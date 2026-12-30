'use strict';
// Pieces come from peers nobody vouched for: a tampered or out-of-range piece must be rejected
// for every torrent format the library creates. Before v4.2.24 pure v2 accepted anything.
const { test, before, after } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('fs');
const os = require('os');
const path = require('path');
const RtcTorrent = require('../dist/rtctorrent.node.js');

const content = Buffer.alloc(100002); // 7 pieces of 16 KiB, the last one short
for (let i = 0; i < content.length; i++) content[i] = (i * 31) & 0xff;
const file = path.join(os.tmpdir(), `rtcverify_${process.pid}.bin`);

before(() => fs.writeFileSync(file, content));
after(() => fs.unlinkSync(file));

for (const version of ['v1', 'hybrid', 'v2']) test(`${version} pieces are verified`, async () => {
    const client = new RtcTorrent({ trackerUrl: 'http://127.0.0.1:9/announce', rtcInterval: 1e9 });
    const created = await client.create([file], { name: `verify-${version}`, version });
    await client.download(created.encodedTorrent);
    const torrent = [...client.torrents.values()][0];
    try {
        const piece = i => content.subarray(i * torrent.pieceLength, Math.min((i + 1) * torrent.pieceLength, content.length));
        assert.equal(torrent.pieceCount, 7);
        for (let i = 0; i < torrent.pieceCount; i++) {
            assert.equal(await torrent._verifyPiece(i, piece(i)), true);
            const tampered = Buffer.from(piece(i));
            tampered[0] ^= 1;
            assert.equal(await torrent._verifyPiece(i, tampered), false);
        }
        assert.equal(await torrent._verifyPiece(torrent.pieceCount, piece(0)), false);
    } finally {
        await torrent.stop();
    }
});

test('a peer cannot queue piece requests without limit', async () => {
    const client = new RtcTorrent({ trackerUrl: 'http://127.0.0.1:9/announce', rtcInterval: 1e9 });
    const created = await client.create([file], { name: 'queue-cap' });
    await client.download(created.encodedTorrent);
    const torrent = [...client.torrents.values()][0];
    try {
        const channel = { readyState: 'open', bufferedAmount: 0, send() {} };
        for (let i = 0; i < 10000; i++) torrent.handlePieceRequest(i % torrent.pieceCount, channel);
        torrent.handlePieceRequest(torrent.pieceCount, channel);
        assert.equal(channel._queued, 128);
        await channel._sendQueue;
        assert.equal(channel._queued, 0);
    } finally {
        await torrent.stop();
    }
});

test('v2 roots follow BEP 52 (a short final block is hashed as it is)', async () => {
    // Computed independently: SHA-256 per 16 KiB block (the last one unpadded), zero leaves up to
    // a power of two, then pairwise SHA-256 up to the root, as libtorrent does.
    const crypto = require('crypto');
    const sha256 = b => crypto.createHash('sha256').update(b).digest();
    let level = [];
    for (let o = 0; o < content.length; o += 16384) level.push(sha256(content.subarray(o, o + 16384)));
    let width = 1;
    while (width < level.length) width *= 2;
    while (level.length < width) level.push(Buffer.alloc(32));
    while (level.length > 1) {
        const next = [];
        for (let i = 0; i < level.length; i += 2) next.push(sha256(Buffer.concat([level[i], level[i + 1]])));
        level = next;
    }
    const client = new RtcTorrent({ trackerUrl: 'http://127.0.0.1:9/announce', rtcInterval: 1e9 });
    const created = await client.create([file], { name: 'bep52', version: 'v2' });
    const parsed = await client.parseTorrentFile(created.encodedTorrent);
    const entry = Object.values(parsed.info['file tree'])[0][''];
    assert.equal(Buffer.from(entry['pieces root']).equals(level[0]), true);
});

for (const version of ['v2', 'hybrid']) test(`multi-file ${version} pieces are laid out per file and verified`, async () => {
    // Given in unsorted order, none a whole number of 16 KiB pieces: the v2 file tree sorts them
    // and starts each on a piece boundary (a hybrid's v1 list too, with BEP 47 pad files), which
    // seeder and leecher must both follow. libtorrent 2.1 accepts and fully verifies these.
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), `rtc${version}-`));
    const sizes = { 'c.bin': 40000, 'a.bin': 5000, 'b.bin': 16384 * 2 + 7 };
    const paths = Object.entries(sizes).map(([name, size]) => {
        const p = path.join(dir, name);
        fs.writeFileSync(p, Buffer.alloc(size, name.charCodeAt(0)));
        return p;
    });
    const seeder = new RtcTorrent({ trackerUrl: 'http://127.0.0.1:9/announce', rtcInterval: 1e9 });
    const created = await seeder.create(paths, { name: `multi-${version}`, version });
    const leecher = new RtcTorrent({ trackerUrl: 'http://127.0.0.1:9/announce', rtcInterval: 1e9 });
    await leecher.download(created.encodedTorrent);
    const verifying = [...leecher.torrents.values()][0];
    const fromDisk = new RtcTorrent({ trackerUrl: 'http://127.0.0.1:9/announce', rtcInterval: 1e9 });
    try {
        assert.equal(verifying.hasGaps, true);
        if (version === 'hybrid') {
            const v1 = verifying.data.info.files.map(f => [Buffer.from(f.path[f.path.length - 1]).toString(), f.attr ? Buffer.from(f.attr).toString() : '']);
            assert.deepEqual(v1, [['a.bin', ''], ['11384', 'p'], ['b.bin', ''], ['16377', 'p'], ['c.bin', '']]);
        }
        assert.equal(verifying.pieceCount, 1 + 3 + 3); // a: 1, b: 3, c: 3
        const memory = await seeder.seed(created);
        const disk = await fromDisk.seed(created.encodedTorrent, paths);
        for (const source of [memory, disk]) {
            for (let i = 0; i < verifying.pieceCount; i++) {
                const piece = Buffer.from(await source._readPieceAsync(i));
                assert.equal(await verifying._verifyPiece(i, piece), true);
                piece[0] ^= 1;
                assert.equal(await verifying._verifyPiece(i, piece), false);
            }
        }
    } finally {
        for (const c of [seeder, leecher, fromDisk]) for (const t of c.torrents.values()) await t.stop();
        fs.rmSync(dir, { recursive: true, force: true });
    }
});

test('info hashes come from the real bencoder and a real SHA-1', async () => {
    const client = new RtcTorrent({ trackerUrl: 'http://127.0.0.1:9/announce', rtcInterval: 1e9 });
    assert.equal(await client.sha1Hex(Buffer.from('abc')), 'a9993e364706816aba3e25717850c26c9cd0d89d');
    const created = await client.create([file], { name: 'infohash' });
    const parsed = await client.parseTorrentFile(created.encodedTorrent);
    const sha1 = require('crypto').createHash('sha1').update(require('bencode').encode(parsed.info)).digest('hex');
    assert.equal(parsed.infoHash, sha1);
    assert.equal(await client.calculateInfoHash(parsed.info), sha1);
});
