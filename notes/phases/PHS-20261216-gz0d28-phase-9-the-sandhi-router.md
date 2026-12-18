---
id: PHS-20261216-gz0d28
type: phase
schema_version: 1
title: "Phase 9: the sandhi router"
project: PRJ-0001
status: active
since: ba4ef58dc127c6c1daeb6c4aabd790d37cd1ace1
until: null               # the commit it finished at: yajna phase done
commits: []               # its work besides commits that change this page: yajna phase claim
created: 2026-12-16
author: agent:claude
tags: [router, authorization]
review: pending
---

## Goal
The router becomes where every flow is decided: which backend carries it, as now, and
whether it may happen at all. That covers three directions: a peer reaching this machine
(inbound), this machine reaching a peer (outbound), and a peer on one network reaching a
peer on another through this machine (across backends). Who may talk to whom is said with
tags on peers and backends and Cedar policies over them. Nothing is allowed unless a policy
allows it. The rules are a base from the config file plus a layer set at runtime, from the
CLI now, the TUI later and sandhi-hub (a cloud service) after that. Changes take effect
without a restart and outlast one.

The router stays lean: it decides once per flow, never per packet, from rules held in memory,
with no network call on the data path, and must not slow sandhi down. A rule names a machine
by what stays constant for it and what its network vouches for. A tailnet name can be
renamed and handed to another machine; an iroh endpoint id is fixed while its key is kept.
What the router decides and what sandhi-hub authors, tags and hands out is settled before
building (9.3).

## Progress
One item per piece of work, ticked when it lands; add items as the plan grows and keep the
done ones. The project page's *Progress* lists this phase on one line.
- [x] 9.1 What stays constant for a machine, and what each network vouches for (an `EXP`
  with a run script). On a tailnet, which of the MagicDNS name, the stable node id, the
  node key, the owner's login and the tags survive a rename, a key expiry or re-auth, a lost
  state directory, the device's removal and rejoin, and another device taking the freed
  name; who can set each (can a device give itself a tag?); and what `whois` returns for an
  inbound connection and how long it takes. On iroh, the endpoint id across restarts and
  networks. The result: per kind of network, the identity a rule may rest on, and what a
  machine keeps across all of them ([[EXP-20261216-h8y765]], concluded positive as a draft
  2026-12-16: a tailnet machine is its stable node ID, kept across restart and rename, new on
  a lost state; the node key changes every start; names move and clash to `-1`; tags are
  classes the tailnet's admin sets; a caller's lookup 17.4 ms; an iroh machine is its
  endpoint id, proven; no identity spans networks)
- [x] 9.2 What Cedar costs on sandhi's data path (an `EXP`): one flow's decision for a
  fleet-sized policy and entity set, with the entities kept live (saarthi: 13.5 µs p50 at
  hub scale, entities per call 35 times that, RUN-20261126-fjh6wk there), with and without
  a decision cache; the time added to `connect`, a TUN flow's first packet and an inbound
  forward against 7.7's numbers; and the crates and bytes cedar-policy adds (8.1's method)
  ([[EXP-20261216-j82pqe]], concluded positive as a draft 2026-12-16: 18 µs p50 a flow at
  fleet scale against a 67 ms direct connect, 107 µs at 1000 machines, a cache hit 0.04 µs,
  swaps do not stall decisions; cedar-policy +98 crates and +6.1 MB)
- [x] 9.3 The design, with the owner; an ADR (ADR-0016, proposed 2026-12-16). The security model: the principals (machines
  by their constant identity, sandhi's tags and groups), resources (this machine's ports
  and forwards, peers, backends) and actions (in, out, across); the schema. What lives in
  the router (the live entity set, local decisions, a cache invalidated on change) and what
  in sandhi-hub (authoring, tags, signed bundles handed out). The base file plus the
  runtime layer and which wins; default deny and how the fleet moves to it without losing
  ssh, mosh and yajna's hub; whether `policy` is a feature or the core. Across backends
  supersedes ADR-0001's "no gateway"
  Settled with the owner 2026-12-16 ([[AGS-20261216-h8y6f0]]): machines as entities listing
  their ids per backend (in the file from neusis, or from the hub), a sandhi key proven on
  every backend later; the hub authors, signs and hands each node only its slice, nodes
  decide locally and keep the last good bundle, and the local layer can only narrow; Cedar
  behind a `policy` feature (on in the command; without it a plain allow-list, still deny
  by default); the fleet moves by an audit mode first, enforcement switched on per machine.
  Then: outbound's principal is the machine and the local user running sandhi; across
  backends is a forward whose target is a name another backend owns, decided per flow
