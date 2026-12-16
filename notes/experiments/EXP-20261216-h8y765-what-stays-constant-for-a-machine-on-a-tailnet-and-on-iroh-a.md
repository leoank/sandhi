---
id: EXP-20261216-h8y765
type: experiment
schema_version: 1
title: what stays constant for a machine on a tailnet and on iroh, and what each network vouches for about a caller
project: PRJ-0001
status: concluded         # planned | active | paused | concluded | abandoned
outcome: positive         # null | positive | negative | inconclusive | infra
influenced_by: []
created: 2026-12-16
author: agent:claude
protocols: []
materials: []
tags: [router, identity, phase-9]
review: pending
---

## Question
Phase 9 ([[PHS-20261216-gz0d28]]) decides every flow by Cedar policies over tags on peers.
A rule has to name a machine by something that stays with that machine and that its network
vouches for, not something a machine can claim or another can inherit. The owner (2026-12-16):
"the names on tailnet can be changed and can be assigned to different machines … think
about this carefully and what are things that stays constant for a machine."

- **Q1, a tailnet.** Of what tsnet's status gives for a node (the MagicDNS name, the host
  name, the stable node id `ID`, the node key `PublicKey`, the owner `UserID`, the `Tags`),
  which stay the same across a restart from saved state, a rename, a lost state directory
  (a fresh join with the same name), and another device taking a name its first holder
  freed?
- **Q2, who sets what.** Which of these can a device choose for itself, and which only the
  tailnet (its admin, an auth key) gives?
- **Q3, a caller.** For an inbound tailnet connection, what does sandhi learn of the caller
  (today `whois` reads the whole status per connection), and how long does that take?
- **Q4, iroh.** Is the endpoint id the same across restarts and networks, and is an inbound
  connection's remote id the dialler's own, proven by its key?

## Hypothesis and predictions
H1: on a tailnet only the stable node id is the machine's (while it stays a member); the
name follows whoever holds it, the node key outlives a restart but not a lost state, and tags
and user are classes, not machines. On iroh the endpoint id is the machine's, proven.

1. A restart from the same state keeps the name, `ID` and `PublicKey`.
2. A rename (the same state, a new host name) keeps `ID` and `PublicKey` and changes the
   name.
3. A lost state directory joining under the same host name is a new device: a new `ID` and
   `PublicKey`, and while the old device is still listed the new one gets a suffixed name
   (`-1`).
4. Once the first device is gone, a new device joining under its host name gets that very
   name with a different `ID`: a name moves to another machine.
5. Tags and `UserID` are the same for every device joined with one auth key (leoank's gives
   `tag:neusis`): they say what class a machine is, not which. libtailscale gives a device
   no way to set its own tags; the auth key does.
6. The caller of an inbound connection is found in the status by its address, with its
   `ID`, `PublicKey` and tags; a status read takes ~20 ms ([[EXP-20261129-32esk5]]), too
   slow for every connection without a cache.
7. iroh: one secret key gives one endpoint id on any address; the accepted connection's
   remote id is the dialler's.

If 1 or 2 fails, even `ID` cannot anchor a rule and machines need an identity of sandhi's
own; if 4 fails, names are safer than feared but still not proof.

## Plan
1. `idprobe/`, a binary on `sandhi-tailnet` and `iroh`: `self` joins (ephemeral) with a
   state directory and host name and prints its own status entry's identity fields;
   `serve` listens on a port and, per caller, times a `whois` and prints the caller's
   fields; `dial` connects to a name; `iroh` runs Q4 on loopback.
2. The run script, on rogue with leoank's auth key file (read by the program, never
   printed), devices ephemeral and named `sandhi-exp9-*`: restart, rename, lost state,
   takeover (polling until the first holder is gone, up to 15 minutes), whois timed 20
   times, and iroh. Public addresses redacted.
3. Q2 from what libtailscale lets a device set (read from its API) and from the auth key's
   behaviour; what is not testable from a device (an admin renaming it, key expiry) is said
   as such, from Tailscale's documentation, not measured.

## Success criteria
- Every prediction answered with what was seen, and the identity a rule may rest on stated
  for each kind of network.
## Runs
One line per run after its link, what was tried and what it showed; `yajna validate`
rejects a bare link here. Metric runs also land in results.tsv.
- [[RUN-20261216-h93ecv]] leoank, ephemeral devices: the stable ID kept across restart and
  rename, new on lost state; the node key new on every start; names follow a rename and get
  `-1`, `-2` on a clash; UserID differs by viewer; a caller's lookup 17.4 ms median; the
  takeover not reached (offline devices stayed listed); its iroh part timed out
- [[RUN-20261216-j02gbz]] iroh on loopback: one key one id on any address; an accepted
  connection's remote id is the dialler's
- [[RUN-20261216-h93ecv]] compute run, not yet described
- [[RUN-20261216-j02gbz]] compute run, not yet described

## Conclusion
Written when status becomes `concluded`; an agent's draft waits for a human to approve it.

Draft (agent:claude, 2026-12-16), positive (H1 held, with the node key less stable than
predicted and the takeover not reached):

- **On a tailnet, a machine is its stable node ID (1, 2, 3).** Tailscale's `ID` (e.g.
  `n7oqXDe8hg11CNTRL`) stayed across a restart and a rename and was new for a lost state:
  it is the device's membership, given by the control plane. The node key was new on every
  start (prediction 1 wrong for it), so it names a session, not a machine; the machine key,
  which Tailscale says never rotates, is not visible through tsnet's status.
- **Names are not identities (2, 3; 4 not reached).** A rename moved the MagicDNS name at
  once (the device's own status lagged); a fresh device asking for a taken name got `-1`,
  then `-2`. Whether a freed name goes to the next device was not seen: the first device was
  still listed after 15 minutes, and the day's ephemeral devices were all still listed
  hours later. Tailscale's documentation leaves names to whoever holds them, so a rule on a
  name trusts every future holder.
- **Tags and user are classes, vouched for by the tailnet (5).** Every device joined with
  leoank's key carried `tag:neusis`; `UserID` for a tagged device differed by who looked.
  Only tag owners in the tailnet's policy file, or an auth key carrying the tag, can tag a
  device (Tailscale's documentation); libtailscale gives a device no way to set its own.
  Tags say what kind of machine, set by the tailnet's admin, not which machine.
- **A caller is known by its address, at a cost (6).** `whois` found the caller with its ID
  and tags; one lookup reads the whole status, 17.4 ms median. Per connection that is too
  slow; the router needs an address → identity map kept current as the peer list changes.
- **On iroh, a machine is its endpoint id, proven (7).** The id comes from the key alone,
  on any address, and an accepted connection's remote id is the dialler's.

For 9.3: a rule names a tailnet machine by its stable ID (trusting the tailnet's control
plane and admin, as tailnet ACLs do) and an iroh machine by its endpoint id; never by a
name; tags from the tailnet are classes it vouches for. No identity spans networks: one
machine is a tailnet ID on each tailnet and an endpoint id on iroh, so tying them together
(sandhi's own tags and groups, set in the file or by sandhi-hub, or a key of sandhi's own
proven on every backend) is a design choice. Ephemeral devices are not cleaned up quickly:
experiments should use fewer and reuse them.

Tailscale's documentation used: node keys (https://tailscale.com/kb/1010/node-keys), tags
(https://tailscale.com/docs/features/tags), auth keys
(https://tailscale.com/docs/features/access-control/auth-keys).
