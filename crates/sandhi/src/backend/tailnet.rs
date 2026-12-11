//! A tailnet backend: its dutavas is an embedded tsnet identity (`sandhi-tailnet`, ADR-0002).

use std::io;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Result;
use sandhi_tailnet::{AuthKey, Options, Stalled, Tailnet};
use tokio::sync::mpsc;
use tokio_stream::StreamExt;

use super::{Backend, BoxDatagrams, BoxFuture, BoxIo, Datagrams, Inbound, InboundUdp, Peer};
use crate::config::TailnetConfig;

/// A start from saved state returns before the netmap names the peers, so a dial by name
/// may fail at first ([[saarthi/EXP-20261112-rq8kgc]]): dials are retried this long after
/// the dutavas came up.
const SETTLING: Duration = Duration::from_secs(30);
const RETRY_EVERY: Duration = Duration::from_millis(500);
/// How long a join may go unanswered before the backend is reported failed. A join the
/// tailnet will not let through without a person fails within seconds.
const JOIN_LIMIT: Duration = Duration::from_secs(600);
/// How often a missing auth key file is looked for.
const KEY_POLL: Duration = Duration::from_secs(1);
/// A start whose `tailscale_up` has not returned in this long, and that waits for no person,
/// is taken as hung: a healthy one takes ~2 s ([[EXP-20261207-rc4pn4]]).
const STALL: Duration = Duration::from_secs(20);
/// How long to wait before each start again after a hung one, on the same state
/// ([[EXP-20261207-rpp57b]]); the first not at once, as starts right after a close hung
/// more often. Past the last the backend gives up with [`Hung`], and the daemon exits for
/// the service manager to start it fresh: each hung start leaves a thread blocked for good.
const RESTARTS: [Duration; 4] =
    [Duration::from_secs(5), Duration::from_secs(15), Duration::from_secs(60), Duration::from_secs(120)];

/// A backend whose starts hung, one after another, past [`RESTARTS`].
#[derive(Debug)]
pub struct Hung(pub String);

impl std::fmt::Display for Hung {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::error::Error for Hung {}

pub struct TailnetBackend {
    tailnet: Arc<Tailnet>,
    up_at: Instant,
}

impl TailnetBackend {
    /// Joins `name`'s tailnet with its state under `state_dir/<name>`.
    pub async fn start(name: &str, config: &TailnetConfig, state_dir: &Path) -> Result<TailnetBackend> {
        let hostname = match &config.hostname {
            Some(h) => h.clone(),
            None => this_hostname()?,
        };
        let dir = state_dir.join(name);
        if let Some(file) = &config.authkey_file {
            wait_for_key(file, &dir, JOIN_LIMIT, KEY_POLL).await?;
        }
        let opts = Options {
            name: name.to_string(),
            dir,
            hostname,
            authkey: config.authkey_file.clone().map(AuthKey::File),
            ephemeral: config.ephemeral,
            give_up_after: Some(JOIN_LIMIT),
            stall_after: Some(STALL),
        };
        let tailnet = with_restarts(name, &RESTARTS, || Tailnet::start(opts.clone())).await?;
        Ok(TailnetBackend { tailnet, up_at: Instant::now() })
    }
}

impl Backend for TailnetBackend {
    fn dial<'a>(&'a self, host: &'a str, port: u16) -> BoxFuture<'a, io::Result<BoxIo>> {
        Box::pin(async move {
            let addr = format!("{host}:{port}");
            loop {
                match self.tailnet.dial(&addr).await {
                    Ok(s) => return Ok(Box::new(s) as BoxIo),
                    Err(e) if self.up_at.elapsed() < SETTLING => {
                        tracing::debug!(tailnet = %self.tailnet.name(), %addr, error = %e, "dial failed while the tailnet settles; retrying");
                        tokio::time::sleep(RETRY_EVERY).await;
                    }
                    Err(e) => return Err(e),
                }
            }
        })
    }

    fn listen(&self, port: u16) -> io::Result<mpsc::Receiver<Inbound>> {
        let mut incoming = self.tailnet.incoming(port).map_err(|e| io::Error::other(format!("{e:#}")))?;
        let (tx, rx) = mpsc::channel(16);
        let name = self.tailnet.name().to_string();
        tokio::spawn(async move {
            while let Some(conn) = incoming.next().await {
                let conn = match conn {
                    Ok(c) => c,
                    Err(e) => {
                        tracing::warn!(tailnet = %name, port, error = %e, "accepting a connection failed");
                        continue;
                    }
                };
                let caller = match conn.remote().peer().await {
                    Some(p) => format!("{p} at {}", conn.remote().addr),
                    None => conn.remote().addr.clone(),
                };
                if tx.send(Inbound { io: Box::new(conn), caller }).await.is_err() {
                    return;
                }
            }
        });
        Ok(rx)
    }

