//! EXP-20261211-rnzq5h: does iroh 1.7.0 carry what a sandhi backend needs?
//!
//! `irohprobe serve`            prints `id <endpoint id>`, then accepts: each bi stream starts
//!                              with a two-byte port; port 9 discards and answers the byte
//!                              count (8 bytes), any other is spliced to 127.0.0.1:<port>.
//!                              Datagrams are echoed.
//! `irohprobe probe <id> [--relay-only]`
//!                              connects by id alone and reports.
//! `irohprobe dial <id> <port>` splices stdin/stdout to the peer's port (an ssh ProxyCommand).
//! Keys are fresh every start: every run's endpoints are new.

use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use iroh::endpoint::{Connection, presets};
use iroh::address_lookup::AddrFilter;
use iroh::{Endpoint, EndpointId, SecretKey, TransportAddr};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const ALPN: &[u8] = b"sandhi/probe/0";

#[tokio::main]
async fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["serve", rest @ ..] => serve(rest.contains(&"--filter")).await,
        ["probe", id, rest @ ..] => probe(id.parse()?, rest.contains(&"--relay-only"), rest.contains(&"--filter")).await,
        ["dial", id, port] => dial(id.parse()?, port.parse()?).await,
        _ => bail!("usage: irohprobe serve [--filter] | probe <id> [--relay-only] [--filter] | dial <id> <port>"),
    }
}

async fn endpoint(relay_only: bool, filter: bool, alpns: Vec<Vec<u8>>) -> Result<Endpoint> {
    let mut b = Endpoint::builder(presets::N0).secret_key(SecretKey::generate()).alpns(alpns);
    if relay_only {
        b = b.clear_ip_transports();
    }
    if filter {
        // RUN-20261211-spma9b: publish no tailnet (100.64/10, fd7a:115c:a1e0::/48) or sandhi
        // TUN (198.19/16) address
        b = b.addr_filter(AddrFilter::new(|addrs| {
            std::borrow::Cow::Owned(addrs.iter().filter(|a| !tailnet(a)).cloned().collect())
        }));
    }
    Ok(b.bind().await?)
}

fn tailnet(a: &TransportAddr) -> bool {
    match a {
        TransportAddr::Ip(s) => match s.ip() {
            std::net::IpAddr::V4(v) => {
                let o = v.octets();
                (o[0] == 100 && (o[1] & 0xc0) == 64) || (o[0] == 198 && o[1] == 19)
            }
            std::net::IpAddr::V6(v) => v.segments()[..3] == [0xfd7a, 0x115c, 0xa1e0],
        },
        _ => false,
    }
}

async fn serve(filter: bool) -> Result<()> {
    let ep = endpoint(false, filter, vec![ALPN.to_vec()]).await?;
    println!("id {}", ep.id());
    let t = Instant::now();
    ep.online().await;
    println!("online after {:?}; addr {:?}", t.elapsed(), ep.addr());
    while let Some(incoming) = ep.accept().await {
        tokio::spawn(async move {
            let conn = match async { anyhow::Ok(incoming.accept()?.await?) }.await {
                Ok(c) => c,
                Err(e) => return println!("accept failed: {e:#}"),
            };
            println!("connection from {}", conn.remote_id());
            let c = conn.clone();
            tokio::spawn(async move {
                while let Ok(d) = c.read_datagram().await {
                    let _ = c.send_datagram(d);
                }
            });
            while let Ok((mut send, mut recv)) = conn.accept_bi().await {
                tokio::spawn(async move {
                    let port = recv.read_u16().await?;
                    if port == 9 {
                        let mut n = 0u64;
                        let mut buf = vec![0u8; 64 * 1024];
                        while let Some(k) = recv.read(&mut buf).await? {
                            n += k as u64;
                        }
                        send.write_u64(n).await?;
                        send.finish()?;
                        let _ = send.stopped().await;
                        return anyhow::Ok(());
                    }
                    let tcp = tokio::net::TcpStream::connect(("127.0.0.1", port)).await?;
                    let (mut r, mut w) = tcp.into_split();
                    let up = async {
                        tokio::io::copy(&mut recv, &mut w).await?;
                        w.shutdown().await
                    };
                    let down = async {
                        tokio::io::copy(&mut r, &mut send).await?;
                        send.finish().map_err(std::io::Error::other)
                    };
                    let _ = tokio::join!(up, down);
                    anyhow::Ok(())
                });
            }
            println!("connection from {} closed: {:?}", conn.remote_id(), conn.close_reason());
        });
    }
    Ok(())
}

