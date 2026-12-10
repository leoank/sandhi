---
id: AGS-20261209-t0zw4y
type: agent_session
schema_version: 1
title: "Phase 2, 2.9: neusis — the Linux TUN and its route, the darwin helper's launchd daemon, the module's dns and tun options"
model: ""
harness: claude-code
session_id: 7331c2dd-e734-4411-a648-31837e8a8ebf
host: rogue
started: 2026-12-09T23:41+00:00
finished: null
created_entities: []
edited_entities: []
outcome: pending          # done | failed | aborted | pending
created: 2026-12-09
author: agent:claude
---

## Task

## What happened
ghost001 runs networkd and resolved, curiosity NetworkManager without resolved.
[[EXP-20261209-t1k2k8]] (two invocations failed on sudo before the owner ran it in a
terminal on ghost001) showed resolved routes a TUN link's `~domain` to `127.0.0.1:<port>`
while the TUN is held and gives it no DNS scope otherwise, so Linux needs no stand-in. The
owner chose the system modules here and resolved on curiosity: ADR-0010,
`nixosModules.sandhi`, `darwinModules.sandhi`, the home module's `dns` and `tun`, with
`checks.module` covering them. Phase 0's and 2's start commits backfilled. In neusis
(`1ad1a8e`, its session AGS-20261210-qbtpwm) the three machines import them; the systems
of rogue, ghost001 and curiosity build.
