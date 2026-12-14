---
id: EXP-20261211-rnzq5h
type: experiment
schema_version: 1
title: can an iroh endpoint in sandhi carry a TCP flow to a peer's port and UDP datagrams, dialled by endpoint id alone, and what does it say about each peer's path
project: PRJ-0001
status: concluded         # planned | active | paused | concluded | abandoned
outcome: positive         # null | positive | negative | inconclusive | infra
influenced_by: [EXP-20261211-jcg5xs]
created: 2026-12-11
author: agent:claude
protocols: []
materials: []
tags: [iroh, phase-7]
review: pending
---

## Question
Phase 7 ([[PHS-20261211-rneebv]]) adds an iroh backend: sandhi to sandhi, no control server,
each machine an iroh endpoint dialled by its endpoint id. Before its design (ADR) and code,
does iroh 1.7.0, in a process like sandhi's, do what a backend's trait needs?

- `dial(peer, port)` and inbound forwards: a TCP flow to a peer's port as a QUIC
  bidirectional stream with a port header, spliced to `127.0.0.1:<port>` on the far side.
- `dial_udp` and UDP forwards: QUIC datagrams, both ways.
- Dialled by endpoint id alone, with iroh's default (n0) relays and address lookup, from
  rogue (a laptop behind NAT) to ghost001 (an OCI VM with a public address) and to
  karkinos (a lab machine behind the campus NAT).
- What the CLI shows (ADR-0013): whether a peer's path is direct or relayed, its RTT and
  traffic, from `Connection::paths()` and `stats()`.
- And one hazard from the rayfish notes ([[rayfish]]): every machine here also runs
  tailscaled, so iroh may pick a tailnet address (100.64/10, `fd7a:115c:a1e0::/48`) as its
  "direct" path, which would tunnel sandhi's iroh inside another tailnet.

## Hypothesis and predictions
H1: iroh's QUIC connection carries all of it, and the path is direct with both peers.

1. The first connection by id alone takes 1–3 s (relay first, address lookup through n0's
   DNS), a second one well under 1 s.
2. A stream with a two-byte port header splices sshd: the banner arrives, and a 64 MiB
   transfer to a discard port completes; direct, at well over the 2.5 MB/s measured
   through Tailscale's DERP to the sparks (neusis's EXP-20261211-jrh3xy).
3. Datagrams of 1000 bytes echo back, at least 95 of 100; `max_datagram_size` is near
   1200.
4. `paths()` lists a relay path and an IP path, and the selected one becomes the IP path
   within ~5 s; its RTT is close to ping's.
5. Without a filter, at least one path's remote address is a tailnet address (the
   hazard); if so, the backend needs a filter.
6. Forced through the relay (the dialler with no IP transports), the stream still works,
   slower.

If H1 is false, an iroh backend needs more (its own relay, address lookup, a fork as
rayfish has) and that becomes phase 7's first item.

## Plan
1. `irohprobe` (`notes/experiments/EXP-20261211-rnzq5h/irohprobe`, iroh 1.7.0, the N0
   preset, ALPN `sandhi/probe/0`): `serve` accepts, reads a two-byte port per stream and
   splices to `127.0.0.1:<port>` (port 9 discards and answers the byte count), and echoes
   datagrams; `probe <id>` connects by id, watches the paths every 250 ms, reads sshd's
   banner, times 64 MiB, echoes 100 datagrams, prints the paths and the stats, connects
   again; `--relay-only` dials without IP transports. Fresh secret keys each run, so each
   run's endpoints are new.
2. The RUN script builds it on rogue and on each peer (`nix develop` of this repo's flake
   there), runs `serve` on the peer over ssh, `probe` from rogue (direct, then relay-only),
   and stops the peer's serve at the end, whatever happens.

## Success criteria
- Predictions 2 and 3 hold with both peers: the backend is built on streams and
  datagrams with a port header.
- Prediction 4 gives the CLI its path, RTT and traffic for an iroh peer.
- Prediction 5 decides whether the backend filters tailnet addresses.
- Prediction 1 and the throughput numbers are recorded for the ADR, not pass/fail.

## Runs
One line per run after its link, what was tried and what it showed; `yajna validate`
rejects a bare link here. Metric runs also land in results.tsv.
- [[RUN-20261211-rqnqxm]] to ghost001 and karkinos, direct and relay only: streams,
  ssh, datagrams all work; direct 10 MB/s to ghost001, 0.1 MB/s to karkinos; relay only
  0.1 MB/s to both; iroh's first "direct" path is the peer's runxi tailnet address
- [[RUN-20261211-sn2b8j]] karkinos again, bytes per path: 9.4 MB/s, all on its runxi
  address (through tailscaled), never its public one; ssh over runxi 12–14 MB/s
- [[RUN-20261211-spma9b]] both, with addr_filter keeping tailnet addresses unpublished:
  runxi paths used first anyway, then the public ones at 8–10 MB/s, twice each
- [[RUN-20261211-rqnqxm]] compute run, not yet described
- [[RUN-20261211-sn2b8j]] compute run, not yet described
- [[RUN-20261211-spma9b]] compute run, not yet described

## Conclusion
Written when status becomes `concluded`; an agent's draft waits for a human to approve it.

Draft (agent:claude, 2026-12-11), positive with one hazard to design for:

- **Streams and datagrams carry a backend (predictions 2, 3).** A bidirectional stream
  with a two-byte port header spliced sshd (banner, a whole ssh session with the probe as
  ProxyCommand) and 64 MiB; 1000-byte datagrams echoed 98–100 of 100. The maximum
  datagram size moves with the path (1414 on a public path, 1162–1192 on a tailnet one),
  so UDP forwards must check it per datagram.
- **Connecting by id alone is quick (prediction 1).** 0.4–0.5 s for a first connection
  through n0's relay and address lookup, 85–107 ms for a second; an IP path within 0.5 s.
- **The CLI gets what it shows for tailnets (prediction 4).** `paths()` gives each path
  (relay or IP, its address, whether selected) with its RTT, and each path's stats give
  its bytes; RTTs agree with the datagram round trips.
- **The hazard is real (prediction 5), and iroh's stable API does not prevent it.** In
  four connections out of five, iroh's first direct path was the peer's tailnet address
  (through tailscaled) for ~3 s, and in one it stayed there for the whole transfer. iroh's
  `addr_filter` only covers what address lookup publishes; the peers' candidates also
  arrive inside the connection. Refusing a path is iroh's `PathSelector`, behind the
  `unstable-custom-transports` feature (no semver promise), or binding the IP transport
  to non-tailnet addresses only.
- **n0's public relay is no fallback for bulk traffic (prediction 6).** Relay only, 64
  MiB took ~540 s (0.1 MB/s) to both peers, while latency through it was fine (82–102 ms).
  A peer that cannot go direct needs a relay of our own.
- Direct throughput, 8–10 MB/s, is close to tailscaled's WireGuard over the same paths
  (12–14 MB/s through ssh) and 4× the 2.5 MB/s through Tailscale's DERP. One run's 0.1 MB/s
  on karkinos's public path did not recur and is not explained.

For phase 7's design ([[PHS-20261211-rneebv]], 7.2): streams with a port header for TCP,
datagrams for UDP, the CLI from `paths()`; decide how tailnet paths are refused, and run a
relay of our own.
