---
id: RUN-20261211-crfjbh
type: run
schema_version: 1
kind: compute               # bench | compute | assembly | calibration
project: PRJ-0001
experiment: EXP-20261211-c4ywwn
protocols: []
status: done              # planned | in_progress | done | aborted
created: 2026-12-11
author: agent:claude
script: notes/runs/RUN-20261211-crfjbh/run.sh           # executable that re-creates this run, relative to the repo root
commit: ee26b1d57b39e9ba2e605075f2709fe5d5f246e4
host: rogue
outputs:
  - path: notes/runs/RUN-20261211-crfjbh/run.log
    sha256: b7bd01195f1886df031353d2157ffae2b1f8f3b1f3ab5c4d35feba9ce1c52f9d
---

## Notes
Run by the agent from rogue, 2026-12-11 11:37 UTC, with the fragment fix; this tree's sandhi
on rogue and on oppy (`sandhi-exp-mosh-2868`, ephemeral). UDP to the echo through rogue's
TUN: 1, 100, 1200 bytes back whole (339 ms the first, then 85 to 90 ms); 8000 bytes not
back (its fragments are dropped now). Then three ssh banners through the TUN, each at once.
mosh: `mosh -p 60001 --experimental-remote-ip=local ank@sandhi-exp-mosh-2868.tail73031.ts.net`
ran `echo MOSH-REACHED-$(hostname)` on oppy and printed `MOSH-REACHED-oppy`, exit 0 after
5 s. rogue logged TCP flows to 22 (mosh's ssh among them) and a udp flow to 60001; oppy an
inbound on 22 and an inbound udp on 60001 from `sandhi-rogue`. rogue's agent and oppy's
directory were back as before at the end.

## Reproduce
Run `script` from the repo root in the project's dev shell at `commit`; it must produce the
same outputs. Note here what it cannot control.

## Checklist
- [ ] 
