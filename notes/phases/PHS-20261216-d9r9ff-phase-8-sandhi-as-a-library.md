---
id: PHS-20261216-d9r9ff
type: phase
schema_version: 1
title: "Phase 8: sandhi as a library"
project: PRJ-0001
status: planned           # planned | active | done | abandoned
since: null               # the commit it started at: yajna phase start
until: null               # the commit it finished at: yajna phase done
commits: []               # its work besides commits that change this page: yajna phase claim
created: 2026-12-16
author: agent:claude
tags: [library]
review: pending
---

## Goal
sandhi as a Rust library other apps embed, as Go apps embed tsnet: an app starts a node with
dutavas of its own on one or more networks and dials and listens by name in-process, with
no daemon, socket or root. An embedder pays only for what it turns on: each backend
(tailnet, iroh) and each front end (forwards, DNS, the TUN, the control socket) is a Cargo
feature of the one `sandhi` crate, and the core has none of them. The sandhi daemon and CLI
become one consumer of the library, in a binary crate of their own that turns on everything.
Consumers take it from git or the flake; a C interface for other languages comes later, on
top of this.

## Progress
One item per piece of work, ticked when it lands; add items as the plan grows and keep the
done ones. The project page's *Progress* lists this phase on one line.
- [ ] 8.1 What an embedder pays, before the boundaries are fixed: build a small embedder
  with each backend and front end alone and together, and measure dependencies, clean build
  time and binary size; and check that two nodes in one process, and a node beside the
  system's sandhi daemon on the same tailnet, each keep an identity of their own (an `EXP`
  with a run script)
- [ ] 8.2 The design, with the owner: the public API (a node built in code, `dial`,
  `listen`, `dial_udp`, `listen_udp`, `peers`, `ping` by name across its backends), the
  feature list and what the core keeps, the error type, which modules stay private, and how
  a consumer gets libtailscale from the flake; an ADR
- [ ] 8.3 The core without the TOML config: a builder in code for backends, names and
  domains; the router from it rather than from `Config`; keys, auth keys and state
  directories given as values or paths
- [ ] 8.4 Backends as features: `tailnet` (sandhi-tailnet and its Go archive an optional
  dependency) and `iroh` (iroh and its pinned selector); the core builds with neither
- [ ] 8.5 Front ends as features on the core: `forwards` (inbound to local addresses),
  `dns`, `tun` (with the address book), `control` (the socket's line protocol and the
  reports `sandhi` reads), and `config` (the TOML file, onto the builder)
- [ ] 8.6 The daemon and CLI move to their own binary crate (`sandhi` the command, with
  `show`, the client, clap and the log setup), turning on every feature; the flake's
  package, the home module and the system modules unchanged for neusis
- [ ] 8.7 The public surface: re-exports at the crate root, rustdoc on every public item
  with a crate-level example, internals private
- [ ] 8.8 Every feature alone and together builds, passes clippy and its tests, in the
  flake's checks
- [ ] 8.9 An example embedder in the repo (a small server reachable by name over iroh and a
  tailnet), and a page for consumers: the git or flake dependency and libtailscale for the
  `tailnet` feature

## Notes
Made on 2026-12-16 by the owner's word: "start a new phase: sandhi as a library. We want
sandhi to be embeddable by other apps like tsnet and similar things. We don't want to ship
one huge library, so breakdown features into optional things that can be set by the
consumer" ([[AGS-20261216-d9r7s5]]). The owner settled four questions then: Rust first, a C
interface later (not this phase); a tsnet-like core with the daemon's pieces as features on
it; features on one crate, not a crate per piece; from git and the flake only, not
crates.io. The items after 8.1 are a first plan, to be settled in 8.2.
