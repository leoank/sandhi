---
id: RUN-20261214-tabwrc
type: run
schema_version: 1
kind: compute               # bench | compute | assembly | calibration
project: PRJ-0001
experiment: EXP-20261214-ta810f
protocols: []
status: done              # planned | in_progress | done | aborted
created: 2026-12-14
author: agent:claude
script: notes/runs/RUN-20261214-tabwrc/run.sh # executable that re-creates this run, relative to the repo root
commit: 3c00c27fd80178e66a1b0345ff09e3eb9851b9f0
host: rogue
outputs:
  - path: notes/runs/RUN-20261214-tabwrc/run.log
    sha256: ee56af40f4c293809cbbbc8608796983d0d4c1ca9828787b63ab68a8fff7c734
---

## Notes
Run by the agent on rogue, 2026-12-15 00:08 UTC, against the deployed daemons (sandhi
`3c00c27` everywhere, neusis `f7b558f`; ghost001 deployed and the DNS record applied by the
owner minutes before). The script was uncommitted at `commit`, as written here.

- Every member homed on our relay, each pair online; every ping ends on a direct path to a
  public address (never 100.64/10, fd7a:115c:a1e0::/48 or 198.19/16). An earlier attempt of
  this script, 00:07 UTC, first contact for each pair, answered through the relay first
  (rogue→ghost001 101 ms, rogue→karkinos 199 ms, ghost001→karkinos 18.5 ms) and direct on the
  next probe (86, 117, 17 ms); this run's connections were already up, so direct at once.
- ssh by `<peer>.anklab-iroh` and by the TUN's `<peer>.anklab-iroh.internal` (198.19/16, ICMP
  answered at the path's round trip) ran a command on both peers.
- 64 MiB over ssh: ghost001 9.2 MB/s on anklab-iroh against 3.6 on leoank; karkinos 6.9
  against 2.1. leoank's path then (`sandhi peers -b leoank` just after): ghost001 relayed
  through DERP nyc, karkinos direct. So against a direct tailnet path iroh carried 3.3×.
- Surprises: rogue's ISP resolver (ask4) kept the NXDOMAIN it cached before the record
  existed (SOA negative TTL 1800 s), and gave it now and then even after; so rogue's daemon
  was not homed when it started (it retried and homed once the name resolved), and the
  script checks the relay by 1.1.1.1's answer. The earlier attempt also failed ssh by name:
  rogue's hand-written ~/.ssh/config does not include sandhi's config.d, so the script passes
  the ProxyCommand itself.
- Every public IPv4 address is written `<public-ip>` in the log.

## Reproduce
Run `script` from the repo root in the project's dev shell at `commit`; it must produce the
same outputs. Note here what it cannot control.

## Checklist
- [x] run, recorded, public addresses redacted 