fn paths(conn: &Connection) -> String {
    let mut out = Vec::new();
    for p in conn.paths().iter() {
        out.push(format!(
            "{}{} {:?} rtt {:?}",
            if p.is_selected() { "*" } else { " " },
            if p.is_relay() { "relay" } else { "ip" },
            p.remote_addr(),
            p.rtt()
        ));
    }
    out.join(" | ")
}

async fn probe(id: EndpointId, relay_only: bool, filter: bool) -> Result<()> {
    let t = Instant::now();
    let ep = endpoint(relay_only, filter, vec![]).await?;
    println!("bound in {:?} (relay only: {relay_only}, filter: {filter})", t.elapsed());
    let t = Instant::now();
    let conn = ep.connect(id, ALPN).await.context("connect")?;
    println!("connected in {:?}", t.elapsed());

    // the paths, as they change, for 6 s
    let mut last = String::new();
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(6) {
        let now = paths(&conn);
        if now != last {
            println!("  {:>5} ms  {now}", start.elapsed().as_millis());
            last = now;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }

    // sshd's banner through a stream
    let t = Instant::now();
    let (mut send, mut recv) = conn.open_bi().await?;
    send.write_u16(22).await?;
    let mut banner = vec![0u8; 64];
    let n = tokio::time::timeout(Duration::from_secs(10), recv.read(&mut banner)).await??.unwrap_or(0);
    println!("ssh banner in {:?}: {:?}", t.elapsed(), String::from_utf8_lossy(&banner[..n]).trim());
    send.finish()?;

    // 64 MiB to the discard port
    let total: u64 = 64 << 20;
    let t = Instant::now();
    let (mut send, mut recv) = conn.open_bi().await?;
    send.write_u16(9).await?;
    let chunk = vec![7u8; 256 * 1024];
    let mut sent = 0u64;
    // the paths every 5 s while it goes (RUN-20261211-sn2b8j)
    let watch = conn.clone();
    let watcher = tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(5)).await;
            println!("  during: {}", paths(&watch));
        }
    });
    while sent < total {
        send.write_all(&chunk).await?;
        sent += chunk.len() as u64;
    }
    send.finish()?;
    let got = recv.read_u64().await?;
    watcher.abort();
    let secs = t.elapsed().as_secs_f64();
    println!("64 MiB: {got} bytes taken in {secs:.2} s, {:.1} MB/s", got as f64 / secs / 1e6);
    for p in conn.paths().iter() {
        let s = format!("{:?}", p.stats());
        println!("  path {:?}: {}", p.remote_addr(), &s[..s.len().min(400)]);
    }

    // datagrams
    println!("max datagram size {:?}", conn.max_datagram_size());
    let (mut ok, mut rtts) = (0, Vec::new());
    for i in 0..100u32 {
        let mut d = vec![0u8; 1000];
        d[..4].copy_from_slice(&i.to_be_bytes());
        let t = Instant::now();
        conn.send_datagram(d.into())?;
        if let Ok(Ok(back)) = tokio::time::timeout(Duration::from_millis(1000), conn.read_datagram()).await {
            if back[..4] == i.to_be_bytes() {
                ok += 1;
                rtts.push(t.elapsed());
            }
        }
    }
    rtts.sort();
    println!("datagrams: {ok}/100 echoed, median rtt {:?}", rtts.get(rtts.len() / 2));

    println!("paths now: {}", paths(&conn));
    let s = conn.stats();
    println!("stats: {s:?}");
    if let Some(info) = ep.remote_info(id).await {
        for a in info.addrs() {
            println!("  known addr {:?} usage {:?}", a.addr(), a.usage());
        }
    }
    conn.close(0u32.into(), b"done");

    // a second connection on the same endpoint
    let t = Instant::now();
    let again = ep.connect(id, ALPN).await.context("connect again")?;
    println!("second connection in {:?}: {}", t.elapsed(), paths(&again));
    again.close(0u32.into(), b"done");
    ep.close().await;
    Ok(())
}

async fn dial(id: EndpointId, port: u16) -> Result<()> {
    let ep = endpoint(false, false, vec![]).await?;
    let conn = ep.connect(id, ALPN).await?;
    let (mut send, mut recv) = conn.open_bi().await?;
    send.write_u16(port).await?;
    let up = async {
        tokio::io::copy(&mut tokio::io::stdin(), &mut send).await?;
        send.finish().map_err(std::io::Error::other)
    };
    let mut stdout = tokio::io::stdout();
    let down = tokio::io::copy(&mut recv, &mut stdout);
    let _ = tokio::join!(up, down);
    Ok(())
}
