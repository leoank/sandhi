---
id: EXP-20261207-rj0dy0
type: experiment
schema_version: 1
title: Does a HUP to mDNSResponder or a cache flush from the helper make macOS take up and drop an /etc/resolver file within a few seconds?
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
`sandhi-helper` (item 2.8) writes `/etc/resolver/<domain>` when sandhi starts and removes
it when sandhi stops. [[EXP-20261207-msw2gc]] saw a plain file listed by `scutil --dns`
6.5 to 10.4 s after it was written and dropped 0.7 to 13.9 s after removal, one sample
each; the owner's live check of the helper that evening saw neither within 30 s. A HUP to
mDNSResponder once brought a file in 6.4 s later, and a removal followed by nothing once
took 13.9 s. Should the helper nudge macOS after writing and after removing, and with what?

## Hypothesis and predictions
H1: a HUP to mDNSResponder right after the write or the removal makes the change show in
`scutil --dns` within ~3 s every time, where doing nothing takes ~10 s or more. If true:
over repeated cycles, the HUP variant lists and drops the file in a few seconds each, and
the bare variant is slower and more spread. If false: the HUP makes no difference, or the
times vary as much with it as without.

## Plan
1. [[RUN-20261207-rj0d2w]], run by the owner in a terminal (`sudo`): one domain, `sandhi-exp-nudge.ts.net`,
   a plain file (`nameserver 127.0.0.1`, `port 53153`). Three variants after each write and
   each removal: nothing; `killall -HUP mDNSResponder`; `dscacheutil -flushcache` then the
   HUP. Two cycles of each, interleaved (none, hup, flush+hup, none, …), `scutil --dns`
   polled every 100 ms for up to 30 s for each change.

## Success criteria
H1 holds if every HUP change shows within 5 s and the bare ones are slower on average.
Times are recorded either way.

## Runs
One line per run after its link, what was tried and what it showed; `yajna validate`
rejects a bare link here. Metric runs also land in results.tsv.
- [[RUN-20261207-rj0d2w]] rogue: times from 0.3 s to over 30 s in every variant; neither the
  HUP nor the flush bounded them.

## Conclusion
Negative: H1 does not hold. A HUP to mDNSResponder, with or without a cache flush first,
did not make a new or removed file show in `scutil --dns` within a few seconds: 0.9 to
8.8 s to list, 3.5 to 10.9 s to drop. Doing nothing was no better or worse in kind: once
not listed in 30 s, once listed and dropped in 0.3 s ([[RUN-20261207-rj0d2w]]). With
[[EXP-20261207-msw2gc]], over eleven changes, macOS took anything from 0.3 s to over 30 s
to act on a change in `/etc/resolver`, whatever the writer did after it. Two cycles a
variant; what sets the pace was not found.

For sandhi (item 2.8): a resolver file that comes and goes with sandhi leaves the
domain unresolved for up to half a minute or more after each start, and pointed at a dead
port for as long after each stop (where [[EXP-20261128-rn6jge]] saw a lookup stall 30 s).
The helper should not nudge mDNSResponder; whether the file should come and go at all is
for the owner to decide.
