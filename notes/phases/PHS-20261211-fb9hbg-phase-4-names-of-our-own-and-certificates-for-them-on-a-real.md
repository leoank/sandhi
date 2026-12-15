---
id: PHS-20261211-fb9hbg
type: phase
schema_version: 1
title: "Phase 4: names of our own"
project: PRJ-0001
status: done
since: 970274bcf6f45170c91c8a040bfeaef5328473d8       # the commit it started at: yajna phase start
until: 1164443d94dd89a97065b26be24935aff5eddac0
created: 2026-12-11
author: agent:claude
tags: []
review: pending
---

## Goal
Names of sandhi's own for every peer, that do not depend on which tailnet the system
tailscaled is on. TLS certificates for them, so HTTPS works under our names too, moved to
phase 5 ([[PHS-20261211-j1bdja]]) on 2026-12-11.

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
## Notes
Planned on 2026-12-11 after the question whether sandhi shadows leoank's MagicDNS
([[AGS-20261211-fa1512]]). Phase 3's 3.4 (ping) is still open.

2026-12-11: 4.4, certificates of our own, moved to phase 5 as 5.1, by the owner's word
([[AGS-20261211-j1bcqy]]). Started at `970274b`, the commit that planned it (set by hand,
as the work began before `yajna phase start`).

2026-12-15: closed by the owner's word ([[AGS-20261214-e3e1yr]]), every item done; certificates
of our own are phase 5's 5.1. It ends at `1164443`, the fix to 4.2's names on a backend with
no domains (runxi on rogue), after 4.3's `4935475`. Phase 3's 3.4, noted open above, was done
in `18ea931`.
