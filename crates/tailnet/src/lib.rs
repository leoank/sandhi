//! One tailnet identity inside this process, a tailnet backend's dutavas (ADR-0001),
//! through libtailscale's C API declared by hand: connections accepted on the tailnet,
//! connections dialled through it, TCP and UDP, and the peer behind an address named from
//! the identity's own status.
//!
//! Copied from saarthi's `saarthi-tailnet` at saarthi `954bc23` (saarthi ADR-0015,
//! ADR-0048, ADR-0049; [[saarthi/EXP-20261112-rq8kgc]]) and trimmed of what only saarthi
//! uses: tonic's connector and `Connected`, and the Android log directory (ADR-0002).

mod ffi;

use std::io;
use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use anyhow::{Context as _, Result, bail};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::{UnixDatagram, UnixStream};
use tokio::sync::mpsc;
use tokio_stream::wrappers::ReceiverStream;

/// What an identity is started with.
#[derive(Clone, Debug)]
pub struct Options {
    /// The tailnet's name in sandhi's own config and logs.
    pub name: String,
    /// The node key and the rest of tsnet's state; created if missing.
    pub dir: PathBuf,
    /// The machine name on the tailnet, and so its MagicDNS name.
    pub hostname: String,
    /// The auth key, if any.
    pub authkey: Option<AuthKey>,
    /// The tailnet removes the machine soon after it goes offline: for tests.
    pub ephemeral: bool,
    /// How long a join may take before [`Tailnet::start`] gives up, or None to wait as long
    /// as tsnet does. A join the tailnet will not let through without a person (a login,
    /// an admin's approval) is given up within seconds either way when this is set. tsnet
    /// cannot be stopped mid-join, so the given-up join keeps running in the background:
    /// a caller that sets this tries again with a new state directory, not the same one.
    pub give_up_after: Option<std::time::Duration>,
    /// How long `tailscale_up` may go without returning, and without waiting for a person,
    /// before the start is taken as hung: the instance is closed and [`Stalled`] returned,
    /// for the caller to start again on the same state. A healthy start takes ~2 s; a hung
    /// one never returns, and a new instance on the same state after the close comes up
    /// ([[EXP-20261207-rc4pn4]], [[EXP-20261207-rpp57b]]). The close does not end the hung
    /// call: its thread stays blocked for good. None: no limit.
    pub stall_after: Option<std::time::Duration>,
}

/// A start whose `tailscale_up` did not return within [`Options::stall_after`]; its
/// instance has been closed.
#[derive(Debug)]
pub struct Stalled {
    pub name: String,
    pub after: std::time::Duration,
}

impl std::fmt::Display for Stalled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "joining tailnet {}: no progress in {} s", self.name, self.after.as_secs())
    }
}

impl std::error::Error for Stalled {}

/// Where an identity's auth key comes from.
#[derive(Clone)]
pub enum AuthKey {
    /// A file, read on each start while it exists; it is needed only until the first
    /// join, and again if the tailnet logs the identity out.
    File(PathBuf),
    /// The key itself.
    Value(String),
}

impl std::fmt::Debug for AuthKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AuthKey::File(p) => f.debug_tuple("File").field(p).finish(),
            AuthKey::Value(_) => f.write_str("Value(..)"),
        }
    }
}

/// One tailnet identity. Dropping the last handle leaves the tailnet.
pub struct Tailnet {
    name: String,
    sd: ffi::Server,
    /// Set once the instance is closed: a hung start is closed while its blocked thread
    /// still holds a handle, whose drop must not close it, or another, again.
    closed: std::sync::atomic::AtomicBool,
}

impl std::fmt::Debug for Tailnet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Tailnet").field("name", &self.name).finish()
    }
}

/// Where a connection accepted on a tailnet came from.
#[derive(Clone, Debug)]
pub struct Remote {
    tailnet: Arc<Tailnet>,
    /// The caller's tailnet IP.
    pub addr: String,
}

impl Remote {
    pub fn tailnet_name(&self) -> &str {
        &self.tailnet.name
    }

    /// Who the tailnet says the caller is.
    pub async fn peer(&self) -> Option<Peer> {
        self.tailnet.whois(&self.addr).await
    }
}

