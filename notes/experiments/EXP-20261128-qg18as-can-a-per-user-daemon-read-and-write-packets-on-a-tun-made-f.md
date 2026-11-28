---
id: EXP-20261128-qg18as
type: experiment
schema_version: 1
title: "Can a per-user daemon read and write packets on a TUN made for it by root: a persistent TUN on Linux, a utun handed over on darwin?"
project: PRJ-0001
status: concluded         # planned | active | paused | concluded | abandoned
outcome: positive         # null | positive | negative | inconclusive | infra
influenced_by: []
created: 2026-11-28
author: agent:claude
protocols: []
materials: []
tags: []
review: pending
---

## Question
ADR-0008 keeps `sandhi up` per user and leaves only the TUN device and its route to root:
neusis makes a persistent TUN owned by the user on Linux, a root helper makes a `utun` on
darwin and hands its descriptor to the user's daemon. Neither has been tried on the fleet.
Can an unprivileged process, given a TUN that way, read the packets the kernel routes into
it and write packets back that the kernel delivers, on ghost001 and on rogue?

## Hypothesis and predictions
H1 (Linux): a TUN created by root with `ip tuntap add … user <uid>` can be attached by that
user without privilege, and only by that user. If true: ank's process attaches `sandhi-test`
through `/dev/net/tun`; a `ping` to `198.19.0.7` (route `198.19.0.0/16` to the TUN, a rule
at priority 5260 ahead of tailscaled's table 52) arrives as an ICMP echo request, and the
echo reply it writes back makes the ping succeed; `nobody` attaching it fails with `EPERM`.
If false: ank's attach fails with `EPERM`, or packets do not arrive.

H2 (darwin): only root can create a `utun`, and the descriptor stays usable in another
process after it is passed over a unix socket (`SCM_RIGHTS`) and root closes its own copy.
If true: ank creating one fails with `EPERM`; a root helper creates it, sets
`198.19.0.1` and the route, refuses a caller whose uid (`LOCAL_PEERCRED`) is not ank's,
passes the descriptor to ank's process and closes its own; ank's process answers a `ping` to
`198.19.0.7`; the `utun` disappears once ank's process exits. If false: ank can create a
`utun` itself (no helper needed), or the passed descriptor does not carry packets.

## Plan
One probe for both, `probe.py` (Python 3, stdlib only): attach the TUN (Linux: `/dev/net/tun`
and `TUNSETIFF` with `IFF_TUN|IFF_NO_PI`; darwin: receive the descriptor from the helper),
print `ready`, read packets, log each one, and answer ICMP echo requests until it has
answered three or 20 s pass. `ping -c 3` drives it. Python from the sandhi flake's nixpkgs on
rogue and the fleet's on ghost001.
1. ghost001 ([[RUN-20261128-qgdgxn]]): root makes `sandhi-test` owned by ank with `198.19.0.1`,
   the route and the rule; `nobody` tries to attach it; ank's probe answers the ping; `ip route
   get` shows the path; root removes the rule and the device.
2. rogue ([[RUN-20261128-qge0dd]]): ank tries to create a `utun`; the root helper
   `utun_helper.py` creates one, configures it, listens on a socket open to all, refuses
   `nobody`, passes the descriptor to ank's probe and closes its copy; ank's probe answers the
   ping; after it exits the `utun` is gone.

Each run is one script, run by the owner in a terminal (`sudo` asks for a password); it
changes nothing that outlives it: one test device, one route, one rule, removed at the end.

## Success criteria
Positive: on both machines ank's process answers three pings through the TUN, a process of
another uid is refused, and on darwin the `utun` outlives the helper's copy of its
descriptor and goes with ank's. Negative if either mechanism fails; then ADR-0008's
per-user daemon needs a different way to the device (a root daemon for the TUN, or a
NetworkExtension on darwin), which comes back to the owner.

## Runs
One line per run after its link, what was tried and what it showed; `yajna validate`
rejects a bare link here. Metric runs also land in results.tsv.
- [[RUN-20261128-qgdgxn]] ghost001: ank attached a persistent TUN root made for it and answered three pings, nobody got EPERM; the host's own IPv6, IGMP, mDNS and LLMNR came in too
- [[RUN-20261128-qge0dd]] rogue: ank may not create a utun; a root helper's, passed over a unix socket, answered three pings in ank's process and went with its descriptor

## Conclusion
H1 and H2 hold; both of ADR-0008's ways to the device work for a per-user daemon.

On ghost001 a TUN made by root with `ip tuntap add … user ank` is attached by ank's
unprivileged process and by no other uid (`nobody`: `EPERM`); packets routed to
`198.19.0.0/16`, through a rule at 5260 ahead of tailscaled's table 52, arrive and the
replies written back are delivered ([[RUN-20261128-qgdgxn]]). On rogue ank may not create a
`utun`; a root helper's, passed over a unix socket after a `LOCAL_PEERCRED` check that
refused `nobody`, carries packets both ways in ank's process with the helper's copy closed,
and the device and its route vanish with ank's descriptor ([[RUN-20261128-qge0dd]]).

For the design: on darwin the helper is needed at every start of the daemon, not once,
since the device lives only as long as the descriptor; the helper is a socket-activated
launchd daemon rather than a boot job. On Linux the device persists, so neusis makes it at
boot, and it should be made with IPv6 off and resolved's LLMNR and mDNS off on it, or the
host sends its own link traffic into it; the stack drops whatever is not for a peer. Not
tested: the rule against a real exit node's default route in table 52, and TCP through a
userspace stack (item 2.2).
