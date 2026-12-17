# sandhi - reach every network from every machine: architecture

The design of the code for [[PRJ-0001]]. Decisions with their alternatives are recorded one
per file in `decisions/`; this document says how the pieces fit and links them.

## Goals and constraints
- A machine reaches the peers of several networks at once by name, and is reachable in
  each of them, without switching its system tailnet (ADR-0001).
- Tailnets first; nothing above the backend layer may assume a tailnet.
- Coexists with a system tailscaled: never claims its tailnet's domain (ADR-0003), never
  touches its state.
- Configured by neusis on every machine; auth keys come from agenix secrets.
- Out: a gateway for devices with nothing installed, phones (saarthi embeds its own
  identity), exit nodes and subnet routes.

## Data model
- **Backend**: one network this machine is a member of, by name (`leoank`, `runxi`). Owns
  one or more DNS domains (`tail27b080.ts.net`); a domain is owned by one backend only.
  It also owns `<backend>.internal`, sandhi's own names for its peers: `<peer>.leoank.internal`
  is the peer whose name on the network starts with that label (ADR-0012).
- **Dutavas** (दूतावास, an embassy): the machine's identity on one backend, which dials
  out for it and receives callers on its behalf (ADR-0001). For a tailnet it is a tsnet
  identity; its state (the node key) lives in its own directory and is the only thing
  that is not rebuildable: losing it costs a new device and a new key. For an iroh
  backend (phase 7, ADR-0014) it is an iroh endpoint with the machine's key from agenix,
  homed on the backend's one relay, with no address lookup; the roster in the config names
  the members by endpoint id, only they may call, and a path selector keeps its data off
  tailnet and TUN addresses. Its peers are other sandhi daemons only. `sandhi key new`
  makes a key straight into an agenix secret (as agenix's editor) and prints its id;
  `sandhi key id` gives the id of a key.
- **Peer**: a machine on a backend, by name; the list comes from the backend and is
  derived, read again at start, every 15 s and on a name not on it
  ([[EXP-20261129-32esk5]]).
- **Target**: (backend, peer, port), what a front end asks the router for.
- **Router**: between the front ends and the backends, not a front end itself. It picks the
  backend that owns a name (ADR-0001) and decides whether a flow may happen, in, out or
  across (ADR-0016); inbound flows pass through it on their way from a backend to a forward
  or a listener. Its mode and decisions are its own report (`status`'s `router`), beside the
  backends and the front ends, never among the front ends.
- **Forward**: (backend, port) to a local address, published inward; or to a name another
  backend owns (`22 → karkinos.anklab-iroh:22`), which bridges the two, each flow decided
  as `across` (ADR-0016). A forward never points back into its own backend.
- **Address**: an address in the TUN's range `198.19.0.0/16` bound to one (backend, peer),
  derived and saved so it survives restarts (phase 2, ADR-0008): the pair's hash picks it,
  the next free one on a collision, and `<state dir>/addresses` keeps it.

## Components

```mermaid
flowchart LR
  ssh[ssh ProxyCommand] --> connect[sandhi connect]
  connect -- unix socket --> router
  prog[any program] -- DNS --> dns[DNS server]
  prog -- packets to 198.19.x --> tun[TUN and userspace stack]
  tun --> router
  router --> ts1[dutavas on leoank]
  router --> ts2[dutavas on runxi]
  ts1 -- inbound --> router
  ts2 -- inbound --> router
  router -- forwards --> local[local services: sshd, saarthi]
```

- `sandhi up` is the daemon: it starts every backend's dutavas, the router, the forwards and the
  front ends. One per user on shared machines (ADR-0001).
- `sandhi connect <host> <port>` speaks to the daemon over a unix socket and splices
  stdio, for ssh's `ProxyCommand` and `git` over ssh (phase 1).
- The other commands ask the daemon over the same socket and print its JSON as tables
  (`crates/cli`'s `show.rs`: one look for all, colour only on a terminal and never with `NO_COLOR`), or
  as it came with `--json` (phase 6, ADR-0013): `sandhi status` (a line per backend and
  front end), `backends`, `peers [--backend b]` (every machine across backends with its
  status, path, traffic and TUN address), `peer <name>`, `ping <name>` (disco probes until
  direct, each saying the way it went) and `frontends` (each front end's state, detail and
  counters since start, `frontend.rs`).
- The DNS server (`dns.rs`, UDP on `127.0.0.1:53053` by default, the config's `dns`): a
  peer's name gets its address in the range, other types an empty answer, a name not on
  the list NXDOMAIN, SERVFAIL while the list is not known yet, names no backend owns
  REFUSED (ADR-0003). Names under `<backend>.internal` the same, with the same address as
  the peer's network name (ADR-0012). When the machine is on a backend's network outside
  sandhi too (a peer holds one of its interface addresses: the system tailscaled on that
  tailnet), sandhi logs it at ready and `sandhi backends` says to route only the backend's
  `.internal` zone to sandhi there, as that client answers the network's domains.
- The TUN (`tun.rs`, the config's `[tun]`), whose userspace stack (netstack-smoltcp)
  terminates every flow to the range and dials it through the backend of the peer its
  destination address was given to (phase 2, ADR-0008). A new TCP flow's SYN is held while
  the peer is dialled, and a refused one gets a RST. UDP (phase 3) is a flow per (source,
  destination), each a UDP connection through the backend, ended after 60 s idle; IP
  fragments are dropped before the stack, which does not reassemble them. An ICMP echo
  request to a peer's address is answered with an echo reply once the peer answers a ping
  through its backend, within 2 s, and not at all otherwise (ADR-0011). The device and its route are made by
  neusis on Linux and by a root helper on darwin, which hands the descriptor over.
- `homeModules.sandhi` (`nix/module.nix`) runs `sandhi up` as a launchd agent or systemd
  user service, with the config rendered from its options and installed at the clients'
  default path; neusis imports it on every machine (ADR-0006).
- `nixosModules.sandhi` (`nix/nixos.nix`) and `darwinModules.sandhi` (`nix/darwin.nix`),
  under `networking.sandhi`: what the TUN front end needs from root, `sandhi0` with its
  route, rule and resolved DNS domains on Linux, the root helper's launchd daemon on darwin
  (ADR-0010).
- `nixosModules.sandhi-relay` (`nix/relay.nix`), `services.sandhi-relay`: an iroh relay
  for the iroh backends, `iroh-relay` built by the flake at the iroh version in
  `Cargo.lock`, serving only the members' ids, with a Let's Encrypt certificate of its own
  or plain HTTP behind a proxy (ADR-0014).

How the TUN's range is routed, how to look at it and how neusis sets it up:
[routing.md](routing.md).

## Stack
- Rust 2024, tokio (ADR-0002); hickory-proto for DNS messages.
- `crates/sandhi`: the library (ADR-0015, [library.md](library.md) for consumers): a `Node`
  built in code (`Node::builder()`, or `Builder::from_config`) that dials and listens by
  name; `examples/hello.rs` is a whole program on it. The core is the backends' trait, the router, the
  peers, the address book, the forwards, the router's rules (ADR-0016: an allow-list, deny
  by default, a local layer of refusals; `rules/`), the control socket and the TOML config;
  the features `tailnet`, `iroh`, `dns`, `tun`, `policy` (the rules in Cedar) and `hub`
  (sandhi-hub's signed bundles as the rules' base) add the rest, none on by default.
  `sandhi router` shows and changes the rules at runtime and `sandhi why` explains a
  decision; both are requests on the control socket.
- `crates/cli` (`sandhi-cli`): the `sandhi` command and daemon, on the library with every
  feature; clap, the log setup and `show.rs`.
- `crates/tailnet` (`sandhi-tailnet`): libtailscale's C API declared by hand; libtailscale
  `ac7ed43` built by the flake as a static archive (ADR-0002), patched: its netmap cache
  off, UDP on datagram socketpairs, and `TsnetPing` added (ADR-0011).
- Nix flake: the dev shell, `checks.workspace` (cargo build and test), `checks.library-*`
  (the library with no feature and each alone: build, clippy, tests), `checks.module` (the
  home-manager, NixOS, relay and darwin modules, ADR-0006, ADR-0010), `checks.notebook`;
  `homeModules.sandhi`, `nixosModules.sandhi`, `nixosModules.sandhi-relay`,
  `darwinModules.sandhi`; `packages.iroh-relay`.

## Phases
- Phase 0: the tailnet crate and the design. Check: `nix flake check`.
- Phase 1: `connect` and inbound forwards. Check: rogue reaches ghost001 on leoank while its
  system tailnet is runxi; ghost001 reachable on two tailnets at once.
- Phase 2: DNS and a TUN for every TCP port (ADR-0008). Check: `curl
  https://<peer>.<tailnet>.ts.net` with its real certificate and an arbitrary port to a peer,
  with no proxy settings.
- Phase 3: UDP through the TUN, and UDP forwards (`protocol = "udp"`). Check: mosh to a peer
  (`mosh -p 60001 --experimental-remote-ip=local`, the peer forwarding 60001/udp), and
  `ping` to a peer's name.

## Open questions
- Auth keys for machines × tailnets, without hand rotation.
- The Rust userspace stack for the TUN.
