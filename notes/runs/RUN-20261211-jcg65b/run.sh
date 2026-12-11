#!/usr/bin/env bash
# RUN-20261211-jcg65b (EXP-20261211-jcg5xs): pathprobe on rogue, on leoank: what does a
# dutavas know about each peer's path and traffic, from tsnet's status and a disco ping,
# before and after traffic and after a wait?
#
# Run from the repo root on rogue. Builds pathprobe (release, --locked) in the flake's dev
# shell against its libtailscale, its target outside the repo, and runs it with rogue's
# sandhi key (~/.config/sandhi/leoank-authkey, read by the probe, never printed). The
# identity is ephemeral and logs out at the end. Its state holds node keys, so it lives in
# a temporary directory deleted at the end. tsnet's stderr is kept only for lines without a
# login URL. Takes about a minute and a half. Writes run.log beside itself (or into
# $YAJNA_RUN_DIR).
set -euo pipefail
here=notes/runs/RUN-20261211-jcg65b
exp=notes/experiments/EXP-20261211-jcg5xs
out=${YAJNA_RUN_DIR:-$here}
tmp=$(mktemp -d /tmp/sandhi-path.XXXXXX)
trap 'rm -rf "$tmp"' EXIT
export SANDHI_EXP_KEY=$HOME/.config/sandhi/leoank-authkey
export CARGO_TARGET_DIR=$tmp/target
nix develop -c cargo build -q --release --locked --manifest-path "$exp/pathprobe/Cargo.toml"
{
  echo "== host"; uname -a; date -u; id -un
  "$tmp/target/release/pathprobe" "$tmp/state" 2>>"$tmp/stderr" || echo "pathprobe exited $?"
  echo "== tsnet's log: path lines"
  grep -a -i -E 'magicsock: .*(derp|endpoint|direct|disco)' "$tmp"/state/*.tsnet.log | grep -a -v -i -E 'login.tailscale|authkey|tskey|cleanup' | tail -40
} 2>&1 | tee "$out/run.log"
