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

## Notes
Planned on 2026-12-11 after the question whether sandhi shadows leoank's MagicDNS
([[AGS-20261211-fa1512]]). Phase 3's 3.4 (ping) is still open.