/// Who holds a tailnet address, as the identity's own status names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Peer {
    pub host: String,
    /// The owner's login, or the tags for a tagged machine.
    pub login: String,
}

impl std::fmt::Display for Peer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} ({})", self.host, self.login)
    }
}

/// Another machine on the tailnet, as the identity's own status lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node {
    /// Its MagicDNS name, lowercase and without the final dot: `ghost001.tail1234.ts.net`.
    pub name: String,
    pub online: bool,
    /// Its stable node ID, which stays across restarts and renames (sandhi
    /// EXP-20261216-h8y765): the machine, as the tailnet knows it.
    pub id: String,
    /// The tags the tailnet gives it (`tag:neusis`).
    pub tags: Vec<String>,
    /// Its tailnet addresses.
    pub ips: Vec<String>,
}

/// Whether tsnet has already joined from `dir`: it keeps its node key in this file.
fn joined(dir: &Path) -> bool {
    dir.join("tailscaled.state").exists()
}

impl Tailnet {
    /// Joins the tailnet and waits until it is usable. The first join needs the auth key;
    /// later starts use the state in `dir`.
    pub async fn start(opts: Options) -> Result<Arc<Tailnet>> {
        std::fs::create_dir_all(&opts.dir).with_context(|| format!("creating {}", opts.dir.display()))?;
        restrict(&opts.dir)?;
        // tsnet uses the key only when the identity has to log in: the first join, or
        // after the tailnet logged it out. A file may be gone after the first join.
        let authkey = match &opts.authkey {
            Some(AuthKey::Value(key)) => Some(key.trim().to_string()),
            Some(AuthKey::File(file)) => match std::fs::read_to_string(file) {
                Ok(key) => Some(key.trim().to_string()),
                Err(_) if joined(&opts.dir) => None,
                Err(e) => return Err(e).with_context(|| format!("reading {}", file.display())),
            },
            None if joined(&opts.dir) => None,
            None => bail!(
                "tailnet {}: {} holds no state and no auth key was given",
                opts.name,
                opts.dir.display()
            ),
        };
        // tsnet logs a lot; it goes to a file beside its state, not to ours.
        let log = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(opts.dir.join("tsnet.log"))
            .context("opening the tsnet log")?;
        let dir = opts.dir.to_str().context("the tailnet state path is not UTF-8")?;
        let sd = ffi::Server::new(
            dir,
            &opts.hostname,
            authkey.as_deref(),
            opts.ephemeral,
            std::os::fd::IntoRawFd::into_raw_fd(log),
        )
            .with_context(|| format!("tailnet {}", opts.name))?;
        let tailnet = Arc::new(Tailnet { name: opts.name.clone(), sd, closed: Default::default() });
        let up = tailnet.clone();
        let mut joining = tokio::task::spawn_blocking(move || up.sd.up());
        match (opts.give_up_after, opts.stall_after) {
            (None, None) => joining.await?.with_context(|| format!("joining tailnet {}", opts.name))?,
            (limit, stall) => {
                let started = tokio::time::Instant::now();
                // When the tailnet first asked for a person, so a login with the key that is
                // already under way gets a moment to finish.
                let mut asked: Option<tokio::time::Instant> = None;
                loop {
                    tokio::select! {
                        r = &mut joining => {
                            r?.with_context(|| format!("joining tailnet {}", opts.name))?;
                            break;
                        }
                        _ = tokio::time::sleep(std::time::Duration::from_millis(500)) => {
                            if let Some(why) = waits_for_a_person(&tailnet.sd) {
                                let since = *asked.get_or_insert_with(tokio::time::Instant::now);
                                if since.elapsed() >= std::time::Duration::from_secs(3) {
                                    bail!("joining tailnet {}: {why}", opts.name);
                                }
                            } else {
                                asked = None;
                            }
                            if let Some(after) = stall
                                && asked.is_none()
                                && started.elapsed() >= after
                            {
                                tailnet.close();
                                return Err(Stalled { name: opts.name.clone(), after }.into());
                            }
                            if let Some(limit) = limit
                                && started.elapsed() >= limit
                            {
                                bail!("joining tailnet {}: no answer in {} s; this machine may be offline or the tailnet unreachable", opts.name, limit.as_secs());
                            }
                        }
                    }
                }
            }
        }
        tracing::info!(tailnet = %opts.name, hostname = %opts.hostname, ips = %tailnet.sd.ips().unwrap_or_default(), "on the tailnet");
        Ok(tailnet)
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// The identity's tailnet addresses, comma-separated.
    pub fn ips(&self) -> String {
        self.sd.ips().unwrap_or_default()
    }

    /// Connections accepted on `port`. The stream ends when accepting fails.
    pub fn incoming(self: &Arc<Self>, port: u16) -> Result<ReceiverStream<io::Result<Conn>>> {
        self.accepting("tcp", port, |fd, remote| stream(fd).map(|io| Conn { io, remote }))
    }

    /// UDP connections accepted on `port`, one for each calling address and port.
    pub fn incoming_udp(self: &Arc<Self>, port: u16) -> Result<ReceiverStream<io::Result<UdpConn>>> {
        self.accepting("udp", port, |fd, remote| datagrams(fd).map(|io| UdpConn { io, remote }))
    }

    fn accepting<T: Send + 'static>(
        self: &Arc<Self>,
        network: &'static str,
        port: u16,
        wrap: impl Fn(OwnedFd, Remote) -> io::Result<T> + Send + 'static,
    ) -> Result<ReceiverStream<io::Result<T>>> {
        let listener = self.sd.listen(network, &format!(":{port}"))?;
        let (tx, rx) = mpsc::channel(16);
        let me = self.clone();
        let rt = tokio::runtime::Handle::current();
        // `tailscale_accept` blocks, so it gets a thread of its own.
        std::thread::Builder::new()
            .name(format!("tailnet-accept-{}", self.name))
            .spawn(move || {
                let _rt = rt.enter();
                loop {
                    let conn = match ffi::accept(listener) {
                        Ok((fd, addr)) => wrap(fd, Remote { tailnet: me.clone(), addr }),
                        Err(e) => {
                            tracing::warn!(tailnet = %me.name, network, error = %format!("{e:#}"), "accepting stopped");
                            return;
                        }
                    };
                    if tx.blocking_send(conn).is_err() {
                        return;
                    }
                }
            })?;
        Ok(ReceiverStream::new(rx))
    }

