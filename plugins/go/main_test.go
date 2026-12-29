package main

import (
	"bytes"
	"encoding/hex"
	"net/netip"
	"testing"
)

const headerHex = "56ec" + "00000000000000000000ffff0a000001" + "00000000000000000000ffffc0000207" + "c8d5" + "1b39"

func TestHeaderLayout(t *testing.T) {
	b := make([]byte, headerSize)
	putHeader(b, netip.MustParseAddrPort("10.0.0.1:51413"), netip.MustParseAddrPort("192.0.2.7:6969"))
	if got := hex.EncodeToString(b); got != headerHex {
		t.Fatalf("header %s, want %s", got, headerHex)
	}
	putHeader(b, netip.MustParseAddrPort("[2001:db8::1]:1"), netip.MustParseAddrPort("[::1]:2"))
	if got := hex.EncodeToString(b[2:18]); got != "20010db8000000000000000000000001" {
		t.Fatalf("IPv6 client %s", got)
	}
}

func TestParseReturnsClientAndPayload(t *testing.T) {
	h, _ := hex.DecodeString(headerHex)
	client, payload, ok := parseHeader(append(h, "reply"...))
	if !ok || client.Addr().Unmap() != netip.MustParseAddr("10.0.0.1") || client.Port() != 51413 || !bytes.Equal(payload, []byte("reply")) {
		t.Fatalf("got %v %q %v", client, payload, ok)
	}
	if _, _, ok := parseHeader(append([]byte{0, 0, 0, 1}, make([]byte, 40)...)); ok {
		t.Fatal("a datagram without header parsed")
	}
}
