---
id: EXP-20261128-r57nww
type: experiment
schema_version: 1
title: "Which userspace stack carries sandhi's TUN flows: ipstack or netstack-smoltcp, for TCP on every port and UDP, correctly and fast enough?"
project: PRJ-0001
status: concluded         # planned | active | paused | concluded | abandoned
outcome: positive         # null | positive | negative | inconclusive | infra
influenced_by: [EXP-20261128-qg18as]
created: 2026-11-28
author: agent:claude
protocols: []
materials: []
tags: []
review: pending
---

## Question
ADR-0008's TUN needs a userspace TCP/IP stack in the daemon: every flow the kernel routes
into `198.19.0.0/16`, on any port, has to come out as a tokio stream sandhi can splice to a
dutavas's dial, and later UDP the same way. Which of the two maintained crates that do
exactly this should sandhi build on?
- **ipstack** 1.0.1 (Apache-2.0): its own TCP over etherparse; takes the device as one
  `AsyncRead + AsyncWrite`, yields `IpStackStream::{Tcp, Udp, …}`.
- **netstack-smoltcp** 0.2.5 (MIT or Apache-2.0): smoltcp underneath; the stack is a
  `Stream`/`Sink` of packets, with a `TcpListener` of tokio streams and a UDP socket of
  `(payload, local, remote)` messages.
Raw smoltcp (what [@rayfish] drives by hand, TCP and IPv6 only) is the fallback if neither
holds; its driver is ours to write, so it is not a candidate here.

## Hypothesis and predictions
H1: both carry TCP on any port and UDP correctly; they differ in throughput, in behaviour
under many concurrent flows, and in how much code sandhi needs around them. If H1 holds we
expect every transfer's sha256 to match on every port tried, in both directions, for both
stacks, a UDP echo to come back, and throughput far above what a tailnet carries (a
dutavas over tsnet does tens of MB/s at best, so a stack above ~100 MB/s is not the
bottleneck). If it fails we expect a stack to lose or corrupt data, stall on large or
concurrent transfers, or drop UDP, which rules it out.

## Plan
On ghost001 (aarch64, 4 cores), in a user and network namespace (`unshare --user
--map-root-user --net`): root inside it makes a TUN without sudo, nothing leaves it, and no
tailnet is joined. Inside, a TUN `sandhi0` with `198.19.0.1/32` and the route
`198.19.0.0/16`, as ADR-0008 lays it out.
1. `stackprobe` (Rust, this experiment's directory) attaches the TUN through tun-rs
   (`AsyncDevice::from_fd`, as sandhi would with a descriptor from neusis or the helper) and
   runs one stack, chosen by `--stack ipstack|netstack`. It stands in for the router: a TCP
   flow to `198.19.0.7:P` is spliced to `127.0.0.1:P`, a UDP datagram to `198.19.0.7:P` is
   sent to `127.0.0.1:P` and the answer written back. Both stacks get the same harness: the
   device behind two channels, the splice by `copy_bidirectional`.
2. `bench.py` serves on `127.0.0.1` (TCP on 80, 8080 and 50000: `GET n` returns n
   deterministic bytes, `PUT n` reads n bytes and returns their sha256; UDP echo on 5300)
   and drives, as an ordinary client of `198.19.0.7`:
   - T1 correctness, every port: 1 MiB down and up on each of 80, 8080, 50000, sha256
     checked;
   - T2 throughput: 512 MiB down, then 512 MiB up, one flow, MB/s;
   - T3 concurrency: 200 flows at once, 1 MiB down each, all checked, wall time;
   - T4 UDP: 100 datagrams of 1200 bytes to `198.19.0.7:5300`, how many come back intact;
   - after T3, the probe's RSS and thread count.
   It prints one `===RESULT===` line per stack.
3. The same with each stack, one after the other, release builds; the build records
   rustc, the crates' resolved versions and the dependency count.

## Success criteria
A stack is eligible if T1 and T4 pass in full and T3 completes with every flow intact.
Among eligible stacks, choose the one with the higher T2 throughput unless it is below
~100 MB/s or the other needs clearly less code; if both are eligible and close, prefer the
one whose UDP and TCP come out as tokio streams with the least glue. If neither is
eligible: raw smoltcp, a third run. Darwin is not tested here: the chosen stack is checked
on rogue's `utun` through the helper of [[EXP-20261128-qg18as]] before item 2.7.

## Runs
One line per run after its link, what was tried and what it showed; `yajna validate`
rejects a bare link here. Metric runs also land in results.tsv.
- [[RUN-20261128-rft5fc]] ipstack: every server-to-client transfer stalled and was reset after 60 s, on every port and all 200 flows; upload 102.7 MB/s; UDP 100/100
- [[RUN-20261128-rfta79]] netstack-smoltcp: all passed; 477 MB/s down, 495 up, 200/200 flows in 0.85 s, UDP 100/100; 172 MB resident with default buffers
- [[RUN-20261128-rftf2b]] ipstack with TCP window scaling off: the same stall, so window scaling is not its cause

## Conclusion
netstack-smoltcp; H1 does not hold for ipstack.

netstack-smoltcp 0.2.5 carried TCP on every port tried, both ways, intact, at 477 MB/s down
and 495 MB/s up through a TUN (a third of the harness's own ceiling, and ten times what a
tsnet dutavas carries), 200 concurrent flows in under a second, and UDP
([[RUN-20261128-rfta79]]). ipstack 1.0.1 accepted flows on every port and carried UDP and
uploads, but no data from the server ever reached the client: every such flow stalled and
was reset after 60 s ([[RUN-20261128-rft5fc]]); turning window scaling off changed nothing
([[RUN-20261128-rftf2b]]). Its cause was not found; it may be a bug or a use the crate
does not expect, but its upload at ~100 MB/s alone would put it behind.

For sandhi: build the TUN front end on netstack-smoltcp with tun-rs. Its TCP flows come as
tokio `AsyncRead + AsyncWrite` from a `TcpListener` stream, its UDP as `(payload, local,
remote)` messages, the device as a `Stream`/`Sink` of packets, so the glue is the ~70 lines
of `stackprobe`. To watch: 172 MB resident after 200 flows with the default buffers, to be
sized for sandhi; it pulls 62 crates, smoltcp among them. Not yet checked: darwin, on
rogue's `utun` through the helper, before item 2.7.
