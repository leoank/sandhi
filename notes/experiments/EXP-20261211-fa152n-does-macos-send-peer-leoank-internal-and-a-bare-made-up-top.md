---
id: EXP-20261211-fa152n
type: experiment
schema_version: 1
title: Does macOS send <peer>.leoank.internal, and a bare made-up top-level domain, to 127.0.0.1 and a port through an /etc/resolver file, for getaddrinfo, dscacheutil, ssh, curl and mosh alike?
project: PRJ-0001
status: concluded         # planned | active | paused | concluded | abandoned
outcome: positive           # null | positive | negative | inconclusive | infra
influenced_by: []
created: 2026-12-11
author: agent:claude
protocols: []
materials: []
tags: []
review: pending
---

## Question
sandhi answers only `<peer>.<tailnet>.ts.net` today (ADR-0003). Those names clash with the
system tailscaled's MagicDNS as soon as tailscaled is on the same tailnet, and they are long.
ADR-0003 allows short aliases on top; the router already knows `<peer>.<backend>` as one,
but DNS refuses it and the OS is not told about it. The proposal (2026-12-11) is a name of
our own under `.internal`, which ICANN reserved for private use in 2024:
`<peer>.leoank.internal`, routed to sandhi on every machine beside the tailnet's names. Does
macOS route such a domain, and a bare made-up top-level domain (`leoank`) for comparison, to
`127.0.0.1` and a port through an `/etc/resolver` file written with a HUP, as it does a
`ts.net` domain ([[EXP-20261209-psg601]]), and do the programs used every day (getaddrinfo,
dscacheutil, ssh, curl, and mosh the way neusis's alias runs it) all get the answer?

Already seen: rogue has `/etc/resolver/lmb.internal`, written by tailscaled for a split-DNS
domain, so a `.internal` domain to a resolver on port 53 is in use here.

## Hypothesis and predictions
H1: a `.internal` domain is routed like any other. If true: `leoank.internal`'s file is
listed by `scutil --dns` in under a second after the write and HUP, and every tool, on a
fresh name, gets the stand-in's address (192.0.2.9) in under a second (ssh, curl and mosh
then try that address). If false: some tool gets no address or another one (a search
engine's, a "not found" from the global DNS), and that tool's path is looked at before
sandhi answers `.internal`.

H2 (recorded, not needed): a bare made-up top-level domain behaves the same. If it does,
`.internal` is still the choice, for not colliding with a real top-level domain later; if
it does not, `.leoank` is ruled out on macOS.

Not covered: browsers (they may treat a name with an unknown top-level domain as a search,
which a reserved `.internal` should avoid, but this run does not drive a browser), and
Linux, where resolved routes by domain whatever it is ([[EXP-20261209-t1k2k8]]); the live
check after the change covers ghost001.

## Plan
1. [[RUN-20261211-fb9hqg]], run by the owner on rogue in a terminal (`sudo` for the files):
   a stand-in DNS on `127.0.0.1:53153` answering every A query with 192.0.2.9 (TEST-NET-1,
   routed nowhere, so nothing is reached). For `leoank.internal`, then `leoank`: a lookup
   before the file, the file written with a HUP and waited for in `scutil --dns`, each of
   getaddrinfo, `dscacheutil -q host`, `ssh -v -F /dev/null`, `/usr/bin/curl -v` and
   `mosh --experimental-remote-ip=local` on a fresh name, then the file removed.

## Success criteria
H1 holds if `leoank.internal` is listed in under a second and all five tools get 192.0.2.9.

## Runs
One line per run after its link, what was tried and what it showed; `yajna validate`
rejects a bare link here. Metric runs also land in results.tsv.
- [[RUN-20261211-fb9hqg]] leoank.internal listed in 0.20 s, leoank in 0.05 s; all five tools got the stand-in's address for both
- [[RUN-20261211-hdvw4g]] compute run, not yet described
- [[RUN-20261211-hdvw4g]] built (ADR-0012): this tree's sandhi on rogue answered `sandhi-ghost001.leoank.internal` with its tailnet name's address; connect, ping and ssh reached it

## Conclusion
Draft by agent:claude, `review: pending`.

H1 holds ([[RUN-20261211-fb9hqg]]): macOS routes `leoank.internal` to `127.0.0.1:53153`
through an `/etc/resolver` file like a `ts.net` domain. The file was listed 0.20 s after
the write and HUP, and getaddrinfo, `dscacheutil`, ssh, curl and mosh (with
`--experimental-remote-ip=local`) each got the stand-in's address on a fresh name, the
lookup itself taking 0.03 s. H2 also holds: a bare `leoank` behaved the same (0.05 s). So
nothing on macOS chooses between them; `.internal` stays the choice because it is reserved
for private use and cannot later become a real top-level domain. Phase 4's 4.2 can go on:
sandhi answers `<peer>.leoank.internal` and the helper writes its file like any other
domain. Not shown: browsers, and Linux, where resolved routes by domain whatever it is
([[EXP-20261209-t1k2k8]]); the live check after 4.2 covers ghost001.

Built as ADR-0012 and checked live on rogue ([[RUN-20261211-hdvw4g]]), with DNS asked on
sandhi's port until neusis routes the zone: `<peer>.leoank.internal` gets the address of the
peer's tailnet name, and `connect`, ping and ssh reach the peer by it.
