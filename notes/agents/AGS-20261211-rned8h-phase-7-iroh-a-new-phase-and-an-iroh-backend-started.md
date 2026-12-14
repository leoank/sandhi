---
id: AGS-20261211-rned8h
type: agent_session
schema_version: 1
title: "phase 7, iroh: a new phase, and an iroh backend started"
model: claude-opus-5-5
harness: claude-code
session_id: 7331c2dd-e734-4411-a648-31837e8a8ebf
host: rogue
started: 2026-12-11T22:27+00:00
finished: 2026-12-12T00:18+00:00
created_entities: [PHS-20261211-rneebv, EXP-20261211-rnzq5h, RUN-20261211-rqnqxm, RUN-20261211-sn2b8j, RUN-20261211-spma9b, EXP-20261211-t6xd7g, RUN-20261211-t6xex7]
edited_entities: []
outcome: done             # done | failed | aborted | pending
created: 2026-12-11
author: agent:claude
---

## Task
The owner: start a new phase called iroh, and start building an iroh backend.

## What happened
- Made [[PHS-20261211-rneebv]]. [[EXP-20261211-rnzq5h]] (three runs from rogue to ghost001
  and karkinos) found iroh 1.7.0 carries a TCP flow as a stream with a port header, a whole
  ssh session, and datagrams, at 8–10 MB/s direct; but iroh's first direct path is the
  peer's tailnet address, and n0's relay carries bulk at 0.1 MB/s.
- The owner chose: a path selector that refuses tailnet paths, our own relay on ghost001,
  keys as agenix secrets with a roster of ids, and no address lookup.
  [[EXP-20261211-t6xd7g]] checked the two new assumptions (direct without lookup; the
  selector keeps data off tailnet paths); both held.
- ADR-0014 (proposed) and `backend/iroh.rs` with five loopback tests; flake checks and both
  Linux builds pass. Decided without asking: iroh pinned to `=1.7.0`; a stream to a port
  with no forward answers a refusal byte rather than a reset.
