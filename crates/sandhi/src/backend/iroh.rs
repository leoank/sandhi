//! An iroh backend (ADR-0014): sandhi to sandhi with no control server. Its dutavas is an
//! iroh endpoint with this machine's key, homed on the backend's one relay, with no address
//! lookup; the roster names the members by endpoint id, and only they may call.
//!
//! One QUIC connection per peer (ALPN `sandhi/0`), from whichever side dialled first, and
//! kept. A TCP flow is a bidirectional stream opening with `T` and the port; the far side
//! answers one byte, [`ACCEPTED`] or [`REFUSED`] (no forward on that port), then splices. A
//! ping is a stream opening with `P` that the far side echoes. A UDP flow is datagrams with a
//! seven-byte header: `U` (to the port) or `R` (a reply), the port, and a flow id the dialler
//! chose. A path selector keeps the data off tailnet and sandhi-TUN addresses
//! ([[EXP-20261211-t6xd7g]]).

use std::collections::{BTreeMap, HashMap};
use std::io;
use std::net::{IpAddr, SocketAddr};
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use bytes::Bytes;
use iroh::endpoint::transports::{Addr, PathSelection, PathSelectionContext, PathSelectionData, PathSelector};
use iroh::endpoint::{Connection, RecvStream, SendStream, presets};
use iroh::{Endpoint, EndpointAddr, EndpointId, RelayMap, RelayMode, RelayUrl, SecretKey};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::mpsc;

use super::{Backend, BoxDatagrams, BoxFuture, BoxIo, Datagrams, Inbound, InboundUdp, Peer, PeerInfo, PeerPath, Probe};
use crate::node::{Iroh, Secret};

/// The protocol sandhi speaks over iroh, and its only version gate (ADR-0014).
pub const ALPN: &[u8] = b"sandhi/0";
const TCP: u8 = b'T';
const PING: u8 = b'P';
const TO_PORT: u8 = b'U';
const REPLY: u8 = b'R';
/// A TCP flow's answer: the port has a forward and the flow follows.
pub const ACCEPTED: u8 = 0;
/// A TCP flow's answer: no forward on that port.
pub const REFUSED: u8 = 1;
const HEADER: usize = 7;
/// How long a dial waits for a connection to a peer.
const CONNECT_WAIT: Duration = Duration::from_secs(15);
/// How long a missing key file is waited for (agenix may decrypt it after sandhi starts).
const KEY_WAIT: Duration = Duration::from_secs(600);
const FLOW_QUEUE: usize = 64;

/// Where a member is reached: its id and, besides the relay, addresses to try (tests on
/// loopback; the roster gives none).
#[derive(Clone, Debug)]
pub struct Member {
    /// Its endpoint id.
    pub id: EndpointId,
    /// Addresses to try besides the relay.
    pub addrs: Vec<SocketAddr>,
}

/// What an iroh dutavas is started with.
pub struct Options {
    /// The backend's name.
    pub name: String,
    /// This dutavas's secret key, and so its endpoint id.
    pub key: SecretKey,
    /// None: no relay at all (tests).
    pub relay: Option<RelayUrl>,
    /// The members by name: the only callers let in.
    pub roster: BTreeMap<String, Member>,
    /// Bind the IP transport here only (tests: loopback); all interfaces when None.
    pub bind: Option<SocketAddr>,
}

impl Options {
    /// From a node's spec, reading a key file (waiting for it, as agenix may be late).
    pub async fn from_spec(name: &str, spec: &Iroh) -> Result<Options> {
        let key = match &spec.key {
            Secret::File(f) => read_key(f, KEY_WAIT).await?,
            Secret::Value(v) => parse_key(v.as_bytes()).context("the key")?,
        };
        let relay = spec.relay.parse().with_context(|| format!("relay {:?}", spec.relay))?;
        let mut roster = BTreeMap::new();
        for (peer, id) in &spec.peers {
            let id = id.parse().map_err(|e| anyhow!("peer {peer}: endpoint id {id:?}: {e}"))?;
            roster.insert(crate::config::normalise(peer), Member { id, addrs: Vec::new() });
        }
        Ok(Options { name: name.to_string(), key, relay: Some(relay), roster, bind: None })
    }
}

