# Routing: what sandhi does to your machine's routes, and how to see it

sandhi lets programs that know nothing about it reach the peers of every network it is
configured for. It does that with two things the operating system already has: DNS, to
turn a peer's name into an address, and routing, to send packets for that address to
sandhi. This page explains the routing half, how to look at it, and how it is set up.

Status: `sandhi connect` (ssh's `ProxyCommand`) needs no routes and is what works today.
The TUN described here arrives with phase 2 (ADR-0008); until then sandhi changes no route
on your machine. The commands for looking at routes work regardless.

## Routing tables in one page

For every packet it sends, the kernel answers one question: which interface, and which next
hop? The routing table holds the answers, one entry per destination prefix:

```
default via 10.42.0.1 dev enp0s6 src 10.42.77.36 metric 1024
└─dest   └─next hop   └─interface └─source address to use
```

- The **longest matching prefix** wins: `198.19.0.7` matches both `198.19.0.0/16` and
  `default` (`0.0.0.0/0`), and the `/16`, being more specific, is used. `metric` only
  breaks ties between equal prefixes.
- An entry with `dev` and no `via` means "the destination is on this link". A route into a
  TUN looks like that: the kernel hands the packet to the device, and the program that has
  the device open reads it.

### Linux: several tables, and rules that choose between them

Linux keeps many tables and a **rule list** (policy routing) that says which table to
consult, in priority order; a rule whose table has no matching route falls through to the
next rule. A machine running tailscaled looks like this (`ip rule`):

```
0:     from all lookup local                              your own addresses, 127/8, broadcast
5210:  from all fwmark 0x80000/0xff0000 lookup main       ┐ tailscaled's own packets (marked
5230:  from all fwmark 0x80000/0xff0000 lookup default    │ 0x80000) skip table 52, so its
5250:  from all fwmark 0x80000/0xff0000 unreachable       ┘ WireGuard never loops into itself
5270:  from all lookup 52                                 tailscaled's table: its tailnet's routes
32766: from all lookup main                               the ordinary table: LAN and default
32767: from all lookup default
```

Table 52 normally holds only the tailnet's own routes, so other traffic falls through to
`main`. With an exit node, tailscaled puts a `default` route into table 52, and rule 5270
then matches everything.

### macOS: one table

macOS has one table and no rules (`netstat -rn`). Flags: `U` up, `G` via a gateway, `H` a
single host, `S` static, `c`/`C` cloning, `W` cloned, `L` a link-layer entry, `I` bound to
an interface. The Tailscale client claims all of `100.64.0.0/10` for its own `utun`, so on
a Mac on one tailnet every `100.x` address goes into that tailnet's tunnel, even the
address of a peer on another tailnet.

## What sandhi adds (phase 2)

That last point is why sandhi does not hand programs a peer's real tailnet address: the
system's tailnet would swallow it. Instead sandhi owns a range of its own, `198.19.0.0/16`
(part of `198.18.0.0/15`, reserved for benchmarking and routed nowhere), and gives each
peer a stable address in it (ADR-0003, ADR-0008):

1. A program asks DNS for `sandhi-ghost001.tail73031.ts.net`; sandhi answers, say,
   `198.19.0.7`.
2. The route `198.19.0.0/16` sends the program's packets to sandhi's TUN: `sandhi0` on
   Linux, a `utunN` on macOS.
3. sandhi, which has the TUN open, reads them; a TCP/IP stack inside sandhi accepts the
   connection, on whatever port, and dials the peer through that network's dutavas.

What is on the machine for it:

| | Linux | macOS |
|---|---|---|
| Device | `sandhi0`, a persistent TUN owned by your user, made at boot | a `utunN`, made by sandhi's root helper each time sandhi starts; gone when sandhi stops |
| Address | `198.19.0.1/32` | `198.19.0.1` |
| Route | `198.19.0.0/16 dev sandhi0` in table `main` | `198.19.0.0/16 -interface utunN` |
| Rule | `to 198.19.0.0/16 lookup main`, priority 5260, ahead of tailscaled's 5270 so an exit node never captures the range | none (macOS has no rules) |

sandhi never touches the system tailscaled's routes, its table 52 or its `utun`, and never
uses `100.64.0.0/10`.

## Looking at it

Linux:

```
ip rule                                   # the rule list
ip route                                  # table main
ip route show table 52                    # any table; `table all` for every one
ip route get 198.19.0.7                   # what the kernel would do for one destination
ip route get 198.19.0.7 uid 1000          # ... for a given user (also `from`, `mark`)
ip -d link show sandhi0                   # the device: tun, owner, persist
networkctl status sandhi0                 # what systemd-networkd made of it
```

macOS:

```
netstat -rn -f inet                       # the table (`-f inet6` for IPv6)
route -n get 198.19.0.7                   # what the kernel would do for one destination
ifconfig | grep -B3 198.19                # which utun is sandhi's
scutil --dns                              # where DNS for each domain goes
```

`ip route get` and `route -n get` ask the kernel what it would really do, rules and tables
applied; prefer them to reading the tables. When `ip route get 198.19.0.7` names `sandhi0`
(or `route -n get` a `utun` holding `198.19.0.1`), routing is right and a failure lies in
DNS or past sandhi; when it names another interface, something more specific or an earlier
rule is taking the range.

## Changing it by hand

For experiments and debugging; gone at reboot. Touch only your own prefix: networkd and
tailscaled manage their own entries and may undo changes to them, and over ssh a wrong
`default` route cuts you off.

Linux:

```
sudo ip tuntap add dev sandhi0 mode tun user "$USER"    # a TUN only you may open
sudo ip addr add 198.19.0.1/32 dev sandhi0
sudo ip link set sandhi0 up
sudo ip route add 198.19.0.0/16 dev sandhi0
sudo ip rule add to 198.19.0.0/16 lookup main priority 5260
# undo
sudo ip rule del to 198.19.0.0/16 lookup main priority 5260
sudo ip link del sandhi0                                 # its routes go with it
```

macOS (a `utun` can only be made by a program, not a command):

```
sudo route -n add -net 198.19.0.0/16 -interface utun4
sudo route -n delete -net 198.19.0.0/16
```

## How it is set up

Nothing is done by hand: this repo's system modules do it (ADR-0010), and neusis imports
them with the user, the domains and the DNS port.

**Linux**: `nixosModules.sandhi` (`nix/nixos.nix`) has systemd-networkd make the device,
address, route and rule, and routes each domain to sandhi's DNS through systemd-resolved,
which must be on. In effect:

```nix
systemd.network.netdevs."50-sandhi0" = {
  netdevConfig = { Kind = "tun"; Name = "sandhi0"; };
  tunConfig.User = "ank";                  # only this user's sandhi may open it
};
systemd.network.networks."50-sandhi0" = {
  matchConfig.Name = "sandhi0";
  address = [ "198.19.0.1/32" ];
  routes = [ { Destination = "198.19.0.0/16"; } ];
  routingPolicyRules = [ { To = "198.19.0.0/16"; Table = "main"; Priority = 5260; } ];
  dns = [ "127.0.0.1:53053" ];             # sandhi's DNS ...
  domains = [ "~tail73031.ts.net" "~leoank.internal" ];  # ... for each backend's domain and .internal zone
  networkConfig = {
    DNSDefaultRoute = false;               # and for nothing else
    ConfigureWithoutCarrier = true;        # no carrier until sandhi opens it
    LinkLocalAddressing = "no";            # no IPv6 link-local traffic into it
    IPv6AcceptRA = false;
    LLMNR = false;                         # resolved sends no LLMNR or mDNS into it
    MulticastDNS = false;
  };
  linkConfig.RequiredForOnline = "no";     # boot does not wait for it
};
```

Without `ConfigureWithoutCarrier` networkd would wait for a carrier and add no route until
sandhi had the device open. Without the IPv6 and resolved settings the host sends its own
link-local, IGMP, mDNS and LLMNR packets into the device (seen in RUN-20261128-qgdgxn);
sandhi drops them, but they are noise.

resolved uses the link's DNS only while sandhi holds the device: with no carrier the link
has no DNS scope, and the domains' names fail at once like unknown ones
(EXP-20261209-t1k2k8). Where NetworkManager runs, it is told to leave `sandhi0` alone.

**macOS** has nothing to declare: the `utun` exists only while sandhi holds it.
`darwinModules.sandhi` (`nix/darwin.nix`) installs sandhi's root helper as a launchd daemon; each time sandhi starts, the helper
makes the `utun`, sets its address and route, checks that the caller is the user it serves,
and hands the device over. The route disappears with the device.

## Windows

Not supported. The equivalents exist: a TUN driver (Wintun, which WireGuard and Tailscale
use), routes through the IP Helper API or `route add`, and DNS per domain through the Name
Resolution Policy Table, which takes no port, so sandhi's DNS would have to answer on 53.
Each needs administrator rights. Whether a device opened by an administrator could be handed
to a user's process, as on macOS, has not been tried; Tailscale and rayfish run their core
as a service instead, and sandhi would likely do the same there.
