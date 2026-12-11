---
id: EXP-20261211-bk7d7h
type: experiment
schema_version: 1
title: With a datagram socketpair patched into libtailscale for udp, are datagram boundaries kept both ways, and is a closed connection noticed, on darwin and Linux?
project: PRJ-0001
status: concluded         # planned | active | paused | concluded | abandoned
outcome: positive         # null | positive | negative | inconclusive | infra
influenced_by: [EXP-20261211-b9nsnw]
created: 2026-12-11
author: agent:claude
protocols: []
materials: []
tags: []
review: pending
---

## Question
[[EXP-20261211-b9nsnw]] found that libtailscale's stream socketpairs merge `udp` datagrams
both ways. The flake now patches libtailscale (`nix/libtailscale-udp-datagrams.go`, put in
front of `newConn` by `postPatch`): a udp `net.Conn` gets an `AF_LOCAL` socketpair that keeps
message boundaries, `SOCK_SEQPACKET` where the OS has it, else `SOCK_DGRAM` with buffers set
big enough for any UDP datagram, and copy loops that move one datagram per read and write;
when either loop stops, both ends close and `libtailscale.udp: closed` is logged. With it,
are boundaries kept both ways, datagrams up to 60000 bytes included, on darwin and on Linux;
what does a one-byte round trip cost; and is C closing its end noticed by the Go side?

## Hypothesis and predictions
H1: boundaries are kept both ways on both platforms. If true: A reads the ten datagrams as
ten reads of exactly the sizes sent, and B the three as 300, 300, 9000. If false: merged or
lost datagrams on one platform, pointing at its socketpair kind or buffer sizes.
H2: closing the C end is noticed: a `libtailscale.udp: closed` line in that identity's log
within 3 s. Predicted to hold with `SOCK_SEQPACKET` (Linux), where a closed peer reads as
EOF, and perhaps not with `SOCK_DGRAM` (darwin), where it may not.
Recorded too: which kind each platform got, the median round trip, a dial to a port with no
listener.

## Plan
1. [[RUN-20261211-bk7da0]], on rogue (darwin), by the agent: the probe of
   [[EXP-20261211-b9nsnw]] extended, its source under this page's folder, linked against the
   flake's patched libtailscale.
2. [[RUN-20261211-bk7dzr]], the same on ghost001 (Linux), built there from a copy of this
   tree, with ghost001's leoank key; aborted while building, and run instead on oppy as
   [[RUN-20261211-bv6azz]], with oppy's key.

## Success criteria
H1 holds if all reads are exact on both platforms. H2 holds on a platform if both closes
are logged there.

## Runs
One line per run after its link, what was tried and what it showed; `yajna validate`
rejects a bare link here. Metric runs also land in results.tsv.
- [[RUN-20261211-bk7da0]] rogue (dgram): every datagram exact both ways up to 60000 bytes, 0.4 ms round trips; closing an end not noticed in 3 s
- [[RUN-20261211-bk7dzr]] ghost001: aborted, its 4 cores still building the dev shell after 11 minutes
- [[RUN-20261211-bzh9ed]] rogue again, each end writing an empty datagram before closing: both closes noticed within 3 s
- [[RUN-20261211-bv6azz]] the same on oppy (x86_64 Linux, seqpacket): every datagram exact both ways, 0.4 ms round trips; both closes noticed within 3 s

## Conclusion
Draft by agent:claude, `review: pending`.

H1 holds: with the patch, tsnet's udp through libtailscale keeps every datagram whole in
both directions, ten from 10 to 60000 bytes in and three out, on darwin (`SOCK_DGRAM`) and on
Linux (`SOCK_SEQPACKET`), with one-byte round trips of 0.4 ms median between two identities
in one process. Accept also came at once (20 ms) where the unpatched run took 5.1 s; not
looked into.

H2 holds on Linux only, as predicted: there closing the C end reads as end of file on the Go
side, which closes the tsnet connection and logs it within 3 s. On darwin a datagram
socketpair carries no close, so the Go side holds the connection until the identity closes.
sandhi will end UDP flows itself (an idle timeout), so on darwin it needs a way to say so:
an empty datagram before closing its end, which the patch's loop already treats as the end,
at the cost of zero-length UDP datagrams, which then cannot be carried. Checked in
[[RUN-20261211-bzh9ed]]: with an empty datagram before each close, both closes were noticed
on darwin within 3 s.
