---
id: PHS-20261211-fb9hbg
type: phase
schema_version: 1
title: "Phase 4: names of our own, and certificates for them on a real domain"
project: PRJ-0001
status: planned           # planned | active | done | abandoned
since: null               # the commit it started at: yajna phase start
until: null               # the commit it finished at: yajna phase done
created: 2026-12-11
author: agent:claude
tags: []
review: pending
---

## Goal
Names of sandhi's own for every peer, that do not depend on which tailnet the system
tailscaled is on, and, later, TLS certificates for them on a real domain, so HTTPS works
under our names and not only under the MagicDNS ones.

Today sandhi answers only `<peer>.<tailnet>.ts.net` (ADR-0003). That keeps the peers' own
Tailscale certificates valid, but the names are long and clash with the system
tailscaled's MagicDNS if tailscaled is ever on the same tailnet (2026-12-11: two resolvers
for one domain, resolved racing them, macOS picking one by order). A zone of our own was
dropped in ADR-0003 because TLS fails under it; certificates of our own lift that.

## Progress
One item per piece of work, ticked when it lands; add items as the plan grows and keep the
done ones. The project page's *Progress* lists this phase on one line.
- [x] 4.1 An experiment: does macOS route `<peer>.leoank.internal` (and a bare `.leoank`)
  to 127.0.0.1 and a port for getaddrinfo, dscacheutil, ssh, curl and mosh
  ([[EXP-20261211-fa152n]]): yes, both, in 0.2 s, all five tools (2026-12-11)
- [x] 4.2 `<peer>.<backend>.internal` answered beside the tailnet's names: an alias domain
  per backend in the router, DNS answering it, the domain routed by the system modules;
  neusis adds `leoank.internal` on every machine; a decision record (it narrows ADR-0003's
  "short aliases may sit on top"). ADR-0012; live on rogue on sandhi's port
  ([[RUN-20261211-hdvw4g]]); neusis `5cfbb8b` routes the zone on rogue, ghost001 and
  curiosity (2026-12-11; through the system's resolver once they are switched)
- [x] 4.3 A warning when a backend's routed domain is the system tailscaled's MagicDNS
  domain, and neusis drops that domain on such a machine. sandhi: at ready, a backend asks
  whether one of its peers holds an address on this machine's interfaces (a system client
  on the same network; rogue's tailscaled has its runxi address on `utun2`), and if so logs
  a warning and `sandhi status` says to route only `<backend>.internal` there; tests, and on
  rogue (tailscaled on runxi) no warning for leoank (2026-12-11). neusis: nothing to drop
  today, as no machine's tailscaled is on leoank, and neusis does not say which tailnet each
  machine's tailscaled is on; when one moves, its system domains become `leoank.internal`
  alone
- [ ] 4.4 Certificates of our own (the owner, 2026-12-11: "we'll implement a feature to
  issue our own TLS certificates for services or machines in our sandhi mesh using a real
  domain"; the owner has several domains to use). To design, with experiments first: names
  under a subdomain of a real domain (`<peer>.<backend>.<sub>.<domain>`, answered by sandhi
  and never published), certificates from a public ACME CA by the DNS-01 challenge (a TXT
  record at the domain's DNS provider, so nothing has to be reachable from the internet),
  per machine or per service, wildcard or not; who requests and renews them and where the
  keys live (sandhi itself, or neusis with agenix); how a service on a peer gets its
  certificate and key; and whether these names then replace `.internal`

## Notes
Planned on 2026-12-11 after the question whether sandhi shadows leoank's MagicDNS
([[AGS-20261211-fa1512]]). Phase 3's 3.4 (ping) is still open.
