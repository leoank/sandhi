//! `sandhi up`: every backend's dutavas, the router, the inbound forwards, the DNS server,
//! the TUN front end and the control socket that `sandhi connect` and `sandhi status` talk to (ADR-0005).
//!
//! The control protocol is one line from the client, `connect <host> <port>` or `status`.
//! To `connect` the daemon answers `ok` and splices the socket to the peer from then on, or
//! answers `error <why>` and closes; to `status` it writes one line per backend and closes.

use std::collections::BTreeMap;
use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpStream, UdpSocket, UnixListener, UnixStream};
use tokio::sync::{mpsc, watch};

use crate::addresses::Addresses;
use crate::backend::tailnet::{Hung, TailnetBackend};
use crate::backend::{Backend, BoxDatagrams, BoxIo, Inbound, InboundUdp};
use crate::config::{Config, Forward, Kind, Protocol};
use crate::dns::{self, Lookup};
use crate::peers::{Found, Peers};
use crate::router::Router;
use crate::tun;

/// How long a connect waits for a backend that is still joining.
const WAIT_FOR_JOIN: Duration = Duration::from_secs(60);

#[derive(Clone)]
pub enum State {
    Joining,
    Ready {
        backend: Arc<dyn Backend>,
        /// Its peers, read again as they change.
        peers: Arc<Peers>,
        /// Forwards that could not be set up.
        problems: Vec<String>,
    },
    Failed(String),
}

struct Entry {
    kind: &'static str,
    forwards: Vec<Forward>,
    state: watch::Receiver<State>,
}

pub struct Daemon {
    router: Router,
    addresses: Addresses,
    backends: BTreeMap<String, Entry>,
    wait_for_join: Duration,
}

/// Settles one backend's state once its dutavas has joined, or not.
pub struct Joiner {
    pub name: String,
    forwards: Vec<Forward>,
    tx: watch::Sender<State>,
}

impl Joiner {
    /// The dutavas is up: its forwards start listening and connects go through it.
    pub fn ready(self, backend: Arc<dyn Backend>) {
        let mut problems = Vec::new();
        for f in self.forwards {
            let listening = match f.protocol {
                Protocol::Tcp => backend.listen(f.port).map(|rx| {
                    tokio::spawn(forward(self.name.clone(), f.clone(), rx));
                }),
                Protocol::Udp => backend.listen_udp(f.port).map(|rx| {
                    tokio::spawn(forward_udp(self.name.clone(), f.clone(), rx));
                }),
            };
            match listening {
                Ok(()) => tracing::info!(backend = %self.name, port = f.port, protocol = %f.protocol, to = %f.to, "forwarding"),
                Err(e) => {
                    tracing::error!(backend = %self.name, port = f.port, protocol = %f.protocol, error = %e, "cannot listen");
                    problems.push(format!("cannot forward {} port {}: {e}", f.protocol, f.port));
                }
            }
        }
        tracing::info!(backend = %self.name, addresses = %backend.describe(), "ready");
        let peers = Arc::new(Peers::new(&self.name, backend.clone()));
        peers.keep_current();
        let (name, tx) = (self.name, self.tx);
        tx.send_replace(State::Ready { backend: backend.clone(), peers, problems });
        // A machine on the network through its own client too has that client answering the
        // network's domains: sandhi's answers would race it (ADR-0003, ADR-0012).
        tokio::spawn(async move {
            match backend.this_machine().await {
                Ok(Some(peer)) => {
                    let zone = crate::config::names_zone(&name);
                    tracing::warn!(backend = %name, %peer, "this machine is on the network outside sandhi too; route only {zone} to sandhi");
                    let why = format!(
                        "this machine is also {peer} on {name}, outside sandhi: leave {name}'s domains to that client and route only {zone} to sandhi"
                    );
                    tx.send_modify(|s| {
                        if let State::Ready { problems, .. } = s {
                            problems.push(why);
                        }
                    });
                }
                Ok(None) => {}
                Err(e) => tracing::debug!(backend = %name, error = %e, "could not tell whether this machine is on the network outside sandhi"),
            }
        });
    }

