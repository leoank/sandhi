---
id: EXP-20261207-msw2gc
type: experiment
schema_version: 1
title: "What makes macOS load an /etc/resolver file at once: does a comment line stop it, and is a dscacheutil -flushcache needed?"
project: PRJ-0001
status: concluded         # planned | active | paused | concluded | abandoned
outcome: positive         # null | positive | negative | inconclusive | infra
influenced_by: []
created: 2026-12-07
author: agent:claude
protocols: []
materials: []
tags: []
review: pending
---

## Question
`sandhi-helper` (item 2.8, ADR-0009) writes `/etc/resolver/<domain>` when it hands sandhi
its `utun`. In its first live check on rogue (2026-12-07) the file it wrote,

```
# written by sandhi-helper; removed when sandhi stops
nameserver 127.0.0.1
port 53153
```

was not listed by `scutil --dns` within 15 s, and the domain's names did not resolve. In
[[RUN-20261129-2mzjmx]] a file with the same two settings and no comment line was listed
within 2 s, but that run also ran `dscacheutil -flushcache` right after writing it. Which
of the two made the difference, and how quickly does a removed file stop being used?

## Hypothesis and predictions
H1: the comment line makes macOS ignore the file. If true: a file with the comment is not
listed in 15 s with or without a cache flush, and the same file without it is listed in a
few seconds without one. If false: the comment makes no difference and the flush does.
Also recorded: whether a `;` comment is taken, whether a HUP to mDNSResponder brings in a
file that was not listed, and how long a removed file stays listed.

## Plan
1. A root script ([[RUN-20261207-mt0skt]]), run by the owner in a terminal: for each variant, one
   domain of its own under `ts.net` (as sandhi's are, beside neusis's `ts.net`), the file
   written as root, `scutil --dns` polled every 100 ms for 15 s, then the file removed and
   polled until it is gone. Variants, in order: A `#` comment, no flush; B no comment, no
   flush; E `;` comment, no flush; C `#` comment, then a flush; D no comment, then a flush.
   If A was not listed, A again with a HUP to mDNSResponder after 15 s.
2. Each variant's resolver entry as `scutil --dns` shows it, when listed.

## Success criteria
H1 holds if A and C are not listed and B is; it fails if A or C are listed. A run in
which nothing is listed is inconclusive for H1.

## Runs
One line per run after its link, what was tried and what it showed; `yajna validate`
rejects a bare link here. Metric runs also land in results.tsv.
- [[RUN-20261207-mt0skt]] rogue: no file with a comment line was listed within 15 s, with or
  without a flush; both plain files were (10.4 s, and 6.5 s after a flush); a HUP brought a
  commented file in.

## Conclusion
Positive in practice, though not as H1 put it. A comment line kept each file from being
picked up: none of the three with one (`#`, `;`, `#` with a cache flush) was listed within
15 s, while both plain files were, in 10.4 s alone and 6.5 s after a flush
([[RUN-20261207-mt0skt]]). But a commented file is not invalid: a HUP to mDNSResponder
brought one in 6.4 s later. What notices a new file passes over one that starts with a
comment; why was not looked into. One sample per variant, and loading took 6 to 10 s
here against 1.8 s in [[RUN-20261129-2mzjmx]], with ~70 more files in `/etc/resolver`
since; a removed file stayed listed 0.7 to 13.9 s.

For sandhi (item 2.8): `sandhi-helper` writes plain files, `nameserver 127.0.0.1` and
`port <port>` and nothing else, and knows its own by that exact form instead of a mark;
neusis's `ts.net` symlink and the system tailscaled's files point elsewhere. Names under
a backend's domain may take several seconds to resolve after sandhi starts, and lookups
may stall for a while after it stops; whether a HUP or a flush from the helper shortens
either is not yet measured.
