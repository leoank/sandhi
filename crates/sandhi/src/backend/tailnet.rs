//! A tailnet backend: its dutavas is an embedded tsnet identity (`sandhi-tailnet`, ADR-0002).

use std::io;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Result;
use sandhi_tailnet::{AuthKey, Options, Stalled, Tailnet};
use tokio::sync::mpsc;
use tokio_stream::StreamExt;

use super::{Backend, BoxDatagrams, BoxFuture, BoxIo, Datagrams, Inbound, InboundUdp, Peer, PeerInfo, PeerPath, Probe};
use crate::node::{Secret, Tailnet as Spec};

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

/// A backend whose starts hung, one after another, past `RESTARTS`.
#[derive(Debug)]
pub struct Hung(pub String);

impl std::fmt::Display for Hung {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::error::Error for Hung {}

/// A tailnet backend (ADR-0002): this program as an embedded tsnet identity.
pub struct TailnetBackend {
    tailnet: Arc<Tailnet>,
    up_at: Instant,
    callers: Arc<Callers>,
}

/// Who holds each tailnet address, from the peer list (ADR-0016): read again when an
/// address is not on it, at most once every [`crate::peers::MISS_GAP`], rather than a
/// `whois` of the whole status per connection (17 ms, EXP-20261216-h8y765).
struct Callers {
    tailnet: Arc<Tailnet>,
    by_ip: std::sync::Mutex<(std::collections::HashMap<String, Caller>, Option<Instant>)>,
}

#[derive(Clone)]
struct Caller {
    name: String,
    identity: String,
    tags: Vec<String>,
}

impl Callers {
    fn learn(&self, nodes: &[sandhi_tailnet::Node]) {
        let mut by_ip = std::collections::HashMap::new();
        for n in nodes.iter().filter(|n| !n.id.is_empty()) {
            let c = Caller { name: n.name.clone(), identity: format!("tailnet:{}:{}", self.tailnet.name(), n.id), tags: n.tags.clone() };
            for ip in &n.ips {
                by_ip.insert(ip.clone(), c.clone());
            }
        }
        *self.by_ip.lock().unwrap() = (by_ip, Some(Instant::now()));
    }

