//! A backend's peers, kept current by reading its list again on demand (the owner's choice
//! of 2026-11-30, [[EXP-20261129-32esk5]]): at start; every [`EVERY`], for the peers that
//! went offline (the control plane takes ~15 s to say so) or were renamed; and when a name
//! is not on the list, at most once every [`MISS_GAP`], so a peer that has just joined is
//! found at once rather than refused until the next read.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::time::Instant;

use crate::backend::{Backend, Peer};
use crate::config::normalise;

pub const EVERY: Duration = Duration::from_secs(15);
pub const MISS_GAP: Duration = Duration::from_secs(1);

pub struct Peers {
    name: String,
    backend: Arc<dyn Backend>,
    list: Mutex<List>,
    /// Held while reading, so misses that come together read once.
    reading: tokio::sync::Mutex<()>,
}

#[derive(Default)]
struct List {
    /// Name to online.
    by_name: HashMap<String, bool>,
    /// The last read tried, whether it worked or not.
    tried: Option<Instant>,
    /// Whether any read has worked.
    known: bool,
}

impl Peers {
    /// `name` is the backend's, for the log.
    pub fn new(name: &str, backend: Arc<dyn Backend>) -> Peers {
        Peers { name: name.to_string(), backend, list: Mutex::default(), reading: tokio::sync::Mutex::new(()) }
    }

    /// Reads the list now and every [`EVERY`] after, until the last other handle is dropped.
    pub fn keep_current(self: &Arc<Self>) {
        let me = Arc::downgrade(self);
        tokio::spawn(async move {
            while let Some(peers) = me.upgrade() {
                let _one = peers.reading.lock().await;
                peers.read().await;
                drop(_one);
                drop(peers);
                tokio::time::sleep(EVERY).await;
            }
        });
    }

    /// The peer with the full name `name`, reading the list again first when it is not on
    /// it and was not read in the last [`MISS_GAP`].
    pub async fn find(&self, name: &str) -> Option<Peer> {
        let name = normalise(name);
        if let Some(p) = self.get(&name) {
            return Some(p);
        }
        let _one = self.reading.lock().await;
        // Another miss may have read it while this one waited.
        if let Some(p) = self.get(&name) {
            return Some(p);
        }
        if self.list.lock().unwrap().tried.is_some_and(|t| t.elapsed() < MISS_GAP) {
            return None;
        }
        self.read().await;
        self.get(&name)
    }

    /// (peers, online), or None until a read has worked.
    pub fn count(&self) -> Option<(usize, usize)> {
        let list = self.list.lock().unwrap();
        list.known.then(|| (list.by_name.len(), list.by_name.values().filter(|&&o| o).count()))
    }

    fn get(&self, name: &str) -> Option<Peer> {
        let online = *self.list.lock().unwrap().by_name.get(name)?;
        Some(Peer { name: name.to_string(), online })
    }

