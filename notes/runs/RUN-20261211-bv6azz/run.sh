#!/usr/bin/env bash
# RUN-20261211-bv6azz (EXP-20261211-bk7d7h): udpprobe on oppy (x86_64 Linux, the patch's
# SOCK_SEQPACKET path), on leoank: with the datagram socketpair patched into the flake's
# libtailscale, are udp boundaries kept both ways, and is a closed connection noticed?
#
# Run from the repo root on rogue. Copies this tree (tracked and new files, as they are) to a
# temporary directory on oppy, builds udpprobe there in the flake's dev shell, and runs it
# with oppy's sandhi key (~/.config/sandhi/leoank-authkey, a home secret, read by the
# probe, never printed). Both identities are ephemeral and closed at the end. The remote
# directory, state included, is deleted at the end. Writes run.log beside itself (or into
# $YAJNA_RUN_DIR). In place of RUN-20261211-bk7dzr on ghost001, stopped while its 4 cores
# built the dev shell's yajna from source; oppy has 384.
set -euo pipefail
here=notes/runs/RUN-20261211-bv6azz
exp=notes/experiments/EXP-20261211-bk7d7h
out=${YAJNA_RUN_DIR:-$here}
rdir=$(ssh -o BatchMode=yes oppy 'mktemp -d /tmp/sandhi-udp.XXXXXX')
trap 'ssh -o BatchMode=yes oppy "rm -rf $rdir"' EXIT
git ls-files -co --exclude-standard -z | rsync -a --from0 --files-from=- ./ "oppy:$rdir/src/"
{
  echo "== host"; ssh -o BatchMode=yes oppy 'uname -a; date -u; id -un'
  ssh -o BatchMode=yes oppy "cd $rdir/src && git init -q && git add -A >/dev/null 2>&1; export SANDHI_EXP_KEY=\$HOME/.config/sandhi/leoank-authkey CARGO_TARGET_DIR=$rdir/target; nix develop -c cargo build -q --release --locked --manifest-path $exp/udpprobe/Cargo.toml 2>&1 | grep -v '^warning: Git' | tail -5; $rdir/target/release/udpprobe $rdir/state 2>>$rdir/stderr || echo \"udpprobe exited \$?\"; echo '== tsnet logs: the patch and state changes'; for f in $rdir/state/*.tsnet.log; do echo \"-- \$(basename \$f)\"; grep -a -i -E 'libtailscale.udp|ipn state|LoggedOut' \$f | grep -a -v -i -E 'login.tailscale|authkey|tskey' | tail -20; done"
} 2>&1 | tee "$out/run.log"
