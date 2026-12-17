//! A node built in code (ADR-0015): this program's dutavas on one or more networks, dialling
//! and listening by name in-process, as a Go program uses tsnet. The `sandhi` daemon is one
//! of these, built from its config file. The crate root's documentation has an example.

use std::collections::BTreeMap;
use std::fmt;
use std::io;
#[cfg(feature = "dns")]
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use tokio::net::UnixListener;
use tokio::sync::mpsc;

use crate::addresses::Addresses;
use crate::backend::{Backend, BoxDatagrams, BoxIo, Inbound, InboundUdp, PeerInfo, Probe};
use crate::config::{self, Config, Forward, Kind, Protocol};
use crate::daemon::{Daemon, Joiner};
use crate::frontend;
use crate::router::Router;
use crate::rules::{RouterConfig, Rules};

/// A key, or where to read it.
#[derive(Clone)]
pub enum Secret {
    /// A file, read when the backend starts (and, for an auth key, waited for).
    File(PathBuf),
    /// The key itself.
    Value(String),
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Secret::File(p) => f.debug_tuple("File").field(p).finish(),
            Secret::Value(_) => f.write_str("Value(..)"),
        }
    }
}

/// A tailnet backend: an embedded tsnet identity (ADR-0002). Needs the `tailnet` feature.
#[derive(Clone, Debug, Default)]
pub struct Tailnet {
    /// The machine's name on the tailnet; this machine's hostname when None.
    pub hostname: Option<String>,
    /// The auth key, needed for the first join and after the tailnet logs the identity out.
    pub auth_key: Option<Secret>,
    /// The tailnet removes the machine soon after it goes offline.
    pub ephemeral: bool,
}

/// An iroh backend (ADR-0014): sandhi to sandhi by endpoint id. Needs the `iroh` feature.
#[derive(Clone, Debug)]
pub struct Iroh {
    /// This node's secret key: 32 bytes, or 64 hex characters.
    pub key: Secret,
    /// The relay every member is homed on.
    pub relay: String,
    /// The roster: each member's name and endpoint id (hex). Only these may call.
    pub peers: BTreeMap<String, String>,
}

/// Why a node could not be built or a backend did not come up.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// What the node was given does not hold together: a name owned twice, a port forwarded
    /// twice, no state directory, or a kind of network this build has no feature for.
    Config(String),
    /// The node's own files: its state directory, its address book, its sockets.
    Io(String),
    /// No backend by this name.
    NoBackend(String),
    /// The backend did not join its network.
    Failed {
        /// The backend's name.
        backend: String,
        /// What went wrong.
        why: String,
    },
    /// The backend's start hung, again and again: each left a thread blocked in tsnet for
    /// good. A process that hits this is best started afresh; the `sandhi` daemon exits.
    Hung {
        /// The backend's name.
        backend: String,
        /// What hung.
        why: String,
    },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Config(why) | Error::Io(why) => f.write_str(why),
            Error::NoBackend(name) => write!(f, "no backend {name}"),
            Error::Failed { backend, why } => write!(f, "{backend} failed: {why}"),
            Error::Hung { backend, why } => write!(f, "{backend} hung: {why}"),
        }
    }
}

impl std::error::Error for Error {}

fn config_error(e: anyhow::Error) -> Error {
    Error::Config(format!("{e:#}"))
}

enum Network {
    // read only where the build has the kind's feature
    Tailnet(#[cfg_attr(not(feature = "tailnet"), allow(dead_code))] Tailnet),
    Iroh(#[cfg_attr(not(feature = "iroh"), allow(dead_code))] Iroh),
    Custom(Arc<dyn Backend>),
}

impl Network {
    fn label(&self) -> &'static str {
        match self {
            Network::Tailnet(_) => "tailnet",
            Network::Iroh(_) => "iroh",
            Network::Custom(_) => "custom",
        }
    }
}

struct Entry {
    network: Network,
    domains: Vec<String>,
    forwards: Vec<Forward>,
}

/// What a node is built from: [`Node::builder`].
#[derive(Default)]
pub struct Builder {
    state_dir: Option<PathBuf>,
    backends: BTreeMap<String, Entry>,
    /// Names given twice, or settings for a backend not added: reported by `start`.
    problems: Vec<String>,
    wait_for_join: Option<Duration>,
    router: RouterConfig,
}

impl Builder {
    /// Where each backend keeps its state, and the TUN's address book: required. Not the
    /// `sandhi` daemon's, which would then share its identities.
    pub fn state_dir(mut self, dir: impl Into<PathBuf>) -> Builder {
        self.state_dir = Some(dir.into());
        self
    }

