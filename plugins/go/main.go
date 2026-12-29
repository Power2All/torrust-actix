// Command spp-proxy is a UDP proxy that adds the Cloudflare Simple Proxy Protocol (SPP) header,
// for torrust-actix.
//
//	spp-proxy -listen 0.0.0.0:6969 -tracker 127.0.0.1:16969
//
// Every datagram a client sends goes to the tracker with the 38-byte SPP header in front, so the
// tracker sees the client's real address. The tracker sends the same header back on its reply
// (with simple_proxy_protocol on, as Cloudflare requires); the proxy reads the client's address
// from it, removes it and passes the reply on. One socket to the tracker serves every client.
//
// Standard library only.
package main

import (
	"encoding/binary"
	"flag"
	"log"
	"net"
	"net/netip"
	"runtime"
)

const (
	magic      = 0x56EC
	headerSize = 38
	bufferSize = 32 << 20
)

// putHeader writes the SPP header for client, reaching the proxy at proxy, into b[:headerSize].
// IPv4 addresses are written IPv4-mapped (::ffff:a.b.c.d), all fields in network byte order.
func putHeader(b []byte, client, proxy netip.AddrPort) {
	binary.BigEndian.PutUint16(b[0:], magic)
	c, p := client.Addr().As16(), proxy.Addr().As16()
	copy(b[2:18], c[:])
	copy(b[18:34], p[:])
	binary.BigEndian.PutUint16(b[34:], client.Port())
	binary.BigEndian.PutUint16(b[36:], proxy.Port())
}

// parseHeader returns the client a reply is for and its payload, or false without a header.
func parseHeader(b []byte) (netip.AddrPort, []byte, bool) {
	if len(b) < headerSize || binary.BigEndian.Uint16(b) != magic {
		return netip.AddrPort{}, nil, false
	}
	client := netip.AddrPortFrom(netip.AddrFrom16([16]byte(b[2:18])), binary.BigEndian.Uint16(b[34:]))
	return client, b[headerSize:], true
}

func main() {
	listen := flag.String("listen", "0.0.0.0:6969", "address clients send to")
	tracker := flag.String("tracker", "127.0.0.1:16969", "the tracker's UDP listener")
	flag.Parse()

	listenAddr, err := net.ResolveUDPAddr("udp", *listen)
	if err != nil {
		log.Fatal(err)
	}
	downstream, err := net.ListenUDP("udp", listenAddr)
	if err != nil {
		log.Fatal(err)
	}
	trackerAddr, err := net.ResolveUDPAddr("udp", *tracker)
	if err != nil {
		log.Fatal(err)
	}
	upstream, err := net.DialUDP("udp", nil, trackerAddr)
	if err != nil {
		log.Fatal(err)
	}
	// Every client's replies come in on one socket: the default buffer overflows in a burst.
	// The kernel caps the size (on Linux at net.core.rmem_max / wmem_max).
	for _, conn := range []*net.UDPConn{downstream, upstream} {
		_ = conn.SetReadBuffer(bufferSize)
		_ = conn.SetWriteBuffer(bufferSize)
	}
	proxy := downstream.LocalAddr().(*net.UDPAddr).AddrPort()
	ipv4Only := proxy.Addr().Is4()
	log.Printf("SPP proxy: %s -> %s", proxy, trackerAddr)

	for range runtime.NumCPU() {
		go func() {
			buf := make([]byte, 65535)
			for {
				n, err := upstream.Read(buf)
				if err != nil {
					continue // the tracker was down for an earlier datagram
				}
				client, payload, ok := parseHeader(buf[:n])
				if !ok {
					log.Print("reply without an SPP header: is simple_proxy_protocol on?")
					continue
				}
				if ipv4Only {
					client = netip.AddrPortFrom(client.Addr().Unmap(), client.Port())
				}
				_, _ = downstream.WriteToUDPAddrPort(payload, client)
			}
		}()
	}
	for range runtime.NumCPU() - 1 {
		go forward(downstream, upstream, proxy)
	}
	forward(downstream, upstream, proxy)
}

// forward sends each client datagram to the tracker behind its header, read straight in after
// the header so nothing is copied.
func forward(downstream, upstream *net.UDPConn, proxy netip.AddrPort) {
	buf := make([]byte, headerSize+65535)
	for {
		n, client, err := downstream.ReadFromUDPAddrPort(buf[headerSize:])
		if err != nil {
			continue
		}
		putHeader(buf, client, proxy)
		_, _ = upstream.Write(buf[:headerSize+n])
	}
}
