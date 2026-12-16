//! A backend for unit tests: it dials and listens nowhere, and answers for its peers what
//! the test sets, counting the reads; a read takes 10 ms.

use std::io;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use tokio::sync::mpsc;

use super::{Backend, BoxDatagrams, BoxFuture, BoxIo, Inbound, InboundUdp, Peer, PeerInfo, Probe};

/// What a read of the peers gives.
#[derive(Clone)]
pub enum Reply {
    List(Vec<Peer>),
    NotKnown,
    Fails,
}

pub struct Fake {
    pub reply: Mutex<Reply>,
    reads: AtomicUsize,
}

impl Fake {
    pub fn with(names: &[(&str, bool)]) -> Fake {
        let fake = Fake { reply: Mutex::new(Reply::NotKnown), reads: AtomicUsize::new(0) };
        fake.set(names);
        fake
    }

    pub fn set(&self, names: &[(&str, bool)]) {
        self.answer(Reply::List(names.iter().map(|&(n, online)| Peer { name: n.into(), online, ..Default::default() }).collect()));
    }

    pub fn answer(&self, reply: Reply) {
        *self.reply.lock().unwrap() = reply;
    }

    pub fn reads(&self) -> usize {
        self.reads.load(Ordering::SeqCst)
    }
}

impl Backend for Fake {
    fn dial<'a>(&'a self, _: &'a str, _: u16) -> BoxFuture<'a, io::Result<BoxIo>> {
        Box::pin(async { Err(io::Error::other("no dialling here")) })
    }
    fn listen(&self, _: u16) -> io::Result<mpsc::Receiver<Inbound>> {
        Err(io::Error::other("no listening here"))
    }
    fn dial_udp<'a>(&'a self, _: &'a str, _: u16) -> BoxFuture<'a, io::Result<BoxDatagrams>> {
        Box::pin(async { Err(io::Error::other("no dialling here")) })
    }
    fn listen_udp(&self, _: u16) -> io::Result<mpsc::Receiver<InboundUdp>> {
        Err(io::Error::other("no listening here"))
    }
    fn ping<'a>(&'a self, _: &'a str, _: Duration) -> BoxFuture<'a, io::Result<Option<Duration>>> {
        Box::pin(async { Err(io::Error::other("no pinging here")) })
    }
    fn peer_info(&self) -> BoxFuture<'_, io::Result<Vec<PeerInfo>>> {
        Box::pin(async { Err(io::Error::other("no peer details here")) })
    }
    fn probe<'a>(&'a self, _: &'a str, _: Duration) -> BoxFuture<'a, io::Result<Probe>> {
        Box::pin(async { Err(io::Error::other("no probing here")) })
    }
    fn this_machine(&self) -> BoxFuture<'_, io::Result<Option<String>>> {
        Box::pin(async { Ok(None) })
    }
    fn peers(&self) -> BoxFuture<'_, io::Result<Option<Vec<Peer>>>> {
        Box::pin(async {
            self.reads.fetch_add(1, Ordering::SeqCst);
            tokio::time::sleep(Duration::from_millis(10)).await;
            match self.reply.lock().unwrap().clone() {
                Reply::List(l) => Ok(Some(l)),
                Reply::NotKnown => Ok(None),
                Reply::Fails => Err(io::Error::other("the status is unreadable")),
            }
        })
    }
    fn describe(&self) -> String {
        String::new()
    }
}
