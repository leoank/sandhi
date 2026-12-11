package main

// Added to libtailscale by sandhi's flake: a ping to a peer from C, so sandhi can answer an
// ICMP echo on its TUN with a real round trip (ADR-0011). It is tsnet's own ping, the
// LocalAPI's (`tailscale ping --icmp`), called in process through LocalClient's in-memory
// listener, so no LocalAPI port is opened ([[EXP-20261211-gns3e4]]: it answers for
// tailscaled and tsnet peers alike, and for an offline peer only returns when cancelled).
//
// The result is the return code alone, never the server's last error, so pings may run
// concurrently with each other and with other calls: 0 and the latency in nanoseconds,
// ETIMEDOUT when no answer came within timeout_ms, EINVAL for an address that does not
// parse, EBADF for an unknown server, EHOSTUNREACH for any other failure (logged).

//#include "errno.h"
import "C"

import (
	"context"
	"net/netip"
	"time"

	"tailscale.com/tailcfg"
)

//export TsnetPing
func TsnetPing(sd C.int, ip *C.char, timeoutMs C.int, latencyNsOut *C.longlong) C.int {
	s := getServer(sd)
	if s == nil {
		return C.EBADF
	}
	addr, err := netip.ParseAddr(C.GoString(ip))
	if err != nil {
		return C.EINVAL
	}
	lc, err := s.s.LocalClient()
	if err != nil {
		return C.EHOSTUNREACH
	}
	ctx, cancel := context.WithTimeout(context.Background(), time.Duration(timeoutMs)*time.Millisecond)
	defer cancel()
	res, err := lc.Ping(ctx, addr, tailcfg.PingICMP)
	if ctx.Err() != nil {
		return C.ETIMEDOUT
	}
	if err == nil && res.Err != "" {
		err = errString(res.Err)
	}
	if err != nil {
		if s.s.Logf != nil {
			s.s.Logf("libtailscale.ping %v: %v", addr, err)
		}
		return C.EHOSTUNREACH
	}
	*latencyNsOut = C.longlong(res.LatencySeconds * 1e9)
	return 0
}

type errString string

func (e errString) Error() string { return string(e) }
