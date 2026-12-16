---
id: AGS-20261216-gz094w
type: agent_session
schema_version: 1
title: "Phase 9: the sandhi router — the phase page and its tasks"
model: claude-opus-5-5
harness: claude-code
session_id: 7331c2dd-e734-4411-a648-31837e8a8ebf
host: rogue
started: 2026-12-16T15:26+00:00
finished: 2026-12-16T15:50+00:00
created_entities: [PHS-20261216-gz0d28]
edited_entities: []
outcome: done
created: 2026-12-16
author: agent:claude
---

## Task
The owner asked for a new phase, the sandhi router: configurable at runtime, the base for
authorization (who can talk to whom); the phase page and its tasks, asking where unclear.

## What happened
- Asked four questions (directions, identities, where rules live, the default); the owner
  chose all three directions, Cedar over tags as in saarthi, experiments on identity, the
  file plus a runtime layer, and default deny, and asked for a lean router.
- Read how saarthi uses Cedar (through a search agent): its hub decides, one live entity
  set, 13.5 µs p50 a decision, entities built per call 35 times that, no decision cache.
- [[PHS-20261216-gz0d28]] made with twelve items; two experiments (identity, Cedar's cost on
  the data path) come before the design.
