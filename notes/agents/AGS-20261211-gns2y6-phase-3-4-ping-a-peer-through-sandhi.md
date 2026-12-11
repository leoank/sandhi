---
id: AGS-20261211-gns2y6
type: agent_session
schema_version: 1
title: "phase 3.4: ping a peer through sandhi"
model: claude-opus-5-5
harness: claude-code
session_id: 7331c2dd-e734-4411-a648-31837e8a8ebf
host: rogue
started: 2026-12-11T15:10+00:00
finished: 2026-12-11T15:28+00:00
created_entities: [EXP-20261211-gns3e4, RUN-20261211-gns3km, RUN-20261211-gz1f6a]
edited_entities: [PRJ-0001, PHS-20261121-07gkvm]
outcome: done             # done | failed | aborted | pending
created: 2026-12-11
author: agent:claude
---

## Task
Phase 3's 3.4: `ping` to a peer's name through sandhi. First an experiment on what can stand
behind an echo answered on the TUN.

## What happened
- [[EXP-20261211-gns3e4]] with pingprobe (peerprobe's setup, pings in place of the watch):
  [[RUN-20261211-gns3km]] on rogue, all three LocalAPI ping types answered for nitya and
  sandhi-ghost001 at 82 to 96 ms through DERP; an offline peer's ping never returned.
  Conclusion drafted, positive.
- Proposed to the owner: an in-process ping exposed by the libtailscale patch (no
  LocalAPI listener), ICMP type, echo reply injected on return, a bound on the wait.
- The owner said go ahead. Built: `TsnetPing` in `nix/libtailscale-ping.go` (return codes
  only, so concurrent pings do not share the last error), `Server::ping` and
  `Tailnet::ping` (the peer's IPv4 address by name from the status), `Backend::ping`,
  `Daemon::ping_addr` with `PING_WAIT` 2 s, and the TUN answering echo requests; tests for
  the echo packets, the address by name and the daemon's ping. ADR-0011 (proposed).
- [[RUN-20261211-gz1f6a]] live on rogue: 5/5, 5/5, 0/3 offline, ssh fine; replies ~50 ms
  slower than the probe alone, not looked into. 3.4 ticked.
- Decided without asking: a 2 s wait; ICMP as the ping type; the run as the experiment's
  second rather than a new experiment.
