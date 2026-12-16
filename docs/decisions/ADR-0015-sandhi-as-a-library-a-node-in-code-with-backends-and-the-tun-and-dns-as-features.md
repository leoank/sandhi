# ADR-0015: sandhi as a library: a node built in code, dialling and listening by name, with the backends, the TUN and DNS as features off by default

Status: proposed
Date: 2026-12-16

## Context
Phase 8 ([[PHS-20261216-d9r9ff]], the owner, 2026-12-16): other apps embed sandhi as Go apps
embed tsnet, and pay only for what they use. Today the `sandhi` crate is the daemon: every
backend and front end compiled in, a TOML file the only way to say what to run, and
`daemon::run` the only entry point.

[[EXP-20261216-dj0xab]] measured what each piece costs an embedder: the core 30 crates and
0.7 MB; iroh 227 more crates and 11.2 MB; tailnet 20.3 MB (Go's runtime and tailscale); the
TUN and DNS 43 crates each and 0.4 MB each; the control socket and the TOML config 3 and 6
crates. It also found two tailnet nodes of one network in one process independent of each
other and of the system's daemon.

The owner chose (2026-12-16, [[AGS-20261216-dhsn9k]]), from these alternatives:
- Languages: Rust first; a C interface later, on top (not this phase).
- Shape: a tsnet-like node in code, rather than the whole daemon run in-process.
- Packaging: features of one crate, rather than a crate per piece; the CLI and daemon a
  binary crate of their own.
- Distribution: git and the flake, not crates.io.
- Defaults: no feature on by default, rather than both backends.
- Listening: per backend, rather than on every backend at once.
- Errors: `std::io::Error` on the data path and an enum of sandhi's own for building and
  starting, rather than anyhow everywhere.
- Front ends: forwards, the control socket and the config in the core (they cost little);
  the TUN and DNS features.

## Decision
- **Crates.** `crates/sandhi` is the library. Features: `tailnet` (sandhi-tailnet and
  libtailscale), `iroh` (iroh 1.7.0 and the path selector, ADR-0014), `dns` (hickory-proto,
  the DNS server) and `tun` (netstack-smoltcp and tun-rs, the TUN front end). `default = []`.
  `crates/cli` is the `sandhi` command and daemon (clap, the log setup, `show`), with
  every feature on; the flake's `sandhi` package is built from it, so neusis
  sees no change.
- **The core.** A `Node`: the backends, the router of names (ADR-0001, ADR-0012), the peers,
  the address book, the forwards, the front ends' reports, and the control socket's line
  protocol, both its server and its client (ADR-0005, ADR-0013). The `Backend` trait is public, so an embedder may bring a
  backend of its own. The TOML config (`Config::load`) is in the core and turns into a
  builder; a backend kind the build lacks is an error naming the feature.
- **Building a node.** `Node::builder()` takes a state directory (required, so an embedder
  never shares the daemon's identities) and backends by name: `.tailnet(name, Tailnet {
  hostname, auth_key, ephemeral })`, `.iroh(name, Iroh { key, relay, peers })`, keys a
  `Secret::File` or `Secret::Value`, or `.backend(name, Arc<dyn Backend>)`; then
  `.domain(backend, d)` and `.forward(backend, port, to, protocol)`. The checks a config
  file gets apply. `start()` returns the node at once, with each backend joining in the
  background as the daemon does; `node.ready(name)` waits for one with no limit.
  `Builder::from_config` is the same from the TOML file.
- **Using it.** `node.dial(name, port)` and `node.dial_udp(name, port)` by any name the
  router knows (`rogue.leoank`, `rogue.tail1234.ts.net`, `rogue.mesh.internal`);
  `node.listen(backend, port)` and `node.listen_udp(backend, port)`, giving each caller's
  name; `node.peers(backend)`, `node.ping(name, wait)`, `node.probe(name, wait)`. Front
  ends are started on the node: `node.serve_control(listener, …)` on a socket from
  `bind_control(path)`, `node.serve_dns(addr)` (`dns`), `node.serve_tun(&TunConfig)`
  (`tun`). `sandhi up` is these on the node `from_config` builds.
- **Errors.** `std::io::Error` from dialling, listening and the flows, its kind saying what
  happened: NotFound for a name no backend owns or no such backend, NotConnected for a
  backend that failed, TimedOut for one still joining, and the backend's own otherwise. `sandhi::Error` from building and starting: a
  bad config, a key that cannot be read, a backend that failed or whose start hung. The
  library never exits the process: a hung tailnet start is reported, and the `sandhi`
  daemon is what exits for its service manager.
- **Logs.** sandhi's own through `tracing` only, for the embedder to collect or not; tsnet's
  to `tsnet.log` beside the backend's state, as the daemon's already are. A few lines tsnet
  writes at start through Go's global logger still reach stderr: a known wart, for a
  libtailscale patch if an embedder minds.
- **For consumers.** A git dependency, or the flake as an input; with `tailnet`, the build
  needs `LIBTAILSCALE_LIB_DIR`, which the flake's `libtailscale` package and a documented
  dev shell give. Versions stay 0.x; a breaking change is said in the commit.

## Consequences
- An app on iroh alone builds 257 crates and ships ~12 MB, not 315 and 34 MB; one using
  neither backend (its own `Backend`) ships the core's 0.7 MB.
- The daemon becomes a consumer of the library and is kept honest by it: what the CLI does,
  an embedder can.
- Four features means sixteen combinations to build; the checks build each feature alone
  and all together, which covers the code behind each `cfg`.
- Making the API public freezes names that were internal; what is not needed outside stays
  private, and 0.x leaves room to change.
- An embedder that wants `<peer>.<backend>.internal` names system-wide still needs root for
  the TUN and DNS routing, as the daemon does (ADR-0010); in-process `dial` by name needs
  neither.