/// The secret key: 32 raw bytes, or 64 hex characters with any surrounding whitespace.
async fn read_key(file: &Path, wait: Duration) -> Result<SecretKey> {
    let deadline = Instant::now() + wait;
    while !file.exists() {
        if Instant::now() >= deadline {
            bail!("the key file {} did not appear in {} s", file.display(), wait.as_secs());
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    let raw = std::fs::read(file).with_context(|| format!("reading {}", file.display()))?;
    parse_key(&raw).with_context(|| format!("the key in {}", file.display()))
}

/// A secret key from its file's contents: 32 raw bytes, or 64 hex characters with any
/// surrounding whitespace.
pub fn parse_key(raw: &[u8]) -> Result<SecretKey> {
    let bytes: [u8; 32] = match raw.len() {
        32 => raw.try_into()?,
        _ => {
            let text = std::str::from_utf8(raw).map_err(|_| anyhow!("neither 32 bytes nor hex"))?.trim();
            if text.len() != 64 {
                bail!("neither 32 bytes nor 64 hex characters");
            }
            let mut b = [0u8; 32];
            for (i, chunk) in text.as_bytes().chunks(2).enumerate() {
                let hex = std::str::from_utf8(chunk)?;
                b[i] = u8::from_str_radix(hex, 16).map_err(|_| anyhow!("not hex"))?;
            }
            b
        }
    };
    Ok(SecretKey::from_bytes(&bytes))
}

/// Writes a fresh secret key into `file`, as 64 hex characters, and returns its endpoint
/// id. `file` must be absent or empty: an existing key is never replaced. Made to be
/// agenix's editor (`EDITOR="sandhi key new" agenix edit <secret>.age`), which hands it the
/// empty cleartext file, so the key is never shown.
pub fn new_key(file: &Path) -> Result<EndpointId> {
    use std::io::Write;
    if std::fs::metadata(file).is_ok_and(|m| m.len() > 0) {
        bail!("{} is not empty: a new key goes only into an empty file", file.display());
    }
    let key = SecretKey::generate();
    let hex: String = key.to_bytes().iter().map(|b| format!("{b:02x}")).collect();
    let mut open = std::fs::OpenOptions::new();
    open.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut open, 0o600);
    let mut f = open.open(file).with_context(|| format!("opening {}", file.display()))?;
    writeln!(f, "{hex}").with_context(|| format!("writing {}", file.display()))?;
    Ok(key.public())
}

/// The endpoint id of the secret key in `raw` (as `key_file` takes it).
pub fn key_id(raw: &[u8]) -> Result<EndpointId> {
    Ok(parse_key(raw)?.public())
}

/// Addresses iroh may find but sandhi never sends data to: tailnets (100.64/10,
/// `fd7a:115c:a1e0::/48`), which would tunnel through the system's tailscaled, and sandhi's
/// own TUN range (198.19/16).
pub fn refused(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => {
            let o = v.octets();
            (o[0] == 100 && (o[1] & 0xc0) == 64) || (o[0] == 198 && o[1] == 19)
        }
        IpAddr::V6(v) => v.to_ipv4_mapped().is_some_and(|v| refused(IpAddr::V4(v))) || v.segments()[..3] == [0xfd7a, 0x115c, 0xa1e0],
    }
}

/// The lowest-RTT IP path whose address is not [`refused`], else the relay; a switch needs
/// a better tier or 5 ms less (iroh's own rule).
#[derive(Debug)]
struct Selector;

