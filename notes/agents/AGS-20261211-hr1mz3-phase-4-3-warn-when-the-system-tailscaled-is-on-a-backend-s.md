---
id: AGS-20261211-hr1mz3
type: agent_session
schema_version: 1
title: "phase 4.3: warn when the system tailscaled is on a backend's tailnet"
model: claude-opus-5-5
harness: claude-code
session_id: 7331c2dd-e734-4411-a648-31837e8a8ebf
host: rogue
started: 2026-12-11T16:09+00:00
finished: 2026-12-11T16:11+00:00
created_entities: []
edited_entities: [PHS-20261211-fb9hbg]
outcome: done             # done | failed | aborted | pending
created: 2026-12-11
author: agent:claude
---

## Task
Phase 4's 4.3: warn when a backend's domain is also the system tailscaled's, and drop it in
neusis on such a machine.

## What happened
- No experiment: a system tailscaled's addresses are on an OS interface (seen on rogue:
  100.67.98.24 on `utun2`), and the check rests on nothing else.
- Built: `Backend::this_machine` (a peer holding one of this machine's interface
  addresses, from `getifaddrs`), `Tailnet::holders`; the daemon asks at ready and adds a
  problem to the status, now printed as given ("cannot forward ..." moved into the
  problem). Tests: the tailnet crate's holders, local addresses with loopback, the
  daemon's status line.
- Smoke check on rogue with this tree's sandhi: leoank ready, no warning (tailscaled on
  runxi); the agent put back. Not shown live: the warning itself, as no machine has its
  tailscaled on leoank.
- Decided without asking: checked once at ready, not again; no neusis change, as there is
  nothing to drop and neusis does not record each machine's system tailnet; no ADR (a
  consequence of ADR-0003 and ADR-0012).
