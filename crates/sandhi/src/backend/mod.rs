//! A backend is one network this machine is a member of, through its dutavas there
//! (ADR-0001): it dials the network's peers for this machine and receives the network's
//! callers on its behalf. Nothing above this trait knows what kind of network it is.

#[cfg(test)]
#[doc(hidden)]
pub mod fake;
#[cfg(feature = "iroh")]
pub mod iroh;
#[cfg(feature = "tailnet")]
pub mod tailnet;

use std::future::Future;
use std::io;
use std::pin::Pin;
use std::time::Duration;

use serde::Serialize;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::mpsc;

/// A byte stream to or from a peer.
pub trait Io: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> Io for T {}
/// A connection, whichever backend carries it.
pub type BoxIo = Box<dyn Io>;

/// What the backends' methods return: object-safe async.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// UDP to or from one address on the network, a datagram per call. Dropping it ends the
/// connection.
pub trait Datagrams: Send + Sync {
    /// Sends `b` as one datagram.
    fn send<'a>(&'a self, b: &'a [u8]) -> BoxFuture<'a, io::Result<usize>>;
    /// One datagram into `b`; 0 when the other side has ended the connection.
    fn recv<'a>(&'a self, b: &'a mut [u8]) -> BoxFuture<'a, io::Result<usize>>;
}
/// UDP to or from one address, whichever backend carries it.
pub type BoxDatagrams = Box<dyn Datagrams>;

/// UDP from a peer's address to this machine.
pub struct InboundUdp {
    /// Its datagrams.
    pub io: BoxDatagrams,
    /// Who is calling, as the network names them, for the log.
    pub caller: String,
    /// Who is calling as the router's rules name them (ADR-0016): `tailnet:<backend>:<stable
    /// node ID>`, `iroh:<endpoint id>`; None when the network does not say.
    pub identity: Option<String>,
}

/// A connection from a peer to this machine.
pub struct Inbound {
    /// The connection.
    pub io: BoxIo,
    /// Who is calling, as the network names them, for the log.
    pub caller: String,
    /// Who is calling as the router's rules name them (ADR-0016): `tailnet:<backend>:<stable
    /// node ID>`, `iroh:<endpoint id>`; None when the network does not say.
    pub identity: Option<String>,
}

/// Another machine on the network, by its full name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Peer {
    /// Lowercase, without the final dot: `ghost001.tail1234.ts.net`.
    pub name: String,
    /// Whether the network says it is online.
    pub online: bool,
    /// The machine as the router's rules name it (ADR-0016), where the network says.
    pub identity: Option<String>,
    /// The tags its network gives it, which the network vouches for (`tag:neusis`).
    pub tags: Vec<String>,
}

/// How traffic to a peer goes, as far as the network knows (ADR-0013).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum PeerPath {
    /// Nothing has been sent to it yet, so there is no path.
    None,
    /// Straight to the peer, at `via`.
    Direct {
        /// Its address.
        via: String,
    },
    /// Through a relay, `via` naming it.
    Relay {
        /// The relay: a tailnet's DERP region, an iroh relay's URL.
        via: String,
    },
}

/// A machine on the network as `sandhi peers` shows it, in one shape for every kind of
/// network: what the kind does not know is left empty.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct PeerInfo {
    /// Its full name, as `Peer::name`.
    pub name: String,
    /// Whether the network says it is online (iroh: a connection to it is open).
    pub online: bool,
    /// This machine's own dutavas.
    #[serde(rename = "self")]
    pub this: bool,
    /// Its operating system, where the network says.
    pub os: String,
    /// Its addresses on the network.
    pub addresses: Vec<String>,
    /// How traffic to it goes.
    pub path: PeerPath,
    /// Bytes from it.
    pub rx_bytes: u64,
    /// Bytes to it.
    pub tx_bytes: u64,
    /// RFC 3339; None before any.
    pub last_handshake: Option<String>,
}

/// One path probe's outcome (`sandhi ping`): its latency and the way it went, or why not.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Probe {
    /// The round trip; None without an answer.
    pub latency_ms: Option<f64>,
    /// The way it went.
    pub path: PeerPath,
    /// Why there was no answer, where known.
    pub error: Option<String>,
}

/// One network this program is a member of, through its own identity there (ADR-0001):
/// what a node asks of each kind of network. sandhi's own are [`crate::Tailnet`] and
/// [`crate::Iroh`]; an embedder may bring one with [`crate::Builder::backend`].
pub trait Backend: Send + Sync {
    /// A connection to `host:port`, `host` as the network names it.
    fn dial<'a>(&'a self, host: &'a str, port: u16) -> BoxFuture<'a, io::Result<BoxIo>>;

    /// Connections from the network to this machine's `port`, until the receiver is
    /// dropped or listening fails.
    fn listen(&self, port: u16) -> io::Result<mpsc::Receiver<Inbound>>;

    /// UDP to `host:port`, `host` as the network names it.
    fn dial_udp<'a>(&'a self, host: &'a str, port: u16) -> BoxFuture<'a, io::Result<BoxDatagrams>>;

    /// UDP from the network to this machine's `port`, one for each calling address.
    fn listen_udp(&self, port: u16) -> io::Result<mpsc::Receiver<InboundUdp>>;

    /// Pings `host`, as the network names it, through the network: the round trip, or None
    /// when no answer came within `wait`.
    fn ping<'a>(&'a self, host: &'a str, wait: Duration) -> BoxFuture<'a, io::Result<Option<Duration>>>;

    /// Every machine on the network, this one's dutavas too, with its path and traffic.
    fn peer_info(&self) -> BoxFuture<'_, io::Result<Vec<PeerInfo>>>;

    /// One probe of the path to `host`, as the network names it, waiting up to `wait`.
    fn probe<'a>(&'a self, host: &'a str, wait: Duration) -> BoxFuture<'a, io::Result<Probe>>;

    /// This machine's own name on the network outside sandhi, if it has one: a peer holding
    /// one of this machine's interface addresses, as when the system's own client is on the
    /// same network. None when there is none.
    fn this_machine(&self) -> BoxFuture<'_, io::Result<Option<String>>>;

    /// The network's other machines, read now; None while the network has not told the
    /// dutavas yet, as after a start before the tailnet's netmap arrives.
    fn peers(&self) -> BoxFuture<'_, io::Result<Option<Vec<Peer>>>>;

    /// One line about the dutavas for `sandhi status`: its addresses on the network.
    fn describe(&self) -> String;
}
