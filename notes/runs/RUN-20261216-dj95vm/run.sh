#!/usr/bin/env bash
# RUN-20261216-dj95vm (EXP-20261216-dj0xab): what each of sandhi's pieces costs an embedder,
# and two tailnet nodes of leoank in one process beside the system's daemon. Run from the repo
# root on rogue in the dev shell (it sets LIBTAILSCALE_LIB_DIR). Q1 builds the experiment's
# embedcost once per configuration in a fresh target directory (clean release, stripped; the
# crate sources are already downloaded, so no network time); Q2 runs twonodes with leoank's
# auth key file, read by the program, never printed. Every public IPv4 address is written
# <public-ip>. Writes run.log beside itself (or into $YAJNA_RUN_DIR).
set -u
here=notes/runs/RUN-20261216-dj95vm
out=${YAJNA_RUN_DIR:-$here}
exp=notes/experiments/EXP-20261216-dj0xab
scratch=$(mktemp -d)
now() { perl -MTime::HiRes=time -e 'printf "%.1f", time'; }
redact() {
  perl -pe 's{\b(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})\b}{
    my ($a,$b)=($1,$2);
    ($a==10 || $a==127 || ($a==100 && $b>=64 && $b<=127) || ($a==192 && $b==168)
      || ($a==172 && $b>=16 && $b<=31) || ($a==198 && ($b==18 || $b==19)) || $a==0 || $a>=224
      || ($a==203 && $b==0)) ? "$1.$2.$3.$4" : "<public-ip>"}ge'
}
cost() { # label, cargo feature flags...
  local label=$1 t0 t1 crates bytes; shift
  local manifest=$exp/embedcost/Cargo.toml target=$scratch/$label
  crates=$(cargo tree --manifest-path $manifest --locked -e normal,build --prefix none -f '{p}' "$@" \
    | sed 's/ (\*)$//; s/ (proc-macro)$//' | sort -u | wc -l | tr -d ' ')
  t0=$(now)
  if CARGO_TARGET_DIR=$target cargo build --manifest-path $manifest --locked --release -q "$@" 2>"$scratch/$label.err"; then
    t1=$(now)
    bytes=$(wc -c <"$target/release/embedcost" | tr -d ' ')
    perl -e "printf \"  %-10s %4d crates  %6.1f s  %10d bytes  %5.1f MB\n\", '$label', $crates, $t1-$t0, $bytes, $bytes/1e6"
  else
    echo "  $label: build FAILED"; sed 's/^/    /' "$scratch/$label.err" | tail -20
  fi
  rm -rf "$target"
}
{
echo "== host"; date -u; hostname -s; uname -sm; rustc --version; git rev-parse --short HEAD
echo "== Q1: each piece on the core, then all (crates in the build graph, clean release build, stripped binary)"
cost core
for f in iroh tailnet tun dns control config cli; do cost "$f" --features "$f"; done
cost all --all-features
echo "  libtailscale.a (the flake's Go build, linked by tailnet): $(wc -c <"$LIBTAILSCALE_LIB_DIR/libtailscale.a" | tr -d ' ') bytes"
echo "== Q2: the system daemon's leoank before"
sandhi status | grep -E '^ *(BACKEND|leoank)'
echo "== Q2: twonodes"
cargo build --manifest-path $exp/twonodes/Cargo.toml --locked --release -q
timeout_s=300
$exp/twonodes/target/release/twonodes "$HOME/.config/sandhi/leoank-authkey" tail73031.ts.net sandhi-rogue &
pid=$!
( sleep $timeout_s; kill $pid 2>/dev/null && echo "twonodes: killed after ${timeout_s} s" ) &
wait $pid; echo "twonodes exit: $?"
echo "== Q2: the system daemon's leoank after"
sandhi status | grep -E '^ *(BACKEND|leoank)'
} 2>&1 | redact | tee "$out/run.log"
rm -rf "$scratch"
