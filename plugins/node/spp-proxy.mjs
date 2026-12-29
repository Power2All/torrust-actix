#!/usr/bin/env node
// UDP proxy that adds the Cloudflare Simple Proxy Protocol (SPP) header, for torrust-actix.
//
//   node spp-proxy.mjs LISTEN TRACKER
//   node spp-proxy.mjs 0.0.0.0:6969 127.0.0.1:16969
//   node spp-proxy.mjs [::]:6969 [::1]:16969
//
// Every datagram a client sends goes to the tracker with the 38-byte SPP header in front, so the
// tracker sees the client's real address. The tracker sends the same header back on its reply
// (with simple_proxy_protocol on, as Cloudflare requires); the proxy reads the client's address
// from it, removes it and passes the reply on. One socket to the tracker serves every client.
//
// Built-in modules only, Node.js 18 or newer. Importable: header() and parse() build and read the
// header for other code.

import dgram from 'node:dgram';
import { isIPv4 } from 'node:net';
import { pathToFileURL } from 'node:url';

const MAGIC = 0x56EC;
const HEADER_SIZE = 38;
// Every client's replies come in on one socket: the default buffer overflows in a burst. The
// kernel caps the size (on Linux at net.core.rmem_max / wmem_max).
const BUFFER_SIZE = 32 << 20;

// The 16 bytes of an address; IPv4 is written IPv4-mapped (::ffff:a.b.c.d).
export function addressBytes(text) {
    const bytes = Buffer.alloc(16);
    const address = text.split('%')[0];
    if (isIPv4(address)) {
        bytes[10] = 0xff;
        bytes[11] = 0xff;
        address.split('.').forEach((octet, i) => { bytes[12 + i] = Number(octet); });
        return bytes;
    }
    const groups = (part) => part === '' ? [] : part.split(':').flatMap((group) => {
        if (!group.includes('.')) {
            return [parseInt(group, 16)];
        }
        const o = group.split('.').map(Number);
        return [(o[0] << 8) | o[1], (o[2] << 8) | o[3]];
    });
    const [head, tail = ''] = address.split('::');
    const front = groups(head);
    const back = address.includes('::') ? groups(tail) : [];
    [...front, ...new Array(8 - front.length - back.length).fill(0), ...back]
        .forEach((group, i) => bytes.writeUInt16BE(group, i * 2));
    return bytes;
}

// The SPP header for a client at address:port reaching the proxy at address:port.
export function header(clientAddress, clientPort, proxyAddress, proxyPort) {
    const h = Buffer.alloc(HEADER_SIZE);
    h.writeUInt16BE(MAGIC, 0);
    addressBytes(clientAddress).copy(h, 2);
    addressBytes(proxyAddress).copy(h, 18);
    h.writeUInt16BE(clientPort, 34);
    h.writeUInt16BE(proxyPort, 36);
    return h;
}

// { address, port, payload } of a datagram with an SPP header, else null. The address is IPv4
// text for an IPv4-mapped address when ipv4 is true, IPv6 text otherwise.
export function parse(datagram, ipv4) {
    if (datagram.length < HEADER_SIZE || datagram.readUInt16BE(0) !== MAGIC) {
        return null;
    }
    const raw = datagram.subarray(2, 18);
    const mapped = raw.subarray(0, 10).every((b) => b === 0) && raw[10] === 0xff && raw[11] === 0xff;
    const address = ipv4 && mapped
        ? Array.from(raw.subarray(12)).join('.')
        : Array.from({ length: 8 }, (_, i) => raw.readUInt16BE(i * 2).toString(16)).join(':');
    if (ipv4 && !mapped) {
        return null;
    }
    return { address, port: datagram.readUInt16BE(34), payload: datagram.subarray(HEADER_SIZE) };
}

// "host:port" or "[v6]:port" to [host, port].
function splitAddress(text) {
    const i = text.lastIndexOf(':');
    return [text.slice(0, i).replace(/^\[|\]$/g, ''), Number(text.slice(i + 1))];
}

function setBuffers(socket) {
    try {
        socket.setRecvBufferSize(BUFFER_SIZE);
        socket.setSendBufferSize(BUFFER_SIZE);
    } catch {
        // Kept at the system's size.
    }
}

export function run(listen, tracker) {
    const [listenHost, listenPort] = splitAddress(listen);
    const [trackerHost, trackerPort] = splitAddress(tracker);
    const ipv4 = isIPv4(listenHost);
    const downstream = dgram.createSocket(ipv4 ? 'udp4' : 'udp6');
    const upstream = dgram.createSocket(trackerHost.includes(':') ? 'udp6' : 'udp4');
    // A send that failed (the tracker down, a client gone) is not a reason to stop.
    downstream.on('error', (e) => console.error('client socket:', e.message));
    upstream.on('error', (e) => console.error('tracker socket:', e.message));

    upstream.on('message', (datagram) => {
        const reply = parse(datagram, ipv4);
        if (reply === null) {
            console.error('reply without an SPP header: is simple_proxy_protocol on?');
            return;
        }
        try {
            downstream.send(reply.payload, reply.port, reply.address);
        } catch (e) {
            // Thrown, not emitted, for a port it refuses (0: a client that sent from port 0).
            console.error('client socket:', e.message);
        }
    });
    upstream.connect(trackerPort, trackerHost, () => {
        setBuffers(upstream);
        downstream.bind(listenPort, listenHost, () => {
            setBuffers(downstream);
            const proxy = downstream.address();
            downstream.on('message', (data, client) => {
                upstream.send([header(client.address, client.port, proxy.address, proxy.port), data]);
            });
            console.error(`SPP proxy: ${proxy.address}:${proxy.port} -> ${trackerHost}:${trackerPort}`);
        });
    });
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
    if (process.argv.length !== 4) {
        console.error('usage: node spp-proxy.mjs LISTEN TRACKER    e.g. node spp-proxy.mjs 0.0.0.0:6969 127.0.0.1:16969');
        process.exit(2);
    }
    run(process.argv[2], process.argv[3]);
}
