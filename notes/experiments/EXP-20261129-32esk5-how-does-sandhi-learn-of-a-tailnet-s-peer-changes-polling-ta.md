---
id: EXP-20261129-32esk5
type: experiment
schema_version: 1
title: "How does sandhi learn of a tailnet's peer changes: polling tailscale_status_json, or the watch-ipn-bus stream through tailscale_loopback's LocalAPI?"
project: PRJ-0001
status: concluded         # planned | active | paused | concluded | abandoned
outcome: positive         # null | positive | negative | inconclusive | infra
influenced_by: []
created: 2026-11-29
author: agent:claude
protocols: []
materials: []
tags: []
review: pending
---

## Question
sandhi's DNS answers for a tailnet's peers (item 2.6) and gives each a stable address
(2.5), so each backend needs its peer list kept current (2.4): a peer that joins should
resolve soon, one that leaves should stop resolving. libtailscale at `ac7ed43` (tailscale
v1.104.1) offers two ways. `tailscale_status_json` returns the whole `ipnstate.Status`
and would be polled. `tailscale_loopback` starts tsnet's LocalAPI on `127.0.0.1:<random>`
(HTTP basic auth with a 128-bit credential, plus a `Sec-Tailscale: localapi` header),
whose `watch-ipn-bus` streams changes: in v1.104 a watcher asks for `NotifyInitialStatus`
(a baseline) and `NotifyPeerChanges`/`NotifyPeerPatches` (peers added or replaced,
removed, and per-field patches such as `Online`), the old netmap in `Notify` being gone.
Which should sandhi use: how fast does each see a change, and at what cost?

## Hypothesis and predictions
H1: the watch works through `tailscale_loopback` from a C host and reports a peer's join,
logout and going offline within about a second of the control plane knowing it, and no
slower than a poll. If true: the first message carries the baseline with the tailnet's
peers; a joining peer appears as `PeersChanged`, a logged-out one as `PeersRemoved`, an
offline one as a patch with `Online: false`; each at or before the 250 ms poll sees it.
If false: the stream is refused, lacks peers, or misses one of the three changes.

H2: polling is cheap on a small tailnet. If true: `status_json` on leoank takes a few ms
and well under 1 ms of CPU per call, so a poll every few seconds costs nothing worth
avoiding, though it grows with the peer count. Recorded, not decided by a threshold.

Not predicted, recorded: how long the control plane takes to mark a closed (not logged
out) peer offline, and to delete an ephemeral one.

## Plan
`peerprobe` (Rust, linking the flake's libtailscale, as `crates/tailnet` does) on rogue,
on leoank, with ephemeral identities from rogue's sandhi key ([[RUN-20261129-32fh13]]):
1. A joins and measures `status_json` 50 times: bytes, ms (p50, p95), CPU per call.
2. A starts its LocalAPI (`tailscale_loopback`) and watches the bus with mask 53248
   (`InitialStatus|PeerChanges|PeerPatches`), and also polls `status_json` every 250 ms;
   every change each sees is logged with its time.
3. B1 joins, then logs out through its own LocalAPI (`POST /localapi/v0/logout`): when
   does each of A's two views see it appear, and disappear?
4. B2 joins, then closes without logging out: when does each view see it go offline, and
   (within 4 minutes) disappear? It is left for the control plane to delete: a closed
   ephemeral node cannot come back from its state ([[RUN-20261129-32fh13]]).
5. A logs out; the state is deleted.
Peers are matched by their MagicDNS label; times are from the start of each step (before `up`, logout or close).

## Success criteria
Positive (use the watch) if H1 holds: the stream works through the C API, sees all three
changes, and none later than the poll. Negative (poll) if the stream fails or misses
changes the poll sees. Either way the measured costs and delays set the poll interval, or
the resync interval for a watch that drops. Also to be weighed, not measured: the watch
puts a LocalAPI with full write access on a loopback TCP port guarded by a credential,
which sandhi would hold in memory only.

## Runs
One line per run after its link, what was tried and what it showed; `yajna validate`
rejects a bare link here. Metric runs also land in results.tsv.
- [[RUN-20261129-32fh13]] rogue, leoank: A watches and polls while B1 joins and logs out, B2 joins and closes: aborted, delays measured from `up` returning (after A had seen the join), and B2 could not come back to log out; the watch worked, joins were seen within 0.2 s, a logout or close took 16 s to show as offline and no removal came
- [[RUN-20261129-4ey3gr]] as 32fh13, delays from the start of each step, both views waited on together, B2 left to the control plane: the watch saw joins in 0.18 s and the 250 ms poll in 0.23 to 0.37 s, both saw a logout or close as offline 15 s later and no removal within 4 minutes; status_json 23 KB, 20 ms, 3.7 ms CPU
- [[RUN-20261129-4ey3gr]] compute run, not yet described

## Conclusion
H1 holds, H2 does not: the watch works and is never later than a poll; polling costs more
than predicted, though little at a sensible interval.

Through `tailscale_loopback` the watch delivered the baseline (all 21 peers) and every
change the poll saw, first ([[RUN-20261129-4ey3gr]]): a join in 0.18 s, before the joining
node's own `up` returned; offline 15 s after a logout or a close, the control plane's own
delay, which no client method shortens. Neither view saw a peer removed within 4 minutes:
a logged-out or vanished ephemeral peer stays in the list, offline, so `Online` and not
presence is what tells sandhi a peer is gone for now. `status_json` on leoank's 21 peers
is 23 KB, 20 ms and 3.7 ms of CPU a call, growing with the peer count: every 250 ms that
is 1.5% of a core, every 5 s under 0.1%. The watch cost 89 KB in 9 minutes, though each
join re-sent the whole peer list twice (~20 KB).

For sandhi (item 2.4), two designs fit; the owner chose the second (2026-11-30):
- **The watch.** Changes in 0.2 s at no polling cost. It puts tsnet's LocalAPI, with full
  write access (logout among it), on a loopback TCP port guarded by a 128-bit credential
  held in sandhi's memory, and a SOCKS5 proxy beside it; sandhi needs an HTTP client for
  the stream and a resync (`status_json`) when it drops.
- **`status_json` on demand** (the agent's recommendation; chosen). Read it at start, again on a
  DNS miss in the backend's domain (at most once a second, so a peer that has just joined
  resolves at once rather than caching an NXDOMAIN) and on a slow timer (~15 s, the
  control plane's own offline delay) for `Online` and renames. No listener, no new
  dependency, and it is what `whois` already calls; at 3.7 ms of CPU every 15 s it costs
  nothing, and a large tailnet would only make the timer slower.
Seen on the way: a closed ephemeral identity cannot come back from its state (`NeedsLogin`,
[[RUN-20261129-32fh13]], as [[RUN-20261127-j811rw]]); a dutavas that must survive restarts
is not ephemeral, as phase 1 found.
