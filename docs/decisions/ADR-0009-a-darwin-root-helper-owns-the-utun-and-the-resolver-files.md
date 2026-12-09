# ADR-0009: On darwin a small root helper hands each start of sandhi a `utun` and owns the resolver files, within limits root sets

Status: proposed
Date: 2026-12-07

## Context
ADR-0008 has a root helper make the `utun` and pass its descriptor to the per-user
daemon; [[EXP-20261128-qg18as]] showed it works and that the device lives only as long as
the descriptor, so the helper is needed at every start. [[EXP-20261128-rn6jge]] showed that
a static `/etc/resolver/<domain>` stalls the domain's lookups 30 s whenever sandhi is not
running, and it proposed that the files come and go with sandhi, as the `utun` does. Whatever the
helper does for its caller, it does as root.

Considered: a `sandhi helper` subcommand of the main binary (one package, but root would
run libtailscale's and the stack's code too); letting the daemon tell the helper which
domains and port to configure (then any process of the user could point the machine's DNS
for any domain at itself); a socket-activated launchd job (no idle process, but
`launch_activate_socket` and its plist untested here) against a `KeepAlive` daemon that
binds its own socket (one idle root process, only behaviour already tested).

## Decision
- `sandhi-helper` is its own small binary (`crates/helper`): std, libc, clap; no tailnet
  code. A `KeepAlive` launchd daemon, installed by neusis.
- Root sets its limits as arguments: the one user it serves, the domains, sandhi's DNS port,
  its socket. The caller only asks.
- It accepts on a socket anyone may connect to and checks the caller's uid with
  `LOCAL_PEERCRED`; another uid gets `refused`. The user's caller gets a new `utun` with
  `198.19.0.1` and the route `198.19.0.0/16`, in one message with the device's name and
  descriptor, and keeps the connection until it stops.
- The resolver files (`/etc/resolver/<domain>`: `nameserver 127.0.0.1`, `port <port>`) are
  written when the helper starts and removed when it is stopped, not with each run of
  sandhi: macOS took anything from 0.3 s to over 30 s to act on a change there, whatever
  was done after it ([[EXP-20261207-msw2gc]], [[EXP-20261207-rj0dy0]]), and once not in
  900 s ([[EXP-20261208-08hnzq]]). Each write and removal is followed by a HUP to
  mDNSResponder: on a fresh boot that made macOS act in under 0.25 s, three times of three,
  where every slow result had come from a configd and mDNSResponder up for months
  ([[EXP-20261209-psg601]]). A DNS entry in configd's dynamic store was as quick and also
  carries the port, the way to go should the delays come back. While no sandhi is
  connected the helper holds the DNS port and answers every query SERVFAIL, so lookups fail
  at once instead of waiting on a port nothing answers; it lets go of the port before it
  hands over the device, and takes it back when sandhi hangs up. The owner chose this over
  files that come and go with sandhi, or static files alone (2026-12-07).
- It writes and removes only files of its own exact form; another file for the domain
  (neusis's `ts.net` is a symlink, the system tailscaled's point at `100.100.100.100`) is
  left alone. Not a marking comment: macOS did not pick up a new file that starts with one
  ([[EXP-20261207-msw2gc]]).
- One caller at a time; a second waits until the first hangs up.

## Consequences
- sandhi's `[tun] helper` names the socket, and sandhi binds its DNS port only after it has
  the device, when the helper has let go of it. Without `[tun] helper` sandhi would find the
  port taken.
- neusis (item 2.9) renders the daemon's plist with the user, domains and port; the domains
  must match the config's backends, or names resolve to nothing.
- A backend's names fail fast (SERVFAIL) whenever sandhi is not running, and resolve as
  soon as it is, with no wait on macOS.
- A crash of the helper leaves the files until launchd starts it again, at once; lookups
  stall in that moment as on any dead port. A crash of sandhi closes its connection, and
  the helper takes the port back.
