//! A backend's peers, kept current by reading its list again on demand (the owner's choice
//! of 2026-11-30, [[EXP-20261129-32esk5]]): at start; every [`EVERY`], for the peers that
//! went offline (the control plane takes ~15 s to say so) or were renamed; and when a name
//! is not on the list, at most once every [`MISS_GAP`], so a peer that has just joined is
//! found at once rather than refused until the next read.
//!
//! A name not on the list is missing only once the network has given the list: after a
//! start from saved state a tailnet identity is up before it has ([[EXP-20261207-k2fgfy]]),
//! and until then such a name is not known either way.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::time::Instant;

use crate::backend::{Backend, Peer};
use crate::config::normalise;

pub const EVERY: Duration = Duration::from_secs(15);
pub const MISS_GAP: Duration = Duration::from_secs(1);

/// What a backend's list says of a name.
#[derive(Debug, PartialEq, Eq)]
pub enum Found {
    Peer(Peer),
    NoSuchPeer,
    /// Not on the list, but the network has not given the list yet.
    NotKnown,
}

pub struct Peers {
    name: String,
    backend: Arc<dyn Backend>,
    /// Told what the network says of its peers' tags when it changes (ADR-0016).
    rules: Option<Arc<crate::rules::Rules>>,
    list: Mutex<List>,
    /// Held while reading, so misses that come together read once.
    reading: tokio::sync::Mutex<()>,
}

#[derive(Default)]
struct List {
    /// Name to online, and its identity as the router's rules name it.
    by_name: HashMap<String, (bool, Option<String>)>,
    /// The last read tried, whether it worked or not.
    tried: Option<Instant>,
    /// Whether the last read that worked gave a list. The list it gave is kept after.
    known: bool,
    /// The network's tags for each identity, as last told to the rules.
    tags: crate::rules::NetworkTags,
}

impl Peers {
    /// `name` is the backend's, for the log.
    pub fn new(name: &str, backend: Arc<dyn Backend>) -> Peers {
        Peers { name: name.to_string(), backend, rules: None, list: Mutex::default(), reading: tokio::sync::Mutex::new(()) }
    }