impl PathSelector for Selector {
    fn select(&self, ctx: &PathSelectionContext<'_>) -> PathSelection {
        let mut best: Option<(PathSelectionData<'_>, (u8, Duration))> = None;
        let mut current: Option<(u8, Duration)> = None;
        for psd in ctx.paths() {
            let np = psd.network_path();
            let tier = match np.remote() {
                Addr::Ip(a) if refused(a.ip()) => continue,
                Addr::Ip(_) => 0,
                Addr::Relay(..) => 1,
                _ => continue,
            };
            let Some(stats) = psd.stats() else { continue };
            let key = (tier, stats.rtt);
            if Some(np) == ctx.current() && current.is_none_or(|c| key < c) {
                current = Some(key);
            }
            if best.as_ref().is_none_or(|(_, b)| key < *b) {
                best = Some((psd, key));
            }
        }
        let mut selection = PathSelection::none();
        let Some((psd, (tier, rtt))) = best else { return selection };
        match current {
            Some((t, r)) if t == tier && rtt + Duration::from_millis(5) > r => {}
            _ => selection.set(&psd),
        }
        selection
    }
}

/// An iroh backend (ADR-0014): this program as an iroh endpoint, dialling its roster's
/// members by id through one relay, off tailnet paths.
pub struct IrohBackend {
    inner: Arc<Inner>,
}

struct Inner {
    name: String,
    ep: Endpoint,
    relay: Option<RelayUrl>,
    roster: BTreeMap<String, Member>,
    by_id: HashMap<EndpointId, String>,
    conns: Mutex<HashMap<EndpointId, Connection>>,
    /// One dial per peer at a time.
    dialling: Mutex<HashMap<EndpointId, Arc<tokio::sync::Mutex<()>>>>,
    tcp: Mutex<HashMap<u16, mpsc::Sender<Inbound>>>,
    udp: Mutex<HashMap<u16, mpsc::Sender<InboundUdp>>>,
    /// UDP flows by (peer, flow id): those it dialled (`out`), those it was called on (`in`).
    flows_out: Mutex<HashMap<(EndpointId, u32), mpsc::Sender<Bytes>>>,
    flows_in: Mutex<HashMap<(EndpointId, u32), mpsc::Sender<Bytes>>>,
    next_flow: AtomicU32,
}

impl IrohBackend {
    /// Binds the endpoint and homes it on the relay.
    pub async fn start(opts: Options) -> Result<IrohBackend> {
        let mut b = Endpoint::builder(presets::N0)
            .secret_key(opts.key)
            .alpns(vec![ALPN.to_vec()])
            .clear_address_lookup()
            .path_selector(Arc::new(Selector));
        b = match &opts.relay {
            Some(url) => b.relay_mode(RelayMode::Custom(RelayMap::from(url.clone()))),
            None => b.relay_mode(RelayMode::Disabled),
        };
        if let Some(addr) = opts.bind {
            b = b.clear_ip_transports().bind_addr(addr)?;
        }
        let ep = b.bind().await.context("binding the iroh endpoint")?;
        if opts.relay.is_some() {
            // homed on the relay, or peers cannot find it; not fatal, the relay may come later
            if tokio::time::timeout(Duration::from_secs(15), ep.online()).await.is_err() {
                tracing::warn!(backend = %opts.name, "not online through the relay after 15 s");
            }
        }
        let by_id = opts.roster.iter().map(|(n, m)| (m.id, n.clone())).collect();
        let inner = Arc::new(Inner {
            name: opts.name,
            ep,
            relay: opts.relay,
            roster: opts.roster,
            by_id,
            conns: Mutex::default(),
            dialling: Mutex::default(),
            tcp: Mutex::default(),
            udp: Mutex::default(),
            flows_out: Mutex::default(),
            flows_in: Mutex::default(),
            next_flow: AtomicU32::new(1),
        });
        tokio::spawn(accept(Arc::downgrade(&inner)));
        tracing::info!(backend = %inner.name, id = %inner.ep.id(), "iroh endpoint up");
        Ok(IrohBackend { inner })
    }

    /// This dutavas's endpoint id.
    pub fn id(&self) -> EndpointId {
        self.inner.ep.id()
    }

    /// Where it listens, for tests on loopback.
    pub fn bound(&self) -> Vec<SocketAddr> {
        self.inner.ep.bound_sockets()
    }

