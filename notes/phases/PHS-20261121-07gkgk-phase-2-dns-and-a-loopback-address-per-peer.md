---
id: PHS-20261121-07gkgk
type: phase
schema_version: 1
title: "Phase 2: DNS and a TUN for every TCP port"
project: PRJ-0001
status: done
since: cdd54677b132c86870eb056307eb9d5b26125b4c
until: 4a2b43f84edcdc872ca42b3e174d7b7011449c25
created: 2026-11-21
author: agent:claude
review: pending
tags: []
---

## Goal
Programs that know nothing of proxies reach peers by their real tailnet names on any TCP
port: a DNS server answers each backend's domains with a stable address per peer in
`198.19.0.0/16`, and a TUN with a userspace stack in the daemon carries every flow there
through the router (ADR-0003, ADR-0008, which replaced ADR-0004's loopback listeners on
2026-11-28: a user process may not bind ports below 1024 on rogue or ghost001). Done when
rogue runs `curl https://sandhi-ghost001.tail73031.ts.net` with its real certificate and
reaches an arbitrary port on it, with no proxy settings, its system tailnet still runxi.

## Progress
One item per piece of work, ticked when it lands; add items as the plan grows and keep the
done ones. The project page's *Progress* lists this phase on one line.
- [x] 2.1 An experiment: a TUN for a per-user daemon. ghost001: a persistent TUN created
  owned by ank, opened and read by an unprivileged process, its route ahead of tailscaled's
  table 52. rogue: a `utun` created by root, its descriptor passed over a unix socket to an
  unprivileged process that reads and writes packets on it.
  Done, [[EXP-20261128-qg18as]] positive on both: the darwin helper is needed at each start
  (the `utun` lives as long as the descriptor), the Linux TUN persists and needs IPv6 and
  resolved's LLMNR and mDNS off, or the host's own link traffic comes into it.
