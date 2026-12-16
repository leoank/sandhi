---
id: AGS-20261216-d9r7s5
type: agent_session
schema_version: 1
title: "Phase 8: sandhi as a library — the phase page and its tasks"
model: claude-opus-5-5
harness: claude-code
session_id: 7331c2dd-e734-4411-a648-31837e8a8ebf
host: rogue
started: 2026-12-16T12:06+00:00
finished: 2026-12-16T12:10+00:00
created_entities: [PHS-20261216-d9r9ff]
edited_entities: []
outcome: done
created: 2026-12-16
author: agent:claude
---

## Task
The owner asked for a new phase, sandhi as a library embeddable like tsnet, with backends and
front ends as optional features: the phase page and its tasks, asking where unclear.

## What happened
- Asked four questions; the owner took each recommendation: Rust first, a C interface later;
  a tsnet-like core with the daemon's pieces as features; features on one crate; git and the
  flake only.
- [[PHS-20261216-d9r9ff]] made with nine items, 8.1 an experiment on what each feature
  costs an embedder and on identities side by side, before the design (8.2). The C
  interface went to the loose tasks.