    /// The caller at `addr` (`ip:port`) for the log, and its identity.
    async fn who(&self, addr: &str) -> (String, Option<String>) {
        let ip = addr.parse::<std::net::SocketAddr>().map(|a| a.ip().to_string()).unwrap_or_else(|_| addr.to_string());
        let found = |me: &Self| me.by_ip.lock().unwrap().0.get(&ip).cloned();
        let mut caller = found(self);
        let stale = self.by_ip.lock().unwrap().1.is_none_or(|t| t.elapsed() >= crate::peers::MISS_GAP);
        if caller.is_none() && stale {
            if let Ok(Some(nodes)) = self.tailnet.peers().await {
                self.learn(&nodes);
            }
            caller = found(self);
        }
        match caller {
            Some(c) if c.tags.is_empty() => (format!("{} at {addr}", c.name), Some(c.identity)),
            Some(c) => (format!("{} ({}) at {addr}", c.name, c.tags.join(",")), Some(c.identity)),
            None => (addr.to_string(), None),
        }
    }
}

impl TailnetBackend {
    /// Joins `name`'s tailnet with its state under `state_dir/<name>`.
    pub async fn start(name: &str, spec: &Spec, state_dir: &Path) -> Result<TailnetBackend> {
        let hostname = match &spec.hostname {
            Some(h) => h.clone(),
            None => this_hostname()?,
        };
        let dir = state_dir.join(name);
        if let Some(Secret::File(file)) = &spec.auth_key {
            wait_for_key(file, &dir, JOIN_LIMIT, KEY_POLL).await?;
        }
        let authkey = spec.auth_key.clone().map(|k| match k {
            Secret::File(f) => AuthKey::File(f),
            Secret::Value(v) => AuthKey::Value(v),
        });
        let opts = Options {
            name: name.to_string(),
            dir,
            hostname,
            authkey,
            ephemeral: spec.ephemeral,
            give_up_after: Some(JOIN_LIMIT),
            stall_after: Some(STALL),
        };
        let tailnet = with_restarts(name, &RESTARTS, || Tailnet::start(opts.clone())).await?;
        let callers = Arc::new(Callers { tailnet: tailnet.clone(), by_ip: Default::default() });
        Ok(TailnetBackend { tailnet, up_at: Instant::now(), callers })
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
        let callers = self.callers.clone();
        tokio::spawn(async move {
            while let Some(conn) = incoming.next().await {
                let conn = match conn {
                    Ok(c) => c,
                    Err(e) => {
                        tracing::warn!(tailnet = %name, port, error = %e, "accepting a connection failed");
                        continue;
                    }
                };
                let (caller, identity) = callers.who(&conn.remote().addr).await;
                if tx.send(Inbound { io: Box::new(conn), caller, identity }).await.is_err() {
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
        let callers = self.callers.clone();
        tokio::spawn(async move {
            while let Some(conn) = incoming.next().await {
                let conn = match conn {
                    Ok(c) => c,
                    Err(e) => {
                        tracing::warn!(tailnet = %name, port, error = %e, "accepting udp failed");
                        continue;
                    }
                };
                let (caller, identity) = callers.who(&conn.remote().addr).await;
                if tx.send(InboundUdp { io: Box::new(conn.io), caller, identity }).await.is_err() {
                    return;
                }
            }
        });
        Ok(rx)
    }

    fn ping<'a>(&'a self, host: &'a str, wait: Duration) -> BoxFuture<'a, io::Result<Option<Duration>>> {
        Box::pin(self.tailnet.ping(host, wait))
    }

    fn peer_info(&self) -> BoxFuture<'_, io::Result<Vec<PeerInfo>>> {
        Box::pin(async move {
            let status = self.tailnet.status().await.map_err(|e| io::Error::other(format!("{e:#}")))?;
            Ok(peer_info(&status))
        })
    }

    fn probe<'a>(&'a self, host: &'a str, wait: Duration) -> BoxFuture<'a, io::Result<Probe>> {
        Box::pin(async move {
            Ok(match self.tailnet.ping_result(host, "disco", wait).await? {
                Some(r) => probe(&r),
                None => Probe { latency_ms: None, path: PeerPath::None, error: Some(format!("no answer in {wait:?}")) },
            })
        })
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
            if let Some(n) = &nodes {
                self.callers.learn(n);
            }
            let backend = self.tailnet.name();
            Ok(nodes.map(|n| {
                n.into_iter()
                    .map(|n| Peer {
                        identity: (!n.id.is_empty()).then(|| format!("tailnet:{backend}:{}", n.id)),
                        tags: n.tags,
                        name: n.name,
                        online: n.online,
                    })
                    .collect()
            }))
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

/// Each machine in tsnet's status (`ipnstate.Status`), this identity first. The path is
/// `CurAddr` when set (direct), else the home DERP region in `Relay` once the peer is in the
/// engine (traffic has flowed), else none: `Relay` alone is where the peer's relay is, not
/// a path ([[EXP-20261211-jcg5xs]]).
fn peer_info(status: &serde_json::Value) -> Vec<PeerInfo> {
    let peers = status["Peer"].as_object().into_iter().flat_map(|m| m.values());
    std::iter::once((&status["Self"], true))
        .chain(peers.map(|p| (p, false)))
        .filter_map(|(p, this)| {
            let name = p["DNSName"].as_str()?.trim_end_matches('.').to_ascii_lowercase();
            if name.is_empty() {
                return None;
            }
            let text = |k: &str| p[k].as_str().unwrap_or_default().to_string();
            let path = match (text("CurAddr"), text("Relay"), p["InEngine"].as_bool().unwrap_or(false)) {
                _ if this => PeerPath::None,
                (a, _, _) if !a.is_empty() => PeerPath::Direct { via: a },
                (_, r, true) if !r.is_empty() => PeerPath::Relay { via: format!("derp {r}") },
                _ => PeerPath::None,
            };
            let handshake = text("LastHandshake");
            Some(PeerInfo {
                name,
                online: this || p["Online"].as_bool().unwrap_or(false),
                this,
                os: text("OS"),
                addresses: p["TailscaleIPs"].as_array().into_iter().flatten().filter_map(|i| i.as_str().map(str::to_string)).collect(),
                path,
                rx_bytes: p["RxBytes"].as_u64().unwrap_or(0),
                tx_bytes: p["TxBytes"].as_u64().unwrap_or(0),
                last_handshake: (!handshake.is_empty() && !handshake.starts_with("0001-")).then_some(handshake),
            })
        })
        .collect()
}

/// A disco ping's result (`ipnstate.PingResult`) as a probe: direct at `Endpoint`, through a
/// peer relay, or through the DERP region.
fn probe(r: &serde_json::Value) -> Probe {
    let text = |k: &str| r[k].as_str().unwrap_or_default().to_string();
    let path = match (text("Endpoint"), text("PeerRelay"), text("DERPRegionCode")) {
        (e, _, _) if !e.is_empty() => PeerPath::Direct { via: e },
        (_, p, _) if !p.is_empty() => PeerPath::Relay { via: format!("peer relay {p}") },
        (_, _, d) if !d.is_empty() => PeerPath::Relay { via: format!("derp {d}") },
        _ => PeerPath::None,
    };
    let err = text("Err");
    Probe {
        latency_ms: r["LatencySeconds"].as_f64().filter(|_| err.is_empty()).map(|s| (s * 1e6).round() / 1e3),
        path,
        error: (!err.is_empty()).then_some(err),
    }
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
    fn a_peers_path_is_its_direct_address_else_its_relay_once_in_the_engine() {
        let status = serde_json::json!({
            "Self": {"DNSName": "sandhi-rogue.t.ts.net.", "TailscaleIPs": ["100.1.1.1"], "Online": false, "Relay": "lhr"},
            "Peer": {
                "a": {"DNSName": "direct.t.ts.net.", "Online": true, "OS": "linux", "TailscaleIPs": ["100.2.2.2", "fd7a::2"],
                      "CurAddr": "203.0.113.7:59499", "Relay": "iad", "InEngine": true, "RxBytes": 620, "TxBytes": 780,
                      "LastHandshake": "2026-12-11T16:45:40.861269Z"},
                "b": {"DNSName": "relayed.t.ts.net.", "Online": true, "CurAddr": "", "Relay": "lhr", "InEngine": true,
                      "LastHandshake": "2026-12-11T16:45:41.41024Z"},
                "c": {"DNSName": "untouched.t.ts.net.", "Online": true, "CurAddr": "", "Relay": "ord", "InEngine": false,
                      "LastHandshake": "0001-01-01T00:00:00Z"},
                "d": {"DNSName": ""}
            }
        });
        let mut got = peer_info(&status);
        got.sort_by(|a, b| a.name.cmp(&b.name));
        let names: Vec<&str> = got.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["direct.t.ts.net", "relayed.t.ts.net", "sandhi-rogue.t.ts.net", "untouched.t.ts.net"]);
        assert_eq!(got[0].path, PeerPath::Direct { via: "203.0.113.7:59499".into() });
        assert_eq!((got[0].rx_bytes, got[0].tx_bytes, got[0].os.as_str()), (620, 780, "linux"));
        assert_eq!(got[0].addresses, ["100.2.2.2", "fd7a::2"]);
        assert_eq!(got[1].path, PeerPath::Relay { via: "derp lhr".into() });
        assert!(got[2].this && got[2].online && got[2].path == PeerPath::None);
        assert_eq!(got[3].path, PeerPath::None);
        assert_eq!(got[3].last_handshake, None);
        assert_eq!(got[1].last_handshake.as_deref(), Some("2026-12-11T16:45:41.41024Z"));
    }

    #[test]
    fn a_disco_pings_result_says_the_way_it_went() {
        let direct = serde_json::json!({"Err": "", "LatencySeconds": 0.082671, "Endpoint": "203.0.113.7:47552", "DERPRegionCode": ""});
        assert_eq!(probe(&direct), Probe { latency_ms: Some(82.671), path: PeerPath::Direct { via: "203.0.113.7:47552".into() }, error: None });
        let derp = serde_json::json!({"Err": "", "LatencySeconds": 0.093, "Endpoint": "", "PeerRelay": "", "DERPRegionCode": "iad"});
        assert_eq!(probe(&derp).path, PeerPath::Relay { via: "derp iad".into() });
        let failed = serde_json::json!({"Err": "no matching peer", "LatencySeconds": 0.0});
        assert_eq!(probe(&failed), Probe { latency_ms: None, path: PeerPath::None, error: Some("no matching peer".into()) });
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
