---
id: EXP-20261216-dj0xab
type: experiment
schema_version: 1
title: what each of sandhi's pieces costs an embedder alone and together, and whether nodes side by side keep identities of their own
project: PRJ-0001
status: concluded         # planned | active | paused | concluded | abandoned
outcome: positive         # null | positive | negative | inconclusive | infra
influenced_by: []
created: 2026-12-16
author: agent:claude
protocols: []
materials: []
tags: [library, phase-8]
review: pending
---

## Question
Phase 8 ([[PHS-20261216-d9r9ff]]) makes sandhi a library whose backends and front ends are
Cargo features of one crate, with a tsnet-like core. Before the boundaries are fixed (8.2):

- **Q1.** What does each piece cost an embedder, alone on the core and all together: the
  crates it pulls in, a clean release build's time and the stripped binary's size? The
  pieces: the core (tokio, serde, tracing, futures, bytes, anyhow), `iroh` (iroh 1.7.0 with
  `unstable-custom-transports`), `tailnet` (sandhi-tailnet and libtailscale's archive),
  `tun` (netstack-smoltcp and tun-rs), `dns` (hickory-proto), `control` (serde_json),
  `config` (toml) and the CLI's own (clap, tracing-subscriber).
- **Q2.** Do two tailnet nodes in one process, on the same tailnet, each keep an identity of
  their own (their own state, name and address), reach each other by name, and live beside
  the system's sandhi daemon on that tailnet without disturbing it? sandhi runs two tailnets
  in one process today (leoank and runxi), never two nodes of one. For iroh, two endpoints in
  one process are already tested (`crates/sandhi/tests/iroh.rs`, three in one).

## Hypothesis and predictions
H1: the backends are the cost and the front ends are cheap, so the backend features matter
most; the front ends still split along their dependencies.

1. The core alone: about 40 crates, under 1 MB.
2. `iroh`: the most crates (~250 more) and the longest Rust build; +8 to 15 MB.
3. `tailnet`: few Rust crates, but the largest binary (Go's runtime and tailscale), +20 MB
   or more; its Go build is the flake's and not counted here (the archive's size is noted).
4. `tun`: 30 to 60 crates, +1 to 2 MB. `dns`: ~20 crates, about +1 MB.
5. `control`, `config` and the CLI's: under 25 crates and under 1 MB each.
6. All together costs less than the sum (shared crates).

If the front ends turn out as costly as a backend, they stay apart as planned; if each is
tiny, some may be merged into the core in 8.2 (fewer features to test).

H2: two tailnet nodes in one process are independent.

7. Two ephemeral nodes on leoank (`sandhi-exp8-a`, `sandhi-exp8-b`, state in directories of
   their own) both come up, with different addresses, neither of them `sandhi-rogue`'s.
8. `a` dials `b` by name to a port `b` listens on, and the bytes come back; the same from
   `b` to `a`.
9. Both dial `sandhi-rogue` (the system daemon) on 22 and read sshd's banner, and the
   daemon's `sandhi status` shows leoank ready at the same address before and after.

If 7 or 8 fails, libtailscale's state is shared in a process and the library allows one
tailnet node per network per process (to be written into the API).

## Plan
1. `embedcost/`, a crate with a feature per piece: each pulls in the piece's crates and its
   `main` calls each piece's entry point (behind an argument never given) so the linker keeps
   it. The run script builds it once per feature on the core and once with all, each in a
   fresh target directory (clean release, stripped), recording crates (`cargo tree`), build
   seconds and binary bytes.
2. `twonodes/`, a binary on the `sandhi` crate starting two `TailnetBackend`s on leoank,
   ephemeral, with leoank's auth key file (read by the program, never printed), state in
   fresh temporary directories; it checks 7 to 9 and prints what it saw. The script reads
   `sandhi status` before and after.
3. On rogue (darwin, aarch64), in the dev shell, with public addresses redacted in the log.

## Success criteria
- Q1: every configuration builds and the table has crates, seconds and bytes for each.
- Q2: predictions 7 to 9 are answered yes or no, with what was seen.
## Runs
One line per run after its link, what was tried and what it showed; `yajna validate`
rejects a bare link here. Metric runs also land in results.tsv.
- [[RUN-20261216-dj95vm]] on rogue: each piece on the core and all together, built clean;
  two ephemeral leoank nodes in one process beside the daemon. iroh +227 crates and
  +11.2 MB, tailnet +20.3 MB, each front end at most +0.4 MB (the CLI's +1.1 MB); the two
  nodes independent, by name both ways, the daemon undisturbed
- [[RUN-20261216-dj95vm]] compute run, not yet described

## Conclusion
Written when status becomes `concluded`; an agent's draft waits for a human to approve it.

Draft (agent:claude, 2026-12-16), positive:

- **The backends are the cost (predictions 1 to 3 held).** The core is 30 crates and
  0.7 MB. iroh adds 227 crates, 30 s of a clean build and 11.2 MB; tailnet adds only 5 Rust
  crates but 20.3 MB (Go's runtime and tailscale, from a 26.8 MB archive). Together they are
  nine tenths of the 34.1 MB with everything on.
- **The front ends are cheap in bytes, not all in crates (4, 5 partly).** `tun` and `dns`
  add 0.4 MB each but 43 crates each (more than the ~20 predicted for DNS); `control` and
  `config` add 3 and 6 crates and 0.1 to 0.2 MB; the CLI's clap and log setup 26 crates and
  1.1 MB. Pieces share little (6): all is about the sum.
- **Nodes side by side are independent (7 to 9 held).** Two nodes of one tailnet in one
  process came up with their own state and addresses in 0.8 s, reached each other by name
  both ways, and reached the system daemon's node, whose state did not change.

For 8.2: `iroh` and `tailnet` must be features, off unless asked for; `tun` and `dns` are
worth features for their crates (and the TUN for the root it needs), `control` and `config`
mostly for what they mean rather than what they cost, and the CLI's crates belong in the
binary crate. A node may hold several nodes of one network, so the API need not forbid it.
Two things the library must handle that the daemon does not: a few of tsnet's lines at start
reach the embedder's stderr (the rest goes to `tsnet.log` beside the state), and the
daemon's exit on a hung tailnet start is not a library's to make (the error goes to the
caller).
