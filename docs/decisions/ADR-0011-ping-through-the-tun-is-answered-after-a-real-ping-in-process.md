# ADR-0011: an ICMP echo through the TUN is answered by sandhi after a real ping of the peer through its backend, tsnet's ping called in process through a function sandhi's libtailscale patch adds

Status: proposed
Date: 2026-12-11

## Context
`ping <peer>.<tailnet>.ts.net` sends ICMP echo requests to the peer's address in the TUN's
range. The userspace stack terminates TCP and UDP, and a backend carries only those: tsnet
dials `tcp` and `udp`, and has no way to send an arbitrary IP packet to a peer. So sandhi
cannot pass the echo on; it can only answer it.

An answer from the peer list alone (`Online`) would say what the control plane thinks, with
no round trip worth showing and no sign that the path works. tsnet has a real probe, its
LocalAPI ping (`tailscale ping`), by disco, TSMP or ICMP. [[EXP-20261211-gns3e4]] found it
answers from a dutavas for a machine's tailscaled and for a tsnet peer alike, by all three,
with the real round trip (82 to 96 ms through DERP), and for an offline peer does not return
until cancelled.

libtailscale's C API has no ping. `tailscale_loopback` would reach the LocalAPI over a TCP
port with a credential; the owner passed over opening it in [[EXP-20261129-32esk5]], as it
gives full control of the identity to anything holding the credential.

## Decision
- sandhi's flake adds `TsnetPing(sd, ip, timeout_ms, *latency_ns)` to libtailscale
  (`nix/libtailscale-ping.go`, beside the UDP patch): tsnet's LocalAPI ping by ICMP, called
  through `LocalClient`'s in-memory listener, so no port is opened. It reports only through
  its return code (0, `ETIMEDOUT`, `EHOSTUNREACH`, `EINVAL`, `EBADF`), never the server's
  last error, so pings may run concurrently with each other and other calls.
- A backend gains `ping(host, wait)`: the round trip, or None without an answer in `wait`.
  The tailnet backend finds the peer's IPv4 tailnet address by its name in tsnet's status.
- The TUN front end takes IPv4 echo requests before the stack, pings the peer the
  destination address was given to, and on an answer writes an echo reply (addresses
  swapped, identifier, sequence and data kept, checksums made anew) to the TUN; with no
  answer in 2 s (`PING_WAIT`), or for an address given to no peer, it sends nothing, as a
  lost packet.
- ICMP rather than TSMP or disco: it is what `ping` means, answered by the peer's own
  stack, and tsnet peers answer it too.

## Consequences
- `ping` shows the real round trip through the tailnet, plus a little: a status read
  (about 20 ms) and the call to the TUN (live: 135 to 165 ms on rogue to nitya and
  sandhi-ghost001, where the probe alone measured 82 to 89 ms; not looked into).
- A late answer is never sent: `ping` counts the request as lost after 2 s, though the
  peer may answer later over a slow first path.
- Only echo requests are answered; other ICMP to the range (and IPv6) is still dropped by
  the stack. A request in IP fragments is dropped like any fragment.
- The patch grows by a second function to carry when libtailscale's rev moves.
