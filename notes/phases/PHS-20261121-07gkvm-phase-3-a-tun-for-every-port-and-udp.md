---
id: PHS-20261121-07gkvm
type: phase
schema_version: 1
title: "Phase 3: UDP through the TUN"
project: PRJ-0001
status: active
since: 4a2b43f84edcdc872ca42b3e174d7b7011449c25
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
- [x] 3.1 The TUN and the stack were chosen in phase 2 (its 2.1 and 2.2, 2026-11-28)
- [x] 3.2 An experiment: UDP through a dutavas, tsnet's `udp` dial and listen through
  libtailscale's C API: they work, but datagram boundaries are lost both ways through its
  stream socketpairs ([[EXP-20261211-b9nsnw]], 2026-12-11)
- [x] 3.2a libtailscale with a datagram socketpair for `udp`, patched at build like the
  netmap cache; an experiment that boundaries then hold, with round-trip times: exact both
  ways on darwin and Linux, 0.4 ms; a close is noticed on Linux only ([[EXP-20261211-bk7d7h]])
- [x] 3.2b darwin: an empty datagram before closing ends the Go side's connection
  ([[RUN-20261211-bzh9ed]])
- [x] 3.3 UDP flows from the TUN, and UDP forwards inward: a flow per (source, destination)
  dialled through the backend, ended after 60 s idle; `protocol = "udp"` forwards; IP
  fragments dropped before the stack. mosh from rogue to oppy by name
  ([[EXP-20261211-c4ywwn]], 2026-12-11)
- [x] 3.4 `ping` to a peer's name: an ICMP echo from the TUN answered after a real ping of
  the peer through its backend, tsnet's ping in process through a function the libtailscale
  patch adds (ADR-0011, [[EXP-20261211-gns3e4]]); 5/5 to nitya and sandhi-ghost001 from
  rogue, none from an offline peer ([[RUN-20261211-gz1f6a]], 2026-12-11)

## Notes
