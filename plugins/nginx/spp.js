// Cloudflare Simple Proxy Protocol (SPP) for nginx stream UDP proxying, in njs.
//
// Each datagram a client sends gets the 38-byte SPP header prepended before it goes upstream, so
// the tracker sees the client's real address instead of nginx's; each reply the tracker sends
// back (which carries that header, as Cloudflare requires) has it removed before it reaches the
// client, as Cloudflare does.
//
// Header layout (https://developers.cloudflare.com/spectrum/reference/simple-proxy-protocol-header/),
// all in network byte order:
//   magic 0x56EC (2) | client address (16) | proxy address (16) | client port (2) | proxy port (2)
// IPv4 addresses are written IPv4-mapped (::ffff:a.b.c.d).

const MAGIC = 0x56EC;
const HEADER_SIZE = 38;

// 16 bytes for an IPv4 or IPv6 address in text form.
function addressBytes(text) {
    const bytes = Buffer.alloc(16);
    const address = text.split('%')[0];
    if (address.indexOf(':') === -1) {
        bytes[10] = 0xff;
        bytes[11] = 0xff;
        address.split('.').forEach(function (octet, i) { bytes[12 + i] = Number(octet); });
        return bytes;
    }
    // IPv6, possibly with "::" and a trailing dotted IPv4 part (::ffff:1.2.3.4).
    let groups = [];
    const halves = address.split('::');
    const parse = function (part) {
        if (part === '') {
            return [];
        }
        const out = [];
        part.split(':').forEach(function (group) {
            if (group.indexOf('.') !== -1) {
                const o = group.split('.').map(Number);
                out.push((o[0] << 8) | o[1], (o[2] << 8) | o[3]);
            } else {
                out.push(parseInt(group, 16));
            }
        });
        return out;
    };
    const head = parse(halves[0]);
    const tail = halves.length > 1 ? parse(halves[1]) : [];
    groups = head.concat(new Array(8 - head.length - tail.length).fill(0), tail);
    groups.forEach(function (group, i) { bytes.writeUInt16BE(group, i * 2); });
    return bytes;
}

function header(s) {
    const h = Buffer.alloc(HEADER_SIZE);
    h.writeUInt16BE(MAGIC, 0);
    addressBytes(s.remoteAddress).copy(h, 2);
    addressBytes(s.variables.server_addr).copy(h, 18);
    h.writeUInt16BE(Number(s.variables.remote_port), 34);
    h.writeUInt16BE(Number(s.variables.server_port), 36);
    return h;
}

// js_filter handler: a stream session is one client address and port, so its header is built
// once and put in front of every datagram it sends.
function filter(s) {
    const prefix = header(s);
    s.on('upstream', function (data, flags) {
        s.sendUpstream(Buffer.concat([prefix, data]), flags);
    });
    s.on('downstream', function (data, flags) {
        // A tracker reply never starts with the magic (BEP 15 replies start with the action,
        // 0 to 3), so the check cannot strip a reply that came without a header.
        if (data.length >= HEADER_SIZE && data.readUInt16BE(0) === MAGIC) {
            data = data.subarray(HEADER_SIZE);
        }
        s.sendDownstream(data, flags);
    });
}

export default { filter, addressBytes };
