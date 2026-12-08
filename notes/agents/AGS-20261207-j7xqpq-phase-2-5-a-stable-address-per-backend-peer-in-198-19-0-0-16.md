---
id: AGS-20261207-j7xqpq
type: agent_session
schema_version: 1
title: "Phase 2.5: a stable address per (backend, peer) in 198.19.0.0/16, saved across restarts"
model: ""
harness: claude-code
session_id: 7331c2dd-e734-4411-a648-31837e8a8ebf
host: rogue
started: 2026-12-07T16:36+00:00
finished: null
created_entities: []
edited_entities: []
outcome: pending          # done | failed | aborted | pending
created: 2026-12-07
author: agent:claude
---

## Task
Phase 2.5: an address in `198.19.0.0/16` for each (backend, peer), the same after a restart.

## What happened
No experiment: nothing here rests on OS or tool behaviour. Opened [[REV-20261207-j7xr3e]] for
phase 2's code; [[REV-20261121-2gzgx6]] (phase 1.5) is still open with an empty range.
Wrote `crates/sandhi/src/addresses.rs` with seven tests: the pair is (backend, the peer's
full name, compared as DNS does), not the node's ID, as DNS asks by name and a renamed
peer gets a new certificate anyway. FNV-1a of the pair picks the first address tried, so
a lost file gives mostly the same addresses; the file settles collisions. `.0.0`, `.0.1`
(the TUN's own) and `.255.255` are never handed out. A save is written beside and renamed
over; an address whose save failed is not given out. Not wired into the daemon until 2.6.
`cargo test -p sandhi` and clippy pass. The repo is not rustfmt-formatted (every file
differs from its defaults), so the new file follows the wide style around it.

2.5 committed as `7f6f572`. Then 2.4, as the owner chose on 2026-11-30: `Tailnet::peers`
reads `status_json`'s peers by `DNSName`, the `Backend` trait gets `peers()`, and
`crates/sandhi/src/peers.rs` keeps each ready backend's list (start, every 15 s, a miss at
most once a second, misses together read once, a failed read keeps the old list), with
five tests on tokio's paused clock. `sandhi status` shows the count. Checked live: a
throwaway ephemeral daemon on rogue (its own state and socket; the scratchpad path was too
long for a unix socket, so the socket went to `/tmp`) joined leoank in 4 s and showed `11
peers (6 online)`; its device `sandhi-exp-peers5093` is left to the control plane.

2.4 committed as `7fa9fde`. Then 2.6: `crates/sandhi/src/dns.rs` on hickory-proto 0.26.4
(68 crates added to the lock; no existing version moved), `Daemon::lookup` from the
router, the backend's `Peers` and the address table, the config's `dns`
(`127.0.0.1:53053`), and the test fake backend shared. A live check with `dig` against a
throwaway ephemeral daemon answered as designed, but after a restart a real peer got
NXDOMAIN: the start from saved state is up before the netmap. Experiment
[[EXP-20261207-k2fgfy]]: the first run ([[RUN-20261207-k31pyh]]) was aborted, as closing
an ephemeral identity logs it out; the second ([[RUN-20261207-k4j2pd]]) found
`Self.Online` turns true with the peers, while `Self.InNetworkMap` is true from tsnet's
netmap cache with no peers. So the tailnet reports no list until `Self.Online`, the peer
list tells `NotKnown` from `NoSuchPeer`, and DNS answers SERVFAIL for the first. Checked
again: three restarts, SERVFAIL until 1.3 to 1.8 s, then the address and NXDOMAIN.
Devices left on leoank, ephemeral and offline: `sandhi-exp-peers5093`, `sandhi-exp-dns*`
(one identity across the checks), `sandhi-exp-nm19171` (logged out), `sandhi-exp-nm20812`.

2.6 committed as `433d4fc` (the experiment) and `7a4996d`. Then 2.7. First the darwin check
2.2 left: [[EXP-20261207-kcqt92]], 2.2's `stackprobe` with a mode taking the descriptor
from 2.1's helper and its bench on ports 8080, 18080, 50000; the owner ran
[[RUN-20261207-kdf0pe]] (sudo): every test passed, uploads at 83 MB/s against ghost001's
495. Then `crates/sandhi/src/tun.rs`, the config's `[tun]` and `Daemon::open_addr`, on
tun-rs 2.8.18 and netstack-smoltcp 0.2.5 as tested (85 crates added to the lock). Tests
pass on rogue and ghost001 (copied there: the flake sees only committed files). The
owner ran the live check (a scratchpad script, sudo for the stand-in helper): DNS gave
ghost001 `198.19.36.186`, its ssh banner and host keys came through the TUN. Left on
leoank: the ephemeral `sandhi-exp-tun*` device.

2.7 committed as `0f5c875` and `893f9e8`. Then 2.8: `crates/helper` and ADR-0009. Its
first live check (owner, sudo) worked but for the resolver file, never listed;
[[EXP-20261207-msw2gc]]: a new file starting with a comment was not picked up. Rerun with
plain files: listed neither way within 30 s, and sandhi's own joins slow (62 s) or stuck.
nitya's agent sent its fix for the latter, `TS_USE_CACHED_NETMAP=false` compiled into
libtailscale; adopted (`nix/libtailscale-no-netmap-cache.go`, the flake's `postPatch`) and
tested: [[EXP-20261207-rc4pn4]], no start loaded the cache but 2 of 8 restarts hung in
`NoState` (a first run, [[RUN-20261207-rc4qr1]], joined nothing: leoank's joins stalled
that evening, the old and new library alike). The owner asked for one backend to be
restarted rather than the process: [[EXP-20261207-rpp57b]], close returns at once but
leaves a hung `tailscale_up` blocked, and a new instance on the same state came up in
1.4 s (2 of 2); a watchdog is proposed as 2.10. [[EXP-20261207-rj0dy0]]: neither a HUP nor
a flush bounds macOS's resolver lag (0.3 s to over 30 s). The owner chose design B: static
files and a SERVFAIL stand-in on the port while no sandhi is connected. Live: peers
resolved and reached by name through the system resolver in two sessions.