    /// Closes the endpoint: every connection ends.
    pub async fn close(&self) {
        self.inner.ep.close().await;
    }
}

impl Drop for IrohBackend {
    fn drop(&mut self) {
        let ep = self.inner.ep.clone();
        if let Ok(rt) = tokio::runtime::Handle::try_current() {
            rt.spawn(async move { ep.close().await });
        }
    }
}

async fn accept(inner: std::sync::Weak<Inner>) {
    loop {
        let Some(me) = inner.upgrade() else { return };
        let ep = me.ep.clone();
        drop(me);
        let Some(incoming) = ep.accept().await else { return };
        let Some(me) = inner.upgrade() else { return };
        tokio::spawn(async move {
            let conn = match async { anyhow::Ok(incoming.accept()?.await?) }.await {
                Ok(c) => c,
                Err(e) => return tracing::debug!(backend = %me.name, error = %format!("{e:#}"), "an incoming connection failed"),
            };
            let id = conn.remote_id();
            if !me.by_id.contains_key(&id) {
                tracing::warn!(backend = %me.name, caller = %id, "refused: not in the roster");
                conn.close(1u32.into(), b"not in the roster");
                return;
            }
            me.conns.lock().unwrap().insert(id, conn.clone());
            serve(me, conn).await;
        });
    }
}

/// Everything a peer sends on a connection, whichever side dialled: its streams and
/// datagrams, until the connection ends.
async fn serve(me: Arc<Inner>, conn: Connection) {
    let id = conn.remote_id();
    let caller = me.by_id.get(&id).cloned().unwrap_or_else(|| id.fmt_short().to_string());
    let datagrams = {
        let (me, conn) = (me.clone(), conn.clone());
        tokio::spawn(async move {
            while let Ok(d) = conn.read_datagram().await {
                me.datagram(&conn, d).await;
            }
        })
    };
    while let Ok((send, recv)) = conn.accept_bi().await {
        let (me, caller, identity) = (me.clone(), caller.clone(), format!("iroh:{id}"));
        tokio::spawn(async move {
            if let Err(e) = me.stream(&caller, &identity, send, recv).await {
                tracing::debug!(backend = %me.name, %caller, error = %format!("{e:#}"), "a stream failed");
            }
        });
    }
    datagrams.abort();
    let mut conns = me.conns.lock().unwrap();
    if conns.get(&id).is_some_and(|c| c.stable_id() == conn.stable_id()) {
        conns.remove(&id);
    }
}

impl Inner {
    async fn stream(&self, caller: &str, identity: &str, mut send: SendStream, mut recv: RecvStream) -> Result<()> {
        let kind = recv.read_u8().await?;
        let port = recv.read_u16().await?;
        match kind {
            PING => {
                tokio::io::copy(&mut recv, &mut send).await?;
                send.finish()?;
                let _ = send.stopped().await;
            }
            TCP => {
                let tx = self.tcp.lock().unwrap().get(&port).cloned();
                let Some(tx) = tx else {
                    send.write_u8(REFUSED).await?;
                    send.finish()?;
                    return Ok(());
                };
                send.write_u8(ACCEPTED).await?;
                let io = Box::new(tokio::io::join(recv, send));
                let inbound = Inbound { io, caller: caller.to_string(), identity: Some(identity.to_string()) };
                if tx.send(inbound).await.is_err() {
                    self.tcp.lock().unwrap().remove(&port);
                }
            }
            other => bail!("unknown stream kind {other}"),
        }
        Ok(())
    }

    async fn datagram(&self, conn: &Connection, d: Bytes) {
        if d.len() < HEADER {
            return;
        }
        let (kind, port, flow) = (d[0], u16::from_be_bytes([d[1], d[2]]), u32::from_be_bytes([d[3], d[4], d[5], d[6]]));
        let key = (conn.remote_id(), flow);
        let payload = d.slice(HEADER..);
        match kind {
            REPLY => {
                let tx = self.flows_out.lock().unwrap().get(&key).cloned();
                if let Some(tx) = tx {
                    let _ = tx.try_send(payload);
                }
            }
            TO_PORT => {
                let existing = self.flows_in.lock().unwrap().get(&key).cloned();
                let tx = match existing {
                    Some(tx) => tx,
                    None => {
                        let listener = self.udp.lock().unwrap().get(&port).cloned();
                        let Some(listener) = listener else { return };
                        let (tx, rx) = mpsc::channel(FLOW_QUEUE);
                        self.flows_in.lock().unwrap().insert(key, tx.clone());
                        let caller = self.by_id.get(&key.0).cloned().unwrap_or_default();
                        let flow = Flow::new(conn.clone(), REPLY, port, flow, rx);
                        let identity = Some(format!("iroh:{}", key.0));
                        if listener.send(InboundUdp { io: Box::new(flow), caller, identity }).await.is_err() {
                            self.udp.lock().unwrap().remove(&port);
                            self.flows_in.lock().unwrap().remove(&key);
                            return;
                        }
                        tx
                    }
                };
                let _ = tx.try_send(payload);
            }
            _ => {}
        }
    }

