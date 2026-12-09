---
id: EXP-20261209-psg601
type: experiment
schema_version: 1
title: Does a DNS entry in configd's dynamic store route a domain to 127.0.0.1 and a port within seconds, where an /etc/resolver file with a HUP does not?
project: PRJ-0001
status: concluded         # planned | active | paused | concluded | abandoned
outcome: positive         # null | positive | negative | inconclusive | infra
influenced_by: [EXP-20261208-08hnzq, EXP-20261207-rj0dy0, EXP-20261207-msw2gc]
created: 2026-12-09
author: agent:claude
protocols: []
materials: []
tags: []
---

## Question
`sandhi-helper` (ADR-0009, design B) routes each backend's domain to sandhi's DNS port with
a file in `/etc/resolver`. macOS takes from 0.3 s to over 30 s to list such a file, even
with a HUP to mDNSResponder ([[EXP-20261207-rj0dy0]]), and on 2026-12-08 it did not list
one in 900 s through 15 HUPs while every other file there was listed
([[EXP-20261208-08hnzq]]). The doze project reports a HUP lists a new file at once on
macOS 27 (doze-rs PR #185). The system Tailscale writes its default resolver not as a
file but as a DNS entry in configd's dynamic store, `State:/Network/Service/<id>/DNS`,
under a made-up service id (`net/dns/manager_darwin.go`), and VPN apps route single
domains the same way, with `SupplementalMatchDomains`. Does such an entry, with
`ServerAddresses 127.0.0.1`, `ServerPort 53153` and one domain, route that domain's lookups
to the port within seconds of being set, and stop within seconds of being removed? And
does a file with a HUP do as much, on rogue, today?

## Hypothesis and predictions
H1: a store entry takes effect in under 2 s each time, both ways. If true: `scutil --dns`
lists the domain (with port 53153) within 2 s of the `set`, a lookup of a fresh name under
it gets the stand-in's answer, and the domain is gone within 2 s of the `remove`. If false:
the entry is listed late or never, the port is not honoured (the lookup goes to port 53),
or it lingers after removal, and design B keeps its files and lives with the delay.
H2 (doze's claim): a file followed by a HUP is listed in under 2 s each time. Our earlier
runs predict it is not.

## Plan
1. [[RUN-20261209-psgsrk]], run by the owner in a terminal (`sudo` for the store and the
   files). A Python stand-in on `127.0.0.1:53153` answers every A query with `198.19.0.9`
   and logs each query. Three rounds, each of the two ways in turn on a domain of its own
   (`sandhi-exp-s<n>-<rand>.ts.net` for the store, `sandhi-exp-f<n>-<rand>.ts.net` for the
   file), so nothing is cached from an earlier round:
   - set it (the store entry through `scutil`, or the file then `killall -HUP
     mDNSResponder`), and time until `scutil --dns` lists the domain (up to 60 s), keeping
     its `scutil --dns` block;
   - look up a fresh name under it with `getaddrinfo` (killed after 20 s): the time, and
     the answer;
   - remove it (the entry, or the file then a HUP), and time until it is no longer listed
     (up to 60 s).
   Everything set is removed on exit.

## Success criteria
H1 holds if, in all three store rounds, the domain is listed and dropped within 2 s and the
lookup gets `198.19.0.9` (so the port was honoured). H2 holds if all three file rounds are
listed within 2 s.

## Runs
One line per run after its link, what was tried and what it showed; `yajna validate`
rejects a bare link here. Metric runs also land in results.tsv.
- [[RUN-20261209-psgsrk]] three rounds each, 21 h after a reboot: store entries listed in 0.19 to 0.21 s and dropped in 0.19 to 0.22 s, files with a HUP listed in 0.07 to 0.22 s and dropped in 0.07 to 0.10 s; every lookup reached port 53153

## Conclusion
Draft by agent:claude, `review: pending`.

H1 holds: a store entry routed its domain to `127.0.0.1:53153` and was listed within
0.21 s, and gone within 0.22 s of its removal, three times out of three. But H2 held too:
a file followed at once by a HUP was as quick. So the run does not show the store entry to
be the faster way; it shows both are quick on this boot. The confound is the reboot: every
slow result before ([[EXP-20261207-msw2gc]], [[EXP-20261207-rj0dy0]],
[[EXP-20261208-08hnzq]], up to never in 900 s) came from configd and mDNSResponder that had
been running since 2026-08-16; this run came 21 h after a reboot. Whether the slowness was
that long-running state, and whether a store entry would have been quick in it, is not
known and cannot be brought back at will.

What it does settle: `ServerPort` works in a store entry, so the helper could route with
one; a file followed at once by a HUP is the cheapest change to the current design; and,
on a fresh boot, the delays that shaped design B (static files and a stand-in) did not
appear.
