//! A node's insides ([`crate::Node`], ADR-0015): every backend's state, the router, the
//! inbound forwards, what the DNS server and the TUN front end ask, and the control socket
//! that `sandhi connect` and `sandhi status` talk to (ADR-0005).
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
use serde_json::json;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpStream, UdpSocket, UnixListener, UnixStream};
use tokio::sync::{mpsc, watch};

use crate::addresses::Addresses;
use crate::backend::{Backend, BoxDatagrams, BoxIo, Inbound, InboundUdp, PeerInfo, PeerPath, Probe};
use crate::config::{Forward, Protocol};
use crate::frontend::{self, Frontend, Frontends};
use crate::peers::{Found, Peers};
use crate::router::Router;

/// What the daemon knows of a name.
#[derive(Debug, PartialEq, Eq)]
pub enum Lookup {
    /// No backend owns it as a domain.
    NotOurs,
    /// `zone` is owned by a backend that is not ready or has not been given its peer list
    /// yet, or the name has no address.
    Unavailable { zone: String },
    /// Not on the list of `zone`'s backend.
    NoSuchName { zone: String },
    Peer { zone: String, addr: Ipv4Addr },
}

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
    Failed {
        why: String,
        /// Its start hung again and again (`Error::Hung`): the process is best started afresh.
        hung: bool,
    },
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
    /// The front ends' reports (ADR-0013).
    pub frontends: Frontends,
    /// Who may talk to whom (ADR-0016).
    pub rules: Arc<crate::rules::Rules>,
    /// The local user this daemon runs as (by its uid).
    user: Arc<str>,
    /// This daemon once shared ([`Daemon::shared`]): forwards that bridge backends dial through it.
    me: Me,
}

/// A late handle to the daemon, for forwards started before it is shared.
type Me = Arc<std::sync::OnceLock<std::sync::Weak<Daemon>>>;

/// Settles one backend's state once its dutavas has joined, or not.
pub struct Joiner {
    pub name: String,
    forwards: Vec<Forward>,
    tx: watch::Sender<State>,
    /// The inbound forwards' report, shared by every backend.
    report: Arc<Frontend>,
    gate: Gate,
    me: Me,
}

/// Where an inbound flow is decided (ADR-0016): by the rules, counted by the router and
/// logged, before a byte reaches the local service. The router sits between the front ends
/// and the backends; it is not a front end.
#[derive(Clone)]
pub struct Gate {
    rules: Arc<crate::rules::Rules>,
    /// The local user this daemon runs as: the principal of its outbound flows.
    user: Arc<str>,
}

impl Gate {
    /// Whether the caller on `backend` may reach this machine's `port`: allowed, or refused
    /// in audit mode, which is counted and logged as such.
    pub fn admit(&self, backend: &str, caller: &str, identity: Option<&str>, port: u16, protocol: Protocol) -> bool {
        let flow = crate::rules::Flow::In {
            backend: backend.to_string(),
            caller: identity.unwrap_or("unknown").to_string(),
            port,
            protocol,
        };
        let v = self.rules.decide(&flow);
        let keys = ("in_allowed", "in_refused", "in_audited");
        self.settle(&v, keys, || format!("in from {caller} ({}) to {protocol} port {port} on {backend}", identity.unwrap_or("unknown")))
    }

    /// Whether this machine's user may reach `peer` (its `identity`, where its network says)
    /// on `backend` at `port`.
    pub fn admit_out(&self, backend: &str, peer: &str, identity: Option<&str>, port: u16, protocol: Protocol) -> bool {
        let flow = crate::rules::Flow::Out {
            backend: backend.to_string(),
            user: self.user.to_string(),
            peer: identity.unwrap_or("unknown").to_string(),
            port,
            protocol,
        };
        let v = self.rules.decide(&flow);
        let keys = ("out_allowed", "out_refused", "out_audited");
        self.settle(&v, keys, || format!("out from {} to {peer} ({}) {protocol} port {port} on {backend}", self.user, identity.unwrap_or("unknown")))
    }

