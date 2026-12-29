// node --test   (from this directory)
import assert from 'node:assert/strict';
import test from 'node:test';
import { addressBytes, header, parse } from './spp-proxy.mjs';

const HEADER_HEX = '56ec' + '00000000000000000000ffff0a000001' + '00000000000000000000ffffc0000207' + 'c8d5' + '1b39';

test('header layout', () => {
    assert.equal(header('10.0.0.1', 51413, '192.0.2.7', 6969).toString('hex'), HEADER_HEX);
});

test('addresses', () => {
    for (const [text, want] of [
        ['1.2.3.4', '00000000000000000000ffff01020304'],
        ['2001:db8::1', '20010db8000000000000000000000001'],
        ['::1', '00000000000000000000000000000001'],
        ['fe80::1%eth0', 'fe800000000000000000000000000001'],
        ['::ffff:10.0.0.5', '00000000000000000000ffff0a000005'],
        ['1:2:3:4:5:6:7:8', '00010002000300040005000600070008'],
        ['::', '00000000000000000000000000000000'],
    ]) {
        assert.equal(addressBytes(text).toString('hex'), want, text);
    }
});

test('parse returns the client and the payload', () => {
    const datagram = Buffer.concat([Buffer.from(HEADER_HEX, 'hex'), Buffer.from('reply')]);
    const v4 = parse(datagram, true);
    assert.deepEqual([v4.address, v4.port, v4.payload.toString()], ['10.0.0.1', 51413, 'reply']);
    assert.equal(parse(datagram, false).address, '0:0:0:0:0:ffff:a00:1');
    const v6 = Buffer.concat([header('2001:db8::1', 1, '::1', 2), Buffer.from('x')]);
    assert.equal(parse(v6, false).address, '2001:db8:0:0:0:0:0:1');
    assert.equal(parse(v6, true), null);
});

test('parse rejects a datagram without header', () => {
    assert.equal(parse(Buffer.concat([Buffer.from([0, 0, 0, 1]), Buffer.alloc(40)]), true), null);
    assert.equal(parse(Buffer.from([0x56, 0xec]), true), null);
});
