---
id: AGS-20261211-fa1512
type: agent_session
schema_version: 1
title: "names of our own: the <peer>.leoank.internal experiment, and a note on certificates of our own"
model: claude-opus-5-5
harness: claude-code
session_id: 7331c2dd-e734-4411-a648-31837e8a8ebf
host: rogue
started: 2026-12-11T13:56+00:00
finished: 2026-12-11T15:07+00:00
created_entities: [EXP-20261211-fa152n, RUN-20261211-fb9hqg, PHS-20261211-fb9hbg]
edited_entities: [PRJ-0001]
outcome: done             # done | failed | aborted | pending
created: 2026-12-11
author: agent:claude
---

## Task
The owner asked why sandhi answers the tailnet's own ts.net names, which would clash with
the system tailscaled's MagicDNS if it joined leoank, and agreed to names of our own:
`<peer>.leoank.internal` beside the ts.net names, after an experiment on rogue. Also: note
that sandhi will issue TLS certificates of its own for machines and services on a real
domain (the owner has several).

## What happened
- rogue already has `/etc/resolver/lmb.internal` (written by tailscaled), so `.internal` is
  in use here on port 53.
- [[EXP-20261211-fa152n]] and [[RUN-20261211-fb9hqg]] written before any probe: a stand-in
  answering 192.0.2.9 (TEST-NET-1, so nothing is reached), `leoank.internal` and `leoank`,
  five tools each. The probes were tried without sudo against an address and a missing
  name; mosh with `--experimental-remote-ip=local` resolves the name itself
  (getaddrinfo with a canonical name).
- [[PHS-20261211-fb9hbg]] (phase 4, planned): the alias names, a warning for a domain the
  system tailscaled owns, and certificates of our own (4.4) with the open design questions.
- Decided without asking: `.internal` over a bare `.leoank` (reserved for private use);
  the certificate note as a phase item, not an ADR, since nothing is designed yet.
- The owner ran it: both domains routed in 0.2 s, all five tools got the address. Conclusion
  drafted (positive, `review: pending`), 4.1 ticked.