- [x] 9.4 The router's model: tags on peers and backends, policies, the schema; the base
  from the TOML file and the runtime layer in the state directory, each validated strictly
  before it is taken; swapped in atomically, so a decision in flight never waits on a change
  (2026-12-16, `rules/`: `[router]` with machines by identity, tags in tags, allow entries
  and policy files; a local layer of refusals in `router-local.json`; an allow-list engine,
  and with `policy` one Cedar set of the files, the entries as `permit`s and the refusals
  as `forbid`s; one table of flows decided alike by both; `checks.library-policy`. Audit by
  default; nothing enforced until 9.5)
- [x] 9.5 Inbound decided: every forward and `listen` asks the router with the caller's
  constant identity before a byte reaches the local service; refusals counted on the front
  ends' reports and logged (2026-12-17: a tailnet caller's stable ID from an address map the
  peer list keeps, replacing the 17 ms `whois` per connection; an iroh caller's endpoint id;
  the networks' tags told to the rules when the peer list changes them; a `router` front end
  with its mode and `in_allowed`, `in_refused`, `in_audited`; tests enforcing and auditing.
  Not yet live: 9.12). The owner then (2026-12-17): "architecturally router is not a
  frontend. It sits between the frontends and backends" — its report moved out of the front
  ends into its own (`status`'s `router`); ADR-0016 and the architecture say so
- [x] 9.6 Outbound decided: `connect`, `Node::dial`, the TUN's flows and pings, and what DNS
  answers for a peer this machine may not reach (2026-12-17: `connect`, `Node::dial` and
  `dial_udp`, and the TUN's TCP and UDP flows ask the router with the local user and the
  peer's identity from its peer list; refused is PermissionDenied, an `error` line to
  `connect`, a reset in the TUN; `out_allowed`, `out_refused`, `out_audited`. The owner then: DNS answers as before, as it
  does not know the port a name will be dialled on, and pings stay outside the rules, a
  diagnostic that reaches no service; ADR-0016 says so)
- [x] 9.7 Across backends: a forward whose target is a peer on another backend, carried by
  the router and decided by policy (2026-12-17: a forward's `to` that a backend owns makes
  it a bridge; each flow decided as `across` with the caller's and the target's identities,
  dialled on the target's backend and spliced, TCP and UDP; a forward back into its own
  backend refused by the config's and the builder's checks; `across_allowed`, `_refused`,
  `_audited`)
- [x] 9.8 Changed at runtime from the CLI: tags and policies listed, added and removed;
  a dry run of a candidate set; why a flow was allowed or refused (`sandhi why`); the
  control socket's commands for them, which the TUI and sandhi-hub use later (2026-12-17:
  requests `router`, `deny`, `undeny`, `why`, `reload`, `try`; `sandhi router [deny|undeny|
  reload|try|bundle]` and `sandhi why in|out|across [--with <candidate>]`; peers by name or
  identity. Only refusals are set at runtime, as ADR-0016 has it; tags and permits come
  from the file or the hub)
- [x] 9.9 The library: tags and policies given in code and changed on a running `Node`
  (2026-12-17: `Builder::router`, `Node::rules()`: `decide`, `deny`/`undeny`, `candidate`,
  `set_base`, `report`; `docs/library.md` says how; a test of each on a running node)
- [x] 9.10 What sandhi-hub talks to: the router's side of handing out tags and policies
  (versions, signatures, what a node does when the hub is away); the hub itself is a phase
  of its own (2026-12-17, the `hub` feature: a bundle (version, node, rules, inline policies)
  signed with ed25519; taken only if signed by the config's `[router.hub] key`, for this
  machine, newer, and not naming a hub key; kept as `router-bundle.json` and taken again at
  start; a file reload leaves it in force; the `bundle` request and `sandhi router bundle`.
  How the hub delivers bundles, and slices them, is the hub's phase)
- [ ] 9.11 Nix and neusis: the modules' tag and policy options; the fleet's policies, so
  default deny keeps every flow the fleet uses today
- [ ] 9.12 Live (an `EXP`): on the fleet, an allowed flow through and a refused one stopped
  in each direction, a policy changed at runtime taking effect at once, and throughput and
  connect times as before the router decided

## Notes
Made on 2026-12-16 by the owner's word: "open a new phase: The sandhi router … router
should also be configurable in realtime, either through the cli/tui, or later through
sandhi-hub (a cloud service). This will help us implement all the authorization related
features - who can talk to who" ([[AGS-20261216-gz094w]]). The owner's answers then: all
three directions; tags on peers and backends and access policies in Cedar, as saarthi does
(its ADR-0081: Cedar in its hub, one live entity set, validated policies swapped behind a
lock); identities to be settled by experiment ("the names on tailnet can be changed and can
be assigned to different machines … think about this carefully and what are things that
stays constant for a machine"); rules from the file plus a runtime layer; default deny; and
"think carefully into how much of this should live inside sandhi hub and the sandhi router.
keep the router lean and very performant". The TUI stays a loose task. The items after 9.2
are a first plan, to be settled in 9.3.
