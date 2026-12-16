#!/usr/bin/env bash
# RUN-20261216-h93ecv (EXP-20261216-h8y765): what stays constant for a machine. On rogue in the
# dev shell, from the repo root: the experiment's idprobe joins leoank with ephemeral devices
# named sandhi-exp9-* using leoank's auth key file (read by the program, never printed), runs
# restart, rename, lost state, takeover (waiting up to 15 minutes for the first device to
# go) and 20 timed lookups of an inbound caller; then iroh's ids on loopback. Every public
# IPv4 address is written <public-ip>. Writes run.log beside itself (or into $YAJNA_RUN_DIR).
set -u
here=notes/runs/RUN-20261216-h93ecv
out=${YAJNA_RUN_DIR:-$here}
probe=notes/experiments/EXP-20261216-h8y765/idprobe
scratch=$(mktemp -d)
redact() {
  perl -pe 's{\b(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})\b}{
    my ($a,$b)=($1,$2);
    ($a==10 || $a==127 || ($a==100 && $b>=64 && $b<=127) || ($a==192 && $b==168)
      || ($a==172 && $b>=16 && $b<=31) || ($a==198 && ($b==18 || $b==19)) || $a==0 || $a>=224
      || ($a==203 && $b==0)) ? "$1.$2.$3.$4" : "<public-ip>"}ge'
}
{
echo "== host"; date -u; hostname -s; git rev-parse --short HEAD
cargo build --manifest-path $probe/Cargo.toml --locked --release -q
$probe/target/release/idprobe tailnet "$HOME/.config/sandhi/leoank-authkey" "$scratch"
echo "tailnet exit: $?"
$probe/target/release/idprobe iroh
echo "iroh exit: $?"
} 2>&1 | grep -v ' tsnet \| LocalBackend \| AuthLoop' | redact | tee "$out/run.log"
rm -rf "$scratch"
