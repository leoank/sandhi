# Decisions

One architecture decision record per file, `ADR-0001-short-title.md`, numbered in order
and never renumbered. A decision that changes an earlier one supersedes it; both stay.

| ADR | Decision | Status |
|-----|----------|--------|
| [ADR-0001](ADR-0001-dns-and-a-proxy-in-layers-in-both-directions.md) | DNS plus a proxy, as backends, a router and front ends, in both directions; no gateway | accepted |
| [ADR-0002](ADR-0002-rust-with-saarthi-s-tailnet-crate-copied.md) | Rust, saarthi's tailnet crate copied until sandhi is stable | accepted |
| [ADR-0003](ADR-0003-real-tailnet-names-and-stable-addresses.md) | The real tailnet names, never the system tailnet's, with stable addresses | accepted |
| [ADR-0004](ADR-0004-a-loopback-address-per-peer-then-a-tun.md) | A loopback address per peer with listed ports, then a TUN | superseded by ADR-0008 |
| [ADR-0005](ADR-0005-a-toml-config-and-a-line-protocol-on-a-user-socket.md) | A TOML config with a table per kind of network; `connect` and `status` as one line on a user-only socket | accepted |
| [ADR-0006](ADR-0006-a-home-manager-module-in-this-repo.md) | A home-manager module here runs `sandhi up` as a user service, its config rendered from options and installed where clients look | accepted |
| [ADR-0007](ADR-0007-a-missing-auth-key-is-waited-for.md) | A first join waits for an auth key file not there yet, up to the join limit | accepted |
| [ADR-0008](ADR-0008-a-tun-for-every-port-and-no-loopback-listeners.md) | A TUN on `198.19.0.0/16` for every port, made by neusis on Linux and a root helper on darwin; no loopback listeners | accepted |
| [ADR-0009](ADR-0009-a-darwin-root-helper-owns-the-utun-and-the-resolver-files.md) | On darwin a small root helper hands each start a `utun` and owns the resolver files, within limits root sets | proposed |
| [ADR-0010](ADR-0010-system-modules-here-make-the-tun-route-and-dns-routing.md) | NixOS and nix-darwin modules here set up what sandhi needs from root: `sandhi0`, its route, rule and resolved domains; the helper's launchd daemon | proposed |
| [ADR-0011](ADR-0011-ping-through-the-tun-is-answered-after-a-real-ping-in-process.md) | an ICMP echo through the TUN is answered after a real ping of the peer, tsnet's ping called in process through a function the libtailscale patch adds | proposed |
| [ADR-0012](ADR-0012-names-of-our-own-under-backend-internal.md) | every backend's peers also have names of sandhi's own, `<peer>.<backend>.internal`, with the same address as their network names | proposed |
| [ADR-0013](ADR-0013-the-cli-reads-backends-peers-paths-and-front-ends-as-json.md) | the CLI shows backends, peers across backends with paths and traffic, a ping that finds the path, and the front ends with counters, from JSON the control socket answers | proposed |
| [ADR-0014](ADR-0014-an-iroh-backend-with-a-roster-our-relay-and-no-tailnet-paths.md) | an iroh backend: keys from agenix, a roster of endpoint ids, our own relay, no address lookup, and a path selector that keeps sandhi off tailnet paths | proposed |
| [ADR-0015](ADR-0015-sandhi-as-a-library-a-node-in-code-with-backends-and-the-tun-and-dns-as-features.md) | sandhi as a library: a node built in code, dialling and listening by name, with the backends, the TUN and DNS as features off by default; the CLI a binary crate on it | proposed |
| [ADR-0016](ADR-0016-the-router-decides-every-flow-by-policy-over-machines-tags-and-ports-default-deny.md) | the router decides every flow, in, out and across, by Cedar policies over machines, tags and ports, locally and once per flow, deny by default after an audit; sandhi-hub authors, signs and slices | proposed |

Each record:

```markdown
# ADR-0001: <the decision, as a sentence>

Status: proposed | accepted | superseded by ADR-xxxx
Date: YYYY-MM-DD

## Context
What forced the decision, and the alternatives considered.

## Decision
What was chosen.

## Consequences
What follows, good and bad.
```
