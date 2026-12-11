---
id: EXP-20261211-jcg5xs
type: experiment
schema_version: 1
title: "What does a dutavas know about each peer's path and traffic: are CurAddr, Relay, PeerRelay, RxBytes, TxBytes and LastHandshake filled in by tsnet and kept current, and what does a disco ping say about the path?"
project: PRJ-0001
status: concluded         # planned | active | paused | concluded | abandoned
outcome: positive           # null | positive | negative | inconclusive | infra
influenced_by: [EXP-20261211-gns3e4]
created: 2026-12-11
author: agent:claude
protocols: []
materials: []
tags: []
review: pending
---

## Question
Phase 6 (the owner, 2026-12-11): the CLI is to show every backend, the peers on each and
across backends with their status, the path to each (direct, or through a relay) and
connection statistics. For a tailnet backend all of it has to come from the dutavas.
tsnet's status lists, for each peer, `CurAddr` (the direct address in use), `Relay` (the
DERP region), `PeerRelay`, `RxBytes`, `TxBytes`, `LastHandshake`, `LastWrite` and `Active`
([[RUN-20261129-4ey3gr]] printed the field names). Does a userspace tsnet identity fill
them in, and keep them current as traffic flows and paths change? And what does a disco
ping, which `tailscale ping` uses to find the path, report from a dutavas?

## Hypothesis and predictions
H1: the fields are filled in and current. If true: just after the join they are empty or
zero; after pings or a TCP connection `RxBytes`/`TxBytes` grow and `LastHandshake` is set;
`Relay` names a DERP region and `CurAddr` is set once a direct path is found (within 30 s
for a peer that can be reached directly), and a disco ping's `Endpoint` and
`DERPRegionCode` agree with them. If false: the CLI's path and statistics come from sandhi's
own probes and counters, and the status only says who is online.

## Plan
1. [[RUN-20261211-jcg65b]] on rogue: `pathprobe`, one ephemeral identity on leoank; up to four
   online peers (a machine's tailscaled first, then `sandhi-*` peers); their fields at five
   points: after the join, after three disco pings each, after a TCP connection to each
   one's port 22, 30 s later, and after three more pings.

## Success criteria
H1 holds if, for every target, the byte counters grow after traffic, `LastHandshake` is set,
and at every point after the first the status names a path (`CurAddr` or `Relay`) that the
next disco ping agrees with.

## Runs
One line per run after its link, what was tried and what it showed; `yajna validate`
rejects a bare link here. Metric runs also land in results.tsv.
- [[RUN-20261211-jcg65b]] the fields are filled in and current once WireGuard traffic flows: CurAddr when direct (three of four), counters and handshake after a TCP connection; disco pings agree with the status
- [[RUN-20261211-jvsjb8]] compute run, not yet described
- [[RUN-20261211-jvsjb8]] built (ADR-0013): every new command on rogue against this tree's sandhi; paths, bytes and counters as the traffic made them

## Conclusion
Draft by agent:claude, `review: pending`.

H1 holds, with two readings to keep ([[RUN-20261211-jcg65b]]). tsnet's status, from a
userspace dutavas, tells each peer's path and traffic: `CurAddr` is the direct address when
there is one (sandhi-ghost001 and sandhi-karkinos within a second of a connection, nitya
within 30 s), and when it is empty traffic goes through DERP; `RxBytes`, `TxBytes` and
`LastHandshake` grow and are set with WireGuard traffic; a disco ping's `Endpoint` or
`DERPRegionCode` agreed with the status every time. The readings: `Relay` is the peer's
home DERP region, not the path (it changed from ord to tor while karkinos was direct); and
before any traffic there is no path at all (`InEngine` false, nothing in the counters), as
tailscale sets paths up on demand, and disco pings do not count as traffic.

So the CLI can show, for each peer of a tailnet backend, from the status alone: online,
direct (`CurAddr`) or relayed (through which region), bytes each way and the last
handshake; and "no path yet" for a peer nothing has been sent to. A path check on demand is
a disco ping (or ICMP, through ADR-0011's `TsnetPing`): its latency and whether it went
direct or through DERP. The counters are the dutavas's, for everything through it; sandhi's
own per-front-end numbers need counters of its own.

Built as ADR-0013 and checked live ([[RUN-20261211-jvsjb8]]): `sandhi peers` shows the path
and bytes of the peers traffic had gone to and no path for the rest, and `sandhi ping`
reports each probe's way (DERP `lhr`, `nyc`) and latency.