    /// A TCP connection to `host:port` on the tailnet. Right after a start from saved
    /// state the name may not resolve yet; the caller retries as for any failed connect.
    pub async fn dial(self: &Arc<Self>, addr: &str) -> io::Result<UnixStream> {
        stream(self.dialled("tcp", addr).await?)
    }

    /// A UDP connection to `host:port` on the tailnet: datagrams to and from that address.
    pub async fn dial_udp(self: &Arc<Self>, addr: &str) -> io::Result<Datagrams> {
        datagrams(self.dialled("udp", addr).await?)
    }

    async fn dialled(self: &Arc<Self>, network: &'static str, addr: &str) -> io::Result<OwnedFd> {
        let me = self.clone();
        let addr = addr.to_string();
        tokio::task::spawn_blocking(move || me.sd.dial(network, &addr))
            .await
            .map_err(io::Error::other)?
            .map_err(|e| io::Error::other(format!("{e:#}")))
    }

    /// Pings the machine named `host` (its MagicDNS name) by ICMP through the tunnel: the
    /// round trip, or None when no answer came within `wait`; an error when the status does
    /// not name `host`. tsnet's ping waits for an offline peer as long as it is let
    /// ([[EXP-20261211-gns3e4]]), so `wait` bounds it.
    pub async fn ping(self: &Arc<Self>, host: &str, wait: std::time::Duration) -> io::Result<Option<std::time::Duration>> {
        let me = self.clone();
        let host = host.to_string();
        tokio::task::spawn_blocking(move || {
            let status = me.sd.status().map_err(|e| io::Error::other(format!("{e:#}")))?;
            let ip = ip_of(&status, &host).ok_or_else(|| io::Error::other(format!("{host} is not on the tailnet")))?;
            me.sd.ping(&ip, wait).map_err(|e| io::Error::other(format!("{e:#}")))
        })
        .await
        .map_err(io::Error::other)?
    }

