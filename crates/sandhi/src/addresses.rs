//! An address in the TUN's range for each (backend, peer) (ADR-0003, ADR-0008): derived from
//! the pair, so it is the same on every machine and after the file is lost, and saved, so a
//! collision settled once stays settled. A program caches what DNS told it; an address that
//! meant another peer before a restart would send its traffic to the wrong machine.
//!
//! The file has one line per pair, `198.19.12.34 leoank ghost001.tail1234.ts.net`, and is
//! rewritten whole when a pair is added. Pairs are never removed: the range holds 65 533.

use std::collections::HashMap;
use std::io::Write;
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use anyhow::{Context, Result, bail};

use crate::config::normalise;

/// `198.19.0.0/16`, from `198.18.0.0/15`, reserved for benchmarking and routed nowhere.
const NET: u32 = u32::from_be_bytes([198, 19, 0, 0]);
/// Host parts handed out: not `.0.0`, not `.0.1` (the TUN's own address), not `.255.255`.
const FIRST: u32 = 2;
const SLOTS: u32 = 0xffff - FIRST;

pub struct Addresses {
    path: PathBuf,
    table: Mutex<Table>,
}

#[derive(Default)]
struct Table {
    by_pair: HashMap<(String, String), Ipv4Addr>,
    by_addr: HashMap<Ipv4Addr, (String, String)>,
}

impl Addresses {
    /// The table saved at `path`; a missing file is an empty table.
    pub fn load(path: &Path) -> Result<Addresses> {
        let text = match std::fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(e) => return Err(e).with_context(|| format!("reading {}", path.display())),
        };
        let mut table = Table::default();
        for (i, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            table.parse(line).with_context(|| format!("{}:{}", path.display(), i + 1))?;
        }
        Ok(Addresses { path: path.to_path_buf(), table: Mutex::new(table) })
    }

    /// The address of `peer` on `backend`, given out now and saved if it had none.
    pub fn assign(&self, backend: &str, peer: &str) -> Result<Ipv4Addr> {
        let pair = (backend.to_string(), normalise(peer));
        let mut table = self.table.lock().unwrap();
        if let Some(a) = table.by_pair.get(&pair) {
            return Ok(*a);
        }
        let start = derive(&pair.0, &pair.1);
        let Some(addr) = (0..SLOTS).map(|i| slot((start + i) % SLOTS)).find(|a| !table.by_addr.contains_key(a)) else {
            bail!("no address left in 198.19.0.0/16 for {} on {}", pair.1, pair.0);
        };
        table.insert(pair.clone(), addr);
        if let Err(e) = table.save(&self.path) {
            table.by_pair.remove(&pair);
            table.by_addr.remove(&addr);
            return Err(e);
        }
        Ok(addr)
    }

    /// The address given to `peer` on `backend`, without giving one.
    pub fn get(&self, backend: &str, peer: &str) -> Option<Ipv4Addr> {
        self.table.lock().unwrap().by_pair.get(&(backend.to_string(), normalise(peer))).copied()
    }

    /// The (backend, peer) an address was given to.
    pub fn lookup(&self, addr: Ipv4Addr) -> Option<(String, String)> {
        self.table.lock().unwrap().by_addr.get(&addr).cloned()
    }
}

impl Table {
    fn parse(&mut self, line: &str) -> Result<()> {
        let mut words = line.split_whitespace();
        let (Some(addr), Some(backend), Some(peer), None) = (words.next(), words.next(), words.next(), words.next()) else {
            bail!("expected `<address> <backend> <peer>`");
        };
        let addr: Ipv4Addr = addr.parse().with_context(|| format!("{addr:?} is not an address"))?;
        if !(FIRST..FIRST + SLOTS).contains(&u32::from(addr).wrapping_sub(NET)) {
            bail!("{addr} is not one sandhi gives out");
        }
        let pair = (backend.to_string(), normalise(peer));
        if let Some(other) = self.by_addr.get(&addr) {
            bail!("{addr} is given to both {} on {} and {} on {}", other.1, other.0, pair.1, pair.0);
        }
        if self.by_pair.contains_key(&pair) {
            bail!("{} on {} has two addresses", pair.1, pair.0);
        }
        self.insert(pair, addr);
        Ok(())
    }

    fn insert(&mut self, pair: (String, String), addr: Ipv4Addr) {
        self.by_addr.insert(addr, pair.clone());
        self.by_pair.insert(pair, addr);
    }

    /// Written beside and renamed over, so a crash leaves the old file or the new one.
    fn save(&self, path: &Path) -> Result<()> {
        let mut lines: Vec<_> = self.by_addr.iter().collect();
        lines.sort();
        let tmp = path.with_extension("tmp");
        let write = || -> std::io::Result<()> {
            let mut f = std::fs::File::create(&tmp)?;
            writeln!(f, "# sandhi's address for each (backend, peer); kept so they survive restarts")?;
            for (addr, (backend, peer)) in lines {
                writeln!(f, "{addr} {backend} {peer}")?;
            }
            f.sync_all()?;
            std::fs::rename(&tmp, path)
        };
        write().with_context(|| format!("saving {}", path.display()))
    }
}

