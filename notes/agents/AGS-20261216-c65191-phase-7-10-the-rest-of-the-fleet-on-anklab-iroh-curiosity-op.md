---
id: AGS-20261216-c65191
type: agent_session
schema_version: 1
title: "Phase 7.10: the rest of the fleet on anklab-iroh — curiosity, oppy, spirit, lgspark1/3/4/5"
model: claude-opus-5-5
harness: claude-code
session_id: 7331c2dd-e734-4411-a648-31837e8a8ebf
host: rogue
started: 2026-12-16T11:05+00:00
finished: 2026-12-16T11:55+00:00
created_entities: []
edited_entities: [PHS-20261211-rneebv]
outcome: done
created: 2026-12-16
author: agent:claude
---

## Task
Phase 7.10 ([[PHS-20261211-rneebv]]): the owner asked for the rest of the fleet on
anklab-iroh (curiosity, oppy, spirit, lgspark1/3/4/5), with the keys made by the agent; then
to check the deployment and close phase 7.

## What happened
- Seven keys made in neusis with `EDITOR="sandhi key new" agenix edit`, only their ids
  printed; the roster, `ank.host.sandhiIroh` on each and curiosity's `anklab-iroh.internal`
  wired, tests updated. The owner rekeyed; neusis `e9b1d0b` (T0 446/446 on both systems)
  pushed to main and the ten testing branches.
- Checked from rogue, on the lab's network (a 172.25 address): all nine peers answer
  `sandhi ping` and ssh by name. lgspark1/4/5 go direct over the LAN; the others stay on
  sandhi-iroh.leoank.me, and leoank's tailnet relays (DERP) to ghost001, karkinos and oppy
  from there too, so the network, not anklab-iroh. lgspark3, on the same LAN, stayed relayed
  for five probes: not looked into.
- Phase 7 closed at 9ae8f70 by the owner's word; it had no `since`, set to its first
  commit's parent (808f22a).
