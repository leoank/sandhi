#!/usr/bin/env bash
# RUN-20261216-j82tm4 (EXP-20261216-j82pqe): a Cedar decision on sandhi's data path. On rogue
# in the dev shell, from the repo root: cedarcost at 10, 100 and 1000 machines (Q1-Q3); a
# `sandhi connect` to three peers through the running daemon, 10 each, timed to sshd's first
# line (Q4); cedarsize built clean with and without cedar-policy (Q5). Every public IPv4
# address is written <public-ip>. Writes run.log beside itself (or into $YAJNA_RUN_DIR).
set -u
here=notes/runs/RUN-20261216-j82tm4
out=${YAJNA_RUN_DIR:-$here}
exp=notes/experiments/EXP-20261216-j82pqe
scratch=$(mktemp -d)
now() { perl -MTime::HiRes=time -e 'printf "%.4f", time'; }
redact() {
  perl -pe 's{\b(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})\b}{
    my ($a,$b)=($1,$2);
    ($a==10 || $a==127 || ($a==100 && $b>=64 && $b<=127) || ($a==192 && $b==168)
      || ($a==172 && $b>=16 && $b<=31) || ($a==198 && ($b==18 || $b==19)) || $a==0 || $a>=224
      || ($a==203 && $b==0)) ? "$1.$2.$3.$4" : "<public-ip>"}ge'
}
connects() { # name: 10 connects, each timed from start to sshd's banner line
  local t0 t1 line times=()
  for i in $(seq 1 10); do
    t0=$(now)
    line=$(sandhi connect "$1" 22 </dev/null 2>&1 | head -1)
    t1=$(now)
    times+=("$(perl -e "printf '%.1f', ($t1-$t0)*1000")")
  done
  echo "  $1: ${line:0:20} ms: ${times[*]}"
}
size() { # label, flags
  local label=$1 t0 t1 crates bytes; shift
  crates=$(cargo tree --manifest-path $exp/cedarsize/Cargo.toml --locked -e normal,build --prefix none -f '{p}' "$@" \
    | sed 's/ (\*)$//; s/ (proc-macro)$//' | sort -u | wc -l | tr -d ' ')
  t0=$(now)
  CARGO_TARGET_DIR=$scratch/$label cargo build --manifest-path $exp/cedarsize/Cargo.toml --locked --release -q "$@"
  t1=$(now)
  bytes=$(wc -c <"$scratch/$label/release/cedarsize" | tr -d ' ')
  perl -e "printf \"  %-6s %4d crates  %6.1f s  %10d bytes\n\", '$label', $crates, $t1-$t0, $bytes"
}
{
echo "== host"; date -u; hostname -s; uname -sm; rustc --version; git rev-parse --short HEAD
echo "== Q1-Q3 cedarcost (release)"
cargo build --manifest-path $exp/cedarcost/Cargo.toml --locked --release -q
$exp/cedarcost/target/release/cedarcost 10 100 1000
echo "== Q4 sandhi connect, 10 each (ms from start to sshd's first line)"
for p in lgspark4.anklab-iroh karkinos.anklab-iroh sandhi-ghost001.leoank; do connects "$p"; done
sandhi peers 2>&1 | grep -E "^(lgspark4|karkinos|sandhi-ghost001) +(anklab-iroh|leoank)" | sed 's/  */ /g'
echo "== Q5 cedarsize: the core, then with cedar-policy (clean release, stripped)"
size core
size cedar --features cedar
} 2>&1 | redact | tee "$out/run.log"
rm -rf "$scratch"