    pub fn failed(self, why: String) {
        tracing::error!(backend = %self.name, %why, "failed");
        self.tx.send_replace(State::Failed(why));
    }
}

impl Daemon {
    pub fn new(router: Router, addresses: Addresses) -> Daemon {
        Daemon { router, addresses, backends: BTreeMap::new(), wait_for_join: WAIT_FOR_JOIN }
    }

    /// How long a connect waits for a backend still joining; for tests.
    pub fn wait_for_join(mut self, d: Duration) -> Daemon {
        self.wait_for_join = d;
        self
    }

    /// Registers a backend as joining.
    pub fn add(&mut self, name: &str, kind: &'static str, forwards: Vec<Forward>) -> Joiner {
        let (tx, rx) = watch::channel(State::Joining);
        self.backends.insert(name.to_string(), Entry { kind, forwards: forwards.clone(), state: rx });
        Joiner { name: name.to_string(), forwards, tx }
    }

    /// Answers the control socket until accepting fails.
    pub async fn serve(self: Arc<Self>, listener: UnixListener) -> Result<()> {
        loop {
            let (conn, _) = listener.accept().await.context("accepting on the control socket")?;
            let me = self.clone();
            tokio::spawn(async move {
                if let Err(e) = me.handle(conn).await {
                    tracing::debug!(error = %format!("{e:#}"), "control connection");
                }
            });
        }
    }

    async fn handle(&self, mut s: UnixStream) -> Result<()> {
        let line = read_line(&mut s).await?;
        let words: Vec<&str> = line.split_whitespace().collect();
        match words.as_slice() {
            ["connect", host, port] => {
                let opened = match port.parse::<u16>() {
                    Ok(port) => self.open(host, port).await,
                    Err(_) => Err(anyhow!("{port:?} is not a port")),
                };
                match opened {
                    Ok(mut peer) => {
                        s.write_all(b"ok\n").await?;
                        tokio::io::copy_bidirectional(&mut s, &mut peer).await?;
                    }
                    Err(e) => {
                        tracing::info!(%host, %port, error = %format!("{e:#}"), "connect refused");
                        s.write_all(format!("error {}\n", one_line(&e)).as_bytes()).await?;
                    }
                }
            }
            ["status"] => s.write_all(self.status().as_bytes()).await?,
            _ => s.write_all(format!("error unknown command {line:?}\n").as_bytes()).await?,
        }
        Ok(())
    }

    /// A connection to `host:port` through the backend that owns `host`.
    pub async fn open(&self, host: &str, port: u16) -> Result<BoxIo> {
        let route = self.router.route(host).ok_or_else(|| anyhow!("no backend owns {host}"))?;
        let backend = self.ready(&route.backend).await?;
        backend
            .dial(&route.host, port)
            .await
            .with_context(|| format!("dialling {}:{port} on {}", route.host, route.backend))
    }

    /// A connection to the peer DNS gave `addr`'s address to, on `addr`'s port, through
    /// that peer's backend: a flow the TUN front end accepted.
    pub async fn open_addr(&self, addr: SocketAddr) -> Result<BoxIo> {
        let IpAddr::V4(ip) = addr.ip() else { bail!("{addr}: no peer has an IPv6 address here") };
        let (name, host) = self.addresses.lookup(ip).ok_or_else(|| anyhow!("{ip} was given to no peer"))?;
        let backend = self.ready(&name).await?;
        backend
            .dial(&host, addr.port())
            .await
            .with_context(|| format!("dialling {host}:{} on {name}", addr.port()))
    }