    fn add(mut self, name: &str, network: Network) -> Builder {
        let entry = Entry { network, domains: Vec::new(), forwards: Vec::new() };
        if self.backends.insert(name.to_string(), entry).is_some() {
            self.problems.push(format!("backend {name} is added twice"));
        }
        self
    }

    /// A tailnet backend named `name`, its peers `<peer>.<name>` (ADR-0001).
    pub fn tailnet(self, name: &str, tailnet: Tailnet) -> Builder {
        self.add(name, Network::Tailnet(tailnet))
    }

    /// An iroh backend named `name`.
    pub fn iroh(self, name: &str, iroh: Iroh) -> Builder {
        self.add(name, Network::Iroh(iroh))
    }

    /// A backend of the embedder's own.
    pub fn backend(self, name: &str, backend: Arc<dyn Backend>) -> Builder {
        self.add(name, Network::Custom(backend))
    }

    fn entry(&mut self, name: &str) -> Option<&mut Entry> {
        if !self.backends.contains_key(name) {
            self.problems.push(format!("{name} is not a backend: add it before its domains and forwards"));
        }
        self.backends.get_mut(name)
    }

    /// A DNS domain the backend owns: `<peer>.<domain>` is dialled on it with the name
    /// unchanged (a tailnet's MagicDNS domain).
    pub fn domain(mut self, backend: &str, domain: &str) -> Builder {
        if let Some(e) = self.entry(backend) {
            e.domains.push(domain.to_string());
        }
        self
    }

    /// A local service published into the backend: callers to `port` reach `to`.
    pub fn forward(mut self, backend: &str, port: u16, to: &str, protocol: Protocol) -> Builder {
        if let Some(e) = self.entry(backend) {
            e.forwards.push(Forward { port, to: to.to_string(), protocol });
        }
        self
    }

    /// Who may talk to whom: the rules' base (ADR-0016). Their local layer of refusals is
    /// kept in the state directory, `router-local.json`.
    pub fn router(mut self, router: RouterConfig) -> Builder {
        self.router = router;
        self
    }

    /// How long a dial waits for a backend still joining; 60 s by default.
    pub fn wait_for_join(mut self, d: Duration) -> Builder {
        self.wait_for_join = Some(d);
        self
    }

    /// The node a config file describes (ADR-0005): its backends, domains, forwards and
    /// state directory. The control socket, DNS and the TUN are started on the node.
    pub fn from_config(config: &Config) -> Result<Builder, Error> {
        let mut b = Node::builder().state_dir(config.state_dir()).router(config.router.clone());
        for (name, c) in &config.backends {
            b = match c.kind().map_err(config_error)? {
                Kind::Tailnet(t) => b.tailnet(
                    name,
                    Tailnet { hostname: t.hostname, auth_key: t.authkey_file.map(Secret::File), ephemeral: t.ephemeral },
                ),
                Kind::Iroh(i) => b.iroh(name, Iroh { key: Secret::File(i.key_file), relay: i.relay, peers: i.peers }),
            };
            let e = b.backends.get_mut(name).expect("just added");
            e.domains = c.domains.clone();
            e.forwards = c.forwards.clone();
        }
        Ok(b)
    }

