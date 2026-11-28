---
id: RUN-20261128-qgdgxn
type: run
schema_version: 1
kind: compute               # bench | compute | assembly | calibration
project: PRJ-0001
experiment: EXP-20261128-qg18as
protocols: []
status: done              # planned | in_progress | done | aborted
created: 2026-11-28
author: agent:claude
host: ghost001
script: notes/runs/RUN-20261128-qgdgxn/run.sh       # executable that re-creates this run, relative to the repo root
commit: 1720020272864f39f54365ce6fc9c49d3cf1b061
outputs:
  - path: notes/runs/RUN-20261128-qgdgxn/run.log
    sha256: a8bb28e8665c9db19a344f9d901a3a4b509653508ba0b16ceb8d888a257530e3
---

## Notes
On ghost001, driven from rogue: root makes a persistent TUN `sandhi-test` owned by ank
(`ip tuntap add … user`), with `198.19.0.1`, the route `198.19.0.0/16` and a rule at 5260
ahead of tailscaled's table 52; `nobody` tries to attach it; ank's `probe.py` attaches it
and answers `ping -c 3 198.19.0.7`. Everything is removed at the end. Run by the owner in a
terminal (`sudo` on ghost001) at 21:39Z; the scripts were committed after it, on top of
`commit`.
- `sandhi-test` made by root: `persist on user ank`; `ip route get 198.19.0.7` gives `dev
  sandhi-test src 198.19.0.1` through rule 5260, ahead of tailscaled's 5270.
- `nobody` attaching it: `EPERM`.
- ank's probe attached it unprivileged and answered all three pings (0.2 ms); 0% loss.
- **Not only our packets came in.** Between the pings the kernel and the host's daemons sent
  their own: IPv6 link-local traffic (the device got an `eui64` address), IGMP to
  `224.0.0.22`, mDNS to `224.0.0.251` and LLMNR to `224.0.0.252` (systemd-resolved, on by
  default per link). The stack must drop what is not for a peer, and neusis should make the
  device with IPv6 off and resolved's LLMNR and mDNS off on it.
- Cleanup removed the rule and the device.

## Reproduce
Run `script` from the repo root in the project's dev shell at `commit`; it must produce the
same outputs. Note here what it cannot control.

## Checklist
- [x] run by the owner, log recorded
