---
id: EXP-20261207-kcqt92
type: experiment
schema_version: 1
title: Does netstack-smoltcp through tun-rs carry TCP and UDP on a utun descriptor handed over by the root helper on rogue?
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
[[EXP-20261128-r57nww]] chose netstack-smoltcp 0.2.5 with tun-rs 2.8.18 for the TUN front
end (item 2.7) from a bench on ghost001's Linux TUN, and left darwin unchecked. On rogue
the device is a `utun` made by a root helper and passed to the daemon over a unix socket
([[EXP-20261128-qg18as]]). A `utun` prefixes each packet with a 4-byte address family,
which tun-rs strips and adds by default on a descriptor it is given (`Tun::new` sets
`ignore_packet_information`), and macOS's TCP and its loopback differ from Linux's. Does
the same stack carry the same traffic on rogue?

## Hypothesis and predictions
H1: netstack-smoltcp through tun-rs's `AsyncDevice::from_fd` on the helper's `utun`
carries TCP on every port both ways, intact, many flows at once, and UDP. If true: the
bench of [[EXP-20261128-r57nww]] on rogue (ports 8080, 18080 and 50000, since rogue
refuses an unprivileged bind below 1024 on loopback) passes T1 on all three ports, moves
512 MiB each way intact at well over the ~50 MB/s a tsnet dutavas carries, completes 200
concurrent 1 MiB flows, and echoes 100 of 100 UDP datagrams. If false: flows are not
accepted (the family header mishandled), stall, or come back corrupt.

## Plan
1. `stackprobe` from [[EXP-20261128-r57nww]], copied to the sidecar
   `EXP-20261207-kcqt92/stackprobe/` with one change: `--fd-from SOCKET` takes the device
   from the helper (SCM_RIGHTS) instead of opening a Linux TUN by name, and keeps the socket
   open, as the helper deletes its route when the caller hangs up. `bench.py` likewise,
   with `--ports` and the probe's memory from `ps` instead of `/proc`.
2. The helper is [[RUN-20261128-qge0dd]]'s `utun_helper.py`: a `utun`, `198.19.0.1`, the
   route `198.19.0.0/16`, the descriptor to ank's uid only.
3. One run on rogue ([[RUN-20261207-kdf0pe]]), started by the owner in a terminal (`sudo` for the helper).

## Success criteria
H1 holds if T1 passes on 3 of 3 ports, T2 is intact both ways, T3 is 200 of 200 and UDP
100 of 100. Throughput and memory are recorded, not judged.

## Runs
One line per run after its link, what was tried and what it showed; `yajna validate`
rejects a bare link here. Metric runs also land in results.tsv.
- [[RUN-20261207-kdf0pe]] rogue, the helper's `utun`: every test passed; 696 MB/s down, 83 MB/s
  up, 200 flows in 5.3 s, UDP 100 of 100.

## Conclusion
Positive: H1 holds. netstack-smoltcp 0.2.5 through tun-rs 2.8.18 on the root helper's
`utun` carried TCP on all three ports both ways, 512 MiB each way intact, 200 concurrent
flows and 100 of 100 UDP datagrams ([[RUN-20261207-kdf0pe]]). tun-rs took the descriptor
with `AsyncDevice::from_fd` and handled the `utun`'s family header unasked. Uploads were
slow next to ghost001's (83 against 495 MB/s) and the 200 flows took 5.3 s against 0.85 s,
unexplained; both are still above what a tsnet dutavas carries (~50 MB/s), which bounds
sandhi's throughput anyway.

For sandhi (item 2.7): one front end for both platforms, the device as a descriptor: on
Linux opened by name (`sandhi0`, made by neusis), on darwin received from the helper
(2.8). Worth a look when sandhi runs: the darwin upload rate, and memory measured by
sandhi itself rather than read off `ps`.
