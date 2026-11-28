# ADR-0008: Connections reach the proxy through a TUN, every port; no loopback listeners

Status: accepted
Date: 2026-11-28

## Context
Supersedes ADR-0004, which put a loopback address per peer first, with listeners on a
listed port set (22, 80, 443), and the TUN after. Its listeners need the low ports, and the
daemon runs per user (ADR-0001): on rogue (macOS) an unprivileged process may bind a port below 1024 only on the
wildcard address, not on `127.0.0.1` or an alias (`EACCES`, 2026-11-28); on ghost001
(Linux) `net.ipv4.ip_unprivileged_port_start` is 1024. Every listener would need a root
helper to bind it, besides the helper for darwin's `lo0` aliases, and would still carry TCP
on listed ports only.

A TUN binds nothing: the kernel hands sandhi every packet for a range it owns, and a
userspace stack in the daemon accepts each flow on any port, TCP and later UDP. What needs
privilege is the device and its route, made once. On Linux a persistent TUN can be created
owned by a user (`ip tuntap add … user <name>`), so neusis can make it at boot and the user
daemon opens it; on darwin only root creates a `utun`, so a root helper makes it and passes
its descriptor to the user daemon. A NetworkExtension would do the same on darwin at the
cost of a signed app. The owner chose the TUN with DNS in place of the loopback listeners
(2026-11-28).

The range must not be `100.64.0.0/10`: the system tailscaled routes it, and Tailscale drops
packets sourced from it that arrive on another interface (the trap [@rayfish] fell into
with its first DNS address).

## Decision
- One front end for programs that know nothing of sandhi: a TUN, `sandhi0` on Linux and a
  `utun` on darwin, routed `198.19.0.0/16` (from `198.18.0.0/15`, reserved for benchmarking
  and routed nowhere). A userspace stack in the daemon terminates every flow into it, and
  each flow is dialled through the router like `sandhi connect`; the router and backends do
  not change.
- Each (backend, peer) gets an address in that range, derived and saved so it survives
  restarts; DNS answers with it (ADR-0003, which stands: the real names, A answers only,
  AAAA empty).
- The daemon stays per user. Linux: neusis creates the TUN owned by the user and its route,
  with a rule ahead of tailscaled's table 52 (priority 5270) so an exit node's default route
  there never captures the range. darwin: a root helper, installed by neusis, creates the
  `utun`, sets its address and route, and hands the descriptor to the daemon over a unix
  socket after checking the caller's uid.
- No loopback listeners and no `lo0` aliases. `sandhi connect` stays for ssh.
- TCP first; UDP through the same TUN follows.

## Consequences
- Every TCP port to every peer, with no list of ports; HTTPS works with the peer's real
  certificate (ADR-0003).
- More code than listeners: a userspace stack (smoltcp, ipstack or netstack-smoltcp; its
  own experiment), the TUN loop, and a darwin helper with a descriptor hand-over.
- Both mechanisms rest on behaviour not yet checked on rogue and ghost001: a user-owned
  persistent TUN opened by an unprivileged process, and a `utun` descriptor passed from root
  to a user process. They are the phase's first experiments.
- The route and the resolver configuration are the machine's, not the user's: on a machine
  shared by several users of sandhi, one user's daemon would receive another's traffic.
  The fleet's machines have one such user today; Linux can confine the route by uid
  (`ip rule … uidrange`) when that changes.
