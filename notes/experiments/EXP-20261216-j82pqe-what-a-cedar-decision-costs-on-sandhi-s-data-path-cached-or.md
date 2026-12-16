---
id: EXP-20261216-j82pqe
type: experiment
schema_version: 1
title: what a Cedar decision costs on sandhi's data path, cached or not, against a connect, and what cedar-policy adds to a build
project: PRJ-0001
status: concluded         # planned | active | paused | concluded | abandoned
outcome: positive         # null | positive | negative | inconclusive | infra
influenced_by: [EXP-20261216-h8y765]
created: 2026-12-16
author: agent:claude
protocols: []
materials: []
tags: [router, cedar, phase-9]
review: pending
---

## Question
Phase 9 ([[PHS-20261216-gz0d28]]) decides every flow by Cedar policies, in the router, on the
machine: on the data path, where nothing may slow sandhi down (the owner: "keep the router
lean and very performant. This shouldn't become a bottleneck"). saarthi measured Cedar at
its hub's scale (13.5 µs p50 a decision; building entities per call 35 times that;
saarthi's RUN-20261126-fjh6wk). For sandhi:

- **Q1.** One flow's decision against a live entity set and policy set the size of the fleet
  (10 machines, each with identities on 3 to 4 backends, tags, groups, ports) and ten and
  a hundred times that: p50 and p99.
- **Q2.** The same through a decision cache (a map from the request to the answer, dropped
  on any change): p50 and p99 of a hit.
- **Q3.** A policy change at runtime: parsing and validating a set strictly, and whether
  decisions made while sets are being swapped in (an atomic pointer swap) slow down.
- **Q4.** What a flow costs now, to compare: a `sandhi connect` to a peer, direct on the LAN
  and through a relay, from the connect to sshd's first line.
- **Q5.** What cedar-policy 4.15 (saarthi's) adds to a build: crates, clean build time and
  stripped bytes (8.1's method).

## Hypothesis and predictions
H1: Cedar is cheap enough to decide every flow, uncached, at fleet scale; a cache makes it
negligible at any scale; the cost is in the build, not the data path.

1. Fleet scale: p50 under 20 µs, p99 under 50 µs; at 100 times, p50 under 100 µs.
2. A cache hit: under 1 µs.
3. Parsing and validating 50 policies: under 10 ms; decisions during swaps keep their p99.
4. A connect: ~10 ms or more direct, ~100 ms through a relay, so an uncached decision is
   under 0.5 % of the fastest flow's start.
5. cedar-policy: 60 to 120 crates, +3 to 6 MB, the largest piece after the backends.

If 1 fails at fleet scale, decisions are cached from the start; if 5 is far over, the
policy engine is a feature and default deny without it is a fixed table.

## Plan
1. `cedarcost/`: a schema close to the one 9.3 will settle (machines, their identities per
   backend, tags, groups, ports; one action per direction), entities and policies
   generated for N machines; decisions timed over many requests drawn from the set, with
   and without a cache; sets parsed, validated and swapped while another thread decides.
   A feature-gated `size` binary measures what the crate adds, as 8.1 did.
2. The run script: the probe at 10, 100 and 1000 machines; `sandhi connect` to
   `lgspark4.anklab-iroh` (direct on the LAN), `karkinos.anklab-iroh` and
   `sandhi-ghost001.leoank` (relayed from the lab), 10 each, timed to sshd's first line;
   the size builds. On rogue, release builds.

## Success criteria
- Q1 to Q5 answered with numbers; whether decisions need a cache, and whether the policy
  engine belongs in the core or a feature, can be decided from them.
## Runs
One line per run after its link, what was tried and what it showed; `yajna validate`
rejects a bare link here. Metric runs also land in results.tsv.
- [[RUN-20261216-j82tm4]] on rogue: a flow's request built and decided in 18 µs p50 at fleet
  scale, 107 µs at 1000 machines; a cache hit 0.04 µs; swaps every 10 ms leave p50 alone;
  connects take 67 ms direct to 255 ms relayed; cedar-policy +98 crates and +6.1 MB
- [[RUN-20261216-j82tm4]] compute run, not yet described

## Conclusion
Written when status becomes `concluded`; an agent's draft waits for a human to approve it.

Draft (agent:claude, 2026-12-16), positive (H1 held; 1000 machines a little over the
prediction, cedar-policy a little heavier):

- **Uncached is cheap at the fleet's size (1, 4).** At 10 machines a flow's decision takes
  18.3 µs p50 and 23.6 µs p99 with its request built, against 67 ms for the fastest flow's
  start here (a direct `sandhi connect` to sshd): 0.03 %. Two thirds of it is building the
  request (the ids parsed from strings, the context from JSON); the decision alone is
  6.5 µs. At 100 machines 26 µs.
- **The cost grows with the policies, so scale needs a cache or a slice (1, 2).** At 1000
  machines and 208 policies a decision takes 107 µs p50 (95 µs the decision alone); still
  0.2 % of a direct flow, but every policy is tried. A cache hit takes 0.04 µs at any size,
  and a node needs only the policies that can name it, which the hub could hand out alone.
- **Changing the rules does not stall the data path (3).** A set is parsed and validated
  strictly in 0.6 to 3.3 ms, off the data path; swapping one in every 10 ms left p50 as it
  was and p99 within 1 µs at fleet scale (+19 % at 1000 machines).
- **The build pays more than the data path (5).** cedar-policy adds 98 crates, 27 s of a
  clean build and 6.1 MB: more than `dns` or `tun` (43 crates, 0.4 MB), less than either
  backend (iroh 227 crates and 11.2 MB, tailnet 20.3 MB, [[EXP-20261216-dj0xab]]).

For 9.3: decide every flow uncached from the start, with requests built from ids held, not
parsed; add a cache, dropped on every swap, when a node's policy count grows; swap sets
atomically after strict validation; whether the engine is a feature weighs +6.1 MB against
default deny needing it everywhere.