    /// Starts the node: each backend joins its network in the background ([`Node::ready`]
    /// waits for one). Must be called within a tokio runtime.
    pub async fn start(self) -> Result<Node, Error> {
        if let Some(p) = self.problems.first() {
            return Err(Error::Config(p.clone()));
        }
        let state_dir = self.state_dir.ok_or_else(|| Error::Config("a node needs a state directory".into()))?;
        config::check_backends(self.backends.iter().map(|(n, e)| (n.as_str(), e.domains.as_slice(), e.forwards.as_slice())))
            .map_err(config_error)?;
        for (name, e) in &self.backends {
            let built = match e.network {
                Network::Tailnet(_) => cfg!(feature = "tailnet"),
                Network::Iroh(_) => cfg!(feature = "iroh"),
                Network::Custom(_) => true,
            };
            if !built {
                let kind = e.network.label();
                return Err(Error::Config(format!("backend {name}: sandhi was built without the `{kind}` feature")));
            }
        }
        private_dir(&state_dir)?;
        let addresses =
            Addresses::load(&state_dir.join("addresses")).map_err(|e| Error::Io(format!("the address book: {e:#}")))?;
        let router = Router::from_backends(self.backends.iter().map(|(n, e)| (n.as_str(), e.domains.as_slice())));
        router.check_forwards(self.backends.iter().map(|(n, e)| (n.as_str(), e.forwards.as_slice()))).map_err(config_error)?;
        let rules = Rules::new(self.router, Some(state_dir.join("router-local.json"))).map_err(config_error)?;
        let mut daemon = Daemon::new(router, addresses);
        daemon.rules = Arc::new(rules);
        if let Some(d) = self.wait_for_join {
            daemon = daemon.wait_for_join(d);
        }
        let mut joins = Vec::new();
        for (name, e) in self.backends {
            joins.push((daemon.add(&name, e.network.label(), e.forwards), e.network));
        }
        for (joiner, network) in joins {
            start_backend(joiner, network, state_dir.clone());
        }
        Ok(Node { daemon: daemon.shared() })
    }
}

fn start_backend(joiner: Joiner, network: Network, state_dir: PathBuf) {
    match network {
        Network::Custom(b) => joiner.ready(b),
        #[cfg(feature = "tailnet")]
        Network::Tailnet(t) => {
            tokio::spawn(async move {
                use crate::backend::tailnet::{Hung, TailnetBackend};
                match TailnetBackend::start(&joiner.name, &t, &state_dir).await {
                    Ok(b) => joiner.ready(Arc::new(b)),
                    Err(e) if e.is::<Hung>() => joiner.hung(format!("{e:#}")),
                    Err(e) => joiner.failed(format!("{e:#}")),
                }
            });
        }
        #[cfg(feature = "iroh")]
        Network::Iroh(i) => {
            tokio::spawn(async move {
                use crate::backend::iroh::{IrohBackend, Options};
                let started = async { IrohBackend::start(Options::from_spec(&joiner.name, &i).await?).await };
                match started.await {
                    Ok(b) => joiner.ready(Arc::new(b)),
                    Err(e) => joiner.failed(format!("{e:#}")),
                }
            });
        }
        // refused by `start` before anything was started
        #[allow(unreachable_patterns)]
        _ => {
            let _ = state_dir;
            unreachable!("a backend kind without its feature")
        }
    }
}

fn private_dir(dir: &Path) -> Result<(), Error> {
    use std::os::unix::fs::PermissionsExt;
    let made = std::fs::create_dir_all(dir)
        .and_then(|()| std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)));
    made.map_err(|e| Error::Io(format!("the state directory {}: {e}", dir.display())))
}

/// This program on its networks: built by [`Node::builder`], dropped to leave them.
#[derive(Clone)]
pub struct Node {
    daemon: Arc<Daemon>,
}

impl Node {
    /// A node to build: give it a state directory and backends, then [`Builder::start`].
    pub fn builder() -> Builder {
        Builder::default()
    }

    /// The backends' names.
    pub fn backends(&self) -> Vec<String> {
        self.daemon.backend_names()
    }

    /// Waits until `backend` has joined its network, however long that takes.
    pub async fn ready(&self, backend: &str) -> Result<(), Error> {
        self.daemon.joined(backend).await.map(|_| ())
    }

    /// A TCP connection to `name:port`, by any name a backend owns: `rogue.home`,
    /// `rogue.tail1234.ts.net`, `rogue.home.internal`. Waits for a backend still joining
    /// (see [`Builder::wait_for_join`]). PermissionDenied when the router's rules refuse it
    /// (ADR-0016).
    pub async fn dial(&self, name: &str, port: u16) -> io::Result<BoxIo> {
        let (backend, host) = self.daemon.route_reach(name, port, Protocol::Tcp).await?;
        backend.dial(&host, port).await
    }

    /// UDP to `name:port`, a datagram per call.
    pub async fn dial_udp(&self, name: &str, port: u16) -> io::Result<BoxDatagrams> {
        let (backend, host) = self.daemon.route_reach(name, port, Protocol::Udp).await?;
        backend.dial_udp(&host, port).await
    }

    /// TCP connections from `backend`'s network to this node's `port`, each with its
    /// caller's name, until the receiver is dropped. Waits for the backend to join.
    pub async fn listen(&self, backend: &str, port: u16) -> io::Result<mpsc::Receiver<Inbound>> {
        let mut all = self.daemon.ready_io(backend).await?.listen(port)?;
        let (tx, rx) = mpsc::channel(16);
        let (gate, backend) = (self.daemon.gate(), backend.to_string());
        tokio::spawn(async move {
            while let Some(call) = all.recv().await {
                if gate.admit(&backend, &call.caller, call.identity.as_deref(), port, Protocol::Tcp) && tx.send(call).await.is_err() {
                    return;
                }
            }
        });
        Ok(rx)
    }

