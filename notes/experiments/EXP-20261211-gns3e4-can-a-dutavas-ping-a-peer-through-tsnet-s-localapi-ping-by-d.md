---
id: EXP-20261211-gns3e4
type: experiment
schema_version: 1
title: Can a dutavas ping a peer through tsnet's LocalAPI ping, by disco, TSMP and ICMP, and how fast does an online peer answer and an offline one fail?
project: PRJ-0001
status: concluded         # planned | active | paused | concluded | abandoned
outcome: positive           # null | positive | negative | inconclusive | infra
influenced_by: [EXP-20261129-32esk5]
created: 2026-12-11
author: agent:claude
protocols: []
materials: []
tags: []
review: pending
---

## Question
Phase 3's 3.4: `ping <peer>.tail73031.ts.net` through sandhi. `ping` sends ICMP echo to the
peer's 198.19 address, which arrives on sandhi's TUN; tsnet can dial only TCP and UDP, so
sandhi cannot pass the echo on as it is. It could answer it itself: either from the peer
list (`Online`, which says only what the control plane thinks, with no time worth
showing), or after a real probe. tsnet's LocalAPI has one, `POST /localapi/v0/ping` with
`type` disco (tailscale's path probe, answered by the peer's magicsock), TSMP (answered by
the peer's tailscale in its WireGuard stack) or ICMP (a real echo through the tunnel,
answered by the peer's OS, or by a tsnet peer's netstack). sandhi reaches the LocalAPI
through `tailscale_loopback`, which [[EXP-20261129-32esk5]] used for the watch. Does a
dutavas's LocalAPI ping work for each type, to a machine's tailscaled and to a tsnet peer,
with what latency, and how long does it take to fail for an offline peer?

## Hypothesis and predictions
H1: from a dutavas, all three types answer for an online peer, with latencies close to
each other (a few ms direct, tens through DERP), the first one slower while the path is
set up; for an offline peer each fails or times out. If true: sandhi answers an echo on the
TUN after a LocalAPI ping of the type that works (TSMP or ICMP preferred, as they cross the
tunnel), with the real round trip as the delay. If false for some type: that type is not
used. If none works, the fallback is an answer from `Online`, or a `sandhi ping` command.

Recorded too: whether the LocalAPI returns for an offline peer on its own (and after how
long) or only when the request is cut off at 10 s, which sets how long sandhi waits.

## Plan
1. [[RUN-20261211-gns3km]] on rogue: `pingprobe`, one ephemeral identity on leoank, picks an
   online peer running tailscaled, an online `sandhi-*` (tsnet) peer and an offline peer
   from its peer list, and pings each five times by each type through its LocalAPI, 10 s
   allowed each; wall time, `LatencySeconds`, `Err` and the path for each.

## Success criteria
H1 holds if at least one of TSMP and ICMP answers 5 of 5 for both online peers, and the
offline peer's pings end, with an error or the 10 s cut-off, every time.

## Runs
One line per run after its link, what was tried and what it showed; `yajna validate`
rejects a bare link here. Metric runs also land in results.tsv.
- [[RUN-20261211-gns3km]] every ping to an online peer answered (tailscaled and tsnet, all three types, 82 to 96 ms through DERP); an offline peer's never returned before the 10 s cut
- [[RUN-20261211-gz1f6a]] compute run, not yet described

- [[RUN-20261211-gz1f6a]] built (ADR-0011): `ping` by name from rogue through sandhi's TUN got 5/5 from nitya and sandhi-ghost001 (about 140 ms), 0/3 from offline nitya-1, ssh unaffected

## Conclusion
Draft by agent:claude, `review: pending`.

H1 holds ([[RUN-20261211-gns3km]]): a dutavas's LocalAPI ping answered 5 of 5 by disco, TSMP
and ICMP, both to a machine's tailscaled (nitya, 82 ms by ICMP) and to a tsnet peer
(sandhi-ghost001, 89 ms; its netstack answers ICMP itself), each the real round trip
through the tunnel (all through DERP for the fresh identity). The first ping of a type was
slower (up to 280 ms). For an offline peer the call never returned on its own: all 15
were cut at 10 s, so sandhi has to bound the wait itself.

So 3.4 can answer an echo request arriving on the TUN for a peer's address with a real
probe: ping the peer by ICMP (what `ping` means, and answered by tsnet peers too), and
inject the echo reply when it returns, the delay being the real one; send nothing if it
has not returned within a bound. Reaching the ping does not need the LocalAPI's TCP
listener that `tailscale_loopback` opens (which the owner passed over in
[[EXP-20261129-32esk5]]): tsnet calls the same code in process, which sandhi's libtailscale
patch can expose as a C function, as it already does for UDP.

Built as ADR-0011 and checked live ([[RUN-20261211-gz1f6a]]): `ping` by name from rogue
through sandhi's TUN got 5 of 5 replies from nitya and from sandhi-ghost001 at about 140 ms,
none from offline nitya-1, and ssh through the TUN still worked.