    /// Tells `rules` what the network says of its peers' tags, on each read that changes them.
    pub fn telling(mut self, rules: Arc<crate::rules::Rules>) -> Peers {
        self.rules = Some(rules);
        self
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
    pub async fn find(&self, name: &str) -> Found {
        let name = normalise(name);
        if let Some(p) = self.get(&name) {
            return Found::Peer(p);
        }
        let _one = self.reading.lock().await;
        // Another miss may have read it while this one waited.
        if let Some(p) = self.get(&name) {
            return Found::Peer(p);
        }
        if !self.list.lock().unwrap().tried.is_some_and(|t| t.elapsed() < MISS_GAP) {
            self.read().await;
        }
        match self.get(&name) {
            Some(p) => Found::Peer(p),
            None if self.list.lock().unwrap().known => Found::NoSuchPeer,
            None => Found::NotKnown,
        }
    }

    /// (peers, online), or None while the list is not known.
    pub fn count(&self) -> Option<(usize, usize)> {
        let list = self.list.lock().unwrap();
        list.known.then(|| (list.by_name.len(), list.by_name.values().filter(|(o, _)| *o).count()))
    }

    fn get(&self, name: &str) -> Option<Peer> {
        let list = self.list.lock().unwrap();
        let (full, (online, identity)) =
            list.by_name.get_key_value(name).or_else(|| list.by_name.iter().find(|(n, _)| names(name, n)))?;
        Some(Peer { name: full.clone(), online: *online, identity: identity.clone(), ..Default::default() })
    }

    /// With `reading` held. A failed read keeps the list it had.
    async fn read(&self) {
        let result = self.backend.peers().await;
        let mut list = self.list.lock().unwrap();
        list.tried = Some(Instant::now());
        let mut changed = None;
        match result {
            Ok(Some(peers)) => {
                let tags: crate::rules::NetworkTags = peers
                    .iter()
                    .filter(|p| !p.tags.is_empty())
                    .filter_map(|p| Some((p.identity.clone()?, p.tags.clone())))
                    .collect();
                list.by_name = peers.into_iter().map(|p| (p.name, (p.online, p.identity))).collect();
                list.known = true;
                if self.rules.is_some() && tags != list.tags {
                    changed = Some(tags);
                }
            }
            Ok(None) => list.known = false,
            Err(e) => tracing::warn!(backend = %self.name, error = %e, "reading the peer list failed"),
        }
        drop(list);
        // the rules compile a new set (milliseconds): not while the list is held
        if let (Some(rules), Some(tags)) = (&self.rules, changed) {
            match rules.set_network_tags(&self.name, tags.clone()) {
                Ok(()) => self.list.lock().unwrap().tags = tags,
                Err(e) => tracing::error!(backend = %self.name, error = %format!("{e:#}"), "the rules refused the network's tags"),
            }
        }
    }
}

/// Whether `name`, a full name or one label, names the peer whose full name is `full`: a
/// label names the peer whose name starts with it, as names are unique on a network
/// (ADR-0012), whatever the network's domain and whether the config names it.
pub fn names(name: &str, full: &str) -> bool {
    name == full || (!name.contains('.') && full.split('.').next() == Some(name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::fake::{Fake, Reply};

    #[test]
    fn a_label_names_the_peer_whose_name_starts_with_it() {
        assert!(names("ghost001.tail1234.ts.net", "ghost001.tail1234.ts.net"));
        assert!(names("ghost001", "ghost001.tail1234.ts.net"));
        assert!(!names("ghost", "ghost001.tail1234.ts.net"));
        assert!(!names("ghost001.tail1234", "ghost001.tail1234.ts.net"));
    }

    #[tokio::test(start_paused = true)]
    async fn a_peer_is_found_by_its_label() {
        let (_, peers) = rig();
        assert_eq!(peers.find("ghost001").await, peer("ghost001.tail1234.ts.net", true));
        assert_eq!(peers.find("ghost").await, Found::NoSuchPeer);
    }

    fn rig() -> (Arc<Fake>, Arc<Peers>) {
        let fake = Arc::new(Fake::with(&[("ghost001.tail1234.ts.net", true), ("rogue.tail1234.ts.net", false)]));
        let peers = Arc::new(Peers::new("home", fake.clone()));
        (fake, peers)
    }

    fn peer(name: &str, online: bool) -> Found {
        Found::Peer(Peer { name: name.into(), online, ..Default::default() })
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
        assert_eq!(peers.find("ghost001.tail1234.ts.net").await, peer("ghost001.tail1234.ts.net", true));
        tokio::time::sleep(MISS_GAP).await;
        fake.set(&[("ghost001.tail1234.ts.net", true), ("new.tail1234.ts.net", true)]);
        assert_eq!(peers.find("new.tail1234.ts.net").await, peer("new.tail1234.ts.net", true));
        assert_eq!(fake.reads(), 2);
        // and the read also saw rogue leave
        assert_eq!(peers.find("rogue.tail1234.ts.net").await, Found::NoSuchPeer);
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
            assert_eq!(m.await.unwrap(), Found::NoSuchPeer);
        }
        assert_eq!(fake.reads(), 1);
        tokio::time::sleep(MISS_GAP / 2).await;
        assert_eq!(peers.find("missing.tail1234.ts.net").await, Found::NoSuchPeer);
        assert_eq!(fake.reads(), 1);
        tokio::time::sleep(MISS_GAP).await;
        assert_eq!(peers.find("missing.tail1234.ts.net").await, Found::NoSuchPeer);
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
        fake.answer(Reply::Fails);
        tokio::time::sleep(EVERY).await;
        assert_eq!(fake.reads(), 3);
        assert_eq!(peers.count(), Some((2, 0)));
        assert_eq!(peers.find("ghost001.tail1234.ts.net").await, peer("ghost001.tail1234.ts.net", false));
    }

    #[tokio::test(start_paused = true)]
    async fn a_name_is_missing_only_once_the_list_is_known() {
        let (fake, peers) = rig();
        fake.answer(Reply::NotKnown);
        assert_eq!(peers.find("ghost001.tail1234.ts.net").await, Found::NotKnown);
        assert_eq!(peers.count(), None);
        tokio::time::sleep(MISS_GAP).await;
        fake.set(&[("ghost001.tail1234.ts.net", true)]);
        assert_eq!(peers.find("ghost001.tail1234.ts.net").await, peer("ghost001.tail1234.ts.net", true));
        assert_eq!(peers.find("missing.tail1234.ts.net").await, Found::NoSuchPeer);
        // the network stops saying: names on the list still resolve, the rest are not known
        tokio::time::sleep(MISS_GAP).await;
        fake.answer(Reply::NotKnown);
        assert_eq!(peers.find("missing.tail1234.ts.net").await, Found::NotKnown);
        assert_eq!(peers.find("ghost001.tail1234.ts.net").await, peer("ghost001.tail1234.ts.net", true));
        assert_eq!(peers.count(), None);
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
