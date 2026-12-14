# ADR-0014: an iroh backend: keys from agenix, a roster of endpoint ids, our own relay, no address lookup, and a path selector that keeps sandhi off tailnet paths

Status: proposed
Date: 2026-12-12

## Context
Phase 7 ([[PHS-20261211-rneebv]], the owner, 2026-12-11): a second kind of backend, iroh,
sandhi to sandhi with no control server. [[EXP-20261211-rnzq5h]] found iroh 1.7.0 carries
what the `Backend` trait needs (a TCP flow as a QUIC stream with a port header, UDP as
datagrams, path and traffic from `Connection::paths()`), and found two problems: iroh's
first "direct" path is usually the peer's tailnet address, through tailscaled, which
every machine here also runs (once for a whole transfer), and n0's public relay carries
bulk traffic at 0.1 MB/s. iroh's stable `addr_filter` does not stop the first: candidates
also travel inside the connection.

The owner chose (2026-12-11, [[AGS-20261211-rned8h]]), from these alternatives:
- Tailnet paths: refused by iroh's `PathSelector` (unstable), rather than binding iroh's
  sockets away from tailnet interfaces (stable, but rebinding on every network change) or
  allowing them.
- Relay: ours, on ghost001, rather than n0's (too slow for bulk) alone.
- Keys and roster: each machine's secret key an agenix secret, so its id is known before
  it first starts, rather than a key made at first start and collected afterwards, or
  accepting any caller.
- Lookup: none; peers find each other through the relay, rather than n0's DNS (which
  publishes every address under the id) or our own.

[[EXP-20261211-t6xd7g]] checked the two new assumptions: with no lookup and one relay both
know, iroh connects in 0.4 s and finds the public path by ~3 s; with the selector the
tailnet paths open but never carry data.

## Decision
- **Config.** `[backends.<name>.iroh]`: `key_file` (the 32-byte secret, as 64 hex
  characters or raw, from agenix), `relay` (the relay URL every member is homed on), and
  `peers`, a table of name to endpoint id (the roster, rendered by neusis). This machine's
  own entry, if listed, is itself. Domains are usually none; the peers' names are their
  roster names, reached as `<peer>.<backend>` (connect) and `<peer>.<backend>.internal`
  (DNS, ADR-0012).
- **The endpoint.** iroh pinned to `=1.7.0` with `unstable-custom-transports`; the key
  from `key_file`; `clear_address_lookup`; a relay map of the one relay; the path
  selector: the lowest-RTT IP path whose address is outside 100.64/10,
  `fd7a:115c:a1e0::/48` and sandhi's TUN range 198.19/16, else the relay, switching only
  for 5 ms better (iroh's own rule). A peer is dialled as its id and the relay URL.
- **Who may call.** Only ids in the roster; a connection from any other is closed at once.
- **The wire.** ALPN `sandhi/0`, the only version gate. One QUIC connection per peer,
  kept and reused, from whichever side dialled first. Each TCP flow is a bidirectional
  stream opening with a kind byte and the port (`T`, two bytes), answered with one byte:
  accepted, then the flow, or refused when the port has no forward (the dialler's
  connection refused). A ping is a stream of kind `P` the far side echoes. UDP flows are
  datagrams with a header (the port and a flow id), at most the path's datagram size less
  the header; a larger one is dropped and counted.
- **The CLI.** A peer is online while a connection to it is open; its path is the selected
  path (direct with its address, or relay with its URL), its traffic the connection's
  bytes; `sandhi ping` is the echo stream, which also opens the connection.
- **Keys.** `sandhi key new <file>` writes a fresh key into an empty file and prints only
  its id; given as agenix's editor (`EDITOR="sandhi key new" agenix edit <secret>.age`) the
  key goes from sandhi into the encrypted secret without being shown or left on disk.
  `sandhi key id <file|->` prints a key's id, for the roster.
- **The relay.** `iroh-relay` on ghost001, from neusis, at a name of our own; until it
  runs, n0's relay can stand in (slow for bulk). The flake builds `iroh-relay` at the iroh
  version in `Cargo.lock` (nixpkgs has 0.98), and `nixosModules.sandhi-relay` runs it with
  an allowlist of the members' ids, either with a Let's Encrypt certificate of its own
  (TCP 443, where Let's Encrypt's TLS-ALPN challenge also comes, and UDP 7842 for QUIC
  address discovery) or as plain HTTP behind a proxy
  that terminates TLS.

## Consequences
- A machine joins an iroh backend with its key secret and a roster entry, and no account
  or control server anywhere; adding a machine is a new key (`agenix edit`, a rekey) and a
  line in each roster.
- sandhi's iroh traffic never rides inside a tailnet; for its first ~3 s it goes through
  our relay while the public path is found.
- The selector is iroh's unstable API: a new iroh release may change it, so iroh is
  updated deliberately, with the selector's tests and a live check.
- Peers are only other sandhi daemons: unlike a tailnet, nothing else answers on an iroh
  backend.
- Without lookup, a member must be homed on the backend's relay; a relay outage stops new
  connections (open ones that went direct continue).
