---
id: PRJ-0001
type: project
schema_version: 1
title: sandhi - reach every network from every machine
status: active            # active | paused | concluded | moved | archived
code: .               # code/<name> here, or a repository URL once it moves out
created: 2026-11-21
author: ank
tags: []
---

## Introduction
sandhi (सन्धि: a joining, a treaty) lets one machine be on several networks at once
without switching anything at the OS level: it reaches the peers of every network it is
configured for, and publishes the machine's own services into each of them. On each network the machine is represented
by its **dutavas** (दूतावास, an embassy). Tailnets come first, with an embedded tsnet
identity as the dutavas; other kinds of network come later as backends of their own.

It exists because a Tailscale client runs one tailnet at a time (neusis ADR-0008), and
moving the neusis fleet between tailnets in November 2026 meant switching every machine by
hand, in order, with deploys broken in between. tailmux does the reaching-out part for
proxy-aware programs on a desktop; sandhi also answers DNS so ordinary programs work,
publishes services inward, and is configured by neusis on every machine. The first sketch
was neusis's tsmux spec (`docs/tailmux-proxy-spec.md` there); the embedding comes from
saarthi, which runs tsnet in its hub, node and phone.

## Progress
The project's phases, one line each, ticked when the phase is done; each phase's page holds
its goal and its own checklist. `yajna new phase` adds one; `yajna tasks` lists the open
items with the rest.
- [x] [[PHS-20261121-07gk9n]] Phase 0: the tailnet crate and the design
- [x] [[PHS-20261121-07gk4r]] Phase 1: connect and inbound, the end of tailnet switching
- [x] [[PHS-20261121-07gkgk]] Phase 2: DNS and a TUN for every TCP port
- [x] [[PHS-20261121-07gkvm]] Phase 3: UDP through the TUN
- [x] [[PHS-20261211-fb9hbg]] Phase 4: names of our own
- [ ] [[PHS-20261211-j1bdja]] Phase 5: L7 UX related features
- [x] [[PHS-20261211-j1bdwn]] Phase 6: the sandhi CLI, and later a TUI
- [x] [[PHS-20261211-rneebv]] Phase 7: iroh
- [x] [[PHS-20261216-d9r9ff]] Phase 8: sandhi as a library
- [ ] [[PHS-20261216-gz0d28]] Phase 9: the sandhi router

## Open questions
- How does neusis hand out auth keys for machines × tailnets without the hand-run rotation
  of November 2026? A key per tailnet shared by the fleet's machines, tagged, or keys
  minted by an OAuth client at activation.
- Does the peer list need a change notification from libtailscale, or is polling
  `status_json` enough for DNS (phase 2)?
- Which Rust userspace stack for the TUN (phase 2)?

