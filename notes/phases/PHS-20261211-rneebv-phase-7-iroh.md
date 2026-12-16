---
id: PHS-20261211-rneebv
type: phase
schema_version: 1
title: "Phase 7: iroh"
project: PRJ-0001
status: done
since: 808f22ae0463e8a854598ff01ce1d94b4de57f03
until: 9ae8f700e22f5cab5eecfe46275b816f9c14b494
created: 2026-12-11
author: agent:claude
tags: [iroh]
review: pending
---

## Goal
A second kind of backend beside tailnets: iroh, sandhi to sandhi with no control server.
Each machine's sandhi is an iroh endpoint, dialled by its endpoint id, and everything that
works on a tailnet backend works on an iroh one: `connect`, the forwards, the DNS and the
TUN, `.internal` names, ping, and the CLI's peers with path and traffic. The rayfish notes
([[rayfish]], 2026-11-27) are the prior art.

## Progress
One item per piece of work, ticked when it lands; add items as the plan grows and keep the
done ones. The project page's *Progress* lists this phase on one line.
- [x] 7.1 What iroh 1.7.0 does for a backend: TCP flows as streams with a port header,
  UDP as datagrams, dialled by id alone, the path and traffic it reports, and whether it
  picks tailnet addresses ([[EXP-20261211-rnzq5h]], concluded as a draft 2026-12-11: all
  of it works; iroh uses tailnet paths unless refused, and n0's relay gives 0.1 MB/s)
- [x] 7.2 The design, with the owner (2026-12-11): a path selector refuses tailnet paths,
  our own relay on ghost001, keys as agenix secrets with a roster of ids, no address
  lookup; checked in [[EXP-20261211-t6xd7g]]; ADR-0014
- [x] 7.3 The backend: `dial` and inbound forwards over streams (`backend/iroh.rs`; tests
  between real endpoints on loopback, 2026-12-12)
- [x] 7.4 UDP over datagrams, flows apart by id
- [x] 7.5 Peers, path, traffic, ping and probe for the CLI (not yet seen live: 7.7)
- [x] 7.6 Nix in sandhi: the home module's `iroh` options; `sandhi key new` (as agenix's
  editor, the key never shown) and `sandhi key id` (2026-12-14, [[AGS-20261214-e3e1yr]])
- [x] 7.9 neusis: each machine's key secret (the owner), the roster and the backend
  `anklab-iroh` on rogue, ghost001 and karkinos (neusis `ef2acdf`, rekeyed `283fb71`,
  2026-12-14)
- [x] 7.8 Our relay: `nixosModules.sandhi-relay` with iroh-relay 1.7.0 built by the flake;
  on ghost001 at `sandhi-iroh.leoank.me` with a Let's Encrypt certificate of its own, TCP 443
  and UDP 7842 open, the roster's ids only (neusis `ef2acdf`, deployed 2026-12-14)
- [x] 7.7 Live: rogue with ghost001 and karkinos ([[EXP-20261214-ta810f]], concluded positive
  as a draft 2026-12-15: every pair direct after the relay, ssh by name and the TUN, 9.2 and
  6.9 MB/s against leoank's 3.6 and 2.1)
- [x] 7.10 The rest of the fleet on anklab-iroh: curiosity, oppy, spirit and lgspark1/3/4/5,
  a key, a roster line and `ank.host.sandhiIroh` each (neusis `e9b1d0b`, 2026-12-16). From
  rogue all nine answer `sandhi ping` and ssh by name; from the lab's network the sparks on
  it go direct and the rest stay on the relay, as leoank's do to the same machines there

## Notes
Made on 2026-12-11 by the owner's word: "let's start a new phase called iroh. And start
building an iroh backend" ([[AGS-20261211-rned8h]]). The items after 7.1 are a first plan,
to be settled in 7.2.
