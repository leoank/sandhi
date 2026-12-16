---
id: AGS-20261216-dhsn9k
type: agent_session
schema_version: 1
title: "Phase 8: building sandhi as a library, from 8.1"
model: claude-opus-5-5
harness: claude-code
session_id: 7331c2dd-e734-4411-a648-31837e8a8ebf
host: rogue
started: 2026-12-16T12:20+00:00
finished: 2026-12-16T15:30+00:00
created_entities: [EXP-20261216-dj0xab, RUN-20261216-dj95vm]
edited_entities: [PHS-20261216-d9r9ff]
outcome: done
created: 2026-12-16
author: agent:claude
---

## Task
Build phase 8 ([[PHS-20261216-d9r9ff]]), sandhi as a library, from 8.1; the owner asked to
commit and push along the way and, at the end, to close the phase.

## What happened
- 8.1: [[EXP-20261216-dj0xab]] and [[RUN-20261216-dj95vm]] written before probing; the
  backends are the cost, the front ends cheap in bytes; two tailnet nodes in one process
  independent. Concluded positive as a draft.
- 8.2: four questions to the owner (no default features; listening per backend; io::Error
  and an enum of sandhi's own; forwards, control and config in the core); ADR-0015.
- 8.5, 8.6: the features and the CLI's crate. Surprise: the repo is not rustfmt-clean with
  the defaults; a `cargo fmt` reflowed untouched files and was undone.
- 8.3, 8.4: `Node`, `Builder`, `Secret`, `Error`; `sandhi up` on the node; a hung tailnet
  start reported, the exit the daemon's.
- 8.7 to 8.9: documented surface, `checks.library-*`, `examples/hello.rs` run on leoank
  (its iroh side not live: our relay serves the roster only), `docs/library.md`.
- Phase closed at aa40133 by the owner's word.
