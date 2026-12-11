#!/usr/bin/env bash
# RUN-20261211-b9nsvt (EXP-20261211-b9nsnw): udpprobe on rogue, on leoank: does tsnet's udp,
# dialled and listened through libtailscale's C API, keep datagram boundaries both ways?
#
# Run from the repo root on rogue. Builds udpprobe (release, --locked) in the flake's dev
# shell against its libtailscale, its target outside the repo, and runs it with rogue's
# sandhi key (~/.config/sandhi/leoank-authkey, read by the probe, never printed). Both
# identities are ephemeral and are closed at the end, which logs them out. The state holds
# node keys, so it lives in a temporary directory deleted at the end. tsnet's stderr is kept
# only for lines without a login URL. Takes about a minute. Writes run.log beside itself (or
# into $YAJNA_RUN_DIR).
set -euo pipefail
here=notes/runs/RUN-20261211-b9nsvt
exp=notes/experiments/EXP-20261211-b9nsnw
out=${YAJNA_RUN_DIR:-$here}
tmp=$(mktemp -d /tmp/sandhi-udp.XXXXXX)
trap 'rm -rf "$tmp"' EXIT
export SANDHI_EXP_KEY=$HOME/.config/sandhi/leoank-authkey
export CARGO_TARGET_DIR=$tmp/target
nix develop -c cargo build -q --release --locked --manifest-path "$exp/udpprobe/Cargo.toml"
{
  echo "== host"; uname -a; date -u; id -un
  "$tmp/target/release/udpprobe" "$tmp/state" 2>>"$tmp/stderr" || echo "udpprobe exited $?"
  echo "== tsnet's stderr, login URLs dropped"
  grep -a -v 'login.tailscale.com' "$tmp/stderr" | tail -30
  echo "== tsnet's logs: state changes and closes"
  for f in "$tmp"/state/*.tsnet.log; do echo "-- $(basename "$f")"; grep -a -i -E 'ipn state|disk cache|Close|shutdown|LoggedOut' "$f" | grep -a -v -i -E 'login.tailscale|authkey|tskey' | tail -60; done
} 2>&1 | tee "$out/run.log"
