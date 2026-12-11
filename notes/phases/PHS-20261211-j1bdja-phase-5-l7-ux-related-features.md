---
id: PHS-20261211-j1bdja
type: phase
schema_version: 1
title: "Phase 5: L7 UX related features"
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
Features above the transport that make reaching a peer's services by name pleasant, at the
application layer (L7). The first is TLS certificates of our own for machines and services
on a real domain, so HTTPS works under sandhi's names and not only under the MagicDNS ones
(ADR-0003, ADR-0012). More are to be added by the owner.

## Progress
One item per piece of work, ticked when it lands; add items as the plan grows and keep the
done ones. The project page's *Progress* lists this phase on one line.
- [ ] 5.1 Certificates of our own (the owner, 2026-12-11: "we'll implement a feature to
  issue our own TLS certificates for services or machines in our sandhi mesh using a real
  domain"; the owner has several domains to use). To design, with experiments first: names
  under a subdomain of a real domain (`<peer>.<backend>.<sub>.<domain>`, answered by sandhi
  and never published), certificates from a public ACME CA by the DNS-01 challenge (a TXT
  record at the domain's DNS provider, so nothing has to be reachable from the internet),
  per machine or per service, wildcard or not; who requests and renews them and where the
  keys live (sandhi itself, or neusis with agenix); how a service on a peer gets its
  certificate and key; and whether these names then replace `.internal` (from phase 4's 4.4)

## Notes
Made on 2026-12-11 by the owner's word: "move 4.4 to a new phase and name it L7 UX related
features. we'll add more things there" ([[AGS-20261211-j1bcqy]]). 5.1 needs the owner first:
which domain, its DNS provider, per machine or per service.
