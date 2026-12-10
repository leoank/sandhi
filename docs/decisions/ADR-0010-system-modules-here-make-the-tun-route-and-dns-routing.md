# ADR-0010: NixOS and nix-darwin modules in this repo set up what sandhi needs from root: `sandhi0` with its route, rule and DNS domains on Linux, the helper's launchd daemon on darwin

Status: proposed
Date: 2026-12-10

## Context
The daemon is per user (ADR-0006), but its TUN front end (ADR-0008) needs things only root
can set up: on Linux a TUN the user may open, its address, route and policy rule, and each
backend's domains routed to sandhi's DNS; on darwin the root helper (ADR-0009) running as a
launchd daemon with the user, domains and port as its arguments. Item 2.9 put this in
neusis. The owner chose this repo instead (2026-12-10), for ADR-0006's reason: the helper's
flags and the config the module renders change with the code, in one commit.

On Linux, [[EXP-20261209-t1k2k8]] showed systemd-resolved sends a TUN link's routing domains
(`~<domain>`) to its DNS server `127.0.0.1:<port>` while a process holds the TUN, and gives
the link no DNS scope while none does, so a lookup fails in 0.06 s either way and no
stand-in is needed. ghost001 has systemd-networkd and resolved; curiosity has
NetworkManager, without resolved until neusis turns it on there (the owner, 2026-12-10).

## Decision
- `nixosModules.sandhi` (`nix/nixos.nix`) and `darwinModules.sandhi` (`nix/darwin.nix`),
  both under `networking.sandhi`: `enable`, `user`, `domains`, `dnsPort` (default 53053).
- Linux: systemd-networkd makes `sandhi0` (a persistent TUN owned by `user`) with
  `198.19.0.1/32`, the route `198.19.0.0/16`, the rule `to 198.19.0.0/16 lookup main`
  at priority 5260 (ahead of tailscaled's 5270), DNS `127.0.0.1:<dnsPort>` and `~<domain>`
  for each domain; no IPv6 link-local, LLMNR or mDNS on it, configured without a carrier,
  not required for online. networkd is enabled for this link alone where the machine uses
  something else; NetworkManager, when on, is told to leave `sandhi0` alone, and networkd's
  wait-online is turned off there (it has no link it may wait for, and failed curiosity's
  switch after 120 s on 2026-12-10). resolved must
  be on: an assertion says so.
- darwin: a `KeepAlive` launchd daemon runs `sandhi-helper` with `--user`, each
  `--domain`, `--dns-port` and `--socket` (default `/var/run/sandhi-helper.sock`).
- The home-manager module gains `dns` and `tun` (`device` on Linux, `helper` on darwin),
  rendered as the config's `dns` and `[tun]`. The machine's config (neusis) gives the two
  modules the same domains and port; nothing checks that across them.

## Consequences
- neusis imports two modules per machine and keeps the domains and port in one place for
  both. The domains are the backends' (a backend's own name too, if names like
  `<peer>.leoank` are to resolve outside ssh), never the system tailnet's (ADR-0003).
- While sandhi is down on Linux, a backend's names go to the global DNS like any unknown
  name, and fail there.
- On curiosity turning on resolved changes how the whole machine resolves names; that is
  neusis's change, made with this one.
