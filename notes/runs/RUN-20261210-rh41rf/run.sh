#!/usr/bin/env bash
# RUN-20261210-rh41rf (EXP-20261210-re6vgt): sandhi in a spark's proot home, by hand.
#
# From the repo root on rogue, whose own sandhi is on leoank with its TUN: `run.sh [spark]`
# (default lgspark1). No sudo. On the spark, inside its home (`launcher -c`), it builds sandhi
# at this commit, starts `sandhi up` with an ephemeral identity `sandhi-exp-<spark>-<rand>` on
# leoank publishing the spark's sshd, and checks: the join and its time, an ssh banner of
# ghost001 through `sandhi connect` from the spark, the spark's sshd from rogue by name (a
# banner through rogue's TUN, and a full ssh login and a 256 MiB read through `sandhi connect`,
# against the same read over the LMB network directly), and whether the DNS port was bound.
# The auth key goes over ssh's stdin into a 0600 file on the spark's local /ssd, never printed,
# and is deleted with the state at the end; the identity is ephemeral, so the tailnet drops it.
# The rerun of RUN-20261210-re6wcn, whose banner through rogue's TUN, tried 2 s after the join,
# came back empty in 10 s: here the TUN banner is tried with 30 s to answer, timed, then again
# after the login, three times.
# Writes run.log beside itself (or into $YAJNA_RUN_DIR).
set -u
spark=${1:-lgspark1}
here=notes/runs/RUN-20261210-rh41rf
out=${YAJNA_RUN_DIR:-$here}
rev=$(git rev-parse HEAD)
key=$HOME/.config/sandhi/leoank-authkey
work=/ssd/kumar/sandhi-exp-rh41rf
name=sandhi-exp-$spark-$RANDOM
L="~/.neusis/hosts/$spark/bin/launcher -c"
on() { ssh -o BatchMode=yes "$spark" "$@"; }
ts() { python3 -c 'import time;print(f"{time.time():.2f}")'; }
since() { python3 -c "print(f'{$(ts)-$1:.2f}')"; }
{
echo "== host"; date -u; echo "rev $rev, identity $name"; on 'uname -a'
git diff --quiet "origin/main" -- crates flake.nix flake.lock Cargo.lock || echo "WARNING: the tree differs from origin/main"

echo "== build sandhi at $rev inside $spark's home"
t0=$(ts)
bin=$(on "$L 'nix build --no-link --print-out-paths github:leoank/sandhi/$rev#sandhi'" 2>/dev/null | tail -1)/bin/sandhi
echo "built in $(since "$t0") s: $bin"
echo "RESULT build_s=$(since "$t0")"

echo "== start"
on "rm -rf $work; umask 077; mkdir -p $work; cat > $work/key" < "$key"
on "cat > $work/config.toml" <<TOML
state_dir = "$work/state"
socket = "$work/sandhi.sock"
dns = "127.0.0.1:53153"

[backends.leoank]
domains = ["tail73031.ts.net"]
forwards = [{ port = 22, to = "127.0.0.1:22" }]

[backends.leoank.tailnet]
hostname = "$name"
ephemeral = true
authkey_file = "$work/key"
TOML
# One proot session holds sandhi until $work/stop appears (or 15 minutes); in the background.
on "$L 'cd $work && ($bin --config config.toml up > up.log 2>&1 & echo \$! > pid; for _ in \$(seq 900); do [ -e stop ] && break; sleep 1; done; kill \$(cat pid); sleep 6; kill -9 \$(cat pid) 2>/dev/null; echo stopped >> up.log)'" > /dev/null 2>&1 &
holder=$!
t0=$(ts); ready=none
for _ in $(seq 240); do
  on "grep -q 'ready backend=leoank' $work/up.log 2>/dev/null" && { ready=$(since "$t0"); break; }
  sleep 0.5
done
echo "ready after $ready s (from the ssh that started it)"
echo "RESULT ready_s=$ready"
on "grep -v -i 'authkey\|login\.tailscale\|/a/' $work/up.log | head -20 | sed 's/^/  | /'"
on "$L '$bin --config $work/config.toml status'" 2>&1 | sed 's/^/  status: /'

echo "== from $spark out: ghost001's sshd through sandhi connect"
t0=$(ts)
b=$(on "$L 'timeout 20 $bin --config $work/config.toml connect sandhi-ghost001.leoank 22 < /dev/null | head -c 20'" 2>&1 | tr -d '\r')
echo "banner: $b ($(since "$t0") s, with the launcher)"
echo "RESULT out_banner=$( [[ $b == SSH-* ]] && echo yes || echo no )"

echo "== from rogue in: $spark's sshd by name"
python3 -c "import socket;print('rogue resolves', socket.gethostbyname('$name.tail73031.ts.net'))" 2>&1
tun() { local t0=$(ts) b; b=$(nc -w 30 "$name.tail73031.ts.net" 22 < /dev/null | head -c 20 | tr -d '\r'); echo "banner through rogue's TUN ($1): ${b:-none} in $(since "$t0") s"; echo "RESULT tun_$1=$( [[ $b == SSH-* ]] && echo yes || echo no )"; }
tun first
px=(-o BatchMode=yes -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o LogLevel=ERROR -o "ProxyCommand=sandhi connect %h %p")
t0=$(ts); h=$(ssh "${px[@]}" "kumar@$name.leoank" hostname 2>&1); echo "ssh login: $h ($(since "$t0") s)"
echo "RESULT login=$( [[ $h == $spark* ]] && echo yes || echo no )"
for i in 1 2 3; do tun again$i; done
t0=$(ts); n=$(ssh "${px[@]}" "kumar@$name.leoank" 'head -c 268435456 /dev/zero' | wc -c); s=$(since "$t0")
echo "256 MiB through sandhi: $n bytes in $s s"
echo "RESULT sandhi_MiBps=$(python3 -c "print(f'{256/$s:.1f}')")"
t0=$(ts); n=$(ssh -o BatchMode=yes "$spark" 'head -c 268435456 /dev/zero' | wc -c); s=$(since "$t0")
echo "256 MiB over the LMB network directly: $n bytes in $s s"
echo "RESULT direct_MiBps=$(python3 -c "print(f'{256/$s:.1f}')")"

echo "== the DNS port and the end"
on "grep -i 'dns' $work/up.log | head -3 | sed 's/^/  | /'"
on "touch $work/stop"; wait $holder
on "tail -3 $work/up.log | sed 's/^/  | /'; rm -rf $work; ls -d $work 2>&1 | sed 's/^/  /'"
} 2>&1 | tee "$out/run.log.tmp"
grep '^RESULT' "$out/run.log.tmp" | cut -d' ' -f2- | tr '\n' ' ' | sed 's/^/===RESULT=== /;s/$/\n/' | tee -a "$out/run.log.tmp"
mv "$out/run.log.tmp" "$out/run.log"