    /// UDP to the peer DNS gave `addr`'s address to, on `addr`'s port, through that peer's
    /// backend: a flow the TUN front end saw.
    pub async fn open_addr_udp(&self, addr: SocketAddr) -> Result<BoxDatagrams> {
        let IpAddr::V4(ip) = addr.ip() else { bail!("{addr}: no peer has an IPv6 address here") };
        let (name, host) = self.addresses.lookup(ip).ok_or_else(|| anyhow!("{ip} was given to no peer"))?;
        let backend = self.ready(&name).await?;
        backend
            .dial_udp(&host, addr.port())
            .await
            .with_context(|| format!("dialling udp {host}:{} on {name}", addr.port()))
    }

    /// Pings the peer DNS gave `ip` to, through that peer's backend: the round trip, or
    /// None when it did not answer within [`PING_WAIT`]. An echo request the TUN front end
    /// saw.
    pub async fn ping_addr(&self, ip: Ipv4Addr) -> Result<Option<Duration>> {
        let (name, host) = self.addresses.lookup(ip).ok_or_else(|| anyhow!("{ip} was given to no peer"))?;
        let backend = self.ready(&name).await?;
        backend.ping(&host, PING_WAIT).await.with_context(|| format!("pinging {host} on {name}"))
    }

    /// What DNS should say about `name`: names under the backends' domains, and under their
    /// zones of sandhi's own names (`<peer>.<backend>.internal`, ADR-0012), which give the
    /// same peer the same address. The one-label aliases (`<peer>.<backend>`) are for
    /// `connect` alone and not answered.
    pub async fn lookup(&self, name: &str) -> Lookup {
        let Some(route) = self.router.route(name).filter(|r| r.zone != r.backend) else {
            return Lookup::NotOurs;
        };
        let zone = route.zone.clone();
        let peers = match &*self.backends[&route.backend].state.borrow() {
            State::Ready { peers, .. } => peers.clone(),
            _ => return Lookup::Unavailable { zone },
        };
        let (mut peer, mut known) = (None, true);
        for full in self.router.full_names(&route) {
            match peers.find(&full).await {
                Found::Peer(p) => {
                    peer = Some(p);
                    break;
                }
                Found::NoSuchPeer => {}
                Found::NotKnown => known = false,
            }
        }
        let peer = match peer {
            Some(p) => p,
            None if known => return Lookup::NoSuchName { zone },
            None => return Lookup::Unavailable { zone },
        };
        match self.addresses.assign(&route.backend, &peer.name) {
            Ok(addr) => Lookup::Peer { zone, addr },
            Err(e) => {
                tracing::error!(backend = %route.backend, peer = %peer.name, error = %format!("{e:#}"), "no address");
                Lookup::Unavailable { zone }
            }
        }
    }

    async fn ready(&self, name: &str) -> Result<Arc<dyn Backend>> {
        let entry = self.backends.get(name).ok_or_else(|| anyhow!("no backend {name}"))?;
        let mut rx = entry.state.clone();
        let deadline = tokio::time::Instant::now() + self.wait_for_join;
        loop {
            match &*rx.borrow_and_update() {
                State::Ready { backend, .. } => return Ok(backend.clone()),
                State::Failed(why) => bail!("{name} failed: {why}"),
                State::Joining => {}
            }
            if tokio::time::timeout_at(deadline, rx.changed()).await.is_err() {
                bail!("{name} is still joining");
            }
        }
    }

    /// One line per backend: name, kind, state, addresses, peers and forwards.
    pub fn status(&self) -> String {
        let mut out = String::new();
        for (name, e) in &self.backends {
            let state = match &*e.state.borrow() {
                State::Joining => "joining".to_string(),
                State::Ready { backend, peers, problems } => {
                    let mut s = format!("ready {}", backend.describe());
                    if let Some((n, online)) = peers.count() {
                        s += &format!(" {n} peers ({online} online)");
                    }
                    for p in problems {
                        s += &format!(" ({p})");
                    }
                    s
                }
                State::Failed(why) => format!("failed: {}", why.replace('\n', " ")),
            };
            let forwards: Vec<String> = e
                .forwards
                .iter()
                .map(|f| match f.protocol {
                    Protocol::Tcp => format!("{}->{}", f.port, f.to),
                    Protocol::Udp => format!("{}/udp->{}", f.port, f.to),
                })
                .collect();
            out += &format!("{name} {} {state}", e.kind);
            if !forwards.is_empty() {
                out += &format!(" forwards {}", forwards.join(","));
            }
            out.push('\n');
        }
        out
    }
}

