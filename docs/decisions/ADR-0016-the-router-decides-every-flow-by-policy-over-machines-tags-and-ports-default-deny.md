# ADR-0016: the router decides every flow, in, out and across, by Cedar policies over machines, tags and ports, locally and once per flow, deny by default; sandhi-hub authors and signs

Status: proposed
Date: 2026-12-16

## Context
Phase 9 ([[PHS-20261216-gz0d28]], the owner, 2026-12-16): the router is to decide who may
talk to whom, set at runtime from the CLI, later the TUI and sandhi-hub (a cloud service),
with Cedar as in saarthi, and stay lean ("This shouldn't become a bottleneck"). Today it only
picks the backend that owns a name (ADR-0001); any peer on a network reaches every forward.

Two experiments came first:
- [[EXP-20261216-h8y765]]: on a tailnet a machine is its stable node ID, kept across restart
  and rename and new on a lost state; names move and clash to `-1`, the node key changes on
  every start, tags are classes the tailnet's admin sets; finding a caller by `whois` reads
  the whole status, 17.4 ms. On iroh a machine is its endpoint id, proven by its key. No
  identity spans networks.
- [[EXP-20261216-j82pqe]]: a Cedar decision costs 18 µs a flow at the fleet's size (6.5 µs
  the decision, the rest building the request from strings), 107 µs at 1000 machines and
  208 policies, 0.04 µs from a cache, against 67 ms for the fastest connect; swapping sets
  every 10 ms does not stall decisions; cedar-policy adds 98 crates and 6.1 MB.

saarthi decides in its hub (its ADR-0081); sandhi cannot, as the data path is on the machine.

The owner chose (2026-12-16, [[AGS-20261216-h8y6f0]]), from these alternatives:
- Identity: machines as entities listing their ids per backend now, a sandhi key proven on
  every backend later, rather than the key now (a round trip per peer, sandhi peers only).
- Hub: it authors, signs and hands each node only its slice, rather than everything to
  every node; the local layer can only narrow what the hub allows, rather than widen it.
- Engine: Cedar behind a feature, rather than in the core.
- Rollout: an audit mode first, then enforcement per machine, rather than at once.
- Outbound: the machine and the local user as principal, rather than the machine alone.
- Across backends: a forward to a name another backend owns, rather than an open bridge.

## Decision
- **Who is who.** A rule never names a machine by a network name. Each backend's peers are
  `Identity` entities: `tailnet:<backend>:<stable node ID>` or `iroh:<endpoint id>`, with
  the backend, and the tailnet's tags as parents (`Tag::"tailnet:tag:neusis"`), which the
  tailnet vouches for. A `Machine` lists its identities; tags and groups of sandhi's own are
  parents of machines. The local user running sandhi is a `User` in this machine. An
  identity no machine lists still has its backend and its network's tags.
- **The schema.** Actions `in` (principal: the caller's `Identity`; resource: a `Port` of
  this machine, `<backend>/<port>/<protocol>`), `out` (principal: the local `User`;
  resource: the peer's `Identity`) and `across` (principal: the caller's `Identity`;
  resource: the target's `Identity` on the other backend). The flow's backend (for `across`
  both), port and protocol are in the request's context, so no port needs an entity before
  it is decided. The schema is versioned; a set that does not validate against
  it strictly is refused whole.
- **Where flows are decided.** In: when a forward or a `listen` accepts, before a byte
  reaches the local service. Out: in `connect`, `Node::dial` and `dial_udp`, and at a TUN
  flow's first packet. DNS answers every peer's name, as it cannot know the port a name will
  be dialled on, and pings (answered by the network, reaching no service) are a diagnostic
  outside the rules (the owner, 2026-12-17).
  Across: a forward whose `to` is a name another backend owns (`22 → karkinos.anklab-iroh:22`),
  decided per flow with both identities; this supersedes ADR-0001's "no gateway" for such
  forwards only. A refused dial is `PermissionDenied` to the library's caller, an `error`
  line to `sandhi connect`, a reset to a TUN flow; a refused caller's connection is closed
  before a byte reaches the service.
- **Lean.** Once per flow, never per packet. The caller's identity comes from an address →
  identity map kept current with each backend's peer list (no `whois` per connection);
  requests are built from entity ids held, not parsed; the entity set is live, updated as
  peers come and go. A decision cache, dropped on every change, comes when a node's policy
  count makes it worth it. Nothing on the data path waits on the network or on a change.
- **Layers.** The base is the hub's last verified bundle on a node that has a hub, else the
  config file (rendered by neusis). Above it, a local layer in the state directory, set from
  the CLI and kept across restarts, holds only refusals (`forbid`s): it narrows, never
  widens. Not tags: a tag added locally could bring a machine under a `permit`. Each layer is validated strictly before it is taken; the combined set is swapped
  in atomically.
- **sandhi-hub.** The hub authors machines, tags, groups and policies, and hands each node
  the slice that can name it, as a bundle with a version and the hub's signature. A node
  checks the signature against the hub key in its config, refuses an older version, keeps
  the last good bundle on disk and decides from it while the hub is away. The hub never
  decides a flow.
- **Deny by default, after an audit.** No policy allowing a flow means refused. A node runs
  in `audit` (decided, logged and counted, not enforced) or `enforce`; neusis renders a
  fleet policy allowing today's flows (ssh, mosh, yajna's hub), each machine audits, and
  enforcement is switched on per machine once the audit shows no unexpected refusals.
- **Where it sits.** The router is between the front ends and the backends, not a front end:
  it decides flows going either way through it. Its mode and decisions are its own report
  (`status`'s `router`, a line of its own in `sandhi status`), not one of the front ends'.
- **Telling.** Refusals are counted by the router and logged with the rule's id; `sandhi why` says which policy allowed or refused a flow; a candidate set can be tried
  before it is taken.
- **The engine is a feature.** `policy` (cedar-policy) is off by default in the library and
  on in the `sandhi` command. Without it a node still denies by default and decides from a
  plain allow-list of (direction, backend, identity or machine, port) given in the config or
  in code, with the same layers.

## Consequences
- A rule cannot be fooled by a rename or a reused name; it trusts each network's control
  plane for who holds an identity, as tailnet ACLs do, until a sandhi key is proven on every
  backend.
- Decisions cost microseconds against connects of tens of milliseconds; the price is in the
  build (6.1 MB with `policy`) and in keeping the entity set live.
- The fleet's flows must all be written down before enforcement; the audit mode is how the
  missing ones are found.
- A node with a hub still works offline on its last bundle, and its owner can still close
  something locally, never open what the hub has not.
- A bridge exists only where a forward names it, so a machine is not an open gateway.
- Two identities of one machine on two backends are one machine only because a bundle or the
  file says so: a wrong or stale entity decides wrongly, as in saarthi (its ADR-0081).
