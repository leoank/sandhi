---
id: AGS-20261208-08hm2c
type: agent_session
schema_version: 1
title: "Phase 2: the fail-fast check of the helper's stand-in, and 2.10 the join watchdog"
model: ""
harness: claude-code
session_id: 7331c2dd-e734-4411-a648-31837e8a8ebf
host: rogue
started: 2026-12-08T00:14+00:00
finished: null
created_entities: []
edited_entities: []
outcome: pending          # done | failed | aborted | pending
created: 2026-12-08
author: agent:claude
---

## Task
The fail-fast experiment the owner asked for, of the helper's stand-in, and 2.10, the
per-backend watchdog for a hung join, as agreed on 2026-12-08.

## What happened
Committed and pushed first: `cbe8b66` (libtailscale without the netmap cache), `4eac7ea`,
`7972548`, `6ad0319` (the resolver, nudge and close experiments), `66687e8` (the helper,
2.8); mixed files were staged in parts built from HEAD. Wrote [[EXP-20261208-08hnzq]] and
its run for the owner (sudo): with the resolver file listed, how fast a lookup fails on
SERVFAIL, REFUSED, or nothing. Then 2.10: `stall_after` and `Stalled` in `sandhi-tailnet`,
the restart loop with backoff and the `Hung` give-up in the tailnet backend, the daemon's
exit on it; three tests on tokio's paused clock. A live check started a throwaway daemon
three times and met real hangs: one start recovered on its first restart, ready in ~27 s.