    /// UDP from `backend`'s network to this node's `port`, a flow per calling address.
    pub async fn listen_udp(&self, backend: &str, port: u16) -> io::Result<mpsc::Receiver<InboundUdp>> {
        let mut all = self.daemon.ready_io(backend).await?.listen_udp(port)?;
        let (tx, rx) = mpsc::channel(16);
        let (gate, backend) = (self.daemon.gate(), backend.to_string());
        tokio::spawn(async move {
            while let Some(call) = all.recv().await {
                if gate.admit(&backend, &call.caller, call.identity.as_deref(), port, Protocol::Udp) && tx.send(call).await.is_err() {
                    return;
                }
            }
        });
        Ok(rx)
    }

    /// Every machine on `backend`'s network, this node too, with its path and traffic.
    pub async fn peers(&self, backend: &str) -> io::Result<Vec<PeerInfo>> {
        self.daemon.ready_io(backend).await?.peer_info().await
    }

    /// Pings `name` through its network: the round trip, or None with no answer in `wait`.
    pub async fn ping(&self, name: &str, wait: Duration) -> io::Result<Option<Duration>> {
        let (backend, host) = self.daemon.route_ready(name).await?;
        backend.ping(&host, wait).await
    }

    /// One probe of the path to `name`: its latency and whether it went direct.
    pub async fn probe(&self, name: &str, wait: Duration) -> io::Result<Probe> {
        let (backend, host) = self.daemon.route_ready(name).await?;
        backend.probe(&host, wait).await
    }

    /// Answers the control socket (ADR-0005, ADR-0013) on `listener` until accepting fails:
    /// what `sandhi status`, `peers` and `connect` talk to. [`bind_control`] makes one.
    pub async fn serve_control(&self, listener: UnixListener, shown_as: &Path) -> Result<(), Error> {
        self.daemon.frontends.get("control").set(frontend::State::Running, shown_as.display().to_string());
        self.daemon.clone().serve(listener).await.map_err(|e| Error::Io(format!("the control socket: {e:#}")))
    }

    /// Answers DNS on `addr` (UDP) for the backends' domains and `.internal` zones, with
    /// addresses in the TUN's range (ADR-0008, ADR-0012). Runs in the background.
    #[cfg(feature = "dns")]
    pub async fn serve_dns(&self, addr: SocketAddr) -> Result<(), Error> {
        let report = self.daemon.frontends.get("dns");
        match tokio::net::UdpSocket::bind(addr).await {
            Ok(udp) => {
                tracing::info!(dns = %addr, "answering DNS");
                report.set(frontend::State::Running, addr.to_string());
                tokio::spawn(crate::dns::serve(self.daemon.clone(), udp));
                Ok(())
            }
            Err(e) => {
                report.set(frontend::State::Failed { why: e.to_string() }, addr.to_string());
                Err(Error::Io(format!("DNS on {addr}: {e}")))
            }
        }
    }

    /// Carries every flow to the TUN's addresses (ADR-0008), on the device `tun` names.
    /// Runs in the background.
    #[cfg(feature = "tun")]
    pub fn serve_tun(&self, tun: &config::TunConfig) -> Result<(), Error> {
        let report = self.daemon.frontends.get("tun");
        let failed = |why: String| {
            report.set(frontend::State::Failed { why: why.clone() }, "");
            Error::Io(format!("the TUN: {why}"))
        };
        let dev = crate::tun::Device::open(tun).map_err(|e| failed(one_line(&e)))?;
        let daemon = self.daemon.clone();
        let report = report.clone();
        tokio::spawn(async move {
            if let Err(e) = crate::tun::serve(daemon, dev).await {
                tracing::error!(error = %format!("{e:#}"), "the TUN front end stopped");
                report.set(frontend::State::Failed { why: one_line(&e) }, "");
            }
        });
        Ok(())
    }

    /// Who may talk to whom (ADR-0016): decide a flow, or change the local layer.
    pub fn rules(&self) -> &Rules {
        &self.daemon.rules
    }

    /// The reports `sandhi status` shows, as JSON (ADR-0013).
    pub fn status(&self) -> serde_json::Value {
        self.daemon.status_report()
    }
}

/// The control socket at `path`, for this user only; a stale one left by a node that died
/// is replaced, one a running node answers on is refused.
pub fn bind_control(path: &Path) -> Result<UnixListener, Error> {
    crate::daemon::bind(path).map_err(|e| Error::Io(format!("{e:#}")))
}

#[cfg(feature = "tun")]
fn one_line(e: &anyhow::Error) -> String {
    format!("{e:#}").replace('\n', " ")
}
