---
id: RUN-20261209-psgsrk
type: run
schema_version: 1
kind: compute               # bench | compute | assembly | calibration
project: PRJ-0001
experiment: EXP-20261209-psg601
protocols: []
status: done              # planned | in_progress | done | aborted
created: 2026-12-09
author: agent:claude
script: notes/runs/RUN-20261209-psgsrk/run.sh           # executable that re-creates this run, relative to the repo root
commit: 2d9463451968df35fae39d66f56764ab10c5e224
host: rogue
outputs:
  - path: notes/runs/RUN-20261209-psgsrk/run.log
    sha256: 7c0745d2bc477c45afa6b8f2a45c2cbd32c7c8cb00bdf25928412a30b815e7e8
---

## Notes
For the owner to run in a terminal (`sudo`). Three rounds of a store entry and a file with
a HUP, alternating, each on a fresh domain; a stand-in answers A queries on the port with
`198.19.0.9`. The store entry's key is a fresh `State:/Network/Service/<uuidgen>/DNS`.

Run by the owner on rogue, 2026-12-09 21:29 UTC, 21 h after a reboot (2026-12-08 23:25;
before it, configd and mDNSResponder had run since 2026-08-16, through every earlier run).

| round | way   | listed s | lookup s | answer     | dropped s |
|-------|-------|----------|----------|------------|-----------|
| 1     | store | 0.21     | 0.06     | 198.19.0.9 | 0.22      |
| 1     | file  | 0.22     | 0.05     | 198.19.0.9 | 0.10      |
| 2     | store | 0.19     | 0.04     | 198.19.0.9 | 0.19      |
| 2     | file  | 0.07     | 0.06     | 198.19.0.9 | 0.07      |
| 3     | store | 0.20     | 0.05     | 198.19.0.9 | 0.20      |
| 3     | file  | 0.08     | 0.05     | 198.19.0.9 | 0.08      |

Both ways honoured the port (`port : 53153` listed, and each lookup got the stand-in's
answer). The store entry is listed as `Supplemental` with `order 101600`; the file without
the flag. On each store entry mDNSResponder at once asked the port for
`lb._dns-sd._udp.<domain>` (PTR) and `_dns.resolver.arpa` (SVCB); on each file only the
latter, with the lookup. Nothing was left behind.

## Reproduce
Run `script` from the repo root in the project's dev shell at `commit`; it must produce the
same outputs. Note here what it cannot control.

## Checklist
- [ ] 