/// Splices each caller on a backend's port to the local service.
async fn forward(backend: String, f: Forward, mut rx: mpsc::Receiver<Inbound>) {
    while let Some(inbound) = rx.recv().await {
        let (backend, f) = (backend.clone(), f.clone());
        tokio::spawn(async move {
            let Inbound { mut io, caller } = inbound;
            match TcpStream::connect(&f.to).await {
                Ok(mut local) => {
                    tracing::info!(%backend, port = f.port, %caller, to = %f.to, "inbound");
                    let _ = tokio::io::copy_bidirectional(&mut io, &mut local).await;
                }
                Err(e) => tracing::warn!(%backend, port = f.port, %caller, to = %f.to, error = %e, "the local service refused"),
            }
        });
    }
}

/// Relays each UDP caller on a backend's port to the local service, from a socket of its own,
/// until either side goes quiet for [`UDP_IDLE`] or the caller ends.
async fn forward_udp(backend: String, f: Forward, mut rx: mpsc::Receiver<InboundUdp>) {
    while let Some(inbound) = rx.recv().await {
        let (backend, f) = (backend.clone(), f.clone());
        tokio::spawn(async move {
            let InboundUdp { io, caller } = inbound;
            let local = match local_udp(&f.to).await {
                Ok(s) => s,
                Err(e) => {
                    tracing::warn!(%backend, port = f.port, %caller, to = %f.to, error = %e, "cannot reach the local udp service");
                    return;
                }
            };
            tracing::info!(%backend, port = f.port, %caller, to = %f.to, "inbound udp");
            let (mut a, mut b) = (vec![0u8; 65536], vec![0u8; 65536]);
            loop {
                tokio::select! {
                    r = io.recv(&mut a) => match r {
                        Ok(0) | Err(_) => break,
                        Ok(n) => { let _ = local.send(&a[..n]).await; }
                    },
                    r = local.recv(&mut b) => match r {
                        Ok(n) => { let _ = io.send(&b[..n]).await; }
                        Err(_) => break,
                    },
                    _ = tokio::time::sleep(UDP_IDLE) => break,
                }
            }
            tracing::debug!(%backend, port = f.port, %caller, "inbound udp ended");
        });
    }
}

/// How long a UDP flow may go without a datagram either way before it is ended.
pub const UDP_IDLE: Duration = Duration::from_secs(60);

/// How long an echo request through the TUN waits for its peer's answer before it is let go
/// unanswered, as a lost packet: the backend's ping would wait for an offline peer for as
/// long as it is let ([[EXP-20261211-gns3e4]]).
pub const PING_WAIT: Duration = Duration::from_secs(2);

/// A UDP socket connected to `to`, from loopback when `to` is.
async fn local_udp(to: &str) -> io::Result<UdpSocket> {
    let addr = tokio::net::lookup_host(to).await?.next().ok_or_else(|| io::Error::other(format!("{to} resolves to nothing")))?;
    let from: SocketAddr = if addr.is_ipv4() { ([0, 0, 0, 0], 0).into() } else { (std::net::Ipv6Addr::UNSPECIFIED, 0).into() };
    let s = UdpSocket::bind(from).await?;
    s.connect(addr).await?;
    Ok(s)
}

/// One `\n`-terminated line, read a byte at a time so nothing after it is consumed.
pub async fn read_line(s: &mut (impl AsyncRead + Unpin)) -> Result<String> {
    let mut line = Vec::new();
    loop {
        let b = s.read_u8().await.context("the line ended early")?;
        if b == b'\n' {
            break;
        }
        if line.len() >= 4096 {
            bail!("the line is too long");
        }
        line.push(b);
    }
    Ok(String::from_utf8(line)?.trim_end_matches('\r').to_string())
}

