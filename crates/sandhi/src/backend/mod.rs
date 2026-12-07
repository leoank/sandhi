//! A backend is one network this machine is a member of, through its dutavas there
//! (ADR-0001): it dials the network's peers for this machine and receives the network's
//! callers on its behalf. Nothing above this trait knows what kind of network it is.

#[cfg(test)]
pub mod fake;
pub mod tailnet;

use std::future::Future;
use std::io;
use std::pin::Pin;

use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::mpsc;

/// A byte stream to or from a peer.
pub trait Io: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> Io for T {}
pub type BoxIo = Box<dyn Io>;

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// A connection from a peer to this machine.
pub struct Inbound {
    pub io: BoxIo,
    /// Who is calling, as the network names them, for the log.
    pub caller: String,
}

/// Another machine on the network, by its full name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Peer {
    /// Lowercase, without the final dot: `ghost001.tail1234.ts.net`.
    pub name: String,
    pub online: bool,
}

pub trait Backend: Send + Sync {
    /// A connection to `host:port`, `host` as the network names it.
    fn dial<'a>(&'a self, host: &'a str, port: u16) -> BoxFuture<'a, io::Result<BoxIo>>;

    /// Connections from the network to this machine's `port`, until the receiver is
    /// dropped or listening fails.
    fn listen(&self, port: u16) -> io::Result<mpsc::Receiver<Inbound>>;

    /// The network's other machines, read now; None while the network has not told the
    /// dutavas yet, as after a start before the tailnet's netmap arrives.
    fn peers(&self) -> BoxFuture<'_, io::Result<Option<Vec<Peer>>>>;

    /// One line about the dutavas for `sandhi status`: its addresses on the network.
    fn describe(&self) -> String;
}
