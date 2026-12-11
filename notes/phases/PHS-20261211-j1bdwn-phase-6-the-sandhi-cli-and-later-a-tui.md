---
id: PHS-20261211-j1bdwn
type: phase
schema_version: 1
title: "Phase 6: the sandhi CLI, and later a TUI"
project: PRJ-0001
status: active
since: 4935475706705f5b0ded748c460cbe9471ace927
until: null               # the commit it finished at: yajna phase done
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
- [ ] 6.1 What the CLI should do, with the owner: the commands and output wanted (the
  peers and their names and addresses, a name resolved, the forwards, logs), and what the
  daemon's control socket must say for them
- [ ] 6.2 A TUI, after the CLI: what it shows and does, and the library

## Notes
Made on 2026-12-11 by the owner's word: "start a new phase to work on the sandhi cli and
later tui" ([[AGS-20261211-j1bcqy]]). The items are placeholders until the owner says what
the CLI should do.
