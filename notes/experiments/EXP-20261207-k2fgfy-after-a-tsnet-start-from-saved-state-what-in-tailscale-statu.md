---
id: EXP-20261207-k2fgfy
type: experiment
schema_version: 1
title: After a tsnet start from saved state, what in tailscale_status_json tells a peer list not yet known from a tailnet without the peer?
project: PRJ-0001
status: concluded         # planned | active | paused | concluded | abandoned
outcome: positive         # null | positive | negative | inconclusive | infra
influenced_by: []
created: 2026-12-07
author: agent:claude
protocols: []
materials: []
tags: []
review: pending
---

## Question
sandhi's DNS (item 2.6) answers NXDOMAIN for a name not on its backend's peer list. A
tsnet start from saved state returns from `tailscale_up` before the netmap names the peers
([[saarthi/EXP-20261112-rq8kgc]]); the DNS server's first live check on 2026-12-07 showed
it: after a restart `sandhi status` said `0 peers` and a real peer got NXDOMAIN, which
resolvers cache. sandhi should answer SERVFAIL (try again) while the list is not known, and
NXDOMAIN only once it is. What in `tailscale_status_json` (libtailscale `ac7ed43`,
tailscale v1.104.1) tells the two apart, and how long is the window?

## Hypothesis and predictions
H1: a field of the status flips when the netmap arrives, at the same poll as the peers
appear: `Self.InNetworkMap` from false to true, or `Peer` from null to an object. If true:
on every start from saved state, polled every 50 ms from before `tailscale_up`, the field
is false (or null) while `Peer` is empty and true from the first poll that lists peers,
and never true before. If false: no field changes with the peers, or one changes at
another time, and sandhi has to fall back on time (the backend's 30 s `SETTLING`) or on
the list having been non-empty once.

Also recorded: how long after `tailscale_up` returns the peers appear, on a fresh join
and on each restart.

## Plan
1. `netmapprobe` (sidecar `EXP-20261207-k2fgfy/netmapprobe/`, linking the flake's
   libtailscale as `peerprobe` did): one ephemeral identity on leoank with rogue's sandhi
   key. Round 0 joins fresh; rounds 1 to 3 close it and start again from its state
   without a key. Each round polls `status_json` every 50 ms for 20 s from just before
   `tailscale_up` and prints a line whenever any of these change: `BackendState`, `Peer`
   (null, or its count), `Self.InNetworkMap`, `Self.Online`, `Self.DNSName`, the number
   of `Health` messages, `CurrentTailnet` present; the top-level and `Self` keys once.
2. One run on rogue ([[RUN-20261207-k31pyh]]); the identity is closed at the end and left to the
   control plane.

## Success criteria
H1 holds if one field is in step with the peers on all four rounds; the run is infra if
the identity cannot join or restart.

## Runs
One line per run after its link, what was tried and what it showed; `yajna validate`
rejects a bare link here. Metric runs also land in results.tsv.
- [[RUN-20261207-k31pyh]] aborted: the probe closed the ephemeral identity between rounds,
  which logs it out, so the restarts sat in `NeedsLogin`; its fresh join is read all the same.
- [[RUN-20261207-k4j2pd]] one round per process, exiting without closing: `Self.Online` and
  the peers arrived together in all four rounds; `Self.InNetworkMap` was true from the
  netmap cache with no peers; one restart had no live netmap within 20 s.
- [[RUN-20261207-k4j2pd]] compute run, not yet described

## Conclusion
Positive, though not by the field predicted first. `Self.InNetworkMap` does not tell the
two apart: a start from tsnet's netmap disk cache sets it (with `BackendState` `Running`
and the identity's own name) within 63 ms, with no peers, and `tailscale_up` then returns
in 0.2 s. `Self.Online` does: it is false until the live netmap arrives and turned true at
the same 50 ms poll as the peers in every round, fresh or restarted
([[RUN-20261207-k4j2pd]]). `Peer` is null for exactly as long, but a tailnet with no other
machine would look the same. The window was 1.2 to 1.4 s on three starts, and over 20 s on
one restart from the cache, unexplained.

For sandhi (item 2.6): a backend's peer list counts as known only when the status says
`Self.Online`; until then a name not on the list gets SERVFAIL, which resolvers retry and
do not cache as a missing name, and NXDOMAIN only once the list is known. A name on a list
read before is still answered while the identity is offline. Seen on the way: closing an
ephemeral identity logs it out ([[RUN-20261207-k31pyh]]), which is why the closed
ephemeral identity of [[RUN-20261129-32fh13]] could not come back.