## Design
The architecture is `docs/architecture.md` and its decision records are
`docs/decisions/`; here, only the few choices
a reader must know before touching the code.
- Three layers: backends (peers, dial, listen; the machine's identity on each is its
  dutavas), the router (name or address to one
  backend's peer, no fallback), front ends (`connect`, inbound forwards, DNS with an address per
  peer in a TUN's range) (ADR-0001, ADR-0008).
- Rust; `crates/tailnet` is saarthi's crate copied at `954bc23`, to be shared once
  sandhi is stable (ADR-0002).
- DNS answers for each tailnet's real domain, never the system tailnet's, so TLS works
  (ADR-0003).

## Lessons
What was tried and dropped, and why, so nobody tries it again.
- Several tailscaled daemons on one machine: Linux only, breaks exit nodes and MSS
  clamping (neusis ADR-0008).
- A zone of our own for peer names: TLS fails, certificates name the MagicDNS name
  (ADR-0003).
- Loopback listeners per peer: a per-user daemon may not bind ports below 1024 on a
  specific address on macOS or Linux; replaced by a TUN (ADR-0008).
- From saarthi ([[saarthi/EXP-20261112-rq8kgc]]): `up` from saved state returns before the
  netmap names the peers, so the first dial by name can fail; retry it, do not treat it as
  an outage.

## Experiments
One line per experiment after its link, what it asks and what came of it; `yajna validate`
rejects a bare link here. Newest last.
- [[EXP-20261127-hsprp3]] rogue reaches ghost001 and curiosity over leoank through sandhi while all stay on runxi, one host key each; curiosity needed its identity kept on SPARKDATA
- [[EXP-20261127-j1rwdg]] a dutavas resumes from its tailscaled.state alone, without a key, if not ephemeral: the basis for saving curiosity's on SPARKDATA
- [[EXP-20261127-jwk3y3]] sandhi up outlived SIGTERM after a join tsnet kept waiting on (tokio's blocking pool); a 5 s shutdown_timeout fixes it
- [[EXP-20261128-qg18as]] Can a per-user daemon read and write packets on a TUN made for it by root: a persistent TUN on Linux, a utun handed over on darwin?
- [[EXP-20261128-r57nww]] Which userspace stack carries sandhi's TUN flows: ipstack or netstack-smoltcp, for TCP on every port and UDP, correctly and fast enough?
- [[EXP-20261128-rn6jge]] Does an unprivileged DNS server on 127.0.0.1:53053 get leoank's names beside the system tailscaled: /etc/resolver with a port on darwin, a resolved routing domain on the TUN's link on Linux?
- [[EXP-20261129-32esk5]] How does sandhi learn of a tailnet's peer changes: polling tailscale_status_json, or the watch-ipn-bus stream through tailscale_loopback's LocalAPI?
- [[EXP-20261207-k2fgfy]] After a tsnet start from saved state, what in tailscale_status_json tells a peer list not yet known from a tailnet without the peer?
- [[EXP-20261207-kcqt92]] Does netstack-smoltcp through tun-rs carry TCP and UDP on a utun descriptor handed over by the root helper on rogue?
- [[EXP-20261207-msw2gc]] What makes macOS load an /etc/resolver file at once: does a comment line stop it, and is a dscacheutil -flushcache needed?
- [[EXP-20261207-rc4pn4]] With tsnet's netmap cache off (TS_USE_CACHED_NETMAP=false compiled into libtailscale), does every start from saved state get its peers within seconds?
- [[EXP-20261207-rj0dy0]] Does a HUP to mDNSResponder or a cache flush from the helper make macOS take up and drop an /etc/resolver file within a few seconds?
- [[EXP-20261207-rpp57b]] Does tailscale_close end a hung tailscale_up, so one backend can start again from the same state in the same process?
- [[EXP-20261208-08hnzq]] With its resolver file loaded, how fast does a lookup fail on rogue when the port answers SERVFAIL, REFUSED, or nothing?
- [[EXP-20261209-psg601]] Does a DNS entry in configd's dynamic store route a domain to 127.0.0.1 and a port within seconds, where an /etc/resolver file with a HUP does not?
- [[EXP-20261209-t1k2k8]] Does systemd-resolved send a domain to 127.0.0.1 and a port through sandhi0's link DNS, with and without a process holding the TUN?
- [[EXP-20261210-re6vgt]] Does sandhi run in a spark's proot home: join leoank, publish the spark's sshd, reach peers out, and at what cost?
- [[EXP-20261211-b9nsnw]] Does tsnet's udp, dialled and listened through libtailscale's C API, keep datagram boundaries both ways between two dutavas?
- [[EXP-20261211-bk7d7h]] With a datagram socketpair patched into libtailscale for udp, are datagram boundaries kept both ways, and is a closed connection noticed, on darwin and Linux?
- [[EXP-20261211-c4ywwn]] Does mosh reach a peer by its tailnet name through sandhi's TUN and a UDP forward, with no proxy settings?
- [[EXP-20261211-fa152n]] macOS routes `leoank.internal` (and a bare `leoank`) to 127.0.0.1 and a port like a ts.net domain; getaddrinfo, dscacheutil, ssh, curl and mosh all got the answer
- [[EXP-20261211-gns3e4]] a dutavas's LocalAPI ping answers for online peers by disco, TSMP and ICMP (tsnet peers too) with the real round trip, and never returns for an offline one
- [[EXP-20261211-jcg5xs]] What does a dutavas know about each peer's path and traffic: are CurAddr, Relay, PeerRelay, RxBytes, TxBytes and LastHandshake filled in by tsnet and kept current, and what does a disco ping say about the path?
- [[EXP-20261211-rnzq5h]] can an iroh endpoint in sandhi carry a TCP flow to a peer's port and UDP datagrams, dialled by endpoint id alone, and what does it say about each peer's path
- [[EXP-20261211-t6xd7g]] with one fixed relay and no address lookup, and a path selector that refuses tailnet and sandhi-TUN addresses, does iroh still go direct, and never through a tailnet
- [[EXP-20261214-ta810f]] Live, between rogue, ghost001 and karkinos: does anklab-iroh connect each pair through our relay, go direct and never through a tailnet, carry ssh by name and the TUN's names, and how fast against leoank
- [[EXP-20261216-dj0xab]] what each of sandhi's pieces costs an embedder alone and together, and whether nodes side by side keep identities of their own
- [[EXP-20261216-h8y765]] what stays constant for a machine on a tailnet and on iroh, and what each network vouches for about a caller
- [[EXP-20261216-j82pqe]] what a Cedar decision costs on sandhi's data path, cached or not, against a connect, and what cedar-policy adds to a build
