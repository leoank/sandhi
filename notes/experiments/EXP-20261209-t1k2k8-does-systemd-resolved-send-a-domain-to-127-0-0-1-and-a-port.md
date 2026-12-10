---
id: EXP-20261209-t1k2k8
type: experiment
schema_version: 1
title: Does systemd-resolved send a domain to 127.0.0.1 and a port through sandhi0's link DNS, with and without a process holding the TUN?
project: PRJ-0001
status: concluded         # planned | active | paused | concluded | abandoned
outcome: positive         # null | positive | negative | inconclusive | infra
influenced_by: [EXP-20261128-rn6jge, EXP-20261208-08hnzq]
created: 2026-12-09
author: agent:claude
protocols: []
materials: []
tags: []
review: pending
---

## Question
Item 2.9 has neusis make `sandhi0` on Linux with systemd-networkd and route each backend's
domain to sandhi's DNS through resolved: the link's DNS server `127.0.0.1:<port>` and its
domains as routing domains (`~<domain>`), as `docs/routing.md` sketches. Whether resolved
does that has not been tried. Its per-link settings may count only while the link is
"relevant", and a TUN with no process holding it has no carrier; sandhi holds it only while
it runs. So: on ghost001 (systemd 260, networkd and resolved, the system tailscaled on
`tailscale0` with `tail27b080.ts.net`), with a TUN link whose DNS is `127.0.0.1:53153` and
whose domain is `~sandhi-exp-rd.ts.net`, where does a lookup under it go, and how fast does
it fail, with and without a process holding the TUN, and with and without anything on the
port? On darwin the answer needed a stand-in on the port ([[EXP-20261208-08hnzq]]).

## Hypothesis and predictions
H1: while the TUN is held, resolved sends the domain's lookups to `127.0.0.1:53153`. If
true: each lookup gets the stand-in's `198.19.0.9`. If false: the lookup fails or goes
elsewhere, and networkd's settings are not the way.
Recorded too, with no prediction made: what happens with no one holding the TUN (no
carrier): the lookups reach the port anyway, go to the global DNS (OCI's `169.254.169.254`,
which says NXDOMAIN at once), or fail; and how long a lookup takes with nothing on the port.
Those decide whether Linux needs a stand-in like darwin's.

## Plan
1. [[RUN-20261209-t1k2hs]], run by the owner from rogue over `ssh -t` (`sudo` on ghost001):
   a TUN of its own, `sandhiexp0`, owned by ank, with `198.19.0.1/32`, up; resolved's link
   settings by `resolvectl` (DNS `127.0.0.1:53153`, domain `~sandhi-exp-rd.ts.net`, LLMNR,
   mDNS and default route off), which is what networkd would give it. Four modes in turn:
   no holder with the stand-in on the port; a holder (a Python process with the TUN open)
   with the stand-in; a holder with nothing on the port; no holder with nothing. In each,
   the link's state and resolved's view of it, then three lookups of fresh names through
   `getaddrinfo` (glibc, nss-resolve), each killed after 40 s, timed. The device is deleted
   at the end.

## Success criteria
H1 holds if all three lookups with a holder and the stand-in get `198.19.0.9`.

## Runs
One line per run after its link, what was tried and what it showed; `yajna validate`
rejects a bare link here. Metric runs also land in results.tsv.
- [[RUN-20261209-t1k2hs]] four modes on ghost001: held, the domain went to the port in 0.01 s; unheld (no carrier, no DNS scope), lookups failed in 0.06 s without reaching it; held with nothing on the port, they failed in 0.01 s

## Conclusion
Draft by agent:claude, `review: pending`.

H1 holds: while a process held the TUN, resolved sent the link's routing domain to
`127.0.0.1:53153`, and each lookup got the stand-in's answer in 0.01 s. A TUN link's DNS
server and `~domain`, as networkd would set them for `sandhi0`, are the way on Linux.

Without a holder the link has no carrier and resolved gives it no DNS scope: the domain is
not sent to the port, and lookups failed in 0.06 s. With a holder and nothing on the port
they failed in 0.01 s (the kernel refuses a UDP datagram to a closed loopback port at
once). So on Linux a lookup fails fast whether or not sandhi runs, and there is no need
for darwin's stand-in: the device's carrier is sandhi's own presence. The cost: while
sandhi is down, a backend's names go to the global DNS like any unknown name.
