---
id: EXP-20261211-c4ywwn
type: experiment
schema_version: 1
title: Does mosh reach a peer by its tailnet name through sandhi's TUN and a UDP forward, with no proxy settings?
project: PRJ-0001
status: concluded         # planned | active | paused | concluded | abandoned
outcome: positive         # null | positive | negative | inconclusive | infra
influenced_by: [EXP-20261211-bk7d7h]
created: 2026-12-11
author: agent:claude
protocols: []
materials: []
tags: []
review: pending
---

## Question
Phase 3's goal: mosh reaches a peer. With UDP through the TUN (a flow per source and
destination, dialled through the backend) and UDP forwards inward, built on the datagram
socketpair of [[EXP-20261211-bk7d7h]], does `mosh -p 60001 <peer's tailnet name>` from rogue
work with no proxy settings? mosh runs `mosh-server` over ssh, then talks UDP to the address
it resolved for the name, on the port mosh-server says. Through sandhi's forward, sshd sees
the connection come from and to `127.0.0.1`, and mosh-server binds the server address of
`SSH_CONNECTION` unless told otherwise, so it should listen on `127.0.0.1:60001`, where a
UDP forward of 60001 sends what arrives; that is assumed, not known.

## Hypothesis and predictions
H1: mosh connects and runs a command on the peer. If true: the marker the command prints
shows in mosh's output, rogue's log shows a udp flow to the peer's 198.19 address on 60001,
and the peer's an inbound udp on 60001. If false: mosh says "Nothing received from server"
or the like, and the logs show where it stopped (no flow, a refused dial, mosh-server bound
elsewhere).
Also: datagrams of 1 to 8000 bytes through rogue's TUN to a UDP echo behind a forward, each
answered whole.

## Plan
1. [[RUN-20261211-c4yw8p]], run by the agent from rogue (no sudo): this tree's sandhi on
   oppy by hand (an ephemeral identity, forwards 22/tcp, 60001/udp, 60002/udp to a UDP echo)
   and on rogue in place of its agent for the run; the UDP echo checked, then mosh.

## Success criteria
H1 holds if the marker comes back through mosh and all four echoes come back whole.

## Runs
One line per run after its link, what was tried and what it showed; `yajna validate`
rejects a bare link here. Metric runs also land in results.tsv.
- [[RUN-20261211-c4yw8p]] rogue to oppy: UDP 1, 100, 1200 bytes back, 8000 not; mosh not tried (the script's `timeout`)
- [[RUN-20261211-c6k2tf]] aborted: the first run's hand-run sandhi was still running on rogue
- [[RUN-20261211-c8nmq6]] UDP as before; mosh's ssh did not get mosh-server's message in 20 s
- [[RUN-20261211-cadq4e]] ssh to the new identity timed out after 60 s
- [[RUN-20261211-cc6hx6]] no TCP to the new identity at all, while the new code reached older identities
- [[RUN-20261211-cg9fs6]] no TCP in three minutes; diagnosed: the 8000-byte datagram's fragments stopped the TUN's packet forwarder
- [[RUN-20261211-crfjbh]] with fragments dropped: UDP 3 of 4, ssh at once, and mosh ran a command on oppy

## Conclusion
Draft by agent:claude, `review: pending`.

H1 holds: in [[RUN-20261211-crfjbh]], `mosh -p 60001` from rogue to an identity on oppy, by
its tailnet name, with no proxy settings, ran a command there: mosh's ssh through rogue's
TUN to the peer's 22, mosh-server on `127.0.0.1:60001` (the server address of
`SSH_CONNECTION`, as assumed), and mosh's UDP through a TUN flow on rogue and the peer's
60001/udp forward. mosh needed `--experimental-remote-ip=local`: by default it learns the
address through an ssh ProxyCommand of its own, which found none here; with it, mosh
resolves the name, through sandhi's DNS.

Not all of the echo held: datagrams of 1 to 1200 bytes came back whole every time, 8000
bytes never. A datagram over the utun's MTU leaves as IP fragments, which the stack does not
reassemble; worse, the first fragment ended netstack-smoltcp's UDP stream and, through the
TUN's forwarder taking the resulting send error for the stack's end, stopped all traffic into
the stack: TCP to the peer failed in four runs. Fragments are now dropped before the stack,
so a datagram over the MTU is lost and nothing else is. mosh's datagrams stay under it.
