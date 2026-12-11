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
//
// TsnetPingJSON is the same ping of any type (disco, TSMP, ICMP) with its whole result as
// JSON (tailscale's ipnstate.PingResult: latency, and the endpoint or DERP region it went
// through), for `sandhi ping` (ADR-0013; [[EXP-20261211-jcg5xs]]). It returns 0 with the
// JSON, also when the result carries an error; the codes above otherwise. The caller frees
// the JSON.

//#include "errno.h"
import "C"

import (
	"context"
	"encoding/json"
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

//export TsnetPingJSON
func TsnetPingJSON(sd C.int, ip *C.char, kind *C.char, timeoutMs C.int, jsonOut **C.char) C.int {
	*jsonOut = nil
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
	res, err := lc.Ping(ctx, addr, tailcfg.PingType(C.GoString(kind)))
	if ctx.Err() != nil {
		return C.ETIMEDOUT
	}
	if err != nil {
		if s.s.Logf != nil {
			s.s.Logf("libtailscale.ping %v: %v", addr, err)
		}
		return C.EHOSTUNREACH
	}
	b, err := json.Marshal(res)
	if err != nil {
		return C.EHOSTUNREACH
	}
	*jsonOut = C.CString(string(b))
	return 0
}

type errString string

func (e errString) Error() string { return string(e) }
