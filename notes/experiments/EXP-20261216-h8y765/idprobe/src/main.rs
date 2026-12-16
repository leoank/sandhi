//! EXP-20261216-h8y765: what stays constant for a machine. Usage:
//!   idprobe tailnet <auth key file> <scratch dir>   (Q1 to Q3, on the tailnet the key joins)
//!   idprobe iroh                                     (Q4, on loopback)
//! Devices are ephemeral and named `sandhi-exp9-*`; the auth key is read, never printed.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use sandhi_tailnet::{AuthKey, Options, Tailnet};
use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_stream::StreamExt;

const PORT: u16 = 7109;

#[tokio::main]
async fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("tailnet") => tailnet(Path::new(&args[2]), Path::new(&args[3])).await,
        Some("iroh") => iroh_ids().await,
        _ => bail!("idprobe tailnet <key file> <dir> | idprobe iroh"),
    }
}

async fn join(key: &Path, dir: PathBuf, host: &str) -> Result<Arc<Tailnet>> {
    let t0 = Instant::now();
    let t = Tailnet::start(Options {
        name: host.into(),
        dir,
        hostname: host.into(),
        authkey: Some(AuthKey::File(key.into())),
        ephemeral: true,
        give_up_after: Some(Duration::from_secs(120)),
        stall_after: Some(Duration::from_secs(30)),
    })
    .await
    .with_context(|| format!("joining as {host}"))?;
    println!("  joined as {host} in {:.1} s", t0.elapsed().as_secs_f64());
    Ok(t)
}

/// The identity fields of a status entry (`Self` or a peer): nothing else, and no addresses
/// outside the tailnet.
fn ident(e: &Value) -> String {
    format!(
        "ID={} PublicKey={} HostName={} DNSName={} UserID={} Tags={}",
        e["ID"].as_str().unwrap_or("?"),
        e["PublicKey"].as_str().unwrap_or("?"),
        e["HostName"].as_str().unwrap_or("?"),
        e["DNSName"].as_str().unwrap_or("?").trim_end_matches('.'),
        e["UserID"],
        e["Tags"]
    )
}

async fn me(t: &Arc<Tailnet>) -> Result<Value> {
    // the name settles a moment after the join
    tokio::time::sleep(Duration::from_secs(3)).await;
    Ok(t.status().await?["Self"].clone())
}

/// The peers in `t`'s status whose `field` is `value`.
async fn peers_with(t: &Arc<Tailnet>, field: &str, value: &str) -> Result<Vec<Value>> {
    let s = t.status().await?;
    Ok(s["Peer"].as_object().into_iter().flatten().map(|(_, p)| p.clone()).filter(|p| p[field].as_str() == Some(value)).collect())
}

async fn leave(t: Arc<Tailnet>) {
    drop(t);
    // starts right after a close hung more often (EXP-20261207-rpp57b)
    tokio::time::sleep(Duration::from_secs(5)).await;
}

