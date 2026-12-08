#!/usr/bin/env bash
# RUN-20261207-rpp6vd (EXP-20261207-rpp57b): closeprobe on rogue, on leoank: does
# tailscale_close end a hung tailscale_up, and does a new instance on the same state join?
#
# Run from the repo root on rogue. Builds closeprobe (release, --locked) in the flake's dev
# shell against its libtailscale (netmap cache off), its target outside the repo, and runs
# it with rogue's sandhi key (~/.config/sandhi/leoank-authkey, read by the probe, never
# printed). Part A's identity is ephemeral and ends logged out; part B's is not ephemeral
# and stays on leoank, offline, as sandhi-exp-closeb<pid>, for the owner to delete. The
# state holds node keys, so it lives in a temporary directory deleted at the end. tsnet's
# stderr is kept only for lines without a login URL. Takes up to about 10 minutes. Writes
# run.log beside itself (or into $YAJNA_RUN_DIR).
set -euo pipefail
here=notes/runs/RUN-20261207-rpp6vd
exp=notes/experiments/EXP-20261207-rpp57b
out=${YAJNA_RUN_DIR:-$here}
tmp=$(mktemp -d /tmp/sandhi-close.XXXXXX)
trap 'rm -rf "$tmp"' EXIT
export SANDHI_EXP_KEY=$HOME/.config/sandhi/leoank-authkey
export CARGO_TARGET_DIR=$tmp/target
nix develop -c cargo build -q --release --locked --manifest-path "$exp/closeprobe/Cargo.toml"
{
  echo "== host"; uname -a; date -u; id -un
  "$tmp/target/release/closeprobe" "$tmp/state" 2>>"$tmp/stderr" || echo "closeprobe exited $?"
  echo "== tsnet's stderr, login URLs dropped"
  grep -a -v 'login.tailscale.com' "$tmp/stderr" | tail -30
  echo "== tsnet's logs: state changes and closes"
  for f in "$tmp"/state/*.tsnet.log; do echo "-- $(basename "$f")"; grep -a -i -E 'ipn state|disk cache|Close|shutdown|LoggedOut' "$f" | grep -a -v -i -E 'login.tailscale|authkey|tskey' | tail -60; done
} 2>&1 | tee "$out/run.log"