- [x] 2.2 An experiment: the userspace stack, smoltcp, ipstack or netstack-smoltcp, for TCP
  over IPv4 now and UDP later (was phase 3's 3.1; [@rayfish] used smoltcp, TCP and IPv6 only)
  Done, [[EXP-20261128-r57nww]]: netstack-smoltcp (477/495 MB/s, 200 flows, UDP); ipstack's
  downloads stalled. Darwin to be checked on rogue's `utun` before 2.7.
- [x] 2.3 An experiment: registering the DNS server beside the system tailscaled, on a high
  port. rogue: `/etc/resolver/tail73031.ts.net` with `port`, over runxi's `/etc/resolver/ts.net`.
  ghost001: a resolved routing domain `~tail73031.ts.net` to `127.0.0.1:<port>`, with
  tailscale0 holding `tail27b080.ts.net`.
  Done, [[EXP-20261128-rn6jge]] positive on both. Linux needs the TUN's address and carrier
  for resolved's scope. On darwin a static resolver file stalls lookups 30 s while sandhi
  is down, so the helper (2.8) should write and remove it.
- [x] 2.4 Peer lists kept current: a peer-change notification exported from libtailscale,
  or polling `status_json`
  [[EXP-20261129-32esk5]] (draft): libtailscale needs no patch, `tailscale_loopback`'s
  LocalAPI streams changes (`watch-ipn-bus`); or `status_json` (23 KB, 20 ms, 3.7 ms CPU on
  21 peers) re-read on a DNS miss and every ~15 s. The owner chose `status_json` on demand
  (2026-11-30). Done, `crates/sandhi/src/peers.rs`: each ready backend's list is read at
  start, every 15 s, and on a name not on it at most once a second (misses that come
  together read once); a failed read keeps the old list. `sandhi status` shows the count:
  `11 peers (6 online)` on leoank from a throwaway ephemeral daemon on rogue, 2026-12-07.
- [x] 2.5 Stable address allocation per (backend, peer) in `198.19.0.0/16`, saved across
  restarts
  Done, `crates/sandhi/src/addresses.rs`: keyed by (backend, the peer's full name), since
  DNS asks by name and a certificate is for the name; FNV-1a of the pair picks the first
  address tried, the next free one on a collision, so a lost file mostly gives the same
  addresses again. Saved in `<state dir>/addresses`, one line per pair, never pruned
  (65 533 addresses). Not wired in yet: the DNS server (2.6) assigns, the TUN (2.7) looks up.
- [x] 2.6 The DNS server: A answers for each backend's domains, AAAA empty (NODATA), a miss
  NXDOMAIN with our own SOA, short TTL
  Done, `crates/sandhi/src/dns.rs` with hickory-proto: A with the peer's address (TTL 60),
  other types empty with the zone's SOA, NXDOMAIN with the SOA (negative TTL 5), EDNS0
  in kind, DDR empty, names not ours REFUSED, `127.0.0.1:53053` by default. A start from
  saved state is up before the netmap: [[EXP-20261207-k2fgfy]] found `Self.Online` turns
  true with the peers, so until then a miss is SERVFAIL, not NXDOMAIN. Checked with `dig`
  against a throwaway ephemeral daemon on rogue: answers as listed; after each of three
  restarts SERVFAIL until 1.3 to 1.8 s, then the same address. Aliases
  (`<peer>.<backend>`) are not answered: nothing sends them to sandhi. The module has no
  `dns` option yet (2.9).
- [x] 2.7 The TUN front end: the stack's TCP flows dialled through the router
  Done, `crates/sandhi/src/tun.rs`: netstack-smoltcp through tun-rs, TCP only; a flow's
  destination is looked up in the address table and dialled through that peer's backend.
  `[tun] device` (Linux, opened by name) or `[tun] helper` (darwin, the descriptor from the
  helper, whose socket is kept open). [[EXP-20261207-kcqt92]] checked the stack on rogue's
  `utun` first. Live on rogue, 2026-12-07, with the stand-in helper and a throwaway
  ephemeral daemon: sandhi's DNS gave `sandhi-ghost001.tail73031.ts.net` `198.19.36.186`,
  `nc` read ghost001's ssh banner through the TUN, `ssh-keyscan` its host keys over five
  flows, and the `utun` and route went with the daemon. A flow to an address given to no
  peer is accepted and closed, not reset. Default buffers (320 KiB a direction a flow);
  memory to be measured when sandhi runs for real.
- [x] 2.8 The darwin root helper: creates the `utun`, its address and route, and hands the
  descriptor to the owner's daemon
  Done, `crates/helper` (`sandhi-helper`, ADR-0009 proposed): a `utun` with `198.19.0.1` and
  the route per caller of the configured uid, `refused` to others. Its resolver files are
  plain (a comment kept macOS from picking a new file up, [[EXP-20261207-msw2gc]]) and, by
  the owner's choice, static: written at its start, removed at its stop, as macOS took
  0.3 s to over 30 s to act on a change whatever was done ([[EXP-20261207-rj0dy0]]); while
  no sandhi is connected it answers SERVFAIL on the DNS port and hands the port over before
  the device. Live on rogue, 2026-12-07, under sudo with a throwaway ephemeral sandhi:
  `sandhi-ghost001.tail73031.ts.net` resolved by the system to `198.19.36.186` and `nc` read
  its ssh banner by name, in two sessions; runxi names unaffected; the file listed only
  after more than 60 s at the helper's start. A lookup with no sandhi fails in 0.05 s on the
  stand-in's SERVFAIL ([[EXP-20261208-08hnzq]]), and the helper sends mDNSResponder a HUP
  after writing or removing its files, which made macOS act in under 0.25 s
  ([[EXP-20261209-psg601]]). The launchd plist is 2.9's.
- [x] 2.10 A watchdog for a backend whose join makes no progress: close it and start it
  again on the same state, with backoff and a ceiling past which the process exits
  ([[EXP-20261207-rpp57b]], [[EXP-20261207-rc4pn4]]); agreed by the owner 2026-12-08
  Done: `Options::stall_after` in `sandhi-tailnet` closes a start with no `tailscale_up` in
  20 s that waits for no person and returns `Stalled` (a close-once guard, as the hung
  thread still holds the instance); the tailnet backend starts again on the same state
  after 5, 15, 60, 120 s, and past that the daemon exits (75) for launchd or systemd to
  start it fresh. Live on rogue, 2026-12-08, a throwaway ephemeral daemon started three
  times: one joined in ~3 s; one hung twice in a row before it was stopped at 64 s; one
  hung once and was ready ~27 s after launch on its restart, same identity, 28 peers.
- [x] 2.9 neusis: the Linux TUN (IPv6, LLMNR and mDNS off on it) and its route and rule, the darwin helper, `/etc/resolver/<domain>`
  on darwin and resolved routing domains on Linux, never the system tailnet's domain
  In this repo instead, as the owner chose on 2026-12-10 (ADR-0010, proposed):
  `nixosModules.sandhi` (networkd's `sandhi0`, route, rule 5260, resolved's `~domain` to
  `127.0.0.1:53053`, [[EXP-20261209-t1k2k8]]) and `darwinModules.sandhi` (the helper's
  launchd daemon), and the home module's `dns` and `tun`; `checks.module` covers them.
  neusis `1ad1a8e` imports them on rogue, ghost001 and curiosity (`ank.host.sandhiTun`,
  resolved on curiosity), leoank's domain listed once for the daemon and the system; its
  tests pass and the three systems build. Not yet switched: the owner's rebuilds.

## Notes
Closed by the owner on 2026-12-11. Shown live on 2026-12-10, after the switches of rogue and
ghost001: names resolve both ways through sandhi's DNS, ssh and an arbitrary port (nitya's
7300) through the TUN, a refused port refused at once, a restart on rogue given a new utun.
Not shown: the goal's `curl https://…` with a real certificate, as no leoank peer serves
HTTPS yet (the saarthi admin UI's HTTPS is on runxi). Seen and left open: a fresh tsnet
start's first connection to a peer can take 10 to 21 s.
