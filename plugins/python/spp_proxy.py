#!/usr/bin/env python3
"""UDP proxy that adds the Cloudflare Simple Proxy Protocol (SPP) header, for torrust-actix.

    python3 spp_proxy.py LISTEN TRACKER
    python3 spp_proxy.py 0.0.0.0:6969 127.0.0.1:16969
    python3 spp_proxy.py [::]:6969 [::1]:16969

Every datagram a client sends goes to the tracker with the 38-byte SPP header in front, so the
tracker sees the client's real address. The tracker sends the same header back on its reply (with
simple_proxy_protocol on, as Cloudflare requires); the proxy reads the client's address from it,
removes it and passes the reply on. One socket to the tracker serves every client.

Standard library only, Python 3.8 or newer. Importable: header() and parse() build and read the
header for other Python code.
"""

import ipaddress
import socket
import struct
import sys
import threading

MAGIC = 0x56EC
# magic | client address | proxy address | client port | proxy port, in network byte order.
HEADER = struct.Struct("!H16s16sHH")
BUFFER_SIZE = 32 << 20


def address_bytes(host):
    """The 16 bytes of an address; IPv4 is written IPv4-mapped (::ffff:a.b.c.d)."""
    ip = ipaddress.ip_address(host.split("%")[0])
    if ip.version == 4:
        return b"\0" * 10 + b"\xff\xff" + ip.packed
    return ip.packed


def header(client, proxy):
    """The SPP header for a (host, port) client reaching the proxy at (host, port)."""
    return HEADER.pack(MAGIC, address_bytes(client[0]), address_bytes(proxy[0]), client[1], proxy[1])


def parse(datagram):
    """(client IPv6Address, client port, payload) of a datagram with an SPP header, else None."""
    if len(datagram) < HEADER.size:
        return None
    magic, client, _, port, _ = HEADER.unpack_from(datagram)
    if magic != MAGIC:
        return None
    return ipaddress.IPv6Address(client), port, datagram[HEADER.size:]


def split_address(text):
    """"host:port" or "[v6]:port" to (host, port)."""
    host, _, port = text.rpartition(":")
    return host.strip("[]"), int(port)


def run(listen, tracker):
    listen, tracker = split_address(listen), split_address(tracker)
    family = socket.AF_INET6 if ":" in listen[0] else socket.AF_INET
    downstream = socket.socket(family, socket.SOCK_DGRAM)
    downstream.bind(listen)
    upstream = socket.socket(socket.AF_INET6 if ":" in tracker[0] else socket.AF_INET, socket.SOCK_DGRAM)
    upstream.connect(tracker)
    # Every client's replies come in on one socket: the default buffer overflows in a burst.
    # The kernel caps the size (on Linux at net.core.rmem_max / wmem_max).
    for sock in (downstream, upstream):
        sock.setsockopt(socket.SOL_SOCKET, socket.SO_RCVBUF, BUFFER_SIZE)
        sock.setsockopt(socket.SOL_SOCKET, socket.SO_SNDBUF, BUFFER_SIZE)
    proxy = downstream.getsockname()[:2]

    def replies():
        while True:
            try:
                parsed = parse(upstream.recv(65535))
            except OSError:  # the tracker was down for an earlier datagram
                continue
            if parsed is None:
                print("reply without an SPP header: is simple_proxy_protocol on?", file=sys.stderr)
                continue
            ip, port, payload = parsed
            host = str(ip.ipv4_mapped or ip) if family == socket.AF_INET else str(ip)
            try:
                downstream.sendto(payload, (host, port))
            except OSError:
                pass

    threading.Thread(target=replies, daemon=True).start()
    print(f"SPP proxy: {listen[0]}:{listen[1]} -> {tracker[0]}:{tracker[1]}", file=sys.stderr)
    while True:
        try:
            data, client = downstream.recvfrom(65535)
            upstream.send(header(client, proxy) + data)
        except OSError:  # on Windows, recvfrom reports an earlier reply to a closed client port
            pass


if __name__ == "__main__":
    if len(sys.argv) != 3:
        sys.exit(__doc__.strip().split("\n\n")[1])
    try:
        run(sys.argv[1], sys.argv[2])
    except KeyboardInterrupt:
        pass