    /// Whether the caller on `from` may reach `target` on `to` through a forward here.
    #[allow(clippy::too_many_arguments)]
    pub fn admit_across(
        &self,
        from: &str,
        to: &str,
        caller: &str,
        caller_id: Option<&str>,
        target: &str,
        target_id: Option<&str>,
        port: u16,
        protocol: Protocol,
    ) -> bool {
        let flow = crate::rules::Flow::Across {
            from: from.to_string(),
            to: to.to_string(),
            caller: caller_id.unwrap_or("unknown").to_string(),
            target: target_id.unwrap_or("unknown").to_string(),
            port,
            protocol,
        };
        let v = self.rules.decide(&flow);
        let keys = ("across_allowed", "across_refused", "across_audited");
        self.settle(&v, keys, || {
            format!(
                "across from {caller} ({}) on {from} to {target} ({}) {protocol} port {port} on {to}",
                caller_id.unwrap_or("unknown"),
                target_id.unwrap_or("unknown")
            )
        })
    }

    /// Counts and logs a decision; whether the flow goes ahead.
    fn settle(&self, v: &crate::rules::Verdict, keys: (&'static str, &'static str, &'static str), flow: impl Fn() -> String) -> bool {
        let by = v.by.join(",");
        if v.allowed {
            self.rules.count(keys.0);
        } else if v.enforced {
            self.rules.count(keys.1);
            tracing::warn!(flow = %flow(), %by, "refused by the router");
        } else {
            self.rules.count(keys.2);
            tracing::info!(flow = %flow(), %by, "the router would refuse this (audit)");
        }
        v.proceeds()
    }
}

impl Joiner {
    /// The dutavas is up: its forwards start listening and connects go through it.
    pub fn ready(self, backend: Arc<dyn Backend>) {
        let mut problems = Vec::new();
        for f in self.forwards {
            let listening = match f.protocol {
                Protocol::Tcp => backend.listen(f.port).map(|rx| {
                    tokio::spawn(forward(self.name.clone(), f.clone(), rx, self.report.clone(), self.gate.clone(), self.me.clone()));
                }),
                Protocol::Udp => backend.listen_udp(f.port).map(|rx| {
                    tokio::spawn(forward_udp(self.name.clone(), f.clone(), rx, self.report.clone(), self.gate.clone(), self.me.clone()));
                }),
            };
            if listening.is_ok() {
                self.report.count("listening");
            }
            match listening {
                Ok(()) => tracing::info!(backend = %self.name, port = f.port, protocol = %f.protocol, to = %f.to, "forwarding"),
                Err(e) => {
                    tracing::error!(backend = %self.name, port = f.port, protocol = %f.protocol, error = %e, "cannot listen");
                    problems.push(format!("cannot forward {} port {}: {e}", f.protocol, f.port));
                }
            }
        }
        tracing::info!(backend = %self.name, addresses = %backend.describe(), "ready");
        let peers = Arc::new(Peers::new(&self.name, backend.clone()).telling(self.gate.rules.clone()));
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
        self.tx.send_replace(State::Failed { why, hung: false });
    }

    /// Its start hung, again and again: failed, and the process should be started afresh.
    pub fn hung(self, why: String) {
        tracing::error!(backend = %self.name, %why, "hung");
        self.tx.send_replace(State::Failed { why, hung: true });
    }
}

impl Daemon {
    pub fn new(router: Router, addresses: Addresses) -> Daemon {
        Daemon {
            router,
            addresses,
            backends: BTreeMap::new(),
            wait_for_join: WAIT_FOR_JOIN,
            frontends: Frontends::default(),
            rules: Arc::new(crate::rules::Rules::new(Default::default(), None).expect("empty rules compile")),
            user: crate::rules::local_user().unwrap_or_else(|| "unknown".into()).into(),
            me: Me::default(),
        }
    }

    /// The daemon shared, so forwards that bridge backends can dial through it.
    pub fn shared(self) -> Arc<Daemon> {
        let me = Arc::new(self);
        let _ = me.me.set(Arc::downgrade(&me));
        me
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
        let report = self.frontends.get("forwards");
        if !forwards.is_empty() {
            report.set(frontend::State::Running, "inbound to this machine (`sandhi backends` lists them)");
        }
        Joiner { name: name.to_string(), forwards, tx, report, gate: self.gate(), me: self.me.clone() }
    }

    /// Where inbound flows are decided, by the rules this daemon holds now.
    pub fn gate(&self) -> Gate {
        Gate { rules: self.rules.clone(), user: self.user.clone() }
    }

