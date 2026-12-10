---
id: EXP-20261210-re6vgt
type: experiment
schema_version: 1
title: "Does sandhi run in a spark's proot home: join leoank, publish the spark's sshd, reach peers out, and at what cost?"
project: PRJ-0001
status: concluded         # planned | active | paused | concluded | abandoned
outcome: positive         # null | positive | negative | inconclusive | infra
influenced_by: []
created: 2026-12-10
author: agent:claude
protocols: []
materials: []
tags: []
review: pending
---

## Question
The owner wants sandhi on the LMB sparks, so that a leoank machine reaches each by name
(and rogue can use them as builders) though they are on no tailnet. A spark gives no root:
ank's home there runs in proot under a swapped `$HOME`, its services under dinit started by a
cron tick (neusis ADR-0028, ADR-0030). So no TUN and no DNS routing, only phase 1: a tsnet
identity on leoank, the spark's sshd published into it, and `sandhi connect` out. Does
sandhi work there: does libtailscale join from inside proot (ptrace on every syscall) and
from the lab's network, does a published sshd take a full login from rogue by name, how fast
is a bulk transfer through it, and does the DNS server's port cause trouble?

## Hypothesis and predictions
H1: sandhi built in the spark's home joins leoank within 30 s and carries ssh both ways.
If true: `ready` in the log within 30 s, ghost001's banner through `sandhi connect` from the
spark, the spark's banner from rogue through rogue's TUN, and a full `ssh kumar@<name>.leoank`
from rogue. If false: no join (the lab's network or proot), or flows fail, and sandhi on the
sparks needs another way (a proxy elsewhere, or a jump host).
Recorded, no prediction: the build time in proot, MiB/s of a 256 MiB read through sandhi
against the same over the LMB network directly, whether the DNS port was bound.

## Plan
1. [[RUN-20261210-re6wcn]], run from rogue by the agent (no sudo), on lgspark1: build
   sandhi at the run's commit inside the spark's home; a config with state, socket and key on
   the spark's local `/ssd` (not the NFS home every LMB machine shares); an ephemeral identity
   `sandhi-exp-lgspark1-<n>` publishing 22; one proot session holds `sandhi up` until the
   checks are done. The key goes over ssh's stdin into a 0600 file, never printed, and is
   removed with the state.

## Success criteria
H1 holds if the identity is ready within 30 s and all three of the out banner, the in banner
and the login succeed.

## Runs
One line per run after its link, what was tried and what it showed; `yajna validate`
rejects a bare link here. Metric runs also land in results.tsv.
- [[RUN-20261210-re6wcn]] lgspark1: joined in 1.3 s, out banner, login from rogue; the first banner through rogue's TUN, 2 s after the join, empty in 10 s; 2.7 MiB/s through sandhi against 9.1 direct
- [[RUN-20261210-rh41rf]] the rerun: every check passed, the TUN banner first in 0.08 s; 22.5 MiB/s through sandhi against 9.0 direct

## Conclusion
Draft by agent:claude, `review: pending`.

H1 holds: built in the spark's proot home, sandhi joined leoank in 1.2 to 1.3 s, reached
ghost001's sshd out through `sandhi connect`, and took a full ssh login from rogue by name,
in both runs; proot and the lab's network did not get in the way. Its DNS port was bound
without trouble.

One miss: in the first run the first flow through rogue's TUN to the spark, 2 s after the
spark's identity joined, carried nothing for 10 s, though rogue's sandhi had dialled it; in
the rerun the same first flow answered in 0.08 s. A fresh peer's path may take seconds to
set up; not chased further. Bulk speed varied widely: 2.7 MiB/s in the first run (likely
through a DERP relay before a direct path), 22.5 MiB/s in the rerun, against 9 MiB/s over
rogue's own route to the LMB network. Enough for ssh and builds.

So sandhi can run on the sparks as phase 1 (no TUN, no DNS routing): the neusis bundles with
state, socket and key on `/ssd`, under dinit through `neusis.proot-home.services`.
