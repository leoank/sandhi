#!/usr/bin/env bash
# EXP-20261128-r57nww: one stack (STACK=ipstack|netstack) through a TUN on ghost001.
#
# Run from the repo root on rogue. Copies stackprobe, bench.py and the two inner scripts to a
# temporary directory on ghost001, builds stackprobe there (release, --locked), and runs the
# bench in a user and network namespace (unshare --user --map-root-user --net): no sudo,
# nothing leaves the namespace, no tailnet joined. The temporary directory is removed at the
# end. Output: run.log in $YAJNA_RUN_DIR, else out-$STACK/ beside this script.
# NOWSCALE=1 turns TCP window scaling off inside the namespace (a diagnostic run).
set -u
STACK=${STACK:?set STACK=ipstack or STACK=netstack}
here=notes/experiments/EXP-20261128-r57nww
NOWSCALE=${NOWSCALE:-0}
out=${YAJNA_RUN_DIR:-$here/out-$STACK$( [ "$NOWSCALE" = 1 ] && echo -nowscale)}
host=${HOST:-ghost001}
mkdir -p "$out"
dir=$(ssh "$host" mktemp -d /tmp/sandhi-stack.XXXXXX) || exit 1
rsync -a --exclude target "$here/stackprobe" "$here/bench.py" "$here/remote.sh" "$here/netns.sh" "$host:$dir/" || exit 1
ssh "$host" bash "$dir/remote.sh" "$STACK" "$NOWSCALE" 2>&1 | tee "$out/run.log"