    fn member(&self, host: &str) -> io::Result<EndpointId> {
        let host = crate::config::normalise(host);
        self.roster
            .iter()
            .find(|(n, _)| crate::peers::names(&host, n))
            .map(|(_, m)| m.id)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, format!("no peer {host} on {}", self.name)))
    }

    fn live(&self, id: EndpointId) -> Option<Connection> {
        self.conns.lock().unwrap().get(&id).filter(|c| c.close_reason().is_none()).cloned()
    }

    /// The connection to `id`, dialling it when there is none.
    async fn connection(self: &Arc<Self>, id: EndpointId) -> io::Result<Connection> {
        if let Some(c) = self.live(id) {
            return Ok(c);
        }
        let lock = self.dialling.lock().unwrap().entry(id).or_default().clone();
        let _one = lock.lock().await;
        if let Some(c) = self.live(id) {
            return Ok(c);
        }
        let mut addr = EndpointAddr::new(id);
        if let Some(url) = &self.relay {
            addr = addr.with_relay_url(url.clone());
        }
        if let Some(m) = self.roster.values().find(|m| m.id == id) {
            for a in &m.addrs {
                addr = addr.with_ip_addr(*a);
            }
        }
        let conn = tokio::time::timeout(CONNECT_WAIT, self.ep.connect(addr, ALPN))
            .await
            .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "no connection in 15 s"))?
            .map_err(|e| io::Error::new(io::ErrorKind::ConnectionRefused, format!("{e:#}")))?;
        self.conns.lock().unwrap().insert(id, conn.clone());
        tokio::spawn(serve(self.clone(), conn.clone()));
        Ok(conn)
    }

    fn path(conn: &Connection) -> PeerPath {
        for p in conn.paths().iter() {
            if p.is_selected() {
                return match p.remote_addr() {
                    iroh::TransportAddr::Ip(a) => PeerPath::Direct { via: a.to_string() },
                    iroh::TransportAddr::Relay(url) => PeerPath::Relay { via: url.to_string() },
                    other => PeerPath::Relay { via: format!("{other:?}") },
                };
            }
        }
        PeerPath::None
    }

    async fn echo(self: &Arc<Self>, host: &str) -> io::Result<(Duration, Connection)> {
        let id = self.member(host)?;
        let conn = self.connection(id).await?;
        let t = Instant::now();
        let (mut send, mut recv) = conn.open_bi().await.map_err(io::Error::other)?;
        send.write_all(&[PING, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8]).await?;
        send.finish().map_err(io::Error::other)?;
        let mut back = [0u8; 8];
        recv.read_exact(&mut back).await.map_err(io::Error::other)?;
        if back != [1, 2, 3, 4, 5, 6, 7, 8] {
            return Err(io::Error::other("the echo came back wrong"));
        }
        Ok((t.elapsed(), conn))
    }
}

/// A UDP flow over a connection's datagrams.
struct Flow {
    conn: Connection,
    header: [u8; HEADER],
    rx: tokio::sync::Mutex<mpsc::Receiver<Bytes>>,
    /// Takes the flow out of its table when dropped.
    on_drop: Option<Box<dyn FnOnce() + Send + Sync>>,
}

impl Flow {
    fn new(conn: Connection, kind: u8, port: u16, flow: u32, rx: mpsc::Receiver<Bytes>) -> Flow {
        let mut header = [0u8; HEADER];
        header[0] = kind;
        header[1..3].copy_from_slice(&port.to_be_bytes());
        header[3..7].copy_from_slice(&flow.to_be_bytes());
        Flow { conn, header, rx: tokio::sync::Mutex::new(rx), on_drop: None }
    }
}

impl Drop for Flow {
    fn drop(&mut self) {
        if let Some(f) = self.on_drop.take() {
            f();
        }
    }
}

