//! EXP-20261216-dj0xab, Q2: two ephemeral nodes of one tailnet in one process, each with
//! state of its own. Usage: twonodes <auth key file> <tailnet domain> <system node's name>

use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use sandhi::backend::Backend;
use sandhi::backend::tailnet::TailnetBackend;
use sandhi::config::TailnetConfig;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const A: &str = "sandhi-exp8-a";
const B: &str = "sandhi-exp8-b";

async fn echo_on(node: &TailnetBackend, port: u16) -> Result<()> {
    let mut inbound = node.listen(port).context("listen")?;
    tokio::spawn(async move {
        while let Some(mut call) = inbound.recv().await {
            tokio::spawn(async move {
                let mut buf = [0u8; 64];
                let n = call.io.read(&mut buf).await.unwrap_or(0);
                let _ = call.io.write_all(&buf[..n]).await;
                let _ = call.io.shutdown().await;
            });
        }
    });
    Ok(())
}

async fn round_trip(from: &TailnetBackend, host: &str, port: u16, msg: &[u8]) -> Result<String> {
    let t = Instant::now();
    let mut io = tokio::time::timeout(Duration::from_secs(60), from.dial(host, port)).await.context("dial timed out")??;
    io.write_all(msg).await?;
    let mut back = Vec::new();
    tokio::time::timeout(Duration::from_secs(20), io.read_to_end(&mut back)).await.context("read timed out")??;
    Ok(format!("{} back in {:.2} s", String::from_utf8_lossy(&back), t.elapsed().as_secs_f64()))
}

async fn banner(from: &TailnetBackend, host: &str) -> Result<String> {
    let mut io = tokio::time::timeout(Duration::from_secs(60), from.dial(host, 22)).await.context("dial timed out")??;
    let mut buf = [0u8; 64];
    let n = tokio::time::timeout(Duration::from_secs(20), io.read(&mut buf)).await.context("read timed out")??;
    Ok(String::from_utf8_lossy(&buf[..n]).lines().next().unwrap_or("").to_string())
}

#[tokio::main]
async fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let (key, domain, system) = (&args[1], &args[2], &args[3]);
    let base = std::env::temp_dir().join(format!("twonodes-{}", std::process::id()));
    let conf = |host: &str| TailnetConfig { hostname: Some(host.into()), authkey_file: Some(key.into()), ephemeral: true };
    let t = Instant::now();
    let (ca, cb) = (conf(A), conf(B));
    let (a, b) = tokio::try_join!(TailnetBackend::start("a", &ca, &base), TailnetBackend::start("b", &cb, &base))?;
    println!("both up in {:.1} s, state under {}/a and /b", t.elapsed().as_secs_f64(), base.display());
    println!("7. a: {}", a.describe());
    println!("7. b: {}", b.describe());
    echo_on(&a, 7002).await?;
    echo_on(&b, 7001).await?;
    let (fa, fb) = (format!("{A}.{domain}"), format!("{B}.{domain}"));
    println!("8. a -> b: {}", round_trip(&a, &fb, 7001, b"from-a").await.unwrap_or_else(|e| format!("FAILED {e:#}")));
    println!("8. b -> a: {}", round_trip(&b, &fa, 7002, b"from-b").await.unwrap_or_else(|e| format!("FAILED {e:#}")));
    let sys = format!("{system}.{domain}");
    println!("9. a -> {system}:22: {}", banner(&a, &sys).await.unwrap_or_else(|e| format!("FAILED {e:#}")));
    println!("9. b -> {system}:22: {}", banner(&b, &sys).await.unwrap_or_else(|e| format!("FAILED {e:#}")));
    let names = |p: Option<Vec<sandhi::backend::Peer>>| {
        p.unwrap_or_default().into_iter().map(|p| p.name).filter(|n| n.starts_with("sandhi-exp8") || n.starts_with(system.as_str())).collect::<Vec<_>>()
    };
    println!("a sees: {:?}", names(a.peers().await?));
    println!("b sees: {:?}", names(b.peers().await?));
    Ok(())
}