    /// With `reading` held. A failed read keeps the list it had.
    async fn read(&self) {
        let result = self.backend.peers().await;
        let mut list = self.list.lock().unwrap();
        list.tried = Some(Instant::now());
        match result {
            Ok(peers) => {
                list.by_name = peers.into_iter().map(|p| (p.name, p.online)).collect();
                list.known = true;
            }
            Err(e) => tracing::warn!(backend = %self.name, error = %e, "reading the peer list failed"),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use tokio::sync::mpsc;

    use super::*;
    use crate::backend::{BoxFuture, BoxIo, Inbound};

    /// A backend whose list the test sets (None: reading fails), counting the reads; a read
    /// takes 10 ms.
    #[derive(Default)]
    struct Fake {
        list: Mutex<Option<Vec<Peer>>>,
        reads: AtomicUsize,
    }

    impl Fake {
        fn set(&self, names: &[(&str, bool)]) {
            *self.list.lock().unwrap() = Some(names.iter().map(|&(n, online)| Peer { name: n.into(), online }).collect());
        }
        fn reads(&self) -> usize {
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
        fn peers(&self) -> BoxFuture<'_, io::Result<Vec<Peer>>> {
            Box::pin(async {
                self.reads.fetch_add(1, Ordering::SeqCst);
                tokio::time::sleep(Duration::from_millis(10)).await;
                self.list.lock().unwrap().clone().ok_or_else(|| io::Error::other("the status is unreadable"))
            })
        }
        fn describe(&self) -> String {
            String::new()
        }
    }

    fn rig() -> (Arc<Fake>, Arc<Peers>) {
        let fake = Arc::new(Fake::default());
        fake.set(&[("ghost001.tail1234.ts.net", true), ("rogue.tail1234.ts.net", false)]);
        let peers = Arc::new(Peers::new("home", fake.clone()));
        (fake, peers)
    }

    fn peer(name: &str, online: bool) -> Option<Peer> {
        Some(Peer { name: name.into(), online })
    }

    #[tokio::test(start_paused = true)]
    async fn a_name_on_the_list_is_found_without_reading_again() {
        let (fake, peers) = rig();
        assert_eq!(peers.count(), None);
        peers.keep_current();
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(fake.reads(), 1);
        assert_eq!(peers.count(), Some((2, 1)));
        assert_eq!(peers.find("Ghost001.Tail1234.ts.net.").await, peer("ghost001.tail1234.ts.net", true));
        assert_eq!(peers.find("rogue.tail1234.ts.net").await, peer("rogue.tail1234.ts.net", false));
        assert_eq!(fake.reads(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn a_peer_that_has_just_joined_is_found_at_once() {
        let (fake, peers) = rig();
        peers.find("ghost001.tail1234.ts.net").await.unwrap();
        tokio::time::sleep(MISS_GAP).await;
        fake.set(&[("ghost001.tail1234.ts.net", true), ("new.tail1234.ts.net", true)]);
        assert_eq!(peers.find("new.tail1234.ts.net").await, peer("new.tail1234.ts.net", true));
        assert_eq!(fake.reads(), 2);
        // and the read also saw rogue leave
        assert_eq!(peers.find("rogue.tail1234.ts.net").await, None);
    }

    #[tokio::test(start_paused = true)]
    async fn misses_read_at_most_once_a_gap_and_together_once() {
        let (fake, peers) = rig();
        let misses: Vec<_> = (0..20)
            .map(|i| {
                let peers = peers.clone();
                tokio::spawn(async move { peers.find(&format!("missing-{i}.tail1234.ts.net")).await })
            })
            .collect();
        for m in misses {
            assert_eq!(m.await.unwrap(), None);
        }
        assert_eq!(fake.reads(), 1);
        tokio::time::sleep(MISS_GAP / 2).await;
        assert_eq!(peers.find("missing.tail1234.ts.net").await, None);
        assert_eq!(fake.reads(), 1);
        tokio::time::sleep(MISS_GAP).await;
        assert_eq!(peers.find("missing.tail1234.ts.net").await, None);
        assert_eq!(fake.reads(), 2);
    }

    #[tokio::test(start_paused = true)]
    async fn the_list_is_read_again_every_period_and_a_failed_read_keeps_the_old_one() {
        let (fake, peers) = rig();
        peers.keep_current();
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(peers.count(), Some((2, 1)));
        fake.set(&[("ghost001.tail1234.ts.net", false), ("rogue.tail1234.ts.net", false)]);
        tokio::time::sleep(EVERY).await;
        assert_eq!(fake.reads(), 2);
        assert_eq!(peers.count(), Some((2, 0)));
        *fake.list.lock().unwrap() = None;
        tokio::time::sleep(EVERY).await;
        assert_eq!(fake.reads(), 3);
        assert_eq!(peers.count(), Some((2, 0)));
        assert_eq!(peers.find("ghost001.tail1234.ts.net").await, peer("ghost001.tail1234.ts.net", false));
    }

    #[tokio::test(start_paused = true)]
    async fn the_reads_stop_when_the_peers_are_dropped() {
        let (fake, peers) = rig();
        peers.keep_current();
        tokio::time::sleep(Duration::from_millis(50)).await;
        drop(peers);
        tokio::time::sleep(3 * EVERY).await;
        assert_eq!(fake.reads(), 1);
    }
}
