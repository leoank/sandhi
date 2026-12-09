---
id: EXP-20261208-08hnzq
type: experiment
schema_version: 1
title: With its resolver file loaded, how fast does a lookup fail on rogue when the port answers SERVFAIL, REFUSED, or nothing?
project: PRJ-0001
status: concluded         # planned | active | paused | concluded | abandoned
outcome: positive         # null | positive | negative | inconclusive | infra
influenced_by: []
created: 2026-12-08
author: agent:claude
protocols: []
materials: []
tags: []
review: pending
---

## Question
`sandhi-helper` (ADR-0009, design B) keeps each backend's `/etc/resolver` file in place and,
while no sandhi is connected, answers every query on the DNS port with SERVFAIL, so that a
lookup fails at once rather than stalling 30 s on a port nothing answers
([[EXP-20261128-rn6jge]]). In its live check on 2026-12-07 one such lookup took 7.8 s to
fail, at a time when `scutil --dns` did not yet list the file; whether mDNSResponder was
retrying on SERVFAIL, or the file was not in use yet, was not told. With the file listed,
how long does a lookup take to fail with SERVFAIL, with REFUSED, and with nothing on the
port, and what does the program get?

## Hypothesis and predictions
H1: with the file listed, SERVFAIL fails a lookup in well under a second. If true: each
SERVFAIL lookup returns an error from `getaddrinfo` in < 1 s and the stand-in sees one or
two queries for it. If false: mDNSResponder retries SERVFAIL for seconds (the stand-in sees
many queries), and REFUSED, or another answer, should be tried. Also recorded: whether
REFUSED makes mDNSResponder ask `ts.net`'s resolver instead (an answer other than an error,
or a long wait), and the time with nothing on the port.

## Plan
1. [[RUN-20261208-08hn90]], run by the owner in a terminal (`sudo` for the file): a domain of
   its own, `sandhi-exp-ff.ts.net`, a plain resolver file to `127.0.0.1:53153`, waited for
   until `scutil --dns` lists it (up to 3 minutes). A Python stand-in on the port answers
   SERVFAIL, then REFUSED (the helper's reply, with the rcode changed), logging each query;
   then nothing listens. Four lookups of fresh names a mode (so no answer is cached), each
   `getaddrinfo` in a child process killed after 45 s, timed.

## Success criteria
H1 holds if all four SERVFAIL lookups fail in under 1 s.

## Runs
One line per run after its link, what was tried and what it showed; `yajna validate`
rejects a bare link here. Metric runs also land in results.tsv.
- [[RUN-20261208-08hn90]] aborted: the file was not listed in 180 s, so nothing was measured
- [[RUN-20261208-bvgbj4]] aborted: not listed in 900 s through 15 HUPs to mDNSResponder, while the other 68 files were listed; nothing measured
- [[RUN-20261209-r5j3kq]] with a HUP right after the write, listed in 0.15 s: SERVFAIL and REFUSED each failed a lookup in 0.04 to 0.06 s with one query, nothing on the port in 30.06 s

## Conclusion
Draft by agent:claude, `review: pending`.

H1 holds: with the file listed, SERVFAIL failed every lookup in 0.05 to 0.06 s, after one
query, four times of four; the program got `EAI_NONAME`, as for a name that does not
exist. REFUSED was the same, 0.04 to 0.06 s, and was not passed on to `ts.net`'s resolver.
With nothing on the port a lookup took 30 s, as in [[EXP-20261128-rn6jge]]. So the
helper's stand-in does what it was for, and SERVFAIL stays: it says what is true (the
server cannot answer now) and fails as fast as REFUSED. The 7.8 s seen at the helper's
live check came before macOS had listed the file. The first two runs measured nothing:
the file was not listed until a HUP right after the write, on a fresh boot
([[EXP-20261209-psg601]]).
