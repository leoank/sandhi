#!/usr/bin/env bash
# RUN-20261214-tabwrc (EXP-20261214-ta810f): anklab-iroh live, from rogue, with the deployed
# daemons (sandhi 3c00c27, neusis f7b558f): each member's backend; sandhi ping rogue→ghost001,
# rogue→karkinos and ghost001→karkinos; the peers' path and traffic; ssh by .anklab-iroh, then
# 64 MiB over it and over .leoank for the same pair; on rogue the TUN's .anklab-iroh.internal
# by DNS, ICMP and ssh. Run from the repo root on rogue by the agent; no sudo. Every public
# IPv4 address is written <public-ip> (the owner keeps ghost001's out of the repo).
# Writes run.log beside itself (or into $YAJNA_RUN_DIR).
set -u
here=notes/runs/RUN-20261214-tabwrc
out=${YAJNA_RUN_DIR:-$here}
peers="ghost001 karkinos"
ssh_=(ssh -o BatchMode=yes -o ConnectTimeout=30)
# rogue's ~/.ssh/config is hand-written and does not include sandhi's config.d, so the
# ProxyCommand that config.d/sandhi would give is passed here
via=(-o "ProxyCommand=sandhi connect %h %p")
redact() {
  perl -pe 's{\b(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})\b}{
    my ($a,$b)=($1,$2);
    ($a==10 || $a==127 || ($a==100 && $b>=64 && $b<=127) || ($a==192 && $b==168)
      || ($a==172 && $b>=16 && $b<=31) || ($a==198 && ($b==18 || $b==19)) || $a==0 || $a>=224
      || ($a==203 && $b==0)) ? "$1.$2.$3.$4" : "<public-ip>"}ge'
}
mib64() { # host, label: 64 MiB from the peer to here over ssh, timed
  local t0 t1 n
  t0=$(perl -MTime::HiRes=time -e 'printf "%.3f", time')
  n=$("${ssh_[@]}" "${via[@]}" -o HostKeyAlias="$2" "$1" 'head -c 67108864 /dev/zero' | wc -c | tr -d ' ')
  t1=$(perl -MTime::HiRes=time -e 'printf "%.3f", time')
  perl -e "printf \"  %-34s %d bytes in %.2f s = %.1f MB/s\n\", '$1', $n, $t1-$t0, $n/($t1-$t0)/1e6"
}
{
echo "== host"; date -u; hostname -s
echo "== each member's backend"
sandhi backends | grep '^anklab-iroh'
for p in $peers; do "${ssh_[@]}" "$p" 'sandhi backends | grep "^anklab-iroh"'; done
echo "== sandhi ping, rogue -> ghost001, karkinos"
for p in $peers; do sandhi ping "$p.anklab-iroh" -c 10; done
echo "== sandhi ping, ghost001 -> karkinos"
"${ssh_[@]}" ghost001 'sandhi ping karkinos.anklab-iroh -c 10'
echo "== rogue's peers on anklab-iroh"
sandhi peers -b anklab-iroh
echo "== ssh by name over anklab-iroh"
for p in $peers; do "${ssh_[@]}" "${via[@]}" -o HostKeyAlias="$p" "$p.anklab-iroh" 'echo "$(hostname) over anklab-iroh"'; done
echo "== 64 MiB, anklab-iroh then leoank"
for p in $peers; do
  mib64 "$p.anklab-iroh" "$p"
  mib64 "sandhi-$p.leoank" "$p"
done
echo "== rogue's peers after the transfers"
sandhi peers -b anklab-iroh
echo "== the TUN's names on rogue"
for p in $peers; do
  echo "-- $p.anklab-iroh.internal"
  dscacheutil -q host -a name "$p.anklab-iroh.internal" | grep ip_address
  ping -c 3 -t 10 "$p.anklab-iroh.internal" | tail -2
  "${ssh_[@]}" -o HostKeyAlias="$p" "$p.anklab-iroh.internal" 'echo "$(hostname) over the TUN"'
done
echo "== the relay"
# by 1.1.1.1's answer: rogue's ISP resolver kept a negative answer from before the record
ip=$(dig +short @1.1.1.1 sandhi-iroh.leoank.me A | head -1)
curl -sS -o /dev/null -w "https://sandhi-iroh.leoank.me/ %{http_code} verify=%{ssl_verify_result}\n" --max-time 15 --resolve "sandhi-iroh.leoank.me:443:$ip" https://sandhi-iroh.leoank.me/
} 2>&1 | redact | tee "$out/run.log"