    fn dial_udp<'a>(&'a self, host: &'a str, port: u16) -> BoxFuture<'a, io::Result<BoxDatagrams>> {
        Box::pin(async move {
            let addr = format!("{host}:{port}");
            loop {
                match self.tailnet.dial_udp(&addr).await {
                    Ok(d) => return Ok(Box::new(d) as BoxDatagrams),
                    Err(e) if self.up_at.elapsed() < SETTLING => {
                        tracing::debug!(tailnet = %self.tailnet.name(), %addr, error = %e, "udp dial failed while the tailnet settles; retrying");
                        tokio::time::sleep(RETRY_EVERY).await;
                    }
                    Err(e) => return Err(e),
                }
            }
        })
    }

    fn listen_udp(&self, port: u16) -> io::Result<mpsc::Receiver<InboundUdp>> {
        let mut incoming = self.tailnet.incoming_udp(port).map_err(|e| io::Error::other(format!("{e:#}")))?;
        let (tx, rx) = mpsc::channel(16);
        let name = self.tailnet.name().to_string();
        tokio::spawn(async move {
            while let Some(conn) = incoming.next().await {
                let conn = match conn {
                    Ok(c) => c,
                    Err(e) => {
                        tracing::warn!(tailnet = %name, port, error = %e, "accepting udp failed");
                        continue;
                    }
                };
                let caller = match conn.remote().peer().await {
                    Some(p) => format!("{p} at {}", conn.remote().addr),
                    None => conn.remote().addr.clone(),
                };
                if tx.send(InboundUdp { io: Box::new(conn.io), caller }).await.is_err() {
                    return;
                }
            }
        });
        Ok(rx)
    }

    fn ping<'a>(&'a self, host: &'a str, wait: Duration) -> BoxFuture<'a, io::Result<Option<Duration>>> {
        Box::pin(self.tailnet.ping(host, wait))
    }

    fn this_machine(&self) -> BoxFuture<'_, io::Result<Option<String>>> {
        Box::pin(async move {
            let ours = local_addresses()?;
            let holders = self.tailnet.holders(ours).await.map_err(|e| io::Error::other(format!("{e:#}")))?;
            Ok(holders.into_iter().next())
        })
    }

    fn peers(&self) -> BoxFuture<'_, io::Result<Option<Vec<Peer>>>> {
        Box::pin(async move {
            let nodes = self.tailnet.peers().await.map_err(|e| io::Error::other(format!("{e:#}")))?;
            Ok(nodes.map(|n| n.into_iter().map(|n| Peer { name: n.name, online: n.online }).collect()))
        })
    }

    fn describe(&self) -> String {
        self.tailnet.ips()
    }
}

/// Starts with `start`, and again after each start that stalled, waiting `waits` in turn;
/// a stall past the last is [`Hung`]. Any other error ends it.
async fn with_restarts<T, F, Fut>(name: &str, waits: &[Duration], mut start: F) -> Result<T>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<T>>,
{
    let mut waits = waits.iter();
    let mut tries = 0;
    loop {
        tries += 1;
        match start().await {
            Ok(t) => return Ok(t),
            Err(e) if e.is::<Stalled>() => match waits.next() {
                Some(wait) => {
                    tracing::warn!(tailnet = %name, error = %e, retry_in_s = wait.as_secs(), "the start hung; it is closed and started again on the same state");
                    tokio::time::sleep(*wait).await;
                }
                None => return Err(Hung(format!("{e}, {tries} times in a row; giving up")).into()),
            },
            Err(e) => return Err(e),
        }
    }
}

/// Waits for an auth key file that is not there yet, when a join will need it: the
/// service can start before agenix has decrypted the key (ADR-0007). An identity that
/// has joined before needs no key, so its start is never held up.
async fn wait_for_key(file: &Path, dir: &Path, limit: Duration, poll: Duration) -> Result<()> {
    // tsnet keeps the node key in this file; `sandhi-tailnet` reads the auth key only
    // while it is missing.
    let joined = || dir.join("tailscaled.state").exists();
    if file.exists() || joined() {
        return Ok(());
    }
    tracing::info!(file = %file.display(), "waiting for the auth key file");
    let deadline = Instant::now() + limit;
    while !file.exists() {
        if Instant::now() >= deadline {
            anyhow::bail!("the auth key file {} did not appear in {} s", file.display(), limit.as_secs());
        }
        tokio::time::sleep(poll).await;
    }
    Ok(())
}

/// This machine's hostname, without a `.local` or other domain.
fn this_hostname() -> Result<String> {
    let mut buf = [0u8; 256];
    if unsafe { libc::gethostname(buf.as_mut_ptr().cast(), buf.len()) } != 0 {
        anyhow::bail!("gethostname: {}", io::Error::last_os_error());
    }
    let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    let name = String::from_utf8_lossy(&buf[..end]);
    Ok(name.split('.').next().unwrap_or_default().to_string())
}

