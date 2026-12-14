---
id: EXP-20261211-t6xd7g
type: experiment
schema_version: 1
title: with one fixed relay and no address lookup, and a path selector that refuses tailnet and sandhi-TUN addresses, does iroh still go direct, and never through a tailnet
project: PRJ-0001
status: concluded         # planned | active | paused | concluded | abandoned
outcome: positive         # null | positive | negative | inconclusive | infra
influenced_by: [EXP-20261211-rnzq5h]
created: 2026-12-11
author: agent:claude
protocols: []
materials: []
tags: [iroh, phase-7]
review: pending
---

## Question
The owner's choices for phase 7's iroh backend (2026-12-11, [[AGS-20261211-rned8h]]): a
path selector refuses tailnet paths, the relay is ours, keys are agenix secrets and peers
are found through their relay with no address lookup. [[EXP-20261211-rnzq5h]] ran with
n0's lookup and iroh's own selector. Two assumptions are new:

- With address lookup off and each endpoint homed on one relay that both know (the
  roster gives a peer's id and the backend's relay), iroh still finds a direct path by
  exchanging candidates through the relay.
- A `PathSelector` (iroh's `unstable-custom-transports` feature) that never selects an IP
  path to 100.64/10, `fd7a:115c:a1e0::/48` or 198.19/16 keeps the data off those paths from
  the first byte, with nothing else lost.

## Hypothesis and predictions
H1: both hold.

1. Connected in under 1 s through the one relay, with no lookup at all.
2. A direct (public) IP path is selected within ~3 s, as before.
3. No tailnet path is ever selected: the paths printed every 250 ms and during the
   transfer never mark one, and the bytes on any tailnet path are only probes (under
   100 KB), against 70+ MB on the public path.
4. Throughput direct is as before, 8–10 MB/s.
5. Without the selector, in the same setup, a tailnet path is selected first, as before
   (the control).

If 1 or 2 fails, peers need address lookup (ours or n0's) after all; if 3 fails, the
selector is not enough and binding sockets away from tailnet interfaces is next.

## Plan
1. `irohprobe` grows `--no-lookup` (no address lookup; `serve` prints its home relay,
   `probe` dials the id with that relay URL only), `--relay <url>` (a relay map of one;
   n0's use1 relay stands in for ours, which does not exist yet) and `--selector` (the
   path selector above, otherwise iroh's lowest-RTT choice with IPv6 bias dropped).
2. The RUN script: to karkinos and ghost001, serve and probe with all three, twice each;
   then once with `--no-lookup --relay` only, as the control.

## Success criteria
- Predictions 1–3 hold to both peers: the backend is built with no lookup, one relay and
  the selector.
- Prediction 5 shows the selector is what kept the tailnet out.

## Runs
One line per run after its link, what was tried and what it showed; `yajna validate`
rejects a bare link here. Metric runs also land in results.tsv.
- [[RUN-20261211-t6xex7]] karkinos and ghost001, no lookup and one relay: connected in
  0.37–0.40 s, public paths by ~3 s, 8.8–10.4 MB/s; with the selector the runxi paths were
  never selected, without it they were from 0.5 s
- [[RUN-20261211-t6xex7]] compute run, not yet described

## Conclusion
Written when status becomes `concluded`; an agent's draft waits for a human to approve it.

Draft (agent:claude, 2026-12-11), positive:

- **No address lookup is enough (predictions 1, 2).** Knowing a peer's id and the one relay
  both are homed on, iroh connected in 0.37–0.40 s and found the public path by ~3 s, as
  with n0's lookup: the candidates travel through the relay. The roster needs no addresses.
- **The selector keeps tailnet paths from carrying data (predictions 3, 5).** With it, the
  runxi paths opened (iroh tries every candidate) and were never selected; the relay
  carried the first ~3 s until the public path was up. Without it, in the same setup, the
  runxi path was selected from 0.5 s. The cost is those first seconds through the relay,
  which our own relay makes cheap.
- **Nothing else lost (prediction 4).** 8.8–10.4 MB/s, datagrams 100/100, second
  connections 83–106 ms on the public path.

For the backend: build with `unstable-custom-transports` and iroh pinned to `=1.7.0`,
`clear_address_lookup`, a relay map of one (ours), and this selector; the roster is ids.