impl Datagrams for Flow {
    fn send<'a>(&'a self, b: &'a [u8]) -> BoxFuture<'a, io::Result<usize>> {
        Box::pin(async move {
            let max = self.conn.max_datagram_size().unwrap_or(0);
            if b.len() + HEADER > max {
                return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("{} bytes is more than the path's {}", b.len(), max.saturating_sub(HEADER))));
            }
            let mut d = Vec::with_capacity(HEADER + b.len());
            d.extend_from_slice(&self.header);
            d.extend_from_slice(b);
            self.conn.send_datagram(d.into()).map_err(io::Error::other)?;
            Ok(b.len())
        })
    }

    fn recv<'a>(&'a self, b: &'a mut [u8]) -> BoxFuture<'a, io::Result<usize>> {
        Box::pin(async move {
            match self.rx.lock().await.recv().await {
                Some(d) => {
                    let n = d.len().min(b.len());
                    b[..n].copy_from_slice(&d[..n]);
                    Ok(n)
                }
                None => Ok(0),
            }
        })
    }
}

impl Backend for IrohBackend {
    fn dial<'a>(&'a self, host: &'a str, port: u16) -> BoxFuture<'a, io::Result<BoxIo>> {
        Box::pin(async move {
            let id = self.inner.member(host)?;
            let conn = self.inner.connection(id).await?;
            let (mut send, mut recv) = conn.open_bi().await.map_err(io::Error::other)?;
            let mut head = [TCP, 0, 0];
            head[1..].copy_from_slice(&port.to_be_bytes());
            send.write_all(&head).await?;
            match recv.read_u8().await? {
                ACCEPTED => Ok(Box::new(tokio::io::join(recv, send)) as BoxIo),
                _ => Err(io::Error::new(io::ErrorKind::ConnectionRefused, format!("{host} forwards nothing on port {port}"))),
            }
        })
    }

    fn listen(&self, port: u16) -> io::Result<mpsc::Receiver<Inbound>> {
        let (tx, rx) = mpsc::channel(16);
        self.inner.tcp.lock().unwrap().insert(port, tx);
        Ok(rx)
    }

    fn dial_udp<'a>(&'a self, host: &'a str, port: u16) -> BoxFuture<'a, io::Result<BoxDatagrams>> {
        Box::pin(async move {
            let id = self.inner.member(host)?;
            let conn = self.inner.connection(id).await?;
            let flow = self.inner.next_flow.fetch_add(1, Ordering::Relaxed);
            let (tx, rx) = mpsc::channel(FLOW_QUEUE);
            self.inner.flows_out.lock().unwrap().insert((id, flow), tx);
            let mut f = Flow::new(conn, TO_PORT, port, flow, rx);
            let inner = Arc::downgrade(&self.inner);
            f.on_drop = Some(Box::new(move || {
                if let Some(i) = inner.upgrade() {
                    i.flows_out.lock().unwrap().remove(&(id, flow));
                }
            }));
            Ok(Box::new(f) as BoxDatagrams)
        })
    }

    fn listen_udp(&self, port: u16) -> io::Result<mpsc::Receiver<InboundUdp>> {
        let (tx, rx) = mpsc::channel(16);
        self.inner.udp.lock().unwrap().insert(port, tx);
        Ok(rx)
    }

    fn ping<'a>(&'a self, host: &'a str, wait: Duration) -> BoxFuture<'a, io::Result<Option<Duration>>> {
        Box::pin(async move {
            match tokio::time::timeout(wait, self.inner.echo(host)).await {
                Ok(Ok((rtt, _))) => Ok(Some(rtt)),
                Ok(Err(e)) if e.kind() == io::ErrorKind::NotFound => Err(e),
                Ok(Err(_)) | Err(_) => Ok(None),
            }
        })
    }

