#!/usr/bin/env bash
# RUN-20261216-j02gbz (EXP-20261216-h8y765): Q4 again, after RUN-20261216-h93ecv's iroh part
# timed out (its second endpoint fell back to [::1], which the IPv4 dialler could not
# reach). On rogue in the dev shell, from the repo root: one key on two endpoints, and an
# accepted connection's remote id. Loopback only. Writes run.log beside itself.
set -u
here=notes/runs/RUN-20261216-j02gbz
out=${YAJNA_RUN_DIR:-$here}
probe=notes/experiments/EXP-20261216-h8y765/idprobe
{
echo "== host"; date -u; hostname -s; git rev-parse --short HEAD
cargo build --manifest-path $probe/Cargo.toml --locked --release -q
$probe/target/release/idprobe iroh
echo "iroh exit: $?"
} 2>&1 | tee "$out/run.log"