    /// The names of this tailnet's other machines holding any of `addrs`: given this
    /// machine's own interface addresses, a system tailscaled on the same tailnet.
    pub async fn holders(self: &Arc<Self>, addrs: Vec<std::net::IpAddr>) -> Result<Vec<String>> {
        let me = self.clone();
        let status = tokio::task::spawn_blocking(move || me.sd.status()).await??;
        Ok(holders_in(&status, &addrs))
    }

    /// tsnet's ping of `kind` ("disco", "TSMP", "ICMP") to the machine named `host`, its
    /// whole result as tailscale gives it (`ipnstate.PingResult`), or None when no answer
    /// came within `wait`.
    pub async fn ping_result(self: &Arc<Self>, host: &str, kind: &str, wait: std::time::Duration) -> io::Result<Option<serde_json::Value>> {
        let me = self.clone();
        let (host, kind) = (host.to_string(), kind.to_string());
        tokio::task::spawn_blocking(move || {
            let status = me.sd.status().map_err(|e| io::Error::other(format!("{e:#}")))?;
            let ip = ip_of(&status, &host).ok_or_else(|| io::Error::other(format!("{host} is not on the tailnet")))?;
            me.sd.ping_result(&ip, &kind, wait).map_err(|e| io::Error::other(format!("{e:#}")))
        })
        .await
        .map_err(io::Error::other)?
    }

    /// tsnet's status as it gives it: tailscale's `ipnstate.Status`.
    pub async fn status(self: &Arc<Self>) -> Result<serde_json::Value> {
        let me = self.clone();
        tokio::task::spawn_blocking(move || me.sd.status()).await?
    }

    /// Who holds `addr` on this tailnet, or None when the status does not name it.
    pub async fn whois(self: &Arc<Self>, addr: &str) -> Option<Peer> {
        let me = self.clone();
        let status = tokio::task::spawn_blocking(move || me.sd.status()).await.ok()?.ok()?;
        peer_in(&status, addr)
    }

    /// The machines on the tailnet, this one too, read from its status now: 23 KB, 20 ms
    /// and 4 ms of CPU for 21 peers ([[EXP-20261129-32esk5]]). None until the control plane
    /// has sent the live netmap: a start from saved state is up before it, and may first
    /// show tsnet's cached netmap with no peers ([[EXP-20261207-k2fgfy]]).
    pub async fn peers(self: &Arc<Self>) -> Result<Option<Vec<Node>>> {
        let me = self.clone();
        let status = tokio::task::spawn_blocking(move || me.sd.status()).await??;
        Ok(nodes_in(&status))
    }
}

/// Why a join is stuck waiting for a person, from tsnet's status: a login it cannot do with
/// the key it has, or an admin's approval. None while it is getting on with it.
fn waits_for_a_person(sd: &ffi::Server) -> Option<&'static str> {
    let status = sd.status().ok()?;
    match status["BackendState"].as_str()? {
        "NeedsLogin" if status["AuthURL"].as_str().is_some_and(|u| !u.is_empty()) => Some(
            "the tailnet wants this device to log in again: its auth key was not accepted (revoked, expired or used up) \
             or the device was removed; forget this device's tailnet identity and join with a new key",
        ),
        "NeedsMachineAuth" => Some("the tailnet's admin has to approve this device first"),
        _ => None,
    }
}

impl Tailnet {
    /// Closes the instance, once.
    fn close(&self) {
        if !self.closed.swap(true, std::sync::atomic::Ordering::SeqCst) {
            self.sd.close();
        }
    }
}

impl Drop for Tailnet {
    fn drop(&mut self) {
        self.close();
    }
}

/// The state holds the node key: only this user may read it.
fn restrict(dir: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
        .with_context(|| format!("restricting {}", dir.display()))
}

/// libtailscale's connections are stream sockets ([[EXP-20261112-rq8kgc]]).
fn stream(fd: OwnedFd) -> io::Result<UnixStream> {
    let s = std::os::unix::net::UnixStream::from(fd);
    s.set_nonblocking(true)?;
    UnixStream::from_std(s)
}