fn one_line(e: &anyhow::Error) -> String {
    format!("{e:#}").replace('\n', " ")
}

/// Runs the daemon from a config until interrupted.
pub async fn run(config: Config) -> Result<()> {
    let state_dir = config.state_dir();
    private_dir(&state_dir)?;
    let socket = config.socket();
    let listener = bind(&socket)?;

    let addresses = Addresses::load(&state_dir.join("addresses"))?;
    let mut daemon = Daemon::new(Router::new(&config), addresses);
    let mut joins = Vec::new();
    for (name, b) in &config.backends {
        match b.kind()? {
            Kind::Tailnet(t) => joins.push((daemon.add(name, "tailnet", b.forwards.clone()), t)),
        }
    }
    for (joiner, t) in joins {
        let state_dir = state_dir.clone();
        tokio::spawn(async move {
            match TailnetBackend::start(&joiner.name, &t, &state_dir).await {
                Ok(b) => joiner.ready(Arc::new(b)),
                // Each hung start left a thread blocked; a new process starts clean, and
                // the service manager starts one (launchd KeepAlive, systemd Restart).
                Err(e) if e.is::<Hung>() => {
                    tracing::error!(backend = %joiner.name, error = %format!("{e:#}"), "exiting for the service manager to start sandhi again");
                    std::process::exit(75);
                }
                Err(e) => joiner.failed(format!("{e:#}")),
            }
        });
    }
    tracing::info!(socket = %socket.display(), "listening");
    let daemon = Arc::new(daemon);
    // Without the TUN, `sandhi connect` and DNS still work: a device that cannot be had is
    // logged, not fatal.
    if let Some(t) = &config.tun {
        match tun::Device::open(t) {
            Ok(dev) => {
                let daemon = daemon.clone();
                tokio::spawn(async move {
                    if let Err(e) = tun::serve(daemon, dev).await {
                        tracing::error!(error = %format!("{e:#}"), "the TUN front end stopped");
                    }
                });
            }
            Err(e) => tracing::error!(error = %format!("{e:#}"), "no TUN front end"),
        }
    }
    // Without DNS, `sandhi connect` still works: a port taken is logged, not fatal.
    match UdpSocket::bind(config.dns()).await {
        Ok(udp) => {
            tracing::info!(dns = %config.dns(), "answering DNS");
            tokio::spawn(dns::serve(daemon.clone(), udp));
        }
        Err(e) => tracing::error!(dns = %config.dns(), error = %e, "cannot answer DNS"),
    }
    let result = tokio::select! {
        r = daemon.serve(listener) => r,
        _ = shutdown() => Ok(()),
    };
    let _ = std::fs::remove_file(&socket);
    result
}

async fn shutdown() {
    use tokio::signal::unix::{SignalKind, signal};
    let mut term = signal(SignalKind::terminate()).expect("a SIGTERM handler");
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        _ = term.recv() => {}
    }
}

fn private_dir(dir: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
        .with_context(|| format!("restricting {}", dir.display()))
}

/// The control socket, for this user only. A socket left by a daemon that died is
/// replaced; one a running daemon answers on is not.
pub fn bind(socket: &Path) -> Result<UnixListener> {
    use std::os::unix::fs::PermissionsExt;
    if let Some(dir) = socket.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    }
    if socket.exists() {
        if std::os::unix::net::UnixStream::connect(socket).is_ok() {
            bail!("sandhi is already running on {}", socket.display());
        }
        std::fs::remove_file(socket).with_context(|| format!("removing the stale {}", socket.display()))?;
    }
    let listener = UnixListener::bind(socket).with_context(|| format!("binding {}", socket.display()))?;
    std::fs::set_permissions(socket, std::fs::Permissions::from_mode(0o600))
        .with_context(|| format!("restricting {}", socket.display()))?;
    Ok(listener)
}
