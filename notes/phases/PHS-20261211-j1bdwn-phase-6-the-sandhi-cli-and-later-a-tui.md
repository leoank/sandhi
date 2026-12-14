---
id: PHS-20261211-j1bdwn
type: phase
schema_version: 1
title: "Phase 6: the sandhi CLI, and later a TUI"
project: PRJ-0001
status: done
since: 4935475706705f5b0ded748c460cbe9471ace927
until: cbaec6c54b8879333fdc5f8fe2f1b8dfb9e9d71f
created: 2026-12-11
author: agent:claude
tags: []
review: pending
---

## Goal
A `sandhi` command that is pleasant to use day to day, and later a TUI on top of it. Today
the CLI is three commands: `up` (the daemon), `connect <host> <port>` (for ssh's
ProxyCommand) and `status` (one line per backend, from the daemon's control socket).

## Progress
One item per piece of work, ticked when it lands; add items as the plan grows and keep the
done ones. The project page's *Progress* lists this phase on one line.
- [x] 6.1 What the CLI should do, with the owner (2026-12-11): every backend and whether
  it is connected; the peers on each and across backends with their status; the path to a
  peer (direct or relayed) and connection statistics; the front ends with their status and
  details. An experiment on what a dutavas knows ([[EXP-20261211-jcg5xs]]); the owner's
  choices (nouns, tables and `--json`, a ping like tailscale's, counters since start);
  ADR-0013
- [x] 6.2 The control socket answers JSON (`status`, `backends`), and `sandhi status` and
  `sandhi backends` print it
- [x] 6.3 Peers: a backend reports each peer's status, path and traffic; `sandhi peers`
  across backends and `sandhi peer <name>`
- [x] 6.4 `sandhi ping <name>`: disco pings through tsnet's ping with its whole result
  (the libtailscale patch), until direct
- [x] 6.5 Front ends: each registers its state, detail and counters; `sandhi frontends`.
  6.2 to 6.5 checked live on rogue ([[RUN-20261211-jvsjb8]], 2026-12-11)
- 6.6 A TUI, after the CLI: moved to the loose tasks (`notes/tasks.md`) on 2026-12-14,
  when the owner closed this phase ([[AGS-20261214-e3e1yr]])

## Notes
Made on 2026-12-11 by the owner's word: "start a new phase to work on the sandhi cli and
later tui" ([[AGS-20261211-j1bcqy]]). The items are placeholders until the owner says what
the CLI should do.