/// A UDP connection is a socket that keeps datagram boundaries, as sandhi's flake patches
/// libtailscale to hand over ([[EXP-20261211-bk7d7h]]).
fn datagrams(fd: OwnedFd) -> io::Result<Datagrams> {
    let s = std::os::unix::net::UnixDatagram::from(fd);
    s.set_nonblocking(true)?;
    Ok(Datagrams(UnixDatagram::from_std(s)?))
}

/// UDP to and from one address on the tailnet, a datagram per call. Dropping it ends the
/// connection: it first sends an empty datagram, which libtailscale takes as the end where
/// the socket carries no close of its own (darwin), so zero-length datagrams are not
/// carried.
pub struct Datagrams(UnixDatagram);

impl Datagrams {
    pub async fn send(&self, b: &[u8]) -> io::Result<usize> {
        if b.is_empty() {
            return Ok(0);
        }
        self.0.send(b).await
    }

    /// One datagram into `b`; 0 when the other side has ended the connection.
    pub async fn recv(&self, b: &mut [u8]) -> io::Result<usize> {
        self.0.recv(b).await
    }
}

impl Drop for Datagrams {
    fn drop(&mut self) {
        let _ = self.0.try_send(&[]);
    }
}

/// A UDP connection accepted on a tailnet.
pub struct UdpConn {
    pub io: Datagrams,
    remote: Remote,
}

impl UdpConn {
    /// Who is calling.
    pub fn remote(&self) -> &Remote {
        &self.remote
    }
}

/// Finds `addr` among the peers of a `tailscale_status_json` document.
fn peer_in(status: &serde_json::Value, addr: &str) -> Option<Peer> {
    let ip = addr
        .parse::<std::net::SocketAddr>()
        .map(|a| a.ip().to_string())
        .unwrap_or_else(|_| addr.trim_matches(['[', ']']).to_string());
    let peer = status["Peer"].as_object()?.values().find(|p| {
        p["TailscaleIPs"]
            .as_array()
            .is_some_and(|ips| ips.iter().any(|i| i.as_str() == Some(ip.as_str())))
    })?;
    let tags: Vec<&str> = peer["Tags"].as_array().into_iter().flatten().filter_map(|t| t.as_str()).collect();
    let login = if tags.is_empty() {
        status["User"][peer["UserID"].to_string()]["LoginName"].as_str().unwrap_or_default().to_string()
    } else {
        tags.join(",")
    };
    Some(Peer {
        host: peer["HostName"].as_str().unwrap_or_default().to_string(),
        login,
    })
}

/// The nodes of a `tailscale_status_json` document that have a MagicDNS name, this identity
/// among them (it can dial itself), or None while it is not online: `Self.Online` turns
/// true with the live netmap, and with the peers ([[EXP-20261207-k2fgfy]]).
/// The MagicDNS names of the peers (not this identity) holding any of `addrs`.
fn holders_in(status: &serde_json::Value, addrs: &[std::net::IpAddr]) -> Vec<String> {
    let peers = status["Peer"].as_object().into_iter().flat_map(|m| m.values());
    peers
        .filter(|p| {
            p["TailscaleIPs"].as_array().into_iter().flatten().filter_map(|i| i.as_str()?.parse().ok()).any(|i| addrs.contains(&i))
        })
        .filter_map(|p| Some(p["DNSName"].as_str()?.trim_end_matches('.').to_ascii_lowercase()))
        .collect()
}

/// The IPv4 tailnet address of the machine named `host` (its MagicDNS name, without the
/// final dot), this one too, as [`nodes_in`] lists it.
fn ip_of(status: &serde_json::Value, host: &str) -> Option<String> {
    let peers = status["Peer"].as_object().into_iter().flat_map(|m| m.values());
    let peer = std::iter::once(&status["Self"]).chain(peers).find(|p| {
        p["DNSName"].as_str().is_some_and(|n| n.trim_end_matches('.').eq_ignore_ascii_case(host))
    })?;
    peer["TailscaleIPs"].as_array()?.iter().filter_map(|i| i.as_str()).find(|i| i.contains('.')).map(str::to_string)
}

