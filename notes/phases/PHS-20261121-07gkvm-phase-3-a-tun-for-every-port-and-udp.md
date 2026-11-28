---
id: PHS-20261121-07gkvm
type: phase
schema_version: 1
title: "Phase 3: UDP through the TUN"
project: PRJ-0001
status: planned           # planned | active | done | abandoned
since: null               # the commit it started at: yajna phase start
until: null               # the commit it finished at: yajna phase done
created: 2026-11-21
author: agent:claude
review: pending
tags: []
---

## Goal
UDP to every peer through phase 2's TUN, both ways: the stack's UDP flows dialled through
the router, and UDP forwards published inward (ADR-0008). Done when mosh reaches a peer.

## Progress
One item per piece of work, ticked when it lands; add items as the plan grows and keep the
done ones. The project page's *Progress* lists this phase on one line.
- [ ] 3.1 The TUN and the stack were chosen in phase 2 (its 2.1 and 2.2, 2026-11-28)
- [ ] 3.2 An experiment: UDP through a dutavas, tsnet's `udp` dial and listen through
  libtailscale's C API
- [ ] 3.3 UDP flows from the TUN, and UDP forwards inward

## Notes
