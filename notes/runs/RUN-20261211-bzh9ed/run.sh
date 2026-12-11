#!/usr/bin/env bash
# RUN-20261211-bzh9ed (EXP-20261211-bk7d7h): udpprobe on rogue (darwin, the patch's
# SOCK_DGRAM path), on leoank: with the datagram socketpair patched into the flake's
# libtailscale, are udp boundaries kept both ways, and is a closed connection noticed? This
# run (item 3.2b) sets SANDHI_EXP_EMPTY_CLOSE: each end writes an empty datagram before it
# closes, the convention proposed for darwin.
#
# Run from the repo root on rogue. Builds udpprobe (release, --locked) in the flake's dev
# shell against its libtailscale, its target outside the repo, and runs it with rogue's
# sandhi key (~/.config/sandhi/leoank-authkey, read by the probe, never printed). Both
# identities are ephemeral and are closed at the end, which logs them out. The state holds
# node keys, so it lives in a temporary directory deleted at the end. tsnet's stderr is kept
# only for lines without a login URL. Takes about a minute. Writes run.log beside itself (or
# into $YAJNA_RUN_DIR).
set -euo pipefail
here=notes/runs/RUN-20261211-bzh9ed
exp=notes/experiments/EXP-20261211-bk7d7h
out=${YAJNA_RUN_DIR:-$here}
tmp=$(mktemp -d /tmp/sandhi-udp.XXXXXX)
trap 'rm -rf "$tmp"' EXIT
export SANDHI_EXP_EMPTY_CLOSE=1
export SANDHI_EXP_KEY=$HOME/.config/sandhi/leoank-authkey
export CARGO_TARGET_DIR=$tmp/target
nix develop -c cargo build -q --release --locked --manifest-path "$exp/udpprobe/Cargo.toml"
{
  echo "== host"; uname -a; date -u; id -un
  "$tmp/target/release/udpprobe" "$tmp/state" 2>>"$tmp/stderr" || echo "udpprobe exited $?"
  echo "== tsnet's stderr, login URLs dropped"
  grep -a -v 'login.tailscale.com' "$tmp/stderr" | tail -30
  echo "== tsnet's logs: state changes and closes"
  for f in "$tmp"/state/*.tsnet.log; do echo "-- $(basename "$f")"; grep -a -i -E 'libtailscale.udp|ipn state|Close|shutdown|LoggedOut' "$f" | grep -a -v -i -E 'login.tailscale|authkey|tskey' | tail -60; done
} 2>&1 | tee "$out/run.log"
