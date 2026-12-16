---
id: PHS-20261216-d9r9ff
type: phase
schema_version: 1
title: "Phase 8: sandhi as a library"
project: PRJ-0001
status: active
since: af75461909e851205777102c7f67cc10e38506b0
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
- [x] 8.1 What an embedder pays, before the boundaries are fixed: build a small embedder
  with each backend and front end alone and together, and measure dependencies, clean build
  time and binary size; and check that two nodes in one process, and a node beside the
  system's sandhi daemon on the same tailnet, each keep an identity of their own
  ([[EXP-20261216-dj0xab]], concluded positive as a draft 2026-12-16: the core 30 crates and
  0.7 MB, iroh +227 crates and +11.2 MB, tailnet +20.3 MB, each front end at most +0.4 MB
  but tun and dns 43 crates each; two leoank nodes in one process independent)
- [x] 8.2 The design, with the owner (2026-12-16): no default features; `tailnet`, `iroh`,
  `dns` and `tun` the features, forwards, the control socket and the config in the core;
  listening per backend; `io::Error` on the data path and an enum of sandhi's own for
  building and starting; the library never exits the process; ADR-0015
- [x] 8.3 The core without the TOML config: a builder in code for backends, names and
  domains; the router from it rather than from `Config`; keys, auth keys and state
  directories given as values or paths (2026-12-16: `Node`, `Builder`, `Secret`, `Error`;
  `sandhi up` is `Builder::from_config` and the front ends started on the node;
  `tests/node.rs` with and without iroh, and a smoke run of `up`)
- [x] 8.4 Backends as features: `tailnet` (sandhi-tailnet and its Go archive an optional
  dependency; a hung start an error, not an exit) and `iroh` (iroh and its pinned
  selector); the core builds with neither. The features and the core without them landed
  2026-12-16 (clippy clean on each alone); the exit on a hung start moved to the daemon
  with 8.3: the library reports `Error::Hung`, `sandhi up` exits 75 on it
- [x] 8.5 Front ends: `dns` and `tun` as features; forwards, the control socket's line
  protocol and reports, and the TOML config in the core (2026-12-16; the name lookup moved
  from `dns` to the core, which DNS answers from; the config onto the builder is 8.3's)
- [x] 8.6 The daemon and CLI move to their own binary crate (`sandhi` the command, with
  `show`, the client, clap and the log setup), turning on every feature; the flake's
  package, the home module and the system modules unchanged for neusis (`crates/cli`,
  `sandhi-cli`, 2026-12-16; `show` with it, the control client stays in the core)
- [x] 8.7 The public surface: re-exports at the crate root, rustdoc on every public item
  with a crate-level example, internals private (2026-12-16: the node, the backend trait
  and its types, the config and the control client documented under `missing_docs`; the
  daemon's insides `#[doc(hidden)]`, public for the command and tests only)
- [x] 8.8 Every feature alone and together builds, passes clippy and its tests, in the
  flake's checks (`checks.library-{core,tailnet,iroh,dns,tun}`; together is
  `checks.workspace`)
- [x] 8.9 An example embedder in the repo (a small server reachable by name over iroh and a
  tailnet), and a page for consumers: the git or flake dependency and libtailscale for the
  `tailnet` feature (`examples/hello.rs`, run on leoank 2026-12-16: one instance said
  hello to another as `sandhi-hello-a.home` and by its MagicDNS name; its iroh side not
  run live, as our relay serves the roster's ids only; `docs/library.md`)

## Notes
Made on 2026-12-16 by the owner's word: "start a new phase: sandhi as a library. We want
sandhi to be embeddable by other apps like tsnet and similar things. We don't want to ship
one huge library, so breakdown features into optional things that can be set by the
consumer" ([[AGS-20261216-d9r7s5]]). The owner settled four questions then: Rust first, a C
interface later (not this phase); a tsnet-like core with the daemon's pieces as features on
it; features on one crate, not a crate per piece; from git and the flake only, not
crates.io. The items after 8.1 are a first plan, to be settled in 8.2.
