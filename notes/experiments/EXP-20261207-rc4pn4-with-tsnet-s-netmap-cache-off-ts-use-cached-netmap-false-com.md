---
id: EXP-20261207-rc4pn4
type: experiment
schema_version: 1
title: With tsnet's netmap cache off (TS_USE_CACHED_NETMAP=false compiled into libtailscale), does every start from saved state get its peers within seconds?
project: PRJ-0001
status: concluded         # planned | active | paused | concluded | abandoned
outcome: negative         # null | positive | negative | inconclusive | infra
influenced_by: []
created: 2026-12-07
author: agent:claude
protocols: []
materials: []
tags: []
review: pending
---

## Question
In [[EXP-20261207-k2fgfy]] two of three restarts from saved state loaded tsnet's on-disk
netmap cache, which held no peers; one got the live netmap 1.2 s later, the other had none
after 20 s. nitya found the same on 2026-12-07 (nitya's log): starts that load the cache
wait on a map poll control never answers, and some hang in `tsnet.Up`; with
`TS_USE_CACHED_NETMAP=false`, 20 of 20 of its starts joined within 8 s. On the same day
sandhi's own live check of the darwin helper saw a fresh join take 62 s and a restart
still joining after 60 s. sandhi's flake now compiles nitya's `init` into libtailscale
(`nix/libtailscale-no-netmap-cache.go`). Does every start from saved state then get its
peers within seconds?

## Hypothesis and predictions
H1: with the cache off, no start loads it and every start gets the live netmap, and with
it its peers, within a few seconds. If true: the restart probe of [[EXP-20261207-k2fgfy]],
linked against the patched library, shows on each of eight restarts `Self.Online` and the
peers within ~3 s of the start, `tailscale_up` returning after them, and tsnet's log
without `loaded netmap from disk cache`. If false: a restart loads the cache, or waits
over 10 s for the peers, or does not return from `tailscale_up`.

## Plan
1. [[RUN-20261207-rc4qr1]], then [[RUN-20261207-rfds8k]]: `netmapprobe` from [[EXP-20261207-k2fgfy]] (unchanged), built in
   the dev shell against the patched libtailscale; one ephemeral identity on leoank, a
   fresh join and then eight restarts from its state, one process each, exiting without
   closing; 20 s of polling a round. tsnet's log grepped for the cache.

## Success criteria
H1 holds if all eight restarts list their peers within 10 s and none loads the cache.

## Runs
One line per run after its link, what was tried and what it showed; `yajna validate`
rejects a bare link here. Metric runs also land in results.tsv.
- [[RUN-20261207-rc4qr1]] aborted, infra: no round joined, the fresh join included; one fresh
  join against each library minutes later came up in 1.7 s, so not the patch.
- [[RUN-20261207-rfds8k]] the cache never loaded; 6 of 8 restarts had their peers in 1.3 to
  2.1 s, 2 stayed in `NoState` for their 20 s.
- [[RUN-20261207-rfds8k]] compute run, not yet described

## Conclusion
Negative for H1 as put: not every restart came up. With the cache off no start loaded it,
and six of eight restarts went like a fresh join, the peers at 1.3 to 2.1 s
([[RUN-20261207-rfds8k]]), with none of the empty cached map of [[EXP-20261207-k2fgfy]]. But
two restarts, back to back, never left `NoState` in 20 s: stuck before tsnet reached any
login state, which the knob does not touch; nitya saw starts hang in `tsnet.Up` (its
serve-config reset) and took the knob to have ended that, on 20 starts. Why these two
hung was not found. A first run that evening ([[RUN-20261207-rc4qr1]]) joined nothing, the
fresh join included, though the same probe joined in 1.7 s minutes later on either
library: leoank's joins stalled for a while, outside sandhi.

For sandhi: keep the knob, since it closes the empty-cache path at no cost seen (a start
takes ~1.5 s to its peers instead of returning in 0.2 s with none). It does not make a
start reliable: a start that hangs leaves the backend joining until `JOIN_LIMIT` (600 s),
and only a new process recovers, so sandhi needs a watchdog for a join that makes no
progress. That is a decision for the owner, not taken here.