/// Where a pair's search for a free address starts: FNV-1a of `backend NUL peer`, which,
/// unlike std's hasher, is the same in every build.
fn derive(backend: &str, peer: &str) -> u32 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in backend.bytes().chain([0]).chain(peer.bytes()) {
        h = (h ^ u64::from(b)).wrapping_mul(0x100000001b3);
    }
    (h % u64::from(SLOTS)) as u32
}

fn slot(i: u32) -> Ipv4Addr {
    Ipv4Addr::from(NET + FIRST + i)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(dir: &tempfile::TempDir) -> PathBuf {
        dir.path().join("addresses")
    }

    #[test]
    fn a_pair_keeps_its_address_across_a_restart() {
        let d = tempfile::tempdir().unwrap();
        let a = Addresses::load(&at(&d)).unwrap();
        let ghost = a.assign("leoank", "ghost001.tail1234.ts.net").unwrap();
        let rogue = a.assign("leoank", "rogue.tail1234.ts.net").unwrap();
        assert_ne!(ghost, rogue);
        assert_eq!(a.assign("leoank", "ghost001.tail1234.ts.net").unwrap(), ghost);

        let again = Addresses::load(&at(&d)).unwrap();
        assert_eq!(again.lookup(ghost), Some(("leoank".into(), "ghost001.tail1234.ts.net".into())));
        assert_eq!(again.assign("leoank", "rogue.tail1234.ts.net").unwrap(), rogue);
    }

    #[test]
    fn the_address_is_derived_so_a_lost_file_gives_it_again() {
        let d = tempfile::tempdir().unwrap();
        let first = Addresses::load(&at(&d)).unwrap().assign("runxi", "ghost001.tail9999.ts.net").unwrap();
        std::fs::remove_file(at(&d)).unwrap();
        let second = Addresses::load(&at(&d)).unwrap().assign("runxi", "ghost001.tail9999.ts.net").unwrap();
        assert_eq!(first, second);
        assert_eq!(first, slot(derive("runxi", "ghost001.tail9999.ts.net")));
        // the same peer name on another backend is another pair
        let d = tempfile::tempdir().unwrap();
        assert_ne!(Addresses::load(&at(&d)).unwrap().assign("leoank", "ghost001.tail9999.ts.net").unwrap(), first);
    }

    #[test]
    fn names_are_compared_as_dns_does() {
        let d = tempfile::tempdir().unwrap();
        let a = Addresses::load(&at(&d)).unwrap();
        let x = a.assign("leoank", "Ghost001.Tail1234.ts.net.").unwrap();
        assert_eq!(a.assign("leoank", "ghost001.tail1234.ts.net").unwrap(), x);
    }

    #[test]
    fn a_taken_address_moves_the_newcomer_to_the_next_one() {
        let d = tempfile::tempdir().unwrap();
        let wanted = slot(derive("leoank", "new.tail1234.ts.net"));
        std::fs::write(at(&d), format!("{wanted} leoank old.tail1234.ts.net\n")).unwrap();
        let a = Addresses::load(&at(&d)).unwrap();
        let got = a.assign("leoank", "new.tail1234.ts.net").unwrap();
        assert_eq!(u32::from(got), u32::from(wanted) + 1);
        assert_eq!(a.lookup(wanted), Some(("leoank".into(), "old.tail1234.ts.net".into())));
    }

    #[test]
    fn the_search_wraps_and_never_gives_a_reserved_address() {
        assert_eq!(slot(0), Ipv4Addr::new(198, 19, 0, 2));
        assert_eq!(slot(SLOTS - 1), Ipv4Addr::new(198, 19, 255, 254));
        assert_eq!(slot((SLOTS - 1 + 1) % SLOTS), slot(0));
    }

    #[test]
    fn a_bad_file_is_refused_with_its_line() {
        let d = tempfile::tempdir().unwrap();
        for (text, why, line) in [
            ("198.19.0.9 leoank\n", "expected", 3),
            ("nope leoank x\n", "not an address", 3),
            ("198.19.0.1 leoank x\n", "not one sandhi gives out", 3),
            ("10.0.0.1 leoank x\n", "not one sandhi gives out", 3),
            ("198.19.0.9 leoank x\n198.19.0.9 leoank y\n", "given to both", 4),
            ("198.19.0.9 leoank x\n198.19.0.10 leoank X.\n", "two addresses", 4),
        ] {
            std::fs::write(at(&d), format!("# a comment\n\n{text}")).unwrap();
            let e = format!("{:#}", Addresses::load(&at(&d)).err().unwrap());
            assert!(e.contains(why) && e.contains(&format!("addresses:{line}:")), "{text:?}: {e}");
        }
    }

    #[test]
    fn a_failed_save_gives_no_address() {
        let d = tempfile::tempdir().unwrap();
        let a = Addresses::load(&d.path().join("missing-dir/addresses")).unwrap();
        assert!(a.assign("leoank", "x.tail1234.ts.net").is_err());
        assert_eq!(a.lookup(slot(derive("leoank", "x.tail1234.ts.net"))), None);
    }
}
