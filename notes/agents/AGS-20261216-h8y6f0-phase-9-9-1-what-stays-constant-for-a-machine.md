---
id: AGS-20261216-h8y6f0
type: agent_session
schema_version: 1
title: "Phase 9: 9.1, what stays constant for a machine"
model: claude-opus-5-5
harness: claude-code
session_id: 7331c2dd-e734-4411-a648-31837e8a8ebf
host: rogue
started: 2026-12-16T15:43+00:00
finished: 2026-12-16T16:45+00:00
created_entities: [EXP-20261216-h8y765, RUN-20261216-h93ecv, RUN-20261216-j02gbz, EXP-20261216-j82pqe, RUN-20261216-j82tm4]
edited_entities: [PHS-20261216-gz0d28]
outcome: done
created: 2026-12-16
author: agent:claude
---

## Task
Phase 9's two experiments, asked for in turn by the owner: 9.1, what stays constant for a
machine; 9.2, what Cedar costs on the data path.

## What happened
- 9.1: [[EXP-20261216-h8y765]] on leoank with ephemeral devices: the stable node ID is the
  machine; names and node keys are not; tags are classes. Surprises: the node key is new on
  every start, and no ephemeral device of the day was removed hours after going offline,
  so the name takeover was not reached. The iroh part timed out on an address mix-up and
  was run again.
- 9.2: [[EXP-20261216-j82pqe]]: 18 µs a flow at fleet scale against a 67 ms connect;
  cedar-policy +6.1 MB. The probe was smoke-run once before its run script existed, which
  the run page says.
