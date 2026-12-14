---
id: RUN-20261211-rqnqxm
type: run
schema_version: 1
kind: compute               # bench | compute | assembly | calibration
project: PRJ-0001
experiment: EXP-20261211-rnzq5h
protocols: []
status: done              # planned | in_progress | done | aborted
created: 2026-12-11
author: agent:claude
script: notes/runs/RUN-20261211-rqnqxm/run.sh           # executable that re-creates this run, relative to the repo root
commit: 6cf76fd4e54df3873760541ead766a903ed622e3
host: rogue
outputs:
  - path: notes/runs/RUN-20261211-rqnqxm/run.log
    sha256: 4f14299f32aec43a926ba02baf3e897f4758400d60568cbd92931d45e478a1f6
---

## Notes
2026-12-11, 22:31–23:20 UTC, rogue (on a Cambridge network, 131.111.184.30) to ghost001
(OCI, 129.80.54.71) and karkinos (lab, 128.10.127.250); iroh 1.7.0, the N0 preset, n0's
us-east relay for both. From `run.log`:

| | ghost001 | karkinos |
|---|---|---|
| connected, by id alone | 0.41 s (relay) | 0.42 s (relay) |
| IP path selected | 0.5 s: the runxi address 100.118.38.46, then 129.80.54.71 at 3.0 s | 0.5 s: the runxi address 100.117.220.62, then 128.10.127.250 at 3.0 s |
| sshd banner through a stream | 95 ms | 114 ms |
| ssh session (`dial` as ProxyCommand) | works | works |
| 64 MiB, direct | 6.7 s, 10.0 MB/s | 567 s, 0.1 MB/s |
| 64 MiB, relay only | 539 s, 0.1 MB/s | 539 s, 0.1 MB/s |
| datagrams of 1000 B, direct | 100/100, median 82 ms | 98/100, median 102 ms |
| datagrams, relay only | 100/100, 84 ms | 100/100, 102 ms |
| max datagram size | 1414 | 1414 |
| a second connection | 85 ms, straight to the direct path | 105 ms |

Each serving endpoint advertised every interface address: its runxi tailnet address, its
private ones and, on ghost001, `198.19.0.1`, sandhi's own TUN.

What it cannot show: why karkinos's direct transfer ran at the relay's speed (the bytes on
each path are not printed; a follow-up looks), and the throughput through n0's relay is
theirs to limit and may change.

## Reproduce
Run `script` from the repo root in the project's dev shell at `commit`; it must produce the
same outputs. Note here what it cannot control.

## Checklist
- [x] the probe built here, on ghost001 (aarch64) and karkinos (x86_64)
- [x] direct and relay-only probes to each, and ssh through a stream
- [x] serve stopped on both peers at the end 