/// The addresses on this machine's interfaces, as `getifaddrs` lists them: a system
/// tailscaled's tailnet addresses among them, on its `tailscale0` or `utun`.
fn local_addresses() -> io::Result<Vec<std::net::IpAddr>> {
    let mut out = Vec::new();
    // SAFETY: getifaddrs gives a list freed by freeifaddrs; each entry is read before that,
    // and an address is read by its family's size.
    unsafe {
        let mut list: *mut libc::ifaddrs = std::ptr::null_mut();
        if libc::getifaddrs(&mut list) != 0 {
            return Err(io::Error::last_os_error());
        }
        let mut i = list;
        while !i.is_null() {
            let a = (*i).ifa_addr;
            if !a.is_null() {
                match i32::from((*a).sa_family) {
                    libc::AF_INET => {
                        let s = &*(a as *const libc::sockaddr_in);
                        out.push(std::net::Ipv4Addr::from(u32::from_be(s.sin_addr.s_addr)).into());
                    }
                    libc::AF_INET6 => {
                        let s = &*(a as *const libc::sockaddr_in6);
                        out.push(std::net::Ipv6Addr::from(s.sin6_addr.s6_addr).into());
                    }
                    _ => {}
                }
            }
            i = (*i).ifa_next;
        }
        libc::freeifaddrs(list);
    }
    Ok(out)
}

impl Datagrams for sandhi_tailnet::Datagrams {
    fn send<'a>(&'a self, b: &'a [u8]) -> BoxFuture<'a, io::Result<usize>> {
        Box::pin(sandhi_tailnet::Datagrams::send(self, b))
    }
    fn recv<'a>(&'a self, b: &'a mut [u8]) -> BoxFuture<'a, io::Result<usize>> {
        Box::pin(sandhi_tailnet::Datagrams::recv(self, b))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: Duration = Duration::from_millis(10);

    fn stalled() -> anyhow::Error {
        Stalled { name: "home".into(), after: STALL }.into()
    }

    #[test]
    fn this_machines_addresses_include_loopback() {
        let ours = local_addresses().unwrap();
        assert!(ours.contains(&std::net::Ipv4Addr::LOCALHOST.into()), "{ours:?}");
    }

    #[tokio::test(start_paused = true)]
    async fn a_hung_start_is_started_again_after_a_wait() {
        let tries = std::sync::atomic::AtomicUsize::new(0);
        let started = tokio::time::Instant::now();
        let r = with_restarts("home", &RESTARTS, || async {
            match tries.fetch_add(1, std::sync::atomic::Ordering::SeqCst) {
                0 | 1 => Err(stalled()),
                _ => Ok("up"),
            }
        })
        .await;
        assert_eq!(r.unwrap(), "up");
        assert_eq!(tries.into_inner(), 3);
        assert_eq!(started.elapsed(), RESTARTS[0] + RESTARTS[1]);
    }

    #[tokio::test(start_paused = true)]
    async fn starts_that_keep_hanging_give_up_as_hung() {
        let tries = std::sync::atomic::AtomicUsize::new(0);
        let e = with_restarts("home", &RESTARTS, || async {
            tries.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Err::<(), _>(stalled())
        })
        .await
        .unwrap_err();
        assert_eq!(tries.into_inner(), RESTARTS.len() + 1);
        assert!(e.is::<Hung>(), "{e}");
        assert!(e.to_string().contains("5 times in a row"), "{e}");
    }

    #[tokio::test(start_paused = true)]
    async fn another_failure_is_not_retried() {
        let tries = std::sync::atomic::AtomicUsize::new(0);
        let e = with_restarts("home", &RESTARTS, || async {
            tries.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Err::<(), _>(anyhow::anyhow!("the auth key was refused"))
        })
        .await
        .unwrap_err();
        assert_eq!(tries.into_inner(), 1);
        assert!(!e.is::<Hung>());
    }

    #[tokio::test]
    async fn a_missing_key_is_waited_for_until_it_appears() {
        let t = tempfile::tempdir().unwrap();
        let key = t.path().join("key");
        let writer = {
            let key = key.clone();
            tokio::spawn(async move {
                tokio::time::sleep(5 * MS).await;
                std::fs::write(key, "k").unwrap();
            })
        };
        wait_for_key(&key, &t.path().join("state"), Duration::from_secs(5), MS).await.unwrap();
        writer.await.unwrap();
    }

    #[tokio::test]
    async fn a_key_that_never_appears_fails_after_the_limit() {
        let t = tempfile::tempdir().unwrap();
        let e = wait_for_key(&t.path().join("key"), &t.path().join("state"), 3 * MS, MS).await.unwrap_err();
        assert!(e.to_string().contains("did not appear"), "{e}");
    }

    #[tokio::test]
    async fn a_joined_identity_needs_no_key() {
        let t = tempfile::tempdir().unwrap();
        std::fs::write(t.path().join("tailscaled.state"), "{}").unwrap();
        wait_for_key(&t.path().join("key"), t.path(), Duration::ZERO, MS).await.unwrap();
    }
}
