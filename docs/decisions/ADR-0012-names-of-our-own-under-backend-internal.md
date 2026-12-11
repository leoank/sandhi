# ADR-0012: every backend's peers also have names of sandhi's own, `<peer>.<backend>.internal`, answered by its DNS with the same address as their network names

Status: proposed
Date: 2026-12-11

## Context
sandhi's DNS answers a tailnet's own domain, `<peer>.<tailnet>.ts.net` (ADR-0003), so the
peers' Tailscale certificates stay valid. Those names are long, and they clash with the
system tailscaled's MagicDNS if tailscaled is ever on the same tailnet: two resolvers for
one domain, which resolved races and macOS picks between by order. ADR-0003 allowed short
aliases on top; `<peer>.<backend>` exists, for `connect` only, as a one-label top-level
domain is not something to hand the system's resolver.

`.internal` is reserved by ICANN for private use (2024). [[EXP-20261211-fa152n]] found macOS
routes `leoank.internal` to `127.0.0.1` and a port through an `/etc/resolver` file at once,
and getaddrinfo, dscacheutil, ssh, curl and mosh all used the answer. resolved routes any
domain the same way ([[EXP-20261209-t1k2k8]]).

## Decision
- Each backend owns `<backend>.internal` besides its domains and its name. A name there is
  one label, a peer by the first label of its name on the network:
  `sandhi-ghost001.leoank.internal` is `sandhi-ghost001.tail73031.ts.net`. The label is
  matched against the peers' names, not put under the configured domains, so the zone works
  for a backend with none: one on the system tailscaled's network, whose domain that client
  answers (runxi on rogue, 2026-12-11; the first build matched under the domains only and
  answered nothing there).
- The DNS answers the zone like a domain (A with the peer's address, the same one its
  network name gets; other types empty; NXDOMAIN for a name not on the list, or of more
  than one label; SERVFAIL while the list is not known). The zone's apex is refused.
- `connect` takes these names too, dialling the label as for `<peer>.<backend>`.
- The zone is not configurable: `<backend>.internal` for every backend. The config refuses a
  domain equal to another backend's zone, as for any suffix owned twice.
- Routing the zone to sandhi's DNS is the system's, as for domains: neusis adds
  `<backend>.internal` to the system modules' `domains` (not to the backend's, where it would
  be owned twice).

## Consequences
- `ssh sandhi-ghost001.leoank.internal`, `mosh …`, `ping …` and any program work by a short
  name that does not depend on which tailnet the system tailscaled is on.
- HTTPS by these names fails certificate checks: the certificates name the MagicDNS name.
  Certificates of sandhi's own (phase 4's 4.4) are meant to lift that.
- A label names one peer only where first labels are unique, as on a tailnet, whose
  names are all under its one domain.
