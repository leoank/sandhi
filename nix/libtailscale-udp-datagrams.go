package main

// Added to libtailscale by sandhi's flake. libtailscale hands every connection to C as one
// end of a SOCK_STREAM socketpair, so a "udp" connection loses its datagram boundaries both
// ways: seven datagrams written back to back left as one, two arrived as one read
// ([[EXP-20261211-b9nsnw]]). newConn calls newDatagramConn for a udp net.Conn instead
// (substituted in by the flake): C gets one end of a socketpair that keeps message
// boundaries, SOCK_SEQPACKET where the OS has it for AF_LOCAL (Linux), else SOCK_DGRAM
// (darwin) with buffers big enough for any UDP datagram, and each read or write on either
// side is one datagram ([[EXP-20261211-bk7d7h]]: exact both ways up to 60000 bytes on
// darwin and Linux). When either copy stops, the pair and the net.Conn are closed, and
// "libtailscale.udp: closed" is logged. A SOCK_SEQPACKET end closed by C reads as end of
// file; a SOCK_DGRAM one carries no close, so C ends a connection there by writing an empty
// datagram first, which the copy below takes as the end (zero-length UDP datagrams are
// therefore not carried).

import "C"

import (
	"net"
	"os"
	"syscall"
)

// isDatagram reports whether c is a UDP connection from tsnet.
func isDatagram(c net.Conn) bool {
	_, ok := c.LocalAddr().(*net.UDPAddr)
	return ok
}

// datagramPair returns a close-on-exec AF_LOCAL socketpair that keeps message boundaries.
func datagramPair() ([2]int, string, error) {
	syscall.ForkLock.RLock()
	defer syscall.ForkLock.RUnlock()
	kind, name := syscall.SOCK_SEQPACKET, "seqpacket"
	fds, err := syscall.Socketpair(syscall.AF_LOCAL, kind, 0)
	if err != nil {
		kind, name = syscall.SOCK_DGRAM, "dgram"
		if fds, err = syscall.Socketpair(syscall.AF_LOCAL, kind, 0); err != nil {
			return fds, "", err
		}
	}
	for _, fd := range fds {
		syscall.CloseOnExec(fd)
		// darwin caps an AF_LOCAL datagram at the send buffer (2 KiB by default)
		syscall.SetsockoptInt(fd, syscall.SOL_SOCKET, syscall.SO_SNDBUF, 1<<17)
		syscall.SetsockoptInt(fd, syscall.SOL_SOCKET, syscall.SO_RCVBUF, 1<<18)
	}
	return fds, name, nil
}

func newDatagramConn(s *server, netConn net.Conn, connOut *C.int) error {
	fds, kind, err := datagramPair()
	if err != nil {
		return err
	}
	r := os.NewFile(uintptr(fds[1]), "socketpair-r")
	c := &conn{s: s.s, c: netConn, r: r}
	fdC := C.int(fds[0])

	conns.mu.Lock()
	if conns.m == nil {
		conns.m = make(map[C.int]*conn)
	}
	conns.m[fdC] = c
	conns.mu.Unlock()

	done := make(chan struct{}, 2)
	go func() {
		b := make([]byte, 1<<16)
		for {
			n, err := netConn.Read(b)
			if err != nil {
				break
			}
			if _, err := r.Write(b[:n]); err != nil {
				break
			}
		}
		done <- struct{}{}
	}()
	go func() {
		b := make([]byte, 1<<16)
		for {
			n, err := r.Read(b)
			if err != nil || n == 0 {
				break
			}
			if _, err := netConn.Write(b[:n]); err != nil {
				break
			}
		}
		done <- struct{}{}
	}()
	go func() {
		<-done
		conns.mu.Lock()
		if tsConn, ok := conns.m[fdC]; ok && tsConn.c == netConn {
			delete(conns.m, fdC)
		}
		conns.mu.Unlock()
		r.Close()
		netConn.Close()
		if s.s.Logf != nil {
			s.s.Logf("libtailscale.udp: closed (%s, %v)", kind, netConn.RemoteAddr())
		}
	}()

	*connOut = fdC
	return nil
}
