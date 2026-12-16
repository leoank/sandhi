# sandhi as a library

A program embeds sandhi to be on networks by its own identity, as Go programs embed tsnet
(ADR-0015): a `sandhi::Node` dials and listens by name, with no daemon, socket or root. The
API is in the crate's documentation (`cargo doc -p sandhi --open`); a whole program is
`crates/sandhi/examples/hello.rs`.

## Depending on it
From git, with only the features the program uses (none is on by default):

```toml
[dependencies]
sandhi = { git = "https://github.com/leoank/sandhi", rev = "<commit>", default-features = false, features = ["iroh"] }
tokio = { version = "1", features = ["macros", "rt-multi-thread"] }
```

| feature   | what                                                            | costs (EXP-20261216-dj0xab) |
|-----------|-----------------------------------------------------------------|-----------------------------|
| (none)    | the node, `Backend` for backends of one's own, forwards, the control socket, the TOML config | 30 crates, 0.7 MB |
| `tailnet` | tailnet backends: an embedded tsnet identity                    | +5 crates, +20 MB           |
| `iroh`    | iroh backends: sandhi to sandhi by endpoint id                  | +227 crates, +11 MB         |
| `dns`     | `Node::serve_dns`: the backends' names answered for the system  | +43 crates, +0.4 MB         |
| `tun`     | `Node::serve_tun`: every port of every peer by its address      | +43 crates, +0.4 MB         |
| `policy`  | the router's rules in Cedar policies (ADR-0016)                  | +98 crates, +6.1 MB (EXP-20261216-j82pqe) |

`dns` and `tun` are what give other programs on the machine the peers' names; they need the
system's routing and a TUN device, which take root to set up (ADR-0010). An embedder that
only dials and listens itself needs neither.

## The `tailnet` feature and libtailscale
`tailnet` links libtailscale's static archive, built by sandhi's flake with sandhi's patches
(ADR-0002, ADR-0011), and found through `LIBTAILSCALE_LIB_DIR` at build time. In a flake
that takes sandhi as an input:

```nix
inputs.sandhi.url = "github:leoank/sandhi";
# in the package or dev shell:
LIBTAILSCALE_LIB_DIR = "${inputs.sandhi.packages.${system}.libtailscale}/lib";
```

With `rustPlatform.buildRustPackage`, a git dependency also needs its hash in
`cargoLock.outputHashes` (`"sandhi-0.1.0" = "sha256-…";`). Without `tailnet` no Go is
involved.

## What to know
- **State.** A node needs a state directory of its own: each backend keeps its identity
  there (a tsnet node key; for iroh only the TUN's address book). Sharing the `sandhi`
  daemon's would share its identities.
- **Names.** `<peer>.<backend>`, the network's own names (`<peer>.tail1234.ts.net`, for
  the domains given to the backend) and `<peer>.<backend>.internal` all reach a peer
  (ADR-0001, ADR-0012).
- **Errors.** Dialling and listening give `std::io::Error`: NotFound (no backend owns the
  name), NotConnected (the backend failed), TimedOut (still joining), PermissionDenied (the
  router's rules refuse it, ADR-0016). Building gives
  `sandhi::Error`. A tailnet start that hangs again and again is `Error::Hung`: the
  process is best restarted, which the library leaves to the program.
- **Logs.** sandhi logs through `tracing`. tsnet logs to `tsnet.log` beside its state,
  except a few lines at start, which go to stderr.
- **Versions.** 0.x: an API change is said in its commit.
