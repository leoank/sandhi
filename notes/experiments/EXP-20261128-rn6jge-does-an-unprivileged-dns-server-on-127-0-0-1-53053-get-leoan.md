---
id: EXP-20261128-rn6jge
type: experiment
schema_version: 1
title: "Does an unprivileged DNS server on 127.0.0.1:53053 get leoank's names beside the system tailscaled: /etc/resolver with a port on darwin, a resolved routing domain on the TUN's link on Linux?"
project: PRJ-0001
status: concluded         # planned | active | paused | concluded | abandoned
outcome: positive         # null | positive | negative | inconclusive | infra
influenced_by: []
created: 2026-11-28
author: agent:claude
protocols: []
materials: []
tags: []
review: pending
---

## Question
ADR-0003 has sandhi answer for each tailnet's own domain, registered with the OS per domain,
never the system tailnet's. The daemon runs per user, so its DNS server listens on a high
port on loopback (`127.0.0.1:53053` here), and the registration is the machine's (neusis).
The system tailscaled on runxi already claims more than its own domain: all of `ts.net`
(`/etc/resolver/ts.net` on rogue, `~ts.net` on ghost001's `tailscale0`). Does a
registration for `tail73031.ts.net` pointing at a loopback port take leoank's names from
it, leave runxi's alone, and behave when sandhi is not running?

## Hypothesis and predictions
H1 (darwin): `/etc/resolver/tail73031.ts.net` with `nameserver 127.0.0.1` and `port 53053`
is honoured by mDNSResponder, and the most specific domain wins. If true: `scutil --dns`
lists it with the port; the system resolver (`dscacheutil`, `getaddrinfo`) returns
`198.19.0.7` for `sandhi-ghost001.tail73031.ts.net` and only that, the test server logging
the query; a name the server does not know fails at once (NXDOMAIN); runxi's
`ghost001.tail27b080.ts.net` still resolves to its `100.x` through tailscaled. If false: the
query goes to `ts.net`'s 100.100.100.100, or the port is ignored.

H2 (Linux): a link with `DNS=127.0.0.1:53053` and the routing domain `~tail73031.ts.net`
(set here with `resolvectl` on a TUN, as networkd would on `sandhi0`) wins over
`tailscale0`'s `~ts.net` in systemd-resolved, being longer. If true: `resolvectl query` and
`getent ahosts` return `198.19.0.7` through that link and nothing else; an unknown name fails
at once; runxi's names still resolve through `tailscale0`. If false: resolved sends the
query to `tailscale0`, or refuses a loopback server on a non-loopback link.

Both: what happens while sandhi is not running (on Linux, the TUN without its holder and
so without carrier; on darwin, nothing on the port) is recorded, not predicted.

## Plan
`dnsd.py` (Python stdlib) stands in for sandhi's DNS server on `127.0.0.1:53053` (UDP):
an A query for `*.tail73031.ts.net` answers `198.19.0.7` with TTL 60; any other type for
such a name answers NODATA with an SOA; a name starting `missing-` answers NXDOMAIN with an
SOA (negative TTL 60), as [@rayfish] learnt to; every query is logged with its type. On
Linux it also holds the TUN open (`--hold`), giving the link a carrier, as sandhi would.
1. ghost001 ([[RUN-20261128-rnd2ze]]): root makes the TUN `sandhi-test` owned by ank and
   gives it the DNS server, the routing domain, no default route, no LLMNR or mDNS
   (`resolvectl`); ank's `dnsd.py` holds it; the queries above; then `dnsd.py` stops and
   one query is repeated; `resolvectl revert` and the device removed.
2. rogue ([[RUN-20261128-rndmh0]]): ank's `dnsd.py` on the port; root writes
   `/etc/resolver/tail73031.ts.net`; the queries above; then `dnsd.py` stops and one query
   is repeated; the file removed and the cache flushed.
Each is one script the owner runs in a terminal (`sudo`); nothing outlives it.

## Success criteria
Positive if on both machines the system resolver returns sandhi's answer for leoank's names
and only for them, runxi's names unchanged, unknown names failing at once. Negative on a
machine if the system tailnet's `ts.net` takes the query or the loopback port is not used;
then sandhi's DNS needs another registration there (the darwin helper answering on 53 for
the user's daemon, or the global resolved configuration).

## Runs
One line per run after its link, what was tried and what it showed; `yajna validate`
rejects a bare link here. Metric runs also land in results.tsv.
- [[RUN-20261128-rnd2ze]] ghost001: a routing domain `~tail73031.ts.net` on the TUN's link to 127.0.0.1:53053, beside tailscale0's `~ts.net`: aborted, the TUN had no address and resolved made no DNS scope for it; every query went to `tailscale0`
- [[RUN-20261128-rndmh0]] rogue: `/etc/resolver/tail73031.ts.net` to 127.0.0.1 port 53053, beside `ts.net`: aborted, `scutil --dns` did not list the file 2 s after it was written and no query reached `dnsd.py`; loading time or rejection not told apart
- [[RUN-20261129-2mzjt5]] ghost001: as rnd2ze, the TUN with `198.19.0.1/32` and its route, resolved at debug level positive: resolved sent the zone to 127.0.0.1:53053 on the link, runxi's names unchanged; without carrier the scope went and queries fell to `tailscale0` (60 ms)
- [[RUN-20261129-2mzjmx]] rogue: as rndmh0, waiting up to 15 s for the resolver, then a HUP: positive, listed after 1.8 s with the port, no HUP needed, runxi's names unchanged; with nothing on the port a lookup took 30 s to fail
- [[RUN-20261129-2mzjt5]] compute run, not yet described
- [[RUN-20261129-2mzjmx]] compute run, not yet described

## Conclusion
Positive: H1 and H2 hold. A per-user DNS server on a high loopback port gets a tailnet's
names from the system resolver on both machines, beside the system tailscaled's `ts.net`.

On ghost001 ([[RUN-20261129-2mzjt5]]) a routing domain `~tail73031.ts.net` with
`DNS=127.0.0.1:53053` on the TUN's link won over `tailscale0`'s `~ts.net`; resolved has no
objection to a loopback server on a non-loopback link, and glibc programs got
`198.19.0.7`. The link must carry an address and a carrier for resolved to make the scope:
without an address there is none ([[RUN-20261128-rnd2ze]]); when sandhi lets go of the TUN
the scope goes, and the zone's queries fall back to `tailscale0`, failing in 60 ms. On
rogue ([[RUN-20261129-2mzjmx]]) `/etc/resolver/tail73031.ts.net` with `port 53053` was
loaded in under 2 s with no HUP and won over `ts.net`; `dscacheutil` and `getaddrinfo` got
`198.19.0.7`. Unknown names failed at once on both, and runxi's names were untouched.

For sandhi:
- Linux (item 2.9): networkd's `.network` for `sandhi0` carries `DNS=127.0.0.1:<port>` and
  `Domains=~<domain>` per backend, with the address it already has. resolved then follows
  sandhi's lifetime by itself: when sandhi stops, its names fail quickly.
- darwin: a static `/etc/resolver/<domain>` leaves leoank's names hanging for 30 s whenever
  sandhi is not running. The file should follow sandhi's lifetime, like the `utun`: the root
  helper (item 2.8), which runs at every start, writes the files and removes them when
  sandhi's descriptor closes, rather than neusis installing them. To be decided with 2.8.
- The DNS server (item 2.6) should speak EDNS0 (resolved dropped to plain UDP without it)
  and answer DDR's `_dns.resolver.arpa` queries, refused here, with something harmless.
  An answer the system tailnet gave a name before sandhi started (NXDOMAIN, cached 300 s by
  resolved) did not shadow sandhi's afterwards, since resolved caches per scope; how long
  mDNSResponder keeps such an answer was not tried.