    /// Whether this machine's user may reach `host:port` on `backend` (ADR-0016), the peer
    /// named by its identity from the backend's peer list; PermissionDenied when the router
    /// refuses it.
    pub async fn may_reach(&self, backend: &str, host: &str, port: u16, protocol: Protocol) -> io::Result<()> {
        let identity = self.identity_of(backend, host).await;
        if self.gate().admit_out(backend, host, identity.as_deref(), port, protocol) {
            Ok(())
        } else {
            Err(io::Error::new(io::ErrorKind::PermissionDenied, format!("the router refuses {protocol} {host}:{port} on {backend}")))
        }
    }

    /// `host`'s identity on `backend`, as its peer list gives it.
    async fn identity_of(&self, backend: &str, host: &str) -> Option<String> {
        let peers = match &*self.backends.get(backend)?.state.borrow() {
            State::Ready { peers, .. } => peers.clone(),
            _ => return None,
        };
        match peers.find(host).await {
            Found::Peer(p) => p.identity,
            _ => None,
        }
    }

    /// The backend that owns `name`, once ready, and the name to dial on it, if this
    /// machine's user may reach its `port`.
    pub async fn route_reach(&self, name: &str, port: u16, protocol: Protocol) -> io::Result<(Arc<dyn Backend>, String)> {
        let route = self
            .router
            .route(name)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, format!("no backend owns {name}")))?;
        let backend = self.ready_io(&route.backend).await?;
        self.may_reach(&route.backend, &route.host, port, protocol).await?;
        Ok((backend, route.host))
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
        let report = self.frontends.get("control");
        if let ["connect", host, port] = words.as_slice() {
            report.count("connects");
            let opened = match port.parse::<u16>() {
                Ok(port) => self.open(host, port).await,
                Err(_) => Err(anyhow!("{port:?} is not a port")),
            };
            match opened {
                Ok(mut peer) => {
                    s.write_all(b"ok\n").await?;
                    report.count("connects_open");
                    let copied = tokio::io::copy_bidirectional(&mut s, &mut peer).await;
                    report.drop_one("connects_open");
                    let (out, back) = copied?;
                    report.add("bytes_out", out);
                    report.add("bytes_in", back);
                }
                Err(e) => {
                    report.count("connects_refused");
                    tracing::info!(%host, %port, error = %format!("{e:#}"), "connect refused");
                    s.write_all(format!("error {}\n", one_line(&e)).as_bytes()).await?;
                }
            }
            return Ok(());
        }
        report.count("requests");
        // Every other request is answered in JSON (ADR-0013), `ping` a line per probe.
        let answer = match words.as_slice() {
            ["status"] => Ok(self.status_report()),
            ["backends"] => Ok(self.backends_report()),
            ["peers"] => self.peers_report(None).await,
            ["peers", backend] => self.peers_report(Some(backend)).await,
            ["peer", name] => self.peer_report(name).await,
            ["frontends"] => Ok(self.frontends.report()),
            // the router at runtime (ADR-0016): the rest of the line is JSON or a path
            ["router"] => Ok(self.router_report()),
            ["deny", ..] => self.rules.deny(serde_json::from_str(rest(&line))?).map(|id| json!({"id": id})),
            ["undeny", id] => self.rules.undeny(id).map(|()| json!({"ok": true})),
            ["why", ..] => self.why(serde_json::from_str(rest(&line))?).await,
            ["reload", ..] => {
                let config = crate::config::Config::load(std::path::Path::new(rest(&line)))?;
                self.rules.set_base(config.router).map(|()| self.router_report())
            }
            #[cfg(feature = "hub")]
            ["bundle", ..] => {
                let signed: crate::rules::hub::Signed = serde_json::from_str(rest(&line))?;
                self.rules.apply_bundle(&signed).map(|version| json!({"version": version}))
            }
            ["try", ..] => {
                let config = crate::config::Config::load(std::path::Path::new(rest(&line)))?;
                self.rules.candidate(config.router).map(|c| c.report())
            }
            ["ping", name, count] => {
                let pinged = match count.parse::<u32>() {
                    Ok(n) => self.ping(name, n, &mut s).await,
                    Err(_) => Err(anyhow!("{count:?} is not a count")),
                };
                match pinged {
                    Ok(()) => return Ok(()),
                    Err(e) => Err(e),
                }
            }
            _ => Err(anyhow!("unknown request {line:?}")),
        };
        let answer = answer.unwrap_or_else(|e| json!({"error": one_line(&e)}));
        s.write_all(format!("{answer}\n").as_bytes()).await?;
        Ok(())
    }

    /// The router: its mode, what its rules hold, its decisions and the local refusals.
    pub fn router_report(&self) -> serde_json::Value {
        let mut r = self.rules.report();
        r["local"] = serde_json::to_value(self.rules.local()).unwrap_or_default();
        r
    }

    /// Which rule would decide a flow, and how: `sandhi why`. Peers may be named by their
    /// names, which the backend's peer list turns into identities, or by identities.
    pub async fn why(&self, q: Why) -> Result<serde_json::Value> {
        let protocol = q.protocol.unwrap_or_default();
        let candidate;
        let rules: &crate::rules::Rules = match &q.with {
            Some(path) => {
                candidate = self.rules.candidate(crate::config::Config::load(path)?.router)?;
                &candidate
            }
            None => &self.rules,
        };
        let flow = match q.direction {
            crate::rules::Direction::In => {
                let backend = q.backend.context("why in: give the backend")?;
                let caller = q.from.context("why in: give the caller")?;
                let caller = self.as_identity(&backend, &caller).await;
                crate::rules::Flow::In { backend, caller, port: q.port, protocol }
            }
            crate::rules::Direction::Out => {
                let to = q.to.context("why out: give the peer's name")?;
                let route = self.router.route(&to).ok_or_else(|| anyhow!("no backend owns {to}"))?;
                let peer = self.as_identity(&route.backend, &route.host).await;
                crate::rules::Flow::Out { backend: route.backend, user: self.user.to_string(), peer, port: q.port, protocol }
            }
            crate::rules::Direction::Across => {
                let from = q.backend.context("why across: give the caller's backend")?;
                let caller = q.from.context("why across: give the caller")?;
                let caller = self.as_identity(&from, &caller).await;
                let to = q.to.context("why across: give the target's name")?;
                let route = self.router.route(&to).ok_or_else(|| anyhow!("no backend owns {to}"))?;
                let target = self.as_identity(&route.backend, &route.host).await;
                crate::rules::Flow::Across { from, to: route.backend, caller, target, port: q.port, protocol }
            }
        };
        let v = rules.decide(&flow);
        Ok(json!({
            "flow": format!("{flow:?}"),
            "allowed": v.allowed,
            "enforced": v.enforced,
            "proceeds": v.proceeds(),
            "by": v.by,
            "candidate": q.with.is_some(),
        }))
    }

    /// `who` as the rules name it: an identity already (`tailnet:…`, `iroh:…`), or a peer's
    /// name on `backend`, through its peer list; `unknown` when the list does not say.
    async fn as_identity(&self, backend: &str, who: &str) -> String {
        if who.starts_with("tailnet:") || who.starts_with("iroh:") {
            return who.to_string();
        }
        self.identity_of(backend, who).await.unwrap_or_else(|| "unknown".into())
    }

    /// A connection to `host:port` through the backend that owns `host`.
    pub async fn open(&self, host: &str, port: u16) -> Result<BoxIo> {
        let route = self.router.route(host).ok_or_else(|| anyhow!("no backend owns {host}"))?;
        let backend = self.ready(&route.backend).await?;
        self.may_reach(&route.backend, &route.host, port, Protocol::Tcp).await?;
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
        self.may_reach(&name, &host, addr.port(), Protocol::Tcp).await?;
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
        self.may_reach(&name, &host, addr.port(), Protocol::Udp).await?;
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
                State::Failed { why, .. } => bail!("{name} failed: {why}"),
                State::Joining => {}
            }
            if tokio::time::timeout_at(deadline, rx.changed()).await.is_err() {
                bail!("{name} is still joining");
            }
        }
    }

    /// The backends' names.
    pub fn backend_names(&self) -> Vec<String> {
        self.backends.keys().cloned().collect()
    }

    /// Waits, with no limit, until `name` has joined or failed (ADR-0015).
    pub async fn joined(&self, name: &str) -> std::result::Result<Arc<dyn Backend>, crate::Error> {
        let entry = self.backends.get(name).ok_or_else(|| crate::Error::NoBackend(name.to_string()))?;
        let mut rx = entry.state.clone();
        loop {
            match &*rx.borrow_and_update() {
                State::Ready { backend, .. } => return Ok(backend.clone()),
                State::Failed { why, hung: false } => {
                    return Err(crate::Error::Failed { backend: name.to_string(), why: why.clone() });
                }
                State::Failed { why, hung: true } => {
                    return Err(crate::Error::Hung { backend: name.to_string(), why: why.clone() });
                }
                State::Joining => {}
            }
            if rx.changed().await.is_err() {
                return Err(crate::Error::Failed { backend: name.to_string(), why: "the node is gone".into() });
            }
        }
    }

    /// `name`'s backend once ready, waiting as a dial does, for the library's calls: no such
    /// backend is NotFound, a failed one NotConnected, one still joining TimedOut.
    pub async fn ready_io(&self, name: &str) -> io::Result<Arc<dyn Backend>> {
        if !self.backends.contains_key(name) {
            return Err(io::Error::new(io::ErrorKind::NotFound, format!("no backend {name}")));
        }
        match tokio::time::timeout(self.wait_for_join, self.joined(name)).await {
            Ok(Ok(b)) => Ok(b),
            Ok(Err(e)) => Err(io::Error::new(io::ErrorKind::NotConnected, e.to_string())),
            Err(_) => Err(io::Error::new(io::ErrorKind::TimedOut, format!("{name} is still joining"))),
        }
    }

    /// The backend that owns `name`, once ready, and the name to dial on it.
    pub async fn route_ready(&self, name: &str) -> io::Result<(Arc<dyn Backend>, String)> {
        let route = self
            .router
            .route(name)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, format!("no backend owns {name}")))?;
        Ok((self.ready_io(&route.backend).await?, route.host))
    }

    /// Every backend as `sandhi backends` shows it (ADR-0013): its kind, state, addresses,
    /// peer count, domains, zone of sandhi's own names, forwards and problems.
    pub fn backends_report(&self) -> serde_json::Value {
        let list = self.backends.iter().map(|(name, e)| {
            let forwards: Vec<_> = e.forwards.iter().map(|f| json!({"port": f.port, "protocol": f.protocol.to_string(), "to": f.to})).collect();
            let mut b = json!({
                "name": name,
                "kind": e.kind,
                "domains": self.router.domains(name),
                "zone": crate::config::names_zone(name),
                "forwards": forwards,
            });
            match &*e.state.borrow() {
                State::Joining => b["state"] = json!("joining"),
                State::Ready { backend, peers, problems } => {
                    b["state"] = json!("ready");
                    b["addresses"] = json!(backend.describe().split(',').filter(|a| !a.is_empty()).collect::<Vec<_>>());
                    b["peers"] = match peers.count() {
                        Some((total, online)) => json!({"total": total, "online": online}),
                        None => serde_json::Value::Null,
                    };
                    b["problems"] = json!(problems);
                }
                State::Failed { why, .. } => {
                    b["state"] = json!("failed");
                    b["why"] = json!(why.replace('\n', " "));
                }
            }
            b
        });
        serde_json::Value::Array(list.collect())
    }

    /// The backends and the front ends, for `sandhi status`.
    pub fn status_report(&self) -> serde_json::Value {
        json!({"backends": self.backends_report(), "router": self.rules.report(), "frontends": self.frontends.report()})
    }

    /// The machines on every ready backend, or on `only`, with their status, path and
    /// traffic, each with its backend, its names and its address in the TUN's range if DNS
    /// gave it one; and the backends that could not say, with why.
    pub async fn peers_report(&self, only: Option<&str>) -> Result<serde_json::Value> {
        if let Some(b) = only
            && !self.backends.contains_key(b)
        {
            bail!("no backend {b}");
        }
        let (mut peers, mut unavailable) = (Vec::new(), Vec::new());
        for name in self.backends.keys().filter(|n| only.is_none_or(|o| o == n.as_str())) {
            match self.peer_infos(name).await {
                Ok(list) => peers.extend(list.into_iter().map(|p| self.peer_json(name, p))),
                Err(e) => unavailable.push(json!({"backend": name, "why": one_line(&e)})),
            }
        }
        Ok(json!({"peers": peers, "unavailable": unavailable}))
    }

    /// The machines `name` means: a name a backend owns (its domain or its zone of
    /// sandhi's own names), or a bare label, matched on every backend.
    pub async fn peer_report(&self, name: &str) -> Result<serde_json::Value> {
        let found = self.find(name).await?;
        Ok(json!({"peers": found.into_iter().map(|(b, p)| self.peer_json(&b, p)).collect::<Vec<_>>()}))
    }

    async fn peer_infos(&self, backend: &str) -> Result<Vec<PeerInfo>> {
        let entry = self.backends.get(backend).ok_or_else(|| anyhow!("no backend {backend}"))?;
        let b = match &*entry.state.borrow() {
            State::Ready { backend, .. } => backend.clone(),
            State::Joining => bail!("{backend} is joining"),
            State::Failed { why, .. } => bail!("{backend} failed: {why}"),
        };
        Ok(b.peer_info().await?)
    }

    async fn find(&self, name: &str) -> Result<Vec<(String, PeerInfo)>> {
        let name = crate::config::normalise(name);
        let mut found = Vec::new();
        if let Some(route) = self.router.route(&name) {
            let full = self.router.full_names(&route);
            for p in self.peer_infos(&route.backend).await? {
                if full.iter().any(|f| crate::peers::names(f, &p.name)) {
                    found.push((route.backend.clone(), p));
                }
            }
        } else if !name.contains('.') {
            for b in self.backends.keys() {
                for p in self.peer_infos(b).await.unwrap_or_default() {
                    if p.name.split('.').next() == Some(name.as_str()) {
                        found.push((b.clone(), p));
                    }
                }
            }
        }
        if found.is_empty() {
            bail!("no peer {name}");
        }
        Ok(found)
    }

    fn peer_json(&self, backend: &str, p: PeerInfo) -> serde_json::Value {
        let label = p.name.split('.').next().unwrap_or_default().to_string();
        let address = self.addresses.get(backend, &p.name);
        let mut v = serde_json::to_value(&p).unwrap_or_default();
        v["backend"] = json!(backend);
        v["names"] = json!([p.name, format!("{label}.{}", crate::config::names_zone(backend))]);
        v["address"] = json!(address.map(|a| a.to_string()));
        v
    }

    /// Probes the path to `name` up to `count` times, a second apart, writing a JSON line
    /// for each and stopping at the first that went direct; then a line that sums them up.
    async fn ping(&self, name: &str, count: u32, s: &mut UnixStream) -> Result<()> {
        let found = self.find(name).await?;
        let [(backend, peer)] = found.as_slice() else {
            let names: Vec<&str> = found.iter().map(|(_, p)| p.name.as_str()).collect();
            bail!("{name} is more than one peer: {}", names.join(", "));
        };
        let b = self.ready(backend).await?;
        let (mut answered, mut direct) = (0, false);
        for seq in 1..=count.max(1) {
            let probe = match b.probe(&peer.name, PROBE_WAIT).await {
                Ok(p) => p,
                Err(e) => Probe { latency_ms: None, path: PeerPath::None, error: Some(e.to_string()) },
            };
            answered += probe.latency_ms.is_some() as u32;
            direct = matches!(probe.path, PeerPath::Direct { .. }) && probe.latency_ms.is_some();
            let mut line = serde_json::to_value(&probe).unwrap_or_default();
            line["seq"] = json!(seq);
            line["peer"] = json!(peer.name);
            s.write_all(format!("{line}\n").as_bytes()).await?;
            if direct || seq == count {
                break;
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
        let sum = json!({"done": true, "peer": peer.name, "backend": backend, "answered": answered, "direct": direct});
        s.write_all(format!("{sum}\n").as_bytes()).await?;
        Ok(())
    }
}

/// Splices each caller on a backend's port to the local service.
async fn forward(backend: String, f: Forward, mut rx: mpsc::Receiver<Inbound>, report: Arc<Frontend>, gate: Gate, me: Me) {
    while let Some(inbound) = rx.recv().await {
        let (backend, f, report, gate, me) = (backend.clone(), f.clone(), report.clone(), gate.clone(), me.clone());
        tokio::spawn(async move {
            let Inbound { mut io, caller, identity } = inbound;
            report.count("tcp_callers");
            if let Some((daemon, route, port)) = bridge(&me, &f) {
                return across(&daemon, &backend, &route, port, io, &caller, identity.as_deref(), &report, &gate).await;
            }
            if !gate.admit(&backend, &caller, identity.as_deref(), f.port, Protocol::Tcp) {
                return;
            }
            match TcpStream::connect(&f.to).await {
                Ok(mut local) => {
                    tracing::info!(%backend, port = f.port, %caller, to = %f.to, "inbound");
                    report.count("tcp_open");
                    if let Ok((inward, outward)) = tokio::io::copy_bidirectional(&mut io, &mut local).await {
                        report.add("bytes_in", inward);
                        report.add("bytes_out", outward);
                    }
                    report.drop_one("tcp_open");
                }
                Err(e) => {
                    report.count("refused_locally");
                    tracing::warn!(%backend, port = f.port, %caller, to = %f.to, error = %e, "the local service refused")
                }
            }
        });
    }
}

/// Relays each UDP caller on a backend's port to the local service, from a socket of its own,
/// until either side goes quiet for [`UDP_IDLE`] or the caller ends.
async fn forward_udp(backend: String, f: Forward, mut rx: mpsc::Receiver<InboundUdp>, report: Arc<Frontend>, gate: Gate, me: Me) {
    while let Some(inbound) = rx.recv().await {
        let (backend, f, report, gate, me) = (backend.clone(), f.clone(), report.clone(), gate.clone(), me.clone());
        tokio::spawn(async move {
            let InboundUdp { io, caller, identity } = inbound;
            report.count("udp_callers");
            if let Some((daemon, route, port)) = bridge(&me, &f) {
                return across_udp(&daemon, &backend, &route, port, io, &caller, identity.as_deref(), &report, &gate).await;
            }
            if !gate.admit(&backend, &caller, identity.as_deref(), f.port, Protocol::Udp) {
                return;
            }
            let local = match local_udp(&f.to).await {
                Ok(s) => s,
                Err(e) => {
                    report.count("refused_locally");
                    tracing::warn!(%backend, port = f.port, %caller, to = %f.to, error = %e, "cannot reach the local udp service");
                    return;
                }
            };
            tracing::info!(%backend, port = f.port, %caller, to = %f.to, "inbound udp");
            report.count("udp_open");
            let (mut a, mut b) = (vec![0u8; 65536], vec![0u8; 65536]);
            let (mut inward, mut outward) = (0u64, 0u64);
            loop {
                tokio::select! {
                    r = io.recv(&mut a) => match r {
                        Ok(0) | Err(_) => break,
                        Ok(n) => { inward += n as u64; let _ = local.send(&a[..n]).await; }
                    },
                    r = local.recv(&mut b) => match r {
                        Ok(n) => { outward += n as u64; let _ = io.send(&b[..n]).await; }
                        Err(_) => break,
                    },
                    _ = tokio::time::sleep(UDP_IDLE) => break,
                }
            }
            report.add("bytes_in", inward);
            report.add("bytes_out", outward);
            report.drop_one("udp_open");
            tracing::debug!(%backend, port = f.port, %caller, "inbound udp ended");
        });
    }
}

/// A `why` question (ADR-0016): a flow, its peers by name or identity, optionally against
/// a candidate config.
#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
pub struct Why {
    /// In, out or across.
    pub direction: crate::rules::Direction,
    /// In: the backend; across: the caller's.
    pub backend: Option<String>,
    /// The caller (in, across): a peer's name or an identity.
    pub from: Option<String>,
    /// The peer (out) or target (across), by a name a backend owns.
    pub to: Option<String>,
    /// The port.
    pub port: u16,
    /// TCP unless said.
    pub protocol: Option<Protocol>,
    /// A candidate config file whose `[router]` decides instead (a dry run).
    pub with: Option<std::path::PathBuf>,
}

/// The rest of a control line after its first word.
fn rest(line: &str) -> &str {
    line.split_once(' ').map(|(_, r)| r.trim()).unwrap_or("")
}

/// The daemon and the target when `f` bridges backends: its `to` is a name a backend owns.
fn bridge(me: &Me, f: &Forward) -> Option<(Arc<Daemon>, crate::router::Route, u16)> {
    let daemon = me.get()?.upgrade()?;
    let (route, port) = daemon.router.across_target(&f.to)?;
    Some((daemon, route, port))
}

/// A caller on `from` carried to a peer on another backend (ADR-0016's across): decided with
/// both identities, then dialled on that backend and spliced.
#[allow(clippy::too_many_arguments)]
async fn across(
    daemon: &Daemon,
    from: &str,
    route: &crate::router::Route,
    port: u16,
    mut io: BoxIo,
    caller: &str,
    caller_id: Option<&str>,
    report: &Frontend,
    gate: &Gate,
) {
    let target_id = daemon.identity_of(&route.backend, &route.host).await;
    if !gate.admit_across(from, &route.backend, caller, caller_id, &route.host, target_id.as_deref(), port, Protocol::Tcp) {
        return;
    }
    let dialled = match daemon.ready(&route.backend).await {
        Ok(b) => b.dial(&route.host, port).await.map_err(anyhow::Error::from),
        Err(e) => Err(e),
    };
    match dialled {
        Ok(mut peer) => {
            tracing::info!(%from, to = %route.backend, %caller, target = %route.host, port, "across");
            report.count("tcp_open");
            if let Ok((inward, outward)) = tokio::io::copy_bidirectional(&mut io, &mut peer).await {
                report.add("bytes_in", inward);
                report.add("bytes_out", outward);
            }
            report.drop_one("tcp_open");
        }
        Err(e) => {
            report.count("refused_locally");
            tracing::warn!(%from, to = %route.backend, %caller, target = %route.host, port, error = %format!("{e:#}"), "the bridged peer could not be reached");
        }
    }
}

/// The same for UDP: datagrams relayed both ways until either side ends or goes quiet.
#[allow(clippy::too_many_arguments)]
async fn across_udp(
    daemon: &Daemon,
    from: &str,
    route: &crate::router::Route,
    port: u16,
    io: BoxDatagrams,
    caller: &str,
    caller_id: Option<&str>,
    report: &Frontend,
    gate: &Gate,
) {
    let target_id = daemon.identity_of(&route.backend, &route.host).await;
    if !gate.admit_across(from, &route.backend, caller, caller_id, &route.host, target_id.as_deref(), port, Protocol::Udp) {
        return;
    }
    let dialled = match daemon.ready(&route.backend).await {
        Ok(b) => b.dial_udp(&route.host, port).await.map_err(anyhow::Error::from),
        Err(e) => Err(e),
    };
    let peer = match dialled {
        Ok(p) => p,
        Err(e) => {
            report.count("refused_locally");
            tracing::warn!(%from, to = %route.backend, %caller, target = %route.host, port, error = %format!("{e:#}"), "the bridged peer could not be reached over udp");
            return;
        }
    };
    tracing::info!(%from, to = %route.backend, %caller, target = %route.host, port, "across udp");
    report.count("udp_open");
    let (mut a, mut b) = (vec![0u8; 65536], vec![0u8; 65536]);
    let (mut inward, mut outward) = (0u64, 0u64);
    loop {
        tokio::select! {
            r = io.recv(&mut a) => match r {
                Ok(0) | Err(_) => break,
                Ok(n) => { inward += n as u64; let _ = peer.send(&a[..n]).await; }
            },
            r = peer.recv(&mut b) => match r {
                Ok(0) | Err(_) => break,
                Ok(n) => { outward += n as u64; let _ = io.send(&b[..n]).await; }
            },
            _ = tokio::time::sleep(UDP_IDLE) => break,
        }
    }
    report.add("bytes_in", inward);
    report.add("bytes_out", outward);
    report.drop_one("udp_open");
}

/// How long a UDP flow may go without a datagram either way before it is ended.
pub const UDP_IDLE: Duration = Duration::from_secs(60);

/// How long an echo request through the TUN waits for its peer's answer before it is let go
/// unanswered, as a lost packet: the backend's ping would wait for an offline peer for as
/// long as it is let ([[EXP-20261211-gns3e4]]).
pub const PING_WAIT: Duration = Duration::from_secs(2);

/// How long one probe of `sandhi ping` waits for its answer.
const PROBE_WAIT: Duration = Duration::from_secs(5);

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
