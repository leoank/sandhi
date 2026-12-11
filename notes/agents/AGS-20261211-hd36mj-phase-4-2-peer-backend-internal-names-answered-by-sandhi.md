---
id: AGS-20261211-hd36mj
type: agent_session
schema_version: 1
title: "phase 4.2: <peer>.<backend>.internal names answered by sandhi"
model: claude-opus-5-5
harness: claude-code
session_id: 7331c2dd-e734-4411-a648-31837e8a8ebf
host: rogue
started: 2026-12-11T15:50+00:00
finished: 2026-12-11T16:00+00:00
created_entities: [RUN-20261211-hdvw4g]
edited_entities: [EXP-20261211-fa152n]
outcome: done             # done | failed | aborted | pending
created: 2026-12-11
author: agent:claude
---

## Task
Phase 4's 4.2: sandhi answers `<peer>.<backend>.internal` beside the tailnet's names.

## What happened
- Built: each backend owns `<backend>.internal` (config refuses it owned twice); the router
  routes it as an alias and gives a one-label alias's full names (the label under each of
  the backend's domains); DNS answers it like a domain, same address; `connect` takes it.
  Tests for the router, config and DNS. ADR-0012 (proposed); architecture, routing and the
  system modules' `domains` docs.
- [[RUN-20261211-hdvw4g]] live on rogue: same address as the tailnet name, NXDOMAIN and
  REFUSED where expected, connect, ping 3/3 and ssh by it.
- Decided without asking: the zone is `<backend>.internal` for every backend, not
  configurable; a name there is one label; the zone's routing is the system modules'
  `domains` in neusis, not the backend's.
- The owner said yes: committed and pushed (`116935c`, `d1d6e46`); neusis `5cfbb8b` routes
  `leoank.internal` where the TUN is, with the input to `d1d6e46`, pushed to main and every
  testing branch (`d14fa8b`). 4.2 ticked.
