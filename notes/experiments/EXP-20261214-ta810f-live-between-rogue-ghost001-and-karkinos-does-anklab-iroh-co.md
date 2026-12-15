---
id: EXP-20261214-ta810f
type: experiment
schema_version: 1
title: "Live, between rogue, ghost001 and karkinos: does anklab-iroh connect each pair through our relay, go direct and never through a tailnet, carry ssh by name and the TUN's names, and how fast against leoank"
project: PRJ-0001
status: concluded         # planned | active | paused | concluded | abandoned
outcome: positive         # null | positive | negative | inconclusive | infra
influenced_by: [EXP-20261211-rnzq5h, EXP-20261211-t6xd7g]
created: 2026-12-14
author: agent:claude
protocols: []
materials: []
tags: [iroh, live]
review: pending
---

## Question
Phase 7's 7.7 ([[PHS-20261211-rneebv]], ADR-0014): with anklab-iroh deployed (sandhi `3c00c27`,
neusis `f7b558f`) on rogue (a Mac at home, behind its ISP's NAT), ghost001 (OCI, public
address, where our relay `sandhi-iroh.leoank.me` runs) and karkinos (the lab, campus NAT),
does each pair connect through the relay and then go direct, never on a tailnet path; do ssh
by `<peer>.anklab-iroh` and the TUN's `<peer>.anklab-iroh.internal` work; and how does bulk
throughput compare with the same pair over leoank?

## Hypothesis and predictions
H1: the backend works live as on loopback and in the probes. Predictions: every member is
homed on our relay; `sandhi ping` answers within a few probes and ends on a direct path whose
address is outside 100.64/10, fd7a:115c:a1e0::/48 and 198.19/16; ssh by name runs a command on
each peer; on rogue `<peer>.anklab-iroh.internal` resolves to 198.19/16 and carries ssh; 64 MiB
over ssh is within a factor of two of leoank's for the same pair (the probes gave 8–10 MB/s
direct against tailscale's 12–14). If H1 is false: a member never homes, pings never answer
or stay relayed, or a path is a tailnet address.

## Plan
1. One run from rogue ([[RUN-20261214-tabwrc]]): the backend's state on each machine; `sandhi ping`
   to ghost001 and karkinos from rogue and from ghost001 to karkinos; `sandhi peers` for path
   and traffic; ssh by `.anklab-iroh` (a command, then 64 MiB timed) and the same 64 MiB over
   `.leoank`; on rogue the TUN name by DNS, ICMP and ssh. Public addresses are redacted in
   the log (`<public-ip>`), as the owner asked for ghost001's.
2. Not here: UDP through iroh live (mosh), and the relay's bulk speed (the relay serves only
   the roster, so a probe cannot force it); later runs if wanted.

## Success criteria
Positive: all of the predictions, for both of rogue's peers and ghost001–karkinos.
Negative: any member not homed after the resolver caches clear, any pair that never
answers, or any data path on a tailnet or TUN address. Throughput below half of leoank's is
recorded as a finding, not a failure.

## Runs
One line per run after its link, what was tried and what it showed; `yajna validate`
rejects a bare link here. Metric runs also land in results.tsv.
- [[RUN-20261214-tabwrc]] from rogue: all three homed on our relay, every pair direct (relay first on first contact), ssh by name and by the TUN, 64 MiB at 9.2 and 6.9 MB/s against leoank's 3.6 (DERP) and 2.1 (direct)

## Conclusion
Positive (draft, [[RUN-20261214-tabwrc]]). anklab-iroh works live as designed (ADR-0014):
rogue, ghost001 and karkinos are homed on our relay at `sandhi-iroh.leoank.me`, each pair's
first packets go through it and the next are direct, on public addresses only, with no
lookup service and no tailnet path. ssh by `<peer>.anklab-iroh` and the TUN's
`<peer>.anklab-iroh.internal` both carry a session. Bulk over ssh was 9.2 MB/s to ghost001
and 6.9 to karkinos, 3.3× leoank to karkinos on a direct tailnet path, and 2.6× leoank to
ghost001, which was relayed through DERP at the time.

For the project: phase 7's backend is done for these three; adding a machine is a key, a
roster line and the host flag. Two things to know: a member whose resolver cannot resolve the
relay's name cannot home until it can (rogue's ISP resolver held a negative answer for
~30 min after the record was made), and rogue's hand-written ssh config does not include
sandhi's, so `ssh <peer>.anklab-iroh` (like `.leoank`) needs its Include there. Not tested:
UDP (mosh) over iroh live, and our relay's bulk speed.
