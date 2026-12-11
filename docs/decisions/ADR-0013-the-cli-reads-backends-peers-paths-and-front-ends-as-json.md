# ADR-0013: the CLI shows backends, peers across backends with their paths and traffic, a ping that finds the path, and the front ends with counters, from JSON the control socket answers

Status: proposed
Date: 2026-12-11

## Context
Phase 6 (the owner, 2026-12-11): the CLI is to show every backend and whether it is
connected, every peer on a backend and across backends with its status, a way to check the
path to a peer (direct, or through a relay), connection statistics, and the front ends
(connect, DNS, the TUN, inbound forwards, and more to come) with their status and details.
A TUI is to follow on the same data. Until now the control socket answered `status` with a
text line per backend (ADR-0005).

[[EXP-20261211-jcg5xs]] found what a tailnet dutavas knows: per peer, `CurAddr` (the direct
address, when there is one; otherwise traffic goes through DERP), `RxBytes`, `TxBytes` and
`LastHandshake` once WireGuard traffic flows, `Relay` being the peer's home DERP region and
not the path; and a disco ping says which way it went.

The owner chose (2026-12-11): commands by noun; tables by default and `--json` on every
command, from JSON the socket answers; a ping like `tailscale ping`; counters since start
for every front end.

## Decision
- Commands: `sandhi status` (the backends and front ends, a line each), `sandhi backends`,
  `sandhi peers [--backend <b>]` (across backends by default), `sandhi peer <name>`,
  `sandhi ping <name> [-c <n>]`, `sandhi frontends`. Each prints a table or lines for a
  person, or with `--json` the daemon's JSON as it came.
- The control socket keeps one request line (ADR-0005): `connect <host> <port>` splices as
  before; `status`, `backends`, `peers`, `peer <name>`, `frontends` are answered by one
  JSON document on one line, `{"error": "<why>"}` on failure; `ping <name> <count>` by a
  JSON line per probe and a last line that sums them up.
- A backend reports each peer in one shape for every kind: name, online, OS, its addresses
  on the network, its path (`direct` with the address, `relay` with the relay's name, or
  `none` before any traffic), bytes each way and the last handshake, as far as the kind
  knows them; sandhi adds the peer's address in the TUN's range when DNS gave it one.
- `ping` asks the backend for path probes: on a tailnet, disco pings through tsnet's ping,
  which sandhi's libtailscale patch exposes with its whole result (beside ADR-0011's ICMP
  ping), one a second until one goes direct or the count is reached, each printed as the
  way it went and its latency.
- Every front end registers with the daemon by name (`control`, `dns`, `tun`, `forwards`,
  and later ones the same way): its state (`running`, `failed` with why, or `off` when not
  configured), a detail (its address, device or socket) and counters since start, kept
  where the front end already sees each query, flow, ping, connection or caller, bytes
  added when a flow ends. Which counters a front end has is its own.

## Consequences
- The TUI reads the same requests the CLI makes.
- Peer bytes are the dutavas's, for everything through it; a front end's are sandhi's own,
  through that front end. A flow's bytes count when it ends, so a long one shows late.
- A peer nothing has been sent to has no path yet; `sandhi ping` makes one.
- An old client's `status` gets JSON from a new daemon; both come from one package. This
  replaces ADR-0005's answer to `status` (a text line per backend); the rest of ADR-0005
  stands.
