---
id: EXP-20261207-rpp57b
type: experiment
schema_version: 1
title: Does tailscale_close end a hung tailscale_up, so one backend can start again from the same state in the same process?
project: PRJ-0001
status: concluded         # planned | active | paused | concluded | abandoned
outcome: negative         # null | positive | negative | inconclusive | infra
influenced_by: []
created: 2026-12-07
author: agent:claude
protocols: []
materials: []
tags: []
review: pending
---

## Question
In [[EXP-20261207-rc4pn4]] two of eight starts from saved state hung in `NoState`, and
`tailscale_up` did not return. In sandhi such a start leaves its backend joining until
`JOIN_LIMIT` (600 s). Exiting the process would let the service manager restart it, but
it cuts every other backend's connections and, with several backends, may loop; the owner
asked for the one backend to be restarted instead (2026-12-07). That needs the hung
instance gone: [[EXP-20261127-jwk3y3]] left a stuck `tailscale_up` to the process's end and
never tried `tailscale_close` on it, and `sandhi-tailnet` retries a given-up join only with
a new state directory, so that no two instances run with one node key. Does
`tailscale_close` (libtailscale `ac7ed43`, netmap cache off) end a hung start, and does a
new instance on the same state then come up?

## Hypothesis and predictions
H1: `tailscale_close` on a hung instance returns within a few seconds, its `tailscale_up`
returns with it, and a new instance on the same state joins as a healthy restart does. If
true: in part A (a start waiting for a login) close returns within 5 s and `up` returns
after it; in part B every hung start is closed within 5 s and the next start on the same
state lists its peers within 15 s. If false: close does not return, or `up` stays blocked,
or the next start on the same state hangs or fails.

## Plan
1. `closeprobe` (sidecar `EXP-20261207-rpp57b/closeprobe/`, built in the dev shell against
   the flake's libtailscale), [[RUN-20261207-rpp6vd]], on rogue with its sandhi key:
   - A: an ephemeral identity joins and is closed (which logs it out); a new instance on its
     state waits in `tailscale_up` for a login; it is closed after 5 s.
   - B: a non-ephemeral identity restarted in-process up to 25 times; a start with no
     `tailscale_up` in 15 s is closed and followed by another start on the same state.
     Stops after two hangs. It stays on leoank, offline, for the owner to delete.

## Success criteria
H1 holds if part A's close and `up` both return within 5 s and every hang in part B is
closed within 5 s and followed by a start that lists its peers. If part B sees no hang,
H1 is only tested on part A's kind of hang.

## Runs
One line per run after its link, what was tried and what it showed; `yajna validate`
rejects a bare link here. Metric runs also land in results.tsv.
- [[RUN-20261207-rpp6vd]] close returned at once but no hung `tailscale_up` returned after it;
  both hung starts were followed by a start on the same state that had its peers in 1.4 s.

## Conclusion
Negative for H1 as put, but the restart it was for works. `tailscale_close` returned at
once on every hung instance, a start waiting for a login and two starts hung in `NoState`,
yet none of their `tailscale_up` calls returned in the 30 s after it: close does not end a
hung start, and the thread blocked in it stays ([[RUN-20261207-rpp6vd]]). A new instance on
the same state, started right after the close, listed its peers in 1.4 s both times, as a
healthy restart does. Two hangs is a small sample, and whether a hung instance could still
come to life after its close, with the same node key as its successor, was not seen
either way. Part A's own fresh join did not come up in 30 s, one more of the evening's
stalled joins.

For sandhi: one backend can be restarted without the process. When its start makes no
progress (no `tailscale_up` and no peers for, say, 20 s), close the instance and start
another on the same state, with backoff; each such restart leaves one thread blocked for
good, so the retries need a ceiling, past which the process exits for the service
manager to restart it. In-process restarts that follow each other at once hung 2 of 5
times here, so the first retry should wait a few seconds.