async fn tailnet(key: &Path, dir: &Path) -> Result<()> {
    println!("== observer");
    let obs = join(key, dir.join("o"), "sandhi-exp9-o").await?;
    println!("  {}", ident(&me(&obs).await?));

    println!("== S1 restart from the same state");
    let a = join(key, dir.join("a"), "sandhi-exp9-a").await?;
    let first = me(&a).await?;
    println!("  first:   {}", ident(&first));
    leave(a).await;
    let a = join(key, dir.join("a"), "sandhi-exp9-a").await?;
    println!("  again:   {}", ident(&me(&a).await?));

    println!("== S2 rename: the same state, host name sandhi-exp9-a2");
    leave(a).await;
    let a = join(key, dir.join("a"), "sandhi-exp9-a2").await?;
    let renamed = me(&a).await?;
    println!("  renamed: {}", ident(&renamed));
    for p in peers_with(&obs, "ID", first["ID"].as_str().unwrap_or("")).await? {
        println!("  observer sees it as: {}", ident(&p));
    }

    println!("== S3 lost state: a fresh state directory, host name sandhi-exp9-a2, while the first device is listed");
    leave(a).await;
    let b = join(key, dir.join("b"), "sandhi-exp9-a2").await?;
    println!("  fresh:   {}", ident(&me(&b).await?));
    leave(b).await;

    println!("== S4 takeover: wait until the observer no longer lists the first device, then a new device takes its name");
    let t0 = Instant::now();
    let gone = loop {
        let left = peers_with(&obs, "ID", first["ID"].as_str().unwrap_or("")).await?;
        if left.is_empty() {
            break true;
        }
        if t0.elapsed() > Duration::from_secs(900) {
            break false;
        }
        tokio::time::sleep(Duration::from_secs(15)).await;
    };
    println!("  first device gone from the observer's list: {gone} after {:.0} s", t0.elapsed().as_secs_f64());
    let c = join(key, dir.join("c"), "sandhi-exp9-a2").await?;
    println!("  new:     {}", ident(&me(&c).await?));

    println!("== S5 an inbound caller: c dials the observer 20 times; the observer looks each caller up");
    let mut incoming = obs.incoming(PORT)?;
    let looker = obs.clone();
    let server = tokio::spawn(async move {
        let mut times = Vec::new();
        while let Some(conn) = incoming.next().await {
            let mut conn = conn.unwrap();
            let addr = conn.remote().addr.clone();
            let t0 = Instant::now();
            let found = conn.remote().peer().await;
            times.push(t0.elapsed());
            let status = looker.status().await.unwrap();
            let entry = status["Peer"].as_object().into_iter().flatten().map(|(_, p)| p).find(|p| {
                p["TailscaleIPs"].as_array().into_iter().flatten().any(|ip| ip.as_str() == Some(addr.as_str()))
            });
            if times.len() == 1 {
                println!("  whois says: {found:?}");
                println!("  its entry:  {}", entry.map(ident).unwrap_or_default());
            }
            let _ = conn.write_all(b"x").await;
            if times.len() == 20 {
                break;
            }
        }
        times.sort();
        println!(
            "  whois (one status read): min {:.1} ms, median {:.1} ms, max {:.1} ms over {}",
            times[0].as_secs_f64() * 1e3,
            times[times.len() / 2].as_secs_f64() * 1e3,
            times[times.len() - 1].as_secs_f64() * 1e3,
            times.len()
        );
    });
    let target = format!("{}:{PORT}", obs.status().await?["Self"]["TailscaleIPs"][0].as_str().unwrap_or(""));
    for _ in 0..20 {
        let mut s = c.dial(&target).await?;
        let mut b = [0u8; 1];
        let _ = s.read(&mut b).await;
    }
    server.await?;
    println!("== tags: libtailscale's API sets dir, hostname, authkey, ephemeral and logfd; no tags");
    Ok(())
}

/// Q4: one key, two endpoints on different addresses; an accepted connection's remote id.
async fn iroh_ids() -> Result<()> {
    use iroh::endpoint::presets;
    use iroh::{Endpoint, EndpointAddr, RelayMode, SecretKey};
    const ALPN: &[u8] = b"idprobe/0";
    let bind = |key: SecretKey, addr: &str| {
        let addr: std::net::SocketAddr = addr.parse().unwrap();
        async move {
            Endpoint::builder(presets::N0)
                .secret_key(key)
                .alpns(vec![ALPN.to_vec()])
                .clear_address_lookup()
                .relay_mode(RelayMode::Disabled)
                .clear_ip_transports()
                .bind_addr(addr)?
                .bind()
                .await
                .map_err(anyhow::Error::from)
        }
    };
    let key = SecretKey::generate();
    let one = bind(key.clone(), "127.0.0.1:0").await?;
    let id_one = one.id();
    let one_addrs = one.bound_sockets();
    one.close().await;
    // a second endpoint on another port (macOS has no 127.0.0.2 unless configured): the id
    // comes from the key alone
    let two = bind(key.clone(), "127.0.0.1:0").await?;
    println!(
        "== iroh: one key, two endpoints ({:?}, then {:?}): ids equal {} ({})",
        one_addrs, two.bound_sockets(), id_one == two.id(), two.id()
    );
    let dialler_key = SecretKey::generate();
    let dialler = bind(dialler_key.clone(), "127.0.0.1:0").await?;
    let mut addr = EndpointAddr::new(two.id());
    for a in two.bound_sockets() {
        addr = addr.with_ip_addr(a);
    }
    let accept = tokio::spawn(async move {
        let incoming = two.accept().await.unwrap();
        let conn = incoming.accept().unwrap().await.unwrap();
        conn.remote_id()
    });
    let _conn = dialler.connect(addr, ALPN).await?;
    let seen = accept.await?;
    println!("  accepted connection's remote id is the dialler's: {}", seen == dialler_key.public());
    Ok(())
}
