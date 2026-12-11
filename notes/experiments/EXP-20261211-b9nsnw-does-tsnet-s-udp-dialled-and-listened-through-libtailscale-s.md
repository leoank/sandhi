---
id: EXP-20261211-b9nsnw
type: experiment
schema_version: 1
title: Does tsnet's udp, dialled and listened through libtailscale's C API, keep datagram boundaries both ways between two dutavas?
project: PRJ-0001
status: concluded         # planned | active | paused | concluded | abandoned
outcome: positive         # null | positive | negative | inconclusive | infra
influenced_by: []
created: 2026-12-11
author: agent:claude
protocols: []
materials: []
tags: []
review: pending
---

## Question
Phase 3 carries UDP through sandhi's TUN: each UDP flow from the stack dialled through the
peer's dutavas, and UDP forwards published inward. libtailscale's C API takes `"udp"` for
`tailscale_dial` and `tailscale_listen`, but it hands every connection to C as one end of an
`AF_LOCAL` `SOCK_STREAM` socketpair (`fd_other.go`, `newConn` in `tailscale.go`, `ac7ed43`)
and copies between it and the Go `net.Conn` with `io.CopyBuffer`. A stream has no message
boundaries, so datagrams may be merged or split on the way through. Does a `udp` dial from
one dutavas reach a `udp` listener on another, does `tailscale_accept` give a connection
for it, and are datagram boundaries kept in each direction?

## Hypothesis and predictions
H1: boundaries are lost. If true: B's eight datagrams written back to back reach A in fewer
reads than eight, some read holding two fills; or A's two 300-byte writes reach B as one
600-byte read. Then libtailscale needs a change (a `SOCK_SEQPACKET` or `SOCK_DGRAM` pair for
`udp`, patched in at build as the netmap cache is) or another way to UDP. If false: eight
reads in, two out, and the C API serves as is.
Recorded too: whether listen and accept work for `udp` at all, how an 8000-byte datagram
fares, the round-trip time of a one-byte echo, and what a dial to a port with no listener
does.

## Plan
1. [[RUN-20261211-b9nsvt]], run by the agent on rogue (no sudo): `udpprobe`, two ephemeral
   identities in one process on leoank, A listening on udp 7000 and B dialling it, through
   the flake's libtailscale. The probe's source is under this page's folder.

## Success criteria
H1 holds if any read on either side holds more than one datagram's fill, or fewer reads
than datagrams arrive in total with all bytes there.

## Runs
One line per run after its link, what was tried and what it showed; `yajna validate`
rejects a bare link here. Metric runs also land in results.tsv.
- [[RUN-20261211-b9nsvt]] udpprobe on rogue: listen, dial and accept work for udp (accept 5.1 s after the first datagram); eight datagrams in arrived as two reads (6210 and 8000 bytes), two out as one 600-byte read

## Conclusion
Draft by agent:claude, `review: pending`.

H1 holds: through libtailscale's C API as built, tsnet's udp loses datagram boundaries both
ways. Seven datagrams written back to back left B as one 6210-byte datagram, and two from A
reached B as one 600-byte read. The calls themselves work: a udp listener accepts a
connection for a dialling peer (after 5.1 s here) and a dial returns at once, even to a port
with no listener, where the datagram simply goes nowhere.

So sandhi cannot carry UDP through the C API unchanged. The next step is a libtailscale
change, applied at build as the netmap cache one is: for `udp`, hand C an `AF_LOCAL`
datagram socketpair (`SOCK_DGRAM` or `SOCK_SEQPACKET`) instead of a stream one, so each
read and write on either side is one datagram. That wants its own experiment, with the
round trips measured properly (the probe's were void here).
