#!/usr/bin/env bash
# RUN-20261211-crfjbh (EXP-20261211-c4ywwn): mosh from rogue to oppy by a tailnet name,
# through sandhi's TUN on rogue and a UDP forward on oppy, with this tree's sandhi on both.
#
# Run from the repo root on rogue, by the agent; no sudo. It:
# - builds sandhi from this tree on rogue and, from a copy, on oppy;
# - on oppy starts a UDP echo on 127.0.0.1:60002 and a hand-run sandhi, an ephemeral leoank
#   identity `sandhi-exp-mosh-<n>` with forwards 22/tcp, 60001/udp (mosh) and 60002/udp (the
#   echo), its state, socket and DNS port (127.0.0.1:53155) its own, with oppy's leoank key
#   (~/.config/sandhi/leoank-authkey, a home secret, read by sandhi, never printed);
# - on rogue stops the sandhi agent for the length of the run and runs this tree's sandhi on
#   the agent's own config, so rogue's TUN and DNS are the new code's; the agent is put back
#   at the end, whatever happens;
# - from rogue: resolves the name, sends UDP datagrams to the echo through the TUN, then runs
#   `mosh -p 60001` to the name with a command that prints a marker, under `script` for a tty.
# Everything on oppy is under a temporary directory removed at the end; the identity is
# ephemeral. Writes run.log beside itself (or into $YAJNA_RUN_DIR). The rerun of
# RUN-20261211-c4yw8p, whose `timeout` macOS has not: nixpkgs' coreutils' here; and of
# RUN-20261211-c6k2tf: it waits for the agent's sandhi to be gone before starting this tree's,
# and mosh resolves the name itself (--experimental-remote-ip=local); and of
# RUN-20261211-c8nmq6: mosh's ssh gets 60 s to connect and its output is kept, and the pty
# gets a size (24x80), as mosh's client stops on a 0-row terminal; and of
# RUN-20261211-cadq4e, whose ssh timed out: three ssh banners through the TUN, timed, before
# mosh, and every flow line of both sides kept; and, after RUN-20261211-cg9fs6 found the
# cause (the 8000-byte datagram's fragments stopped the TUN's forwarder), with the fix.
set -u
here=notes/runs/RUN-20261211-crfjbh
out=${YAJNA_RUN_DIR:-$here}
name=sandhi-exp-mosh-$RANDOM
agent=gui/$(id -u)/org.nix-community.home.sandhi
plist=$HOME/Library/LaunchAgents/org.nix-community.home.sandhi.plist
config=$(launchctl print "$agent" | grep -o '/nix/store/[a-z0-9]*-sandhi.toml' | head -1)
on() { ssh -o BatchMode=yes -T oppy "$@"; }
log=$(mktemp -d /tmp/sandhi-mosh.XXXXXX)
rdir=$(on 'mktemp -d /tmp/sandhi-mosh.XXXXXX')
cleanup() {
  [ -n "${newpid:-}" ] && kill "$newpid" 2>/dev/null; sleep 2
  launchctl print "$agent" >/dev/null 2>&1 || launchctl bootstrap "gui/$(id -u)" "$plist"
  on "[ -f $rdir/pids ] && kill \$(cat $rdir/pids) 2>/dev/null; sleep 2; rm -rf $rdir"
  rm -rf "$log"
}
{
# inside the piped block, where newpid is set, or the cleanup cannot see it
trap cleanup EXIT
echo "== host"; date -u; echo "identity $name; rogue's config $config"
echo "== build"
nix develop -c cargo build -q --release -p sandhi 2>&1 | grep -v '^warning: Git' | tail -3
git ls-files -co --exclude-standard -z | rsync -a --from0 --files-from=- ./ "oppy:$rdir/src/"
on "cd $rdir/src && git init -q && git add -A >/dev/null 2>&1 && CARGO_TARGET_DIR=$rdir/target nix develop -c cargo build -q --release -p sandhi 2>&1 | grep -v '^warning: Git' | tail -3; ls $rdir/target/release/sandhi"
mosh_server=$(on 'nix build --no-link --print-out-paths nixpkgs#mosh 2>/dev/null')/bin/mosh-server
py=$(on 'nix build --no-link --print-out-paths nixpkgs#python3 2>/dev/null')/bin/python3
mosh=$(nix build --no-link --print-out-paths nixpkgs#mosh 2>/dev/null)/bin/mosh
timeout=$(nix build --no-link --print-out-paths nixpkgs#coreutils 2>/dev/null)/bin/timeout

echo "== oppy: the echo and sandhi"
on "cat > $rdir/config.toml" <<TOML
state_dir = "$rdir/state"
socket = "$rdir/sandhi.sock"
dns = "127.0.0.1:53155"

[backends.leoank]
domains = ["tail73031.ts.net"]
forwards = [
  { port = 22, to = "127.0.0.1:22" },
  { port = 60001, to = "127.0.0.1:60001", protocol = "udp" },
  { port = 60002, to = "127.0.0.1:60002", protocol = "udp" },
]

[backends.leoank.tailnet]
hostname = "$name"
ephemeral = true
authkey_file = "\$HOME_OPPY/.config/sandhi/leoank-authkey"
TOML
on "sed -i \"s|\\\$HOME_OPPY|\$HOME|\" $rdir/config.toml; cd $rdir && (setsid $py -c '
import socket
s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM); s.bind((\"127.0.0.1\", 60002))
while True:
    d, a = s.recvfrom(65536); s.sendto(b\"oppy:\" + d, a)' > echo.log 2>&1 < /dev/null & echo \$! >> pids; setsid $rdir/target/release/sandhi --config config.toml up > up.log 2>&1 < /dev/null & echo \$! >> pids)"
for _ in $(seq 120); do on "grep -q 'ready backend=leoank' $rdir/up.log" && break; sleep 0.5; done
on "grep -E 'forwarding|ready|error' $rdir/up.log | cut -c1-160 | sed 's/^/  oppy | /'"

echo "== rogue: this tree's sandhi in place of the agent"
launchctl bootout "$agent" 2>/dev/null
for _ in $(seq 60); do pgrep -f "sandhi --config $config up" >/dev/null || break; sleep 0.5; done
pgrep -f "sandhi --config $config up" >/dev/null && echo "the agent's sandhi is still running"
sleep 1
target/release/sandhi --config "$config" up > "$log/rogue.log" 2>&1 &
newpid=$!
for _ in $(seq 120); do grep -q 'ready backend=leoank' "$log/rogue.log" && break; sleep 0.5; done
grep -E 'TUN|ready|error' "$log/rogue.log" | cut -c1-160 | sed 's/^/  rogue | /'
sleep 3

echo "== DNS and UDP through rogue's TUN"
python3 - "$name.tail73031.ts.net" <<'PY'
import socket, sys, time
name = sys.argv[1]
t = time.time(); ip = socket.gethostbyname(name); print(f"{name} -> {ip} ({time.time()-t:.2f} s)")
s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM); s.settimeout(10)
ok = 0
for size in [1, 100, 1200, 8000]:
    t = time.time(); s.sendto(b"x" * size, (ip, 60002))
    try:
        d, _ = s.recvfrom(65536); r = f"{len(d)} bytes back, {d[:5]!r}"; ok += d == b"oppy:" + b"x" * size
    except socket.timeout:
        r = "nothing back in 10 s"
    print(f"udp {size}: {r} ({(time.time()-t)*1000:.1f} ms)")
print(f"RESULT udp_echo_ok={ok}/4")
PY

echo "== ssh banners through rogue's TUN"
for i in 1 2 3; do t=$(date +%s); b=$(nc -w 90 "$name.tail73031.ts.net" 22 < /dev/null | head -c 20 | tr -d '\r'); echo "banner $i: ${b:-none} after $(( $(date +%s) - t )) s"; done

echo "== mosh -p 60001 through rogue's TUN"
t0=$(date +%s)
LC_ALL=en_US.UTF-8 "$timeout" 120 script -q "$log/mosh.out" sh -c "stty rows 24 cols 80; exec $mosh -p 60001 --experimental-remote-ip=local --ssh='ssh -o BatchMode=yes -o HostKeyAlias=oppy -o ConnectTimeout=60 -E $log/ssh.err' --server=$mosh_server ank@$name.tail73031.ts.net -- sh -c 'echo MOSH-REACHED-\$(hostname); sleep 3'" < /dev/null > /dev/null 2>&1
echo "mosh exited $? after $(( $(date +%s) - t0 )) s"
tr -d '\r' < "$log/mosh.out" | sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g' | grep -a -E 'MOSH-REACHED|mosh|error|Nothing received' | head -5 | sed 's/^/  | /'
grep -a -q "MOSH-REACHED-oppy" "$log/mosh.out" && echo "RESULT mosh=yes" || echo "RESULT mosh=no"
[ -s "$log/ssh.err" ] && sed 's/^/  ssh | /' "$log/ssh.err" | head -5

echo "== the flows seen"
grep -E 'flow|refused' "$log/rogue.log" | cut -c1-200 | sed 's/^/  rogue | /' | tail -12
on "grep -E 'inbound|warn|error' $rdir/up.log | cut -c1-200 | sed 's/^/  oppy | /' | tail -12"
} 2>&1 | tee "$out/run.log.tmp"
grep '^RESULT' "$out/run.log.tmp" | cut -d' ' -f2- | tr '\n' ' ' | sed 's/^/===RESULT=== /;s/$/\n/' | tee -a "$out/run.log.tmp"
mv "$out/run.log.tmp" "$out/run.log"