fn nodes_in(status: &serde_json::Value) -> Option<Vec<Node>> {
    if status["Self"]["Online"] != serde_json::Value::Bool(true) {
        return None;
    }
    let peers = status["Peer"].as_object().into_iter().flat_map(|m| m.values());
    std::iter::once(&status["Self"])
        .chain(peers)
        .filter_map(|p| {
            let name = p["DNSName"].as_str()?.trim_end_matches('.').to_ascii_lowercase();
            let strings = |v: &serde_json::Value| -> Vec<String> {
                v.as_array().into_iter().flatten().filter_map(|s| s.as_str().map(String::from)).collect()
            };
            (!name.is_empty()).then(|| Node {
                name,
                online: p["Online"].as_bool().unwrap_or(false),
                id: p["ID"].as_str().unwrap_or_default().to_string(),
                tags: strings(&p["Tags"]),
                ips: strings(&p["TailscaleIPs"]),
            })
        })
        .collect::<Vec<_>>()
        .into()
}

/// A connection accepted on a tailnet.
pub struct Conn {
    io: UnixStream,
    remote: Remote,
}

impl Conn {
    /// Who is calling.
    pub fn remote(&self) -> &Remote {
        &self.remote
    }
}

impl AsyncRead for Conn {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.io).poll_read(cx, buf)
    }
}