    fn peer_info(&self) -> BoxFuture<'_, io::Result<Vec<PeerInfo>>> {
        Box::pin(async move {
            let me = self.inner.ep.id();
            Ok(self
                .inner
                .roster
                .iter()
                .map(|(name, m)| {
                    let conn = self.inner.live(m.id);
                    let stats = conn.as_ref().map(|c| c.stats());
                    PeerInfo {
                        name: name.clone(),
                        online: m.id == me || conn.is_some(),
                        this: m.id == me,
                        os: String::new(),
                        addresses: vec![m.id.to_string()],
                        path: conn.as_ref().map(Inner::path).unwrap_or(PeerPath::None),
                        rx_bytes: stats.as_ref().map(|s| s.udp_rx.bytes).unwrap_or(0),
                        tx_bytes: stats.as_ref().map(|s| s.udp_tx.bytes).unwrap_or(0),
                        last_handshake: None,
                    }
                })
                .collect())
        })
    }

    fn probe<'a>(&'a self, host: &'a str, wait: Duration) -> BoxFuture<'a, io::Result<Probe>> {
        Box::pin(async move {
            match tokio::time::timeout(wait, self.inner.echo(host)).await {
                Ok(Ok((rtt, conn))) => Ok(Probe { latency_ms: Some(rtt.as_secs_f64() * 1000.0), path: Inner::path(&conn), error: None }),
                Ok(Err(e)) if e.kind() == io::ErrorKind::NotFound => Err(e),
                Ok(Err(e)) => Ok(Probe { latency_ms: None, path: PeerPath::None, error: Some(e.to_string()) }),
                Err(_) => Ok(Probe { latency_ms: None, path: PeerPath::None, error: Some("no answer".into()) }),
            }
        })
    }

    fn this_machine(&self) -> BoxFuture<'_, io::Result<Option<String>>> {
        // no other client of this network can run here: it is sandhi's own
        Box::pin(async { Ok(None) })
    }

    fn peers(&self) -> BoxFuture<'_, io::Result<Option<Vec<Peer>>>> {
        Box::pin(async move {
            let me = self.inner.ep.id();
            Ok(Some(
                self.inner
                    .roster
                    .iter()
                    .filter(|(_, m)| m.id != me)
                    .map(|(name, m)| Peer {
                        name: name.clone(),
                        online: self.inner.live(m.id).is_some(),
                        identity: Some(format!("iroh:{}", m.id)),
                        tags: Vec::new(),
                    })
                    .collect(),
            ))
        })
    }

    fn describe(&self) -> String {
        match &self.inner.relay {
            Some(url) => format!("{} via {url}", self.inner.ep.id()),
            None => self.inner.ep.id().to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tailnet_and_tun_addresses_are_refused() {
        for a in ["100.64.0.1", "100.127.255.255", "198.19.4.5", "fd7a:115c:a1e0::1", "::ffff:100.100.1.1"] {
            assert!(refused(a.parse().unwrap()), "{a}");
        }
        for a in ["100.63.0.1", "100.128.0.1", "198.18.0.1", "203.0.113.7", "10.0.0.1", "fd7a:115c:a1e1::1", "2001:db8::1"] {
            assert!(!refused(a.parse().unwrap()), "{a}");
        }
    }

    #[test]
    fn a_key_is_32_bytes_or_64_hex_characters() {
        let k = SecretKey::generate();
        let raw = k.to_bytes();
        assert_eq!(parse_key(&raw).unwrap().public(), k.public());
        let hex: String = raw.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(parse_key(format!("{hex}\n").as_bytes()).unwrap().public(), k.public());
        assert!(parse_key(b"short").is_err());
        assert!(parse_key(&[b'z'; 64]).is_err());
    }

    #[test]
    fn a_new_key_goes_into_an_empty_file_only_and_its_id_reads_back() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("key");
        let id = new_key(&file).unwrap();
        let raw = std::fs::read(&file).unwrap();
        assert_eq!(raw.len(), 65);
        assert_eq!(key_id(&raw).unwrap(), id);
        assert!(new_key(&file).is_err());
        assert_eq!(std::fs::read(&file).unwrap(), raw, "an existing key is kept");
        // agenix's cleartext file: there, but empty
        let empty = dir.path().join("empty");
        std::fs::write(&empty, b"").unwrap();
        assert_ne!(new_key(&empty).unwrap(), id);
        #[cfg(unix)]
        assert_eq!(std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(&file).unwrap().permissions()) & 0o777, 0o600);
    }
}
