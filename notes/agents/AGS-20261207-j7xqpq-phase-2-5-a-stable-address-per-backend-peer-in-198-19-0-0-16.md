---
id: AGS-20261207-j7xqpq
type: agent_session
schema_version: 1
title: "Phase 2.5: a stable address per (backend, peer) in 198.19.0.0/16, saved across restarts"
model: ""
harness: claude-code
session_id: 7331c2dd-e734-4411-a648-31837e8a8ebf
host: rogue
started: 2026-12-07T16:36+00:00
finished: null
created_entities: []
edited_entities: []
outcome: pending          # done | failed | aborted | pending
created: 2026-12-07
author: agent:claude
---

## Task
Phase 2.5: an address in `198.19.0.0/16` for each (backend, peer), the same after a restart.

## What happened
No experiment: nothing here rests on OS or tool behaviour. Opened [[REV-20261207-j7xr3e]] for
phase 2's code; [[REV-20261121-2gzgx6]] (phase 1.5) is still open with an empty range.
Wrote `crates/sandhi/src/addresses.rs` with seven tests: the pair is (backend, the peer's
full name, compared as DNS does), not the node's ID, as DNS asks by name and a renamed
peer gets a new certificate anyway. FNV-1a of the pair picks the first address tried, so
a lost file gives mostly the same addresses; the file settles collisions. `.0.0`, `.0.1`
(the TUN's own) and `.255.255` are never handed out. A save is written beside and renamed
over; an address whose save failed is not given out. Not wired into the daemon until 2.6.
`cargo test -p sandhi` and clippy pass. The repo is not rustfmt-formatted (every file
differs from its defaults), so the new file follows the wide style around it.