impl AsyncWrite for Conn {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.io).poll_write(cx, buf)
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.io).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.io).poll_shutdown(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn status() -> serde_json::Value {
        json!({
            "Peer": {
                "nodekey:a": {"HostName": "rogue", "TailscaleIPs": ["100.1.2.3", "fd7a::1"], "UserID": 7, "Tags": null},
                "nodekey:b": {"HostName": "ci", "TailscaleIPs": ["100.9.9.9"], "UserID": 8, "Tags": ["tag:ci", "tag:x"]}
            },
            "User": {"7": {"LoginName": "me@github"}, "8": {"LoginName": "tagged-devices"}}
        })
    }

    #[test]
    fn a_peer_is_named_by_its_address_with_or_without_a_port() {
        let want = Some(Peer { host: "rogue".into(), login: "me@github".into() });
        assert_eq!(peer_in(&status(), "100.1.2.3"), want);
        assert_eq!(peer_in(&status(), "100.1.2.3:52011"), want);
        assert_eq!(peer_in(&status(), "[fd7a::1]:7700"), want);
        assert_eq!(peer_in(&status(), "fd7a::1"), want);
    }

    #[test]
    fn a_tagged_peer_is_named_by_its_tags_and_a_stranger_not_at_all() {
        assert_eq!(peer_in(&status(), "100.9.9.9").unwrap().login, "tag:ci,tag:x");
        assert_eq!(peer_in(&status(), "100.4.4.4"), None);
        assert_eq!(peer_in(&json!({}), "100.1.2.3"), None);
    }

    #[test]
    fn nodes_are_listed_by_their_magicdns_names_self_too() {
        let status = json!({
            "Self": {"DNSName": "me.tail1234.ts.net.", "Online": true},
            "Peer": {
                "nodekey:a": {"DNSName": "Ghost001.tail1234.ts.net.", "Online": true, "ID": "nGhost1CNTRL",
                    "Tags": ["tag:neusis"], "TailscaleIPs": ["100.2.2.2", "fd7a::2"]},
                "nodekey:b": {"DNSName": "rogue.tail1234.ts.net.", "Online": false},
                "nodekey:c": {"DNSName": "", "Online": true},
                "nodekey:d": {"HostName": "no-name"}
            }
        });
        let mut nodes = nodes_in(&status).unwrap();
        nodes.sort_by(|a, b| a.name.cmp(&b.name));
        assert_eq!(
            nodes,
            [
                Node {
                    name: "ghost001.tail1234.ts.net".into(),
                    online: true,
                    id: "nGhost1CNTRL".into(),
                    tags: vec!["tag:neusis".into()],
                    ips: vec!["100.2.2.2".into(), "fd7a::2".into()],
                },
                Node { name: "me.tail1234.ts.net".into(), online: true, id: String::new(), tags: vec![], ips: vec![] },
                Node { name: "rogue.tail1234.ts.net".into(), online: false, id: String::new(), tags: vec![], ips: vec![] },
            ]
        );
        assert_eq!(nodes_in(&json!({"Self": {"Online": true}, "Peer": null})), Some(vec![]));
    }

    #[test]
    fn a_machine_is_pinged_at_its_ipv4_address_found_by_name() {
        let status = json!({
            "Self": {"DNSName": "me.tail1234.ts.net.", "TailscaleIPs": ["100.1.1.1", "fd7a::9"]},
            "Peer": {
                "nodekey:a": {"DNSName": "Ghost001.tail1234.ts.net.", "TailscaleIPs": ["fd7a::1", "100.2.2.2"]},
                "nodekey:b": {"DNSName": "v6only.tail1234.ts.net.", "TailscaleIPs": ["fd7a::3"]}
            }
        });
        assert_eq!(ip_of(&status, "ghost001.tail1234.ts.net").as_deref(), Some("100.2.2.2"));
        assert_eq!(ip_of(&status, "me.tail1234.ts.net").as_deref(), Some("100.1.1.1"));
        assert_eq!(ip_of(&status, "v6only.tail1234.ts.net"), None);
        assert_eq!(ip_of(&status, "nobody.tail1234.ts.net"), None);
    }

    #[test]
    fn a_peer_holding_one_of_our_addresses_is_named_and_we_are_not() {
        let status = json!({
            "Self": {"DNSName": "sandhi-rogue.tail1234.ts.net.", "TailscaleIPs": ["100.1.1.1"]},
            "Peer": {
                "nodekey:a": {"DNSName": "Rogue.tail1234.ts.net.", "TailscaleIPs": ["100.2.2.2", "fd7a::2"]},
                "nodekey:b": {"DNSName": "ghost001.tail1234.ts.net.", "TailscaleIPs": ["100.3.3.3"]}
            }
        });
        let ours = |a: &[&str]| holders_in(&status, &a.iter().map(|a| a.parse().unwrap()).collect::<Vec<_>>());
        assert_eq!(ours(&["192.168.1.5", "fd7a::2"]), ["rogue.tail1234.ts.net"]);
        assert!(ours(&["100.1.1.1", "192.168.1.5"]).is_empty(), "this identity is not another machine");
        assert!(ours(&[]).is_empty());
    }

    #[test]
    fn no_list_before_the_live_netmap() {
        // as a start from tsnet's netmap cache shows it
        let cached = json!({"BackendState": "Running", "Self": {"InNetworkMap": true, "Online": false}, "Peer": null});
        assert_eq!(nodes_in(&cached), None);
        assert_eq!(nodes_in(&json!({"BackendState": "NeedsLogin", "Peer": null})), None);
    }

    #[tokio::test]
    async fn a_first_start_without_a_key_is_refused_before_touching_the_network() {
        let dir = tempfile::tempdir().unwrap();
        let err = Tailnet::start(Options {
            name: "home".into(),
            dir: dir.path().join("home"),
            hostname: "sandhi-test".into(),
            authkey: None,
            ephemeral: true,
            give_up_after: None,
            stall_after: None,
        })
        .await
        .unwrap_err();
        assert!(format!("{err:#}").contains("no auth key"), "{err:#}");
    }

    /// Against Tailscale's control plane, so not in the default run: a join whose key the
    /// tailnet refuses, with a limit set, ends with why instead of waiting for ever.
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "needs the network"]
    async fn a_refused_join_is_given_up_with_why() {
        let dir = tempfile::tempdir().unwrap();
        let started = std::time::Instant::now();
        let err = Tailnet::start(Options {
            name: "refused".into(),
            dir: dir.path().join("id"),
            hostname: "sandhi-refused-test".into(),
            authkey: Some(AuthKey::Value("tskey-auth-kNotARealKey-0000000000000000000000000000000000".into())),
            ephemeral: true,
            give_up_after: Some(std::time::Duration::from_secs(30)),
            stall_after: None,
        })
        .await
        .err()
        .expect("a made-up key is refused");
        let took = started.elapsed();
        eprintln!("given up after {took:?}: {err:#}");
        assert!(took < std::time::Duration::from_secs(35), "took {took:?}");
    }
}
