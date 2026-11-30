---
id: AGS-20261128-peybgf
type: agent_session
schema_version: 1
title: "Phase 2: DNS and a loopback address per peer — the experiments first"
model: "claude-opus-5-5"
harness: "claude-code"
started: 2026-11-28T20:27+00:00
finished: null
created_entities: []
edited_entities: []
outcome: pending          # done | failed | aborted | pending
created: 2026-11-28
author: agent:claude
---

## Task
The owner: continue the plan, phase 2. On finding that the loopback listeners need ports a
per-user daemon may not bind: go with a TUN and DNS, and amend ADR-0004.

## What happened
Before any experiment, a look at rogue and ghost001 found ADR-0004 unworkable for a per-user
daemon: an unprivileged process may not bind `127.0.0.1:22` or `:443` on rogue (macOS
allows low ports on the wildcard address only) nor any `127.x` port below 1024 on ghost001
(`ip_unprivileged_port_start` 1024); `127.77.0.2` does not exist on rogue without an alias.
Also found: runxi's tailscaled on rogue holds `/etc/resolver/ts.net` besides its own
tailnet's domain; ghost001's tailscaled rule 5270 (table 52) comes before the main table.

The owner chose a TUN with DNS. ADR-0008 supersedes ADR-0004: `198.19.0.0/16`, a userspace
stack, the device made by neusis on Linux and by a root helper on darwin, which hands over
its descriptor; no loopback listeners. Phase 2 is now DNS and a TUN for every TCP port, its
first items three experiments; phase 3 is UDP through the TUN. Architecture and the project
page follow.

[[EXP-20261128-qg18as]], item 2.1, run by the owner on both machines, came out positive:
ank's process attached a TUN root made for it on ghost001 and a `utun` a root helper passed
it on rogue, and answered pings through each; other uids were refused. Learnt on the way:
the darwin `utun` dies with the daemon's descriptor, so its helper serves every start, and
the Linux device must be made with IPv6, LLMNR and mDNS off. Conclusion drafted for review.

The owner asked for a guide to routing: `docs/routing.md`, what sandhi adds to the routes,
how to look at them and change them by hand, how neusis sets them up, and Windows. Then
[[EXP-20261128-r57nww]], item 2.2, run here on ghost001 in a user namespace with no sudo:
netstack-smoltcp passed everything at ~480 MB/s; ipstack never delivered server-to-client
data, window scaling ruled out as the cause. A first `yajna result` call took the log path
as another `--outputs` value; its half-recorded run was deleted and the three recorded again.

[[EXP-20261128-rn6jge]], item 2.3. The first two runs were the agent's mistakes: the test
TUN on ghost001 had no address, so resolved made no DNS scope for it; on rogue the script
looked for the resolver 2 s after writing it, a moment too soon. Repeated with the address,
resolved at debug level, and waiting: positive on both. Found on the way: with sandhi
stopped, a static `/etc/resolver` file stalls a lookup for 30 s on darwin, while on Linux
the scope goes with the TUN's carrier. Conclusion drafted for review.

[[EXP-20261129-32esk5]], item 2.4, run here on rogue on leoank with ephemeral identities.
The first run was the agent's mistake twice over: it timed joins from `up` returning,
after they had already been seen, and tried to bring a closed ephemeral identity back
from its state to log out, which the tailnet refused, leaving `up` waiting for a login
for 56 minutes; three ephemeral devices were left on leoank. The second run: the watch
through `tailscale_loopback` sees joins in 0.18 s and everything a 250 ms poll sees,
first; offline shows 15 s after a logout or close; no removal within 4 minutes.
`status_json` costs 20 ms and 3.7 ms of CPU on 21 peers. Conclusion drafted with two
designs for the owner, `status_json` on demand recommended.
