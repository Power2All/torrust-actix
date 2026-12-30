# Torrust-Actix Tracker
![Test](https://github.com/Power2All/torrust-actix/actions/workflows/rust.yml/badge.svg)
[<img src="https://img.shields.io/badge/DockerHub-link-blue.svg">](<https://hub.docker.com/r/power2all/torrust-actix>)
[<img src="https://img.shields.io/discord/1476196704163201059?label=Discord">](<https://discord.gg/rC7aEtpwMX>)

## Project Description
Torrust-Actix Tracker is a lightweight but incredibly powerful and feature-rich BitTorrent Tracker made using Rust.

Currently, it's being actively used at https://www.gbitt.info/.

This project originated from Torrust-Tracker code originally developed by Mick van Dijke, further developed by Power2All as alternative for OpenTracker and other tracker code available on GitHub.

## Features
* [X] Block array for TCP tracking (HTTP/HTTPS), UDP tracking and API (HTTP/HTTPS)
* [X] Full IPv4 and IPv6 support
* [X] Persistence saving supported using SQLite3, MySQL or PostgresSQL database
* [X] Customize table and database structure in the configuration
* [X] Whitelist system for private tracking
* [X] Blacklist system for blocking unwelcome hashes
* [X] Torrent key support for locking access to announcement through keys as info_hash with a timeout
* [X] User account support, configurable for also database support
* [X] Swagger UI built-in in the API (toggleable), useful both for testing API and documentation for API
* [X] Sentry SaaS and self-hosted support
* [X] Full Stand-Alone/Master/Slave cluster mode
* [X] Optional Redis/Memcache Caching for peers data (can be used to show on a website for instance, to less burden SQL)
* [X] Cloudflare's "Simple Proxy Protocol" support added (https://developers.cloudflare.com/spectrum/how-to/enable-proxy-protocol/#enable-simple-proxy-protocol-for-udp)
* [X] RtcTorrent implementation (as alternative/replacement for WebTorrent)
* [X] Configurable LZ4/Zstd compression for RTC SDP data (lz4 default, enabled by default)
* [X] Adding UDP receive method with recvmmsg or io_uring
* [X] Batched UDP replies with sendmmsg (Linux)
* [X] DHT bootstrap node (BEP 5), off by default
* [X] `torrust-actix-top`: a live console monitor with charts, for Windows, Linux and macOS

## Implemented BEPs
* [BEP 3](https://www.bittorrent.org/beps/bep_0003.html): The BitTorrent Protocol
* [BEP 5](https://www.bittorrent.org/beps/bep_0005.html): DHT Protocol (as a bootstrap node)
* [BEP 7](https://www.bittorrent.org/beps/bep_0007.html): IPv6 Support
* [BEP 15](https://www.bittorrent.org/beps/bep_0015.html): UDP Tracker Protocol for BitTorrent
* [BEP 23](https://www.bittorrent.org/beps/bep_0023.html): Tracker Returns Compact Peer Lists
* [BEP 32](https://www.bittorrent.org/beps/bep_0032.html): IPv6 extension for DHT (as a bootstrap node)
* [BEP 41](https://www.bittorrent.org/beps/bep_0041.html): UDP Tracker Protocol Extensions
* [BEP 43](https://www.bittorrent.org/beps/bep_0043.html): Read-only DHT Nodes
* [BEP 48](https://www.bittorrent.org/beps/bep_0048.html): Tracker Protocol Extension: Scrape

## Getting Started
You can get the latest binaries from [releases](https://github.com/Power2All/torrust-actix/releases) or follow the installation from scratch instructions below.

### Install From Scratch
1. Clone the repository:
```bash
git clone https://github.com/Power2All/torrust-actix.git
cd torrust-actix
```

2. Build the source code using Rust 1.95.0 or newer (make sure you have installed rustup with stable branch)
#### Using build script
```bash
cargo build --release
```

#### System requirements (Linux)

A C compiler (for `ring`, `zstd` and the bundled SQLite) and `curl` (the Swagger UI bundle is downloaded at build time). TLS is rustls throughout, so no OpenSSL is needed:

```bash
# Debian / Ubuntu
sudo apt-get install build-essential curl

# Fedora / RHEL
sudo dnf install gcc make curl

# Arch
sudo pacman -S base-devel curl
```

#### Building

```bash
# Build the project
cargo build --release
```

Optional cargo features:

| Feature | Effect |
|---------|--------|
| `deadlock-detection` | Turns on parking_lot's deadlock detector and logs (and reports to Sentry) any deadlock it finds, every 30 seconds. It adds bookkeeping to every lock and unlock, so use it to debug a hang, not in production: `cargo build --release --features deadlock-detection` |

### Usage
Run the code using `--help` argument for using in your environment:
```bash
./target/release/torrust-actix --help
```
Before you can run the server, you need to either have persistence turned off, and when enabled, make sure your database is created and working. See the help argument above how to fix your setup as you wish.

#### Upgrading a MySQL or PostgreSQL database created before v4.2.24
Databases created with `--create-database` before v4.2.24 store the key expiry (`keys.timeout`) and the user's last update (`users.updated`) as 32-bit Unix timestamps, which cannot hold dates after 19 January 2038. Widen them to 64-bit once, with the tracker stopped:
```bash
./target/release/torrust-actix --migrate-database
```
It reads the table and column names from `config.toml`, is safe to run again, skips tables that do not exist and exits when done. SQLite databases need nothing: SQLite integers are already 64-bit.

Swagger UI is introduced, and when enabled in the configuration, is accessible through the API via `/swagger-ui/`.

Sentry.io support is introduced, you can enable it in the configuration and the URL where to push the data to.

### Run on Docker
To run this application in Docker, we provided a Docker Compose file that you can use to run it locally or remotely.

You can find it in the "docker" folder called "docker-compose.yml". The image is built from the checkout it sits in, and the compose file requires an API key from the environment:

```
cd docker
export TRACKER__API_KEY="$(head -c 32 /dev/urandom | base64)"
docker compose build
docker compose up -d
```

The API is published on `127.0.0.1:8080` only; publish it wider only behind TLS or a firewall. To build the image without compose, run `docker build -f docker/Dockerfile .` from the repository root. The container runs as an unprivileged `tracker` user.

### Environment Variable Overrides

Use environment variables to override the configuration settings.

```
LOG_LEVEL <off | trace | debug | info | warn | error>
LOG_CONSOLE_INTERVAL <UINT64>

TRACKER__API_KEY <STRING>
TRACKER__WHITELIST_ENABLED <true | false>
TRACKER__BLACKLIST_ENABLED <true | false>
TRACKER__KEYS_ENABLED <true | false>
TRACKER__USERS_ENABLED <true | false>
TRACKER__SWAGGER <true | false>
TRACKER__KEYS_CLEANUP_INTERVAL <UINT64>
TRACKER__REQUEST_INTERVAL <UINT64>
TRACKER__REQUEST_INTERVAL_MINIMUM <UINT64>
TRACKER__PEERS_TIMEOUT <UINT64>
TRACKER__PEERS_CLEANUP_INTERVAL <UINT64>
TRACKER__PEERS_CLEANUP_THREADS <UINT64>
TRACKER__PROMETHEUS_ID <STRING>
TRACKER__TLS_CONNECTION_RATE <UINT64>
TRACKER__RTC_INTERVAL <UINT64>
TRACKER__RTC_PEERS_TIMEOUT <UINT64>
TRACKER__TOTAL_DOWNLOADS <UINT64>
TRACKER__RTC_COMPRESSION_ENABLED <true | false>
TRACKER__RTC_COMPRESSION_ALGORITHM <lz4 | zstd>
TRACKER__RTC_COMPRESSION_LEVEL <UINT64>

TRACKER__CLUSTER <standalone | master | slave>
TRACKER__CLUSTER_ENCODING <binary | json | msgpack>
TRACKER__CLUSTER_TOKEN <STRING>
TRACKER__CLUSTER_BIND_ADDRESS <STRING>
TRACKER__CLUSTER_MASTER_ADDRESS <STRING>
TRACKER__CLUSTER_KEEP_ALIVE <UINT64>
TRACKER__CLUSTER_REQUEST_TIMEOUT <UINT64>
TRACKER__CLUSTER_DISCONNECT_TIMEOUT <UINT64>
TRACKER__CLUSTER_RECONNECT_INTERVAL <UINT64>
TRACKER__CLUSTER_MAX_CONNECTIONS <UINT64>
TRACKER__CLUSTER_THREADS <UINT64>
TRACKER__CLUSTER_SSL <true | false>
TRACKER__CLUSTER_SSL_KEY <STRING>
TRACKER__CLUSTER_SSL_CERT <STRING>

CACHE__ENABLED <true | false>
CACHE__ENGINE <redis | memcache>
CACHE__ADDRESS <STRING>
CACHE__PREFIX <STRING>
CACHE__TTL <UINT64>
CACHE__SPLIT_PEERS <true | false>

SENTRY__ENABLED <true | false>
SENTRY__DEBUG <true | false>
SENTRY__ATTACH_STACKTRACE <true | false>
SENTRY__SEND_DEFAULT_PII <true | false>
SENTRY__DSN <STRING>
SENTRY__MAX_BREADCRUMBS <UINT64>
SENTRY__SAMPLE_RATE <F32>
SENTRY__TRACES_SAMPLE_RATE <F32>

DATABASE__PERSISTENT <true | false>
DATABASE__INSERT_VACANT <true | false>
DATABASE__REMOVE_ACTION <true | false>
DATABASE__UPDATE_COMPLETED <true | false>
DATABASE__UPDATE_PEERS <true | false>
DATABASE__PATH <STRING>
DATABASE__ENGINE <sqlite3 | mysql | pgsql>
DATABASE__PERSISTENT_INTERVAL <UINT64>
DATABASE__CHUNK_SIZE <UINT64>

DATABASE_STRUCTURE__TORRENTS__BIN_TYPE_INFOHASH <true | false>
DATABASE_STRUCTURE__TORRENTS__TABLE_NAME <STRING>
DATABASE_STRUCTURE__TORRENTS__COLUMN_INFOHASH <STRING>
DATABASE_STRUCTURE__TORRENTS__COLUMN_SEEDS <STRING>
DATABASE_STRUCTURE__TORRENTS__COLUMN_PEERS <STRING>
DATABASE_STRUCTURE__TORRENTS__COLUMN_COMPLETED <STRING>
DATABASE_STRUCTURE__TORRENTS__PERSISTENT <true | false>

DATABASE_STRUCTURE__WHITELIST__BIN_TYPE_INFOHASH <true | false>
DATABASE_STRUCTURE__WHITELIST__TABLE_NAME <STRING>
DATABASE_STRUCTURE__WHITELIST__COLUMN_INFOHASH <STRING>
DATABASE_STRUCTURE__WHITELIST__PERSISTENT <true | false>

DATABASE_STRUCTURE__BLACKLIST__BIN_TYPE_INFOHASH <true | false>
DATABASE_STRUCTURE__BLACKLIST__TABLE_NAME <STRING>
DATABASE_STRUCTURE__BLACKLIST__COLUMN_INFOHASH <STRING>
DATABASE_STRUCTURE__BLACKLIST__PERSISTENT <true | false>

DATABASE_STRUCTURE__KEYS__BIN_TYPE_HASH <true | false>
DATABASE_STRUCTURE__KEYS__TABLE_NAME <STRING>
DATABASE_STRUCTURE__KEYS__COLUMN_HASH <STRING>
DATABASE_STRUCTURE__KEYS__COLUMN_TIMEOUT <STRING>
DATABASE_STRUCTURE__KEYS__PERSISTENT <true | false>

DATABASE_STRUCTURE__USERS__ID_UUID <true | false>
DATABASE_STRUCTURE__USERS__BIN_TYPE_KEY <true | false>
DATABASE_STRUCTURE__USERS__TABLE_NAME <STRING>
DATABASE_STRUCTURE__USERS__COLUMN_UUID <STRING>
DATABASE_STRUCTURE__USERS__COLUMN_ID <STRING>
DATABASE_STRUCTURE__USERS__COLUMN_ACTIVE <STRING>
DATABASE_STRUCTURE__USERS__COLUMN_KEY <STRING>
DATABASE_STRUCTURE__USERS__COLUMN_UPLOADED <STRING>
DATABASE_STRUCTURE__USERS__COLUMN_DOWNLOADED <STRING>
DATABASE_STRUCTURE__USERS__COLUMN_COMPLETED <STRING>
DATABASE_STRUCTURE__USERS__COLUMN_UPDATED <STRING>
DATABASE_STRUCTURE__USERS__PERSISTENT <true | false>

API_0_ENABLED <true | false>
API_0_SSL <true | false>
API_0_BIND_ADDRESS <STRING>
API_0_REAL_IP <STRING>
API_0_SSL_KEY <STRING>
API_0_SSL_CERT <STRING>
API_0_KEEP_ALIVE <UINT64>
API_0_REQUEST_TIMEOUT <UINT64>
API_0_DISCONNECT_TIMEOUT <UINT64>
API_0_MAX_CONNECTIONS <UINT64>
API_0_THREADS <UINT64>

HTTP_0_ENABLED <true | false>
HTTP_0_SSL <true | false>
HTTP_0_BIND_ADDRESS <STRING>
HTTP_0_REAL_IP <STRING>
HTTP_0_SSL_KEY <STRING>
HTTP_0_SSL_CERT <STRING>
HTTP_0_KEEP_ALIVE <UINT64>
HTTP_0_REQUEST_TIMEOUT <UINT64>
HTTP_0_DISCONNECT_TIMEOUT <UINT64>
HTTP_0_MAX_CONNECTIONS <UINT64>
HTTP_0_THREADS <UINT64>
HTTP_0_RTCTORRENT = <true | false>

UDP_0_ENABLED <true | false>
UDP_0_BIND_ADDRESS <STRING>
UDP_0_UDP_THREADS <UINT64>
UDP_0_WORKER_THREADS <UINT64>
UDP_0_RECEIVE_BUFFER_SIZE <UINT64>
UDP_0_SEND_BUFFER_SIZE <UINT64>
UDP_0_REUSE_ADDRESS <true | false>
UDP_0_USE_PAYLOAD_IP <true | false>
UDP_0_SIMPLE_PROXY_PROTOCOL <true | false>
UDP_0_RECEIVE_METHOD <auto | recvmmsg | io_uring | rio>
UDP_0_PARSE_QUEUE_SIZE <UINT64>

DHT_0_ENABLED <true | false>
DHT_0_BIND_ADDRESS <STRING>
DHT_0_MAX_NODES <UINT64>
DHT_0_MAX_QUERIES_PER_NETWORK <UINT32>
DHT_0_PEER_HINT_ADDRESS <STRING>
DHT_0_PEER_HINT_ONE_IN <UINT32>
```

#### Threads and queues

The defaults suit most trackers; these are the settings that decide how many threads run and how much memory is reserved up front.

| Setting | Default | What it does |
|---------|---------|--------------|
| `tracker_config.peers_cleanup_threads` | `4` | Threads for the periodic peer-expiry pass over the 256 torrent shards. The pass is a background scan, so a few threads are enough; more only lock more shards at the same time. |
| `udp_server.worker_threads` | CPU cores | Threads that answer requests per UDP listener. With `recvmmsg` (and outside Linux), each one also receives, on a socket of its own with `SO_REUSEPORT` on Linux: no queue and no hand-off between threads. They sleep while there is nothing to do, so an idle tracker uses no CPU. |
| `udp_server.udp_threads` | `2` | Receive threads per UDP listener for `io_uring`, which hands packets to the `worker_threads` through a queue. Not used otherwise. |
| `udp_server.receive_buffer_size` | `134217728` | Kernel receive buffer per socket, in bytes: where a burst waits for a thread to answer it. On Linux the kernel caps it at `net.core.rmem_max` unless the tracker has `CAP_NET_ADMIN` (root has it), and the tracker warns at startup when it got less than this. Kernel drops show as `RcvbufErrors` in `/proc/net/snmp`. |
| `udp_server.receive_method` | `recvmmsg` | `recvmmsg` or `io_uring` on Linux (an unavailable io_uring falls back to `recvmmsg`), `rio` on Windows. Anything else, including Windows without RIO, receives one datagram per call. `auto` is an old name for `recvmmsg`. On Linux, replies are sent in batches with `sendmmsg` whichever is chosen. |
| `udp_server.parse_queue_size` | `16384` | Packets waiting between the receive and worker threads, for `io_uring` and RIO only, minimum 1024. Allocated up front at 312 bytes a slot: about 5 MB per UDP listener. A full queue drops new packets and counts them in `udp_queue_dropped` (`QD` on the console's `[STATS UDP]` line); raise it when that count grows. Packets the kernel drops before the tracker reads them show as `RcvbufErrors` in `/proc/net/snmp` instead, and call for a larger `receive_buffer_size` (capped by `net.core.rmem_max`). |

#### Database commit chunk size

`database.chunk_size` controls how many rows the tracker writes per SQL transaction when it flushes torrent/user updates to the database (once per `persistent_interval`). Instead of committing the whole sync batch in a single long-running transaction — which holds row/foreign-key locks for the entire batch and can block other applications writing to the same database (e.g. a website doing `DELETE`/`UPDATE`, leading to lock-wait timeouts) — the tracker commits every `chunk_size` rows, releasing locks frequently.

```toml
[database]
chunk_size = 1000   # rows per transaction (default: 1000; 0 = commit the whole batch in one transaction)
```

Lower the value (e.g. `500` or `250`) if another application sharing the database still experiences lock contention; raise it (or set `0`) for maximum write throughput when the tracker owns the database exclusively. Applies to the high-volume `torrents` and `users` sync tables on MySQL, PostgreSQL, and SQLite.

---

## API Authentication

Every `/api/...` endpoint (and `/stats`, `/metrics`) is protected by the API key configured in `tracker.api_key` (or the `TRACKER__API_KEY` environment variable). The key can be supplied in two ways:

1. **`Authorization` header (recommended)** — keeps the secret out of URLs, access logs and browser history:

   ```
   Authorization: Bearer <api_key>
   ```

   The `Bearer ` prefix is optional; a bare `Authorization: <api_key>` is also accepted.

2. **`token` query-string parameter (legacy)** — kept for backwards compatibility:

   ```
   GET /api/torrents?token=<api_key>
   ```

If both are present, the `Authorization` header takes precedence. The key is compared in constant time. Example:

```bash
# Preferred — token in the header
curl -H "Authorization: Bearer <api_key>" http://127.0.0.1:8080/api/torrents

# Legacy — token in the query string
curl "http://127.0.0.1:8080/api/torrents?token=<api_key>"
```

---

## RtcTorrent — WebRTC BitTorrent in the Browser

RtcTorrent is the built-in WebRTC peer-to-peer library that lets a browser (or Node.js process) act as a BitTorrent seeder or leecher **without any browser plugin or native binary**. It uses the standard HTTP announce endpoint with additional query parameters for WebRTC signalling.

A full protocol white paper is available in [RtcTorrent.md](./RtcTorrent.md).

### How It Works

```
Browser (leecher) ──announce + rtctorrent=1──► Tracker (Torrust-Actix)
                   ◄── SDP offer from seeder ──
Browser ──answer + rtcanswerfor=<peer_id>────► Tracker
Seeder  ──poll (announce) ───────────────────► Tracker
        ◄── SDP answer ──
WebRTC Data Channel established directly between Browser ↔ Seeder
```

### Building the Browser Bundle

```bash
cd lib/rtctorrent
npm install
npm run build          # produces dist/rtctorrent.browser.js (minified)
npm run dev            # watch mode for development
```

The build outputs two bundles:

| File | Target | Use |
|------|--------|-----|
| `dist/rtctorrent.browser.js` | Browser (`<script>`) | Website player/downloader |
| `dist/rtctorrent.node.js` | Node.js (`require`) | CLI seeder, server-side |

### Using the Library on a Website

Copy `dist/rtctorrent.browser.js` to your web server's static assets, then include it in your HTML:

```html
<script src="/assets/rtctorrent.browser.js"></script>
```

#### Downloading a Torrent (Leecher)

```html
<!DOCTYPE html>
<html>
<head><title>RtcTorrent Demo</title></head>
<body>
  <video id="player" controls autoplay style="width:100%"></video>
  <script src="/assets/rtctorrent.browser.js"></script>
  <script>
    const client = new RtcTorrent({
      trackerUrl: 'http://your-tracker.example.com/announce',
      // Optional: override ICE/STUN servers
      iceServers: [
        { urls: 'stun:stun.l.google.com:19302' }
      ]
    });

    // Download via .torrent URL, magnet URI, or parsed torrent object
    client.download('magnet:?xt=urn:btih:INFOHASH&dn=MyVideo&tr=http://your-tracker.example.com/announce')
      .then(torrent => {
        console.log('Started downloading:', torrent.name);
      });

    // Stream a video file directly into a <video> element
    client.streamVideo('INFOHASH_HEX', 0, document.getElementById('player'));
  </script>
</body>
</html>
```

#### Seeding a File from the Browser

```html
<input type="file" id="filePicker">
<script src="/assets/rtctorrent.browser.js"></script>
<script>
  const client = new RtcTorrent({
    trackerUrl: 'http://your-tracker.example.com/announce'
  });

  document.getElementById('filePicker').addEventListener('change', async (e) => {
    const file = e.target.files[0];

    // Create a torrent from the selected file
    const { torrent, magnetUri, infoHash } = await client.create([file], {
      version: 'v1',   // or 'v2' / 'hybrid'
      name: file.name
    });

    console.log('Magnet URI:', magnetUri);
    console.log('Info Hash:', infoHash);

    // Start seeding — the tracker handles WebRTC signalling
    await client.seed(torrent, [file]);
  });
</script>
```

#### Constructor Options

| Option | Default | Description |
|--------|---------|-------------|
| `trackerUrl` | `''` | HTTP announce URL of the Torrust-Actix tracker |
| `announceInterval` | `30000` | Re-announce interval in milliseconds |
| `rtcInterval` | `10000` | WebRTC signalling poll interval in milliseconds |
| `maxPeers` | `50` | Maximum simultaneous WebRTC peers |
| `iceServers` | Google STUN | Array of ICE server objects |

#### Key Methods

| Method | Description |
|--------|-------------|
| `create(files, options)` | Create a torrent from File objects (browser) or file paths (Node) |
| `download(torrentData)` | Download via magnet URI, `.torrent` URL, or parsed torrent object |
| `seed(torrentData, files)` | Seed an existing torrent |
| `streamVideo(infoHash, fileIndex, videoEl)` | Stream a video piece-by-piece into a `<video>` element |
| `stop()` | Stop all torrents and close connections |
| `parseMagnet(uri)` | Parse a magnet URI into a torrent object |
| `parseTorrentFile(buffer)` | Parse a `.torrent` file buffer |
| `calculateInfoHash(info)` | Calculate the SHA-1 info hash of a torrent info dictionary |

### Tracker Configuration for RtcTorrent

Enable RtcTorrent support on the HTTP listener in `config.toml`:

```toml
[[http_trackers]]
enabled = true
bind_address = "0.0.0.0:6969"
rtctorrent = true          # Enable WebRTC signalling endpoint
```

Or via environment variable:
```
HTTP_0_RTCTORRENT=true
```

### CLI Seeder (Node.js)

The `bin/seed.js` script seeds files from the command line:

```bash
# Install dependencies
cd lib/rtctorrent && npm install

# Single file
node bin/seed.js --tracker http://your-tracker.example.com/announce \
                 --name "My Movie" \
                 --out movie.torrent \
                 /path/to/movie.mp4

# Re-seed from an existing .torrent (no re-hashing)
node bin/seed.js --torrent-file movie.torrent /path/to/movie.mp4

# Seed from a magnet URI
node bin/seed.js --magnet "magnet:?xt=urn:btih:..." /path/to/movie.mp4

# Multi-torrent mode via YAML config
node bin/seed.js --torrents torrents.yaml
```

**YAML multi-torrent config example:**

```yaml
torrents:
  - name: "My Movie"
    file:
      - "/data/movie.mp4"
    trackers:
      - "http://your-tracker.example.com/announce"
    out: "/data/movie.torrent"
    version: v1          # v1 | v2 | hybrid
    webseed:
      - "https://cdn.example.com/movie.mp4"
```

Reload the YAML config without restarting by sending `SIGHUP` (Linux/macOS) or simply saving the file (polled every 2 seconds on all platforms).

### Demo

Run the built-in demo server to test locally:

```bash
cd lib/rtctorrent
npm install && npm run build
npm run serve    # serves demo at http://localhost:8080/demo/
```

---

## DHT Bootstrap Node

A BitTorrent client joins the DHT through a node it already knows. On a fresh start that is a
bootstrap node, such as `router.bittorrent.com:6881` or `dht.transmissionbt.com:6881`.
Torrust-Actix can run one next to the tracker, off by default. Like the tracker listeners, each
`[[dht_server]]` block is one node on its own IP and port:

```toml
[[dht_server]]
enabled = true
bind_address = "203.0.113.10:6881"   # or "[::]:6881" for IPv4 and IPv6 on every address

[[dht_server]]
enabled = true
bind_address = "[2001:db8::10]:6881"
```

What it does:

* **It answers `ping`, `find_node` and `get_peers`** ([BEP 5](https://www.bittorrent.org/beps/bep_0005.html))
  with the 8 nodes in its routing table closest to the target, IPv4 in `nodes` and IPv6 in
  `nodes6` ([BEP 32](https://www.bittorrent.org/beps/bep_0032.html)), and tells each client its
  public address in the `ip` field.
* **It stores no peers.** `announce_peer` gets error 203, and `get_peers` answers with nodes, never
  with peers. The tracker's swarms are not shared with the DHT.
* **Its routing table only holds nodes that answered one of its own queries,** sent with a random
  transaction id. It keeps one node per network (an IPv4 /24 or an IPv6 /64), so one host or one
  cheap IPv6 block cannot fill it, up to `max_nodes`; on `[::]` half of them IPv4 and half IPv6. A
  node silent for 15 minutes is pinged, and dropped after 20, or replaced by another node of its
  network. It fills the table from `bootstrap_nodes`, then by asking known nodes for random targets.
* **Its queries are read-only** ([BEP 43](https://www.bittorrent.org/beps/bep_0043.html)), so
  other nodes do not add it to their tables or route the DHT's lookups through it. Clients use
  it when they list it as a bootstrap node, or learn of it from the tracker (below).
* **It limits what a forged source address can get out of it.** It accepts
  `max_queries_per_network` packets per network per second, gives the other address family's
  nodes (BEP 32 `want`) only to a node it knows, and echoes at most 16 bytes of a transaction id.
  It never answers anything but a query.
* **Other nodes cannot point it at hosts.** It has at most one query waiting per network outside its
  table, and pings at most 16 of the nodes one reply names. Nodes on the internet cannot point it at
  private, loopback, link-local, carrier-grade NAT or reserved addresses.

| Setting | Default | |
|---------|---------|-|
| `enabled` | `false` | Run the node. |
| `bind_address` | `0.0.0.0:6881` | UDP address. Open this port in the firewall. |
| `bootstrap_nodes` | four public routers | `host:port` of nodes to fill the table from, at startup and whenever it holds fewer than 8 nodes. |
| `max_nodes` | `2000` | Most nodes in the routing table, at most 20000. Each `find_node` reads the table, so a bigger one costs CPU per query; a bootstrap node needs few. |
| `max_queries_per_network` | `20` | Packets accepted from one network (IPv4 /24, IPv6 /64) per second. |
| `peer_hint_address` | `""` (off) | This node's public `ip:port`, for the tracker to tell clients about (below). A private, loopback or other non-public address is refused. |
| `peer_hint_one_in` | `100` | The tracker tells 1 in this many announce replies. |

**Letting the tracker's clients know.** No tracker reply has a field for DHT nodes, but a peer
can name its DHT node to another with BEP 5's `PORT` message. With `peer_hint_address` set, the
tracker puts that address first in the peer list of 1 in `peer_hint_one_in` announce replies, and
the node also listens for TCP on its `bind_address`. A client connecting there gets a BitTorrent
handshake with the DHT bit set and a `PORT` message naming the node, and the connection closes.
A client with DHT on then pings the node and adds it to its routing table, which it keeps across
restarts. The swarm counts and scrapes are not affected. Open the port for TCP and UDP. The hint
costs each client that gets it one TCP connection (3 seconds at most, 8 at once per network), so
it is meant for spreading the word: once the node is known, empty `peer_hint_address` again.

```toml
[[dht_server]]
enabled = true
bind_address = "0.0.0.0:6881"
peer_hint_address = "203.0.113.10:6881"   # the public address clients reach it on
```

Clients can also list it themselves as an extra bootstrap node, for example
`--dht-entry-point=tracker.example.com:6881` in aria2, or libtorrent's `dht_bootstrap_nodes`
setting (in qBittorrent: Advanced → DHT bootstrap nodes).
The statistics have `dht_nodes`, `dht_queries_handled`, `dht_bad_request` and
`dht_rate_limited`. The console prints them as `[STATS DHT] Nodes Q BR RL` while the node runs.

## Console Monitor — torrust-actix-top

`torrust-actix-top` is a second program, built and released next to the tracker, that shows a
running tracker live in the console, in the style of btop: charts of announces, scrapes,
connections and errors per second, the tracker process's CPU and memory, and the swarm, totals,
queues, DHT and cluster numbers. It runs in any terminal, including bash, PowerShell, Command
Prompt and the macOS Terminal, and redraws when the window is resized.

```bash
./target/release/torrust-actix-top
```

Started on the tracker's system with no options, it finds the running trackers itself. It reads
the API address and key from each tracker's `config.toml`, including `TRACKER__API_KEY` and
`API_<n>_*` overrides in the tracker's environment. With one tracker running, it opens it; with
several, it lists them to choose from. It needs an enabled `[[api_server]]`, and it must run as the
tracker's user (or root) to read the tracker's folder and environment. In Docker, run it inside the
container: `docker exec -it <container> torrust-actix-top`.

| Option | |
|--------|-|
| `-u`, `--url <URL>` | Read this tracker API instead, e.g. `http://203.0.113.10:8080`. Repeatable: with several, it lists them. |
| `-c`, `--config <PATH>` | Read the API address and key from this `config.toml`. Repeatable. |
| `-t`, `--token <KEY>` | The API key for `--url`. Default: the `TORRUST_ACTIX_API_KEY` environment variable, which other users cannot see in the process list, unlike the option. |
| `-r`, `--refresh <MS>` | Milliseconds between updates, 250 to 60000. Default 1000. |
| `--insecure` | Accept any TLS certificate from a `--url` server. |
| `--ascii` | Draw with plain ASCII, for a console font without box-drawing characters. |

Keys: `+` and `-` double or halve the interval, `s` (or `Esc`) goes back to the list, `r` rescans
in the list, and `q` quits. CPU and memory show only for a tracker on the same system. A tracker
listening on `0.0.0.0` or `[::]` is reached on loopback. A tracker found running on this system has
its TLS certificate accepted unchecked, because it names the public host, not `127.0.0.1`; one
given by `--config` or `--url` is checked unless `--insecure` is given. It reads only the
trackers' folders and environments, a `config.toml` of at most 1 MiB, and answers of at most
1 MiB. It reads `/stats`, so it works with older trackers too; numbers those do not have read 0.

## Caching — Redis & Memcache

The tracker can optionally push live torrent peer statistics, and with `users_enabled` the users' totals, to a Redis or Memcache instance after every database sync cycle.  This lets websites and dashboards read seeder/leecher counts and user stats at high speed without querying the SQL database directly.

### Configuration

Add a `[cache]` section to `config.toml`:

```toml
[cache]
enabled     = true
engine      = "redis"       # "redis" or "memcache"
address     = "127.0.0.1:6379" # or "user:pass@redis:6379", or "redis://:pass@redis:6379/0"
prefix      = "tracker:"    # key namespace prefix
ttl         = 300           # seconds until a torrent key expires (0 = no expiry); user keys never expire
split_peers = false         # see "Key format" below
```

`address` takes a host name or IP and a port, optionally with credentials, or a whole URL with a database number; the password is masked in the logs.

The tracker connects to Redis/Memcache **only when it writes** (once per `persistent_interval` seconds).  No persistent connection is kept open between sync cycles.

> The cache is updated independently of `database.persistent`.  Setting `persistent = false` disables SQL writes but the cache is still updated on every sync cycle.

### Key Format

Every torrent is stored under the key:

```
<prefix>t:<info_hash_hex>
```

For example, with the default prefix `tracker:` and a 40-character hex info hash:

```
tracker:t:a1b2c3d4e5f6...
```

#### Aggregated mode (`split_peers = false`, default)

The key is a Redis hash (or colon-delimited string in Memcache) with **three fields**:

| Field | Type | Description |
|-------|------|-------------|
| `s`   | u64  | Total seeders (BitTorrent IPv4 + IPv6 + WebRTC) |
| `p`   | u64  | Total leechers (BitTorrent IPv4 + IPv6 + WebRTC) |
| `c`   | u64  | Total completed downloads |

**Redis — reading aggregated data:**
```bash
HMGET tracker:t:<info_hash_hex> s p c
# returns: [seeds, peers, completed]
```

**Memcache — reading aggregated data:**
```
GET tracker:t:<info_hash_hex>
# returns: "seeds:peers:completed"  e.g. "42:100:500"
```

#### Split mode (`split_peers = true`)

Each pool and IP version is stored as a separate field, giving a full breakdown:

| Field          | Type | Description |
|----------------|------|-------------|
| `bt_seeds_ipv4` | u64 | BitTorrent IPv4 seeders |
| `bt_seeds_ipv6` | u64 | BitTorrent IPv6 seeders |
| `rtc_seeds`     | u64 | WebRTC seeders |
| `bt_peers_ipv4` | u64 | BitTorrent IPv4 leechers |
| `bt_peers_ipv6` | u64 | BitTorrent IPv6 leechers |
| `rtc_peers`     | u64 | WebRTC leechers |
| `c`             | u64 | Total completed downloads |

**Redis — reading split data:**
```bash
HGETALL tracker:t:<info_hash_hex>
# returns all seven fields as a flat key/value list

# Or fetch specific fields:
HMGET tracker:t:<info_hash_hex> bt_seeds_ipv4 bt_seeds_ipv6 rtc_seeds bt_peers_ipv4 bt_peers_ipv6 rtc_peers c
```

**Memcache — reading split data:**
```
GET tracker:t:<info_hash_hex>
# returns: "bt_seeds_ipv4:bt_seeds_ipv6:rtc_seeds:bt_peers_ipv4:bt_peers_ipv6:rtc_peers:completed"
# e.g.  "30:5:7:80:15:5:500"
#        bt4   bt6 rtc bt4  bt6 rtc completed
```

### PHP example (Redis, aggregated mode)

```php
$redis = new Redis();
$redis->connect('127.0.0.1', 6379);

$infoHash = bin2hex($rawInfoHashBytes); // 40-char hex
$key      = 'tracker:t:' . $infoHash;

[$seeds, $peers, $completed] = $redis->hMGet($key, ['s', 'p', 'c']);

echo "Seeders: $seeds, Leechers: $peers, Completed: $completed";
```

### PHP example (Redis, split mode)

```php
$redis = new Redis();
$redis->connect('127.0.0.1', 6379);

$key  = 'tracker:t:' . $infoHash;
$data = $redis->hGetAll($key);

$totalSeeders  = $data['bt_seeds_ipv4'] + $data['bt_seeds_ipv6'] + $data['rtc_seeds'];
$totalLeechers = $data['bt_peers_ipv4'] + $data['bt_peers_ipv6'] + $data['rtc_peers'];

echo "BT IPv4 seeds: {$data['bt_seeds_ipv4']}";
echo "BT IPv6 seeds: {$data['bt_seeds_ipv6']}";
echo "WebRTC seeds:  {$data['rtc_seeds']}";
```

### User stats

Each user's totals are stored under the key:

```
<prefix>u:<id>
```

`<id>` is the user's row identifier in the users table: the uuid with `id_uuid = true`, otherwise the numeric id. For example `tracker:u:7`.

A user is written whenever it changes, by an announce or through the API, in the same sync cycle as torrents. This does not need a persistent users table: with `persistent = false` the cache is the only place the totals are written. A user deleted through the API is deleted from the cache. Unlike torrent keys, user keys **do not expire** (`ttl` does not apply), because the totals stay valid while the user is not announcing. A user that has not changed since the cache was emptied has no key yet; read it from the users table or the API.

| Field        | Type | Description |
|--------------|------|-------------|
| `uploaded`   | u64  | Total bytes uploaded |
| `downloaded` | u64  | Total bytes downloaded |
| `completed`  | u64  | Total completed downloads |
| `active`     | u64  | `1` when the user may announce, `0` when disabled |
| `updated`    | u64  | Unix time of the user's last announce |
| `torrents`   | u64  | Torrents the user is seeding or leeching, counted when the cache is written |

`uploaded` and `downloaded` are credited when a client sends `stopped`, with that session's totals, up to 9,223,372,036,854,775,807 (the largest signed 64-bit number, which the database columns hold); `completed` when it sends `completed`.

**Redis:**
```bash
HMGET tracker:u:7 uploaded downloaded completed
```

**Memcache:**
```
GET tracker:u:7
# returns: "uploaded:downloaded:completed:active:updated:torrents"  e.g. "5368709120:300:2:1:1700000000:2"
```

**PHP (Redis):**
```php
[$uploaded, $downloaded] = $redis->hMGet('tracker:u:' . $userId, ['uploaded', 'downloaded']);
```

---

### ChangeLog

#### v4.3.0
* **New: a DHT bootstrap node**, off by default. With a `[[dht_server]]` block (one per IP and port, like the tracker listeners) and `enabled = true` the tracker also runs a BitTorrent DHT node (BEP 5, with BEP 32's IPv6 lists and BEP 43's read-only flag) that new clients can join the DHT through: it answers `ping`, `find_node` and `get_peers` with the closest nodes it knows, refuses `announce_peer`, and stores no peers. Its routing table holds only nodes that answered it, with random transaction ids, one per network (IPv4 /24, IPv6 /64), up to `max_nodes` (default 2000, at most 20000), and fills itself from public DHT routers. Each network gets `max_queries_per_network` packets a second, only a known node gets the other address family's nodes, at most one query of its own waits per unknown network, and nothing but a query is answered. New statistics `dht_nodes`, `dht_queries_handled`, `dht_bad_request` and `dht_rate_limited`, in `/stats`, `/metrics` and as `[STATS DHT]` on the console. New environment variables `DHT_0_ENABLED`, `DHT_0_BIND_ADDRESS`, `DHT_0_MAX_NODES`, `DHT_0_MAX_QUERIES_PER_NETWORK`, `DHT_0_PEER_HINT_ADDRESS` and `DHT_0_PEER_HINT_ONE_IN`. A config without `[[dht_server]]` loads unchanged. With `peer_hint_address` set, the tracker also tells its own clients about the node: it lists the node first among the peers of 1 in `peer_hint_one_in` announce replies, and answers a client connecting there with a BitTorrent handshake and a `PORT` message (BEP 5), which makes a DHT client add the node. See "DHT Bootstrap Node".
* `docker/build.sh`: builds the image and pushes it to Docker Hub, like `docker/build.bat`, taking the version from `Cargo.toml`. Both now stop at the first failing command, so a failed build no longer pushes the previous image under the new tags.
* **New: `torrust-actix-top`, a live console monitor.** A second binary, built and released next to the tracker for Windows, Linux and macOS and included in the Docker image, that draws a running tracker's announces, scrapes, connections and errors per second, its process's CPU and memory, and its swarm, queue, DHT and cluster numbers as live charts in any terminal. It finds the trackers running on the same system by itself, reading each one's `config.toml` and environment for the API address and key, opens the only one or lists several to choose from, and reads remote ones with `--url`. The update interval is `--refresh` (and `+`/`-` while it runs), and `--ascii` draws without box-drawing characters. See "Console Monitor". `cargo run` still starts the tracker (`default-run`).
* Fixed an "unused import" warning when building for macOS and other platforms that have neither io_uring nor RIO.
* **Security: RtcTorrent seeds could be taken over with their peer id.** Every leecher is sent the seeds' peer ids, and an announce carrying one from another address replaced that seed's SDP offer and collected the answers queued for it, which carry the answering leechers' addresses. The offer is now stored only when the announce is accepted as that peer's (`TorrentPeer::is_same_client`), and the answers go only to that client. An RtcTorrent reply carries at most 10 offers.
* **Security: no UDP answer to a request with a missing or expired connection id.** The 40-byte error answered a 36-byte scrape from any source address. It is counted as an invalid request, as before; clients reconnect on their timeout.
* **Security: the cluster master stops reading a slave that does not read its answers,** past 16 batches in flight, instead of taking every request into memory. A cluster connection has 5 seconds (was 30) to send its handshake; a failed one's `slave_id` is logged cut short and escaped. A weak `cluster_token` gets a warning like a weak API key.
* **The cluster protocol is version 2: the master checks the access key and user key of HTTP announces and scrapes a slave forwards.** The keys are in the URL path, which a slave does not forward, and slaves checked them against their own lists, loaded once at startup: a slave without the keys and users refused every keyed request, a key or user added through the master's API did not work through a slave until it restarted, and forwarded announces never updated user stats. A slave now only checks that the keys are well formed and sends them along, and the master checks them against its own lists and credits the user. Slaves no longer need the keys and users loaded; the master's `keys_enabled` and `users_enabled` decide. **Upgrade the master and its slaves together**; a version 1 slave is refused with "Protocol version mismatch".
* **One out-of-range number no longer blocks database writes.** A torrent's `completed`, and a user's totals and `updated`, are capped at what every database stores (2^63−1), from the API and from `--import`; the API refuses `active` above 1 and a user id above 2^63−1 with `400`. Such a value used to fail its whole batch of writes at every flush, so nothing queued after it reached the database.
* **Scrapes report nothing for torrents the whitelist or blacklist refuses,** over HTTP and UDP as the cluster master already did (as zeros, where the master used to leave them out). UDP checks the access key before the whitelist and blacklist, as HTTP does, so a client without a key does not learn what is listed.
* **IPv4 clients of a `[::]` listener are IPv4 peers.** They arrived as `::ffff:a.b.c.d`, were stored as IPv6 peers and got 18-byte IPv6 entries on an IPv4 UDP connection; the trusted proxy list did not match them either. Their connection ids change once, so they reconnect once.
* **Memcache: a user uuid with spaces or control characters is not used as a key** (the numeric id is used, or the user is not cached): memcache's text protocol takes keys as they are, so a `\r\n` from the database or an import file added commands.
* `--create-selfsigned`'s private key and the `--export` files (keys and users hold passkeys) are created owner-only (0600) on Unix, like `config.toml`; an existing file, such as an export left by an older version, is made owner-only when written.
* `chrono` (unmaintained, RUSTSEC-2026-0543) is replaced by `jiff`. Console timestamps are unchanged, in local time. The certificate API's `loaded_at` ends in `Z` instead of `+00:00`; both are RFC 3339.
* Sentry no longer receives the query string of a request, where an API client may have put `?token=`.
* Docker: the binary, `init.sh` and `healthcheck` are in `/usr/local/bin`, owned by root, so the `tracker` user cannot rewrite them; the configuration and the SQLite database stay in `/app/torrust-actix/target/release`. `healthcheck.py` is about half the size. It also checks the DHT listeners now, and its check of a UDP listener on an IPv6 address such as `[::]` works: it always passed, even with the tracker down. An HTTPS listener no longer makes a healthy container unhealthy: the check verified the certificate against `127.0.0.1`, which neither a self-signed certificate nor one for the public name passes.
* Plugins: the PHP and Lua SPP proxies read at most 64 datagrams a round, so replies keep flowing under load; the Java proxy's reply thread survives a runtime error; the NGINX config waits 2 seconds (was 10) for an answer and allows 64 sessions per client address.
* RtcTorrent library: Node.js 20 or newer (built-in `fetch` and Web Crypto); dead code, the bencode and hashing fallbacks (which produced wrong info hashes in `calculateInfoHash`), babel, jest (tests run on `node:test`), source maps and two unused dependencies removed. `npm audit` reports nothing.
* Removed: the stale generated `THIRDPARTY` file, the unused `.github/test_build_release.yml` and `.github/labels.json`, the cargo-bundle files (`ICON_INSTALLATION.md`, `torrust-actix.desktop`, `[package.metadata.bundle]`), the `serde_millis` dependency (the `--export` torrents file no longer has the meaningless `updated` field), and `PeerId`'s unused client-name table. `src/openapi.json` now documents `peer_id` in `/api/torrent` as the 20 raw bytes the API returns.

#### v4.2.26
* Bumped versions: `actix-web` 4.25.1, `actix-cors` 0.7.5, `log` 0.4.35, `redis` 1.8.6, `sentry`/`sentry-actix` 0.49.6, `sqlx` 0.9.1, `tokio` 1.55.1, `toml` 1.2.3, `rustls` 0.23.49, `utoipa-swagger-ui` 10.0.2, `smallvec` 1.16.7, and the rest of `Cargo.lock`. Breaking ones: `actix-ws` 0.4 → 0.5 (no code changes), `lz4_flex` 0.14 → 1.0 (the size-prepended functions moved to `lz4_flex::block`; same format) and `windows-sys` 0.61 → 0.101. `smallvec` stays on 1.x: 2.0 needs Rust 1.100. rustls 0.23.48 deprecates its *ring* provider (no post-quantum key exchange); the tracker keeps *ring* for now. actix-web's `cookies` feature is off: nothing used it, and its `cookie` 0.16 has RUSTSEC-2026-0594. `parking_lot` 0.12 → 0.13 is the breaking one: it removes `read_recursive()`, which every call site replaced with `read()` (none of them takes the same lock twice), and the `hardware-lock-elision` feature, and needs Rust 1.95, so the minimum Rust version is now 1.95.0. The Docker image builds on `rust:1.99-alpine3.24`.
* **UDP accepts `udp://host:port/announce/<user key>` when `users_enabled` is on and `keys_enabled` is off**, matching HTTP's `/<user key>/announce`. UDP used to read the user key only from the third path segment, so the URL needed a 40-character placeholder for an announce key that was not used (`/announce/<placeholder>/<user key>`); that form keeps working, and whenever there is a second segment the user key is read from it. With keys on, the format is unchanged: `/announce/<key>/<user key>`.
* **Fixed user stats never being recorded over HTTP.** The HTTP announce checked the user key, then passed the key itself on as the user id. Users are stored under their id, so the lookup found nobody, and `uploaded`, `downloaded`, `completed` and `torrents_active` were never updated for HTTP announces. UDP was not affected.
* **Users' totals are written to the cache** (Redis or Memcache) under `<prefix>u:<id>`, next to the torrent keys, so a website can read user stats without the SQL database. `<id>` is the user's uuid or numeric id; the fields are `uploaded`, `downloaded`, `completed`, `active`, `updated` and `torrents`. User keys do not expire and are deleted with the user. With a cache, user changes are queued and flushed even without a persistent users table. See "User stats" under Caching. The torrent keys are unchanged.
* **`--import` writes users to the database only when the users table is persistent**, as it already did for torrents. Imported users also reach the cache.
* **The last peer's `stopped` now credits the user.** When that `stopped` emptied a non-persistent torrent and the torrent was dropped, the session's `uploaded` and `downloaded` were dropped with it.
* The API key `--create-config` generates is now 64 hex characters (32 random bytes, as before) instead of 43 URL-safe Base64 characters, and the `base64` dependency is gone. Existing keys are unaffected.
* SQLite no longer sends a second, nested `load_torrents`/`save_torrents` Sentry transaction; the `db_load_torrents`/`db_save_torrents` transactions every engine sends are unchanged.
* **`/api/stats` no longer has `timestamp_run_timeout` and `timestamp_run_console`.** Nothing ever set them, so they always read 0; they are gone from `src/openapi.json` too. The other fields are unchanged, but `whitelist_enabled`, `blacklist_enabled` and `keys_enabled` now come right after `started` in the JSON. The Prometheus `/metrics` output is unchanged.
* **`--import` is stricter about malformed input.** A hash must be exactly 40 hex characters (a longer string used to be cut to its first 20 bytes), `active` must fit in 0–255, and `user_id` must be a number. Files written by `--export` import as before.
* **One failing server no longer stops the others.** The API, HTTP(S) and cluster servers now run as one group in which each server stops on its own, where a server that ended with an error used to stop the rest of its group. They start accepting connections a few milliseconds later in the boot sequence, after the UDP and cluster setup.
* Removed dependency features nothing used: `redis` `connection-manager`, and `parking_lot` `arc_lock` and `serde`.
* Internal cleanup with no behaviour change: about 2,200 lines of duplicated or dead code merged or removed. Whitelist and blacklist share one list type, one set of API handlers and one database load/save; the stats counters come from one list; and the torrent count structs are now one. The SQL each engine sends is unchanged, except that the users statements now go through the same builders as torrents (on PostgreSQL the column names are quoted; on SQLite the columns are listed in a different order).
* **An idle tracker no longer uses CPU.** The UDP parse workers checked their queue every 0.1–1 ms while it was empty, about 16,000 wakeups a second per UDP listener on a 16-core machine (3% of a core with no traffic). They now sleep until a receiver hands them packets.
* **UDP replies are sent in batches** with `sendmmsg` on Linux, one system call per batch of up to 64 replies instead of one `sendto` each, from reused buffers instead of a new allocation per reply. Windows (RIO) and other platforms are unchanged.
* **Less work under the shard lock per announce.** The peer snapshot now copies only what the response can use: peers of the client's address family, seeds only for a leecher, 73 in all, where it copied up to 73 from each of the four lists. A WebRTC announce copies none, as its response is built from the WebRTC lists.
* **Less memory per torrent and per peer.** A torrent's IPv6 and WebRTC peer lists are created by the first such peer and dropped when they empty, taking a torrent from 360 to 144 bytes; with persistent torrents every one in the database is held in memory. A peer is 80 bytes instead of 112: its id is no longer stored twice, and its last-announce time takes 8 bytes instead of 16.
* **Users: an announce no longer copies the user's whole torrent list.** With `users_enabled`, each announce copied the `torrents_active` map twice under the global users lock, only for the cache to read its length. The queued update carries the totals only, and the cache's `torrents` count is read from the live user when it is flushed. The users table is also split into 256 independently locked shards, like the torrents, so announces from different users no longer wait on one lock.
* **Less contention between cores on a busy tracker.** The users' key index, the announce keys, the whitelist and blacklist, and the user-update queue are split into 256 shards like the torrents, and every shard (the torrent store's included) sits on its own cache line, where neighbouring shards' locks used to share one. The statistics counters are kept per thread and summed when read, instead of every request updating the same few cache lines; `/stats` and `/metrics` report the same numbers. The torrent and user update queues count their sequence numbers per shard instead of through one counter every core shared. A user's queued update is now taken while the user is still locked, so of two simultaneous announces the older copy can no longer overwrite the newer one before a flush.
* **Each torrent has its own lock.** An announce used to take its shard's write lock, so one popular torrent held up every other torrent in the same 1/256th of the store. It now holds the shard's lock only for reading and locks just its own torrent; the shard is write-locked only to add or remove a torrent. The peer cleanup expires peers one torrent at a time under the read lock too, and write-locks a shard only to drop the torrents it emptied.
* **Persistence: a torrent's queued counts are its latest state.** The counts were queued after the torrent's lock was released, so of two simultaneous announces the older snapshot could be the one written to the database and the cache (which the website reads peer counts from), until the torrent's next announce. They are now queued while the torrent is still locked, by announces, `stopped` and the cleanup alike.
* **HTTP announces parse with about 3 allocations instead of about 20.** The query parser borrowed nothing: every key and value was copied. Keys and values now point into the request and are copied only when decoding changes them, which for an announce is the percent-encoded `info_hash` and `peer_id`. A test checks it against the old parser on 200,000 random query strings.
* Heavy-use tests (`tests/load_tests.rs` and the concurrency tests in `tests/tracker_tests.rs`): many threads announcing, stopping, re-keying users and flushing to SQLite at once, checking afterwards that the statistics equal the swarms, the database equals memory and every index is consistent.
* **Cloudflare Simple Proxy Protocol: replies carry the header back.** Cloudflare requires it ("your origin must also prepend packets meant for the client with the same header"); the tracker answered without it, on every receive path and in cluster slave mode. A reply to a datagram that came with a trusted SPP header now starts with that same header.
* **New `plugins/` folder: Cloudflare SPP for NGINX.** An njs script that makes an NGINX UDP proxy add the Simple Proxy Protocol header to what it forwards to the tracker and strip it from the replies, so the tracker records real client addresses behind your own proxy. It runs on the official nginx.org and Angie packages and Docker images without rebuilding them. The folder also has the same proxy as a standalone program, in Rust, C#, C++, Go, Java, Lua, Node.js, PHP, Python and Ruby.
* **A client that connects directly is never taken for one behind Cloudflare.** With `simple_proxy_protocol` on, a datagram starting with the SPP magic is read as carrying a proxy header, and an announce or scrape starts with its connection id: about 1 id in 65,536 started with the magic, so that client's requests were misread whenever its address may send SPP (any address, with `proxy_addresses` empty). Connection ids never start with it now.
* **`simple_proxy_protocol` now needs `proxy_addresses`, which takes CIDR ranges.** An empty list trusted the SPP header from any sender. The connection id is checked against the address in the header while the reply goes to the datagram's real source, so anyone could have the tracker send announce replies, about 10 times the request's size, to a forged address. The tracker now refuses to start with SPP on and an empty list. Behind Cloudflare, list its ranges from https://www.cloudflare.com/ips/, for example `proxy_addresses = ["173.245.48.0/20", "2400:cb00::/32"]`; plain addresses still work.
* **The tracker refuses to start with the API key from the repository's `config.toml`.** It passed the strength check, so it raised no warning, yet anyone can read it. The committed `config.toml` now has an empty `api_key` and `cluster_token`: set your own, or `TRACKER__API_KEY`.
* **A user's upload and download totals stop at 9,223,372,036,854,775,807 bytes**, the most the database columns hold. A client reporting more, or a UDP client sending -1 (read as 18 exabytes), pushed a total past it: PostgreSQL then refused every later save of that user's batch, and SQLite stored it as a decimal number that stopped the tracker from starting. SQLite databases already holding such a value load again, at the cap. A negative UDP amount counts as 0.
* **No answer to an invalid UDP request.** An unknown action, a short announce or a scrape without info-hashes got a "bad request" reply sent to its unverified source. That reply is itself an invalid request, so two trackers, or a tracker and a UDP proxy in front of one, sent one packet with a forged source address answered each other for ever. Such requests are now counted (`udp4_bad_request`, `udp6_bad_request`) and dropped, as BEP 15 allows.
* **`POST /api/certificate/reload` reads its body after checking the token.** It read up to 2 MiB from anyone first. A body that is not valid JSON is now refused with `400 bad json body`; it used to be ignored, which reloaded every certificate.
* **Plugins:** the Node.js proxy no longer exits on a reply for a client at port 0, which a client sending from port 0 could cause. The Python proxy no longer stops on Windows when a client's port has closed. The NGINX example sends to the tracker at `127.0.0.1:16969`; it named the public port 6969, which NGINX itself listens on.
* **Cluster mode: several times the throughput.** Measured locally with one master and one slave, UDP through the slave went from about 30,000 to about 210,000–260,000 requests a second, with each side using less CPU per request:
  * A slave forwards UDP requests without waiting on each one: a worker used to wait for the master's answer before reading the next packet, so at most `worker_threads` requests were ever in flight. Slave mode now uses the same receive loops as a standalone tracker.
  * The slave's bookkeeping of requests waiting for the master is no longer one global lock taken three times per request: ids come from a counter and the waiting requests are spread over 64 locks.
  * The slave writes all requests queued for the master and then flushes once, instead of one socket write (and TLS record) per request.
  * The master answers a slave's requests on `cluster_threads` threads, in batches of those already received. A slave's connection is served by one actix worker, a single thread, which capped what one slave could get answered at one core.
  * At most 65,536 forwarded requests wait for the master at once; past that a request fails at once ("Cluster overloaded") instead of piling up while a stalled master times them out.
  * `ws_connections_active` no longer drops below zero when a slave fails to connect, and a slave disconnecting without a close frame is logged as a warning on the master instead of an error.
* **UDP requests are answered by the threads that receive them.** With `recvmmsg` (the default) and outside Linux, each of the `worker_threads` receives on its own socket and answers what it reads, with no queue and no worker to wake in between. On a production tracker at about 110,000 requests a second that hand-off was a quarter of the CPU, nearly all of it threads waking each other; in a local test the same load took 43% less CPU. `worker_threads` still sets how many threads answer requests, so a config keeps its capacity, and `udp_threads` now only applies to `io_uring` and RIO, which keep the queue. Since bursts now wait in the kernel's receive buffer instead of the queue, see the next entry.
* **`receive_buffer_size` takes effect as configured.** On Linux the kernel silently capped it at `net.core.rmem_max`, often 208 KB, whatever the config said. The tracker now sets it with `SO_RCVBUFFORCE` when it has `CAP_NET_ADMIN` (root does), and otherwise warns at startup with the size it got and the `sysctl` that raises the cap.
* **UDP sockets are woken by their own runtime**: they were created under the main runtime, so each wakeup of a UDP socket ran on a main runtime thread that then woke a `udp` thread. Now the `udp` threads get their sockets' wakeups directly, one thread hop fewer per wakeup.
* **New statistic `udp_queue_dropped`**: UDP packets dropped because the queue between the receive threads and the workers (`parse_queue_size`) was full. They used to be dropped with only a debug log line, invisible at the usual log level. It is in `/stats`, in `/metrics` (with `udp_queue_len`, which `/metrics` lacked), and as `QD` after `Q` on the console's `[STATS UDP]` line. Only `io_uring` and RIO have that queue; on the default path a burst waits in the kernel's receive buffer, whose drops show as `RcvbufErrors` in `/proc/net/snmp`.
* Fewer threads and less memory by default: `peers_cleanup_threads` defaults to 4 instead of 256, and `parse_queue_size` to 16384 slots (~5 MB per UDP listener) instead of 65536 (~20 MB). Each UDP listener also starts one runtime fewer: the receive loops run on the one `main` already builds for it. An existing `config.toml` keeps the values it sets.
* parking_lot's deadlock detector is now opt-in (`cargo build --features deadlock-detection`); it added bookkeeping to every lock and unlock. The whitelist and blacklist use aHash instead of SipHash, a re-announce leaves the shared seed/peer counters alone when they do not change, and the UDP handlers borrow the tracker instead of cloning its `Arc` per packet.
* **Release binaries are no longer compressed with UPX.** A UPX-packed binary unpacks itself into memory at every start, which some systems and virus scanners refuse or flag, and it did not run reliably. The binaries on the release page are larger, and otherwise unchanged.

#### v4.2.25
* **Fixed a whitelist with `persistent = false` not being loaded at startup (regression in v4.2.24).** v4.2.24 loaded a list only when its table was persistent, so a read-only whitelist, such as one pointed at the website's torrents table with `persistent = false`, came up empty. With `whitelist_enabled` on, every announce for a torrent not added over the API since the restart got `unknown info_hash`, and since those refusals are not counted as failures, the only sign was the seed and peer counts dropping. A list is loaded again whenever its mode is on, as before v4.2.24, and also when its table is persistent; `persistent = false` only stops it being written back.
* **Peer expiry no longer rewrites every idle torrent on every pass (regression in v4.2.24).** With `persistent` on, a torrent without announces for longer than the peer timeout stays expired, and each cleanup pass queued it again even when it had no peers left to remove. Every torrent loaded from the database was written to the database and to the cache every `peers_cleanup_interval`, and Redis kept a zero-count key for each one. A torrent is now queued only when the pass actually removed peers from it.

#### v4.2.24
* Bumped versions, including two breaking ones that needed no code changes: `utoipa-swagger-ui` 9 → 10 (and `utoipa` 5 → 6 with it) and `zstd` 0.13 → 0.14.
* Minimum Rust version is now 1.94.0. `sqlx` 0.9 already required it, so the declared 1.88.0 was wrong; `uuid` 1.28 and `actix-server` 2.10 need 1.89.
* Bumped `rtctorrent`'s npm dependencies within their major versions and rebuilt the shipped bundles; `npm audit` reports no vulnerabilities in the runtime dependencies. `bencode` stays on 2.x because 3.x and later are ESM-only and the library is CommonJS.
* Added `version.sh`, the Linux/macOS counterpart of `version.bat`. It updates the same files and leaves line endings and the final newline untouched.
* Added a `.gitattributes` (`* text=auto`) so a checkout on Windows and one on Linux no longer show every file as modified.
* The Linux build requirements in this README listed `fontconfig`, which nothing depends on anymore. They now list what the build actually needs: a C compiler and `curl`.
* **Fixed the tracker aborting at boot while loading users or torrents from the database**, and then failing the same way on every later start:
  * **SQLite:** a numeric-id user row aborted the load (the INTEGER id was decoded as bytes), and so did the first user past 4 GiB uploaded or downloaded (the counters were decoded as `u32`).
  * **MySQL:** `--create-database` makes the counters and the id `BIGINT UNSIGNED`, which the signed decoders refuse. They are now read whether a column is signed or `UNSIGNED`, so tables created elsewhere (such as the website's `torrust_actix_torrents`, whose `completed` is a signed `BIGINT`) keep loading.
  * **PgSQL:** the key `timeout` column is `integer` but was decoded as `bigint`.
  * **Numeric user ids** loaded from SQLite and MySQL are now hashed the way the API and PgSQL already hash them (`hash_id(id)`), so a user loaded from the database and the same user posted over the API share one entry.
* **Fixed announce keys added over the API getting the wrong expiry after a restart.** Memory held `now + timeout`, but the database was handed the bare `timeout` and read it back as an absolute timestamp, so a one-hour key was expired after any restart. A timeout of `0`, documented as permanent, expired immediately. Memory and the database now store the same absolute expiry, `0` stays permanent, and very large timeouts saturate instead of wrapping. `add_key` takes a `u64`. **Library API change.**
* **SIGTERM now shuts the tracker down cleanly.** The background tasks already stopped on it, but the main loop only waited for Ctrl-C, so `docker stop` and `systemctl stop` left the process hanging until it was killed, without the final save to the database. `docker/init.sh` now `exec`s the binary so it receives the signal.
* **Shutdown no longer rewrites `config.toml`.** It re-serialised the running configuration, which wrote secrets set through environment variables (`TRACKER__API_KEY`, the cluster token, the database DSN) into the file in plain text, dropped its comments and made temporary overrides permanent. Its stated purpose, carrying the completed count over without a database, never worked: it wrote the value from startup. `Configuration::save_from_config` is removed. **Library API change.**
* **Added `--migrate-database`, a one-off migration of the key `timeout` and user `updated` columns from 32-bit to 64-bit on MySQL and PostgreSQL** (see *Upgrading a MySQL or PostgreSQL database created before v4.2.24* above). Both columns hold Unix timestamps and would have overflowed on 19 January 2038; a key added with a long timeout could not be stored at all. `--create-database` now creates them as `BIGINT`, and the PostgreSQL loader reads either width, so the tracker keeps working before and after the migration.
* **Fixed every shutdown aborting before the final save to the database.** The UDP parse pool owns a tokio runtime, and the pool was released at the end of an async receive loop, where dropping a runtime panics. Under the release profile's `panic = 'abort'` the process died right there, after the listeners had stopped but before `Saving final data to database...`. The runtime is now disposed of with `shutdown_background()`.
* **Certificate hot reload now takes effect.** The HTTP and API TLS listeners served a key cached once at startup, so `POST /api/certificate/reload` reported success while the old certificate stayed in use until a restart. Handshakes now read the current certificate from the store, and the cluster master's TLS listener goes through the same store instead of loading its PEM files once at startup, so a reload renews it too (filter with `{"server_type": "websocket"}`). The signing key is built when the files are loaded, so a reload with an unusable key now fails the reload request instead of breaking later handshakes. `DynamicCertificateResolver::refresh_cache` is removed. **Library API change.**


##### Security (v4.2.24)
* **HTTP announces now honour `users_enabled`.** `/announce`, and `/{key}/announce` with keys enabled, carry no user key and were served anyway; they now get `unknown user key`, as UDP already answered.
* **A peer can no longer be stopped or moved by anyone who knows its peer id.** Peer ids are no secret (non-compact responses list them, and every BitTorrent handshake reveals one), so `event=stopped` with someone else's id emptied swarms, and a re-announce with it pointed the swarm at another address. A stored peer now only changes for a request from its own IP, or one carrying the same announce `key`, the parameter BitTorrent has for exactly this; clients that change address and send a key (libtorrent-based ones, and every UDP client) keep moving freely. A peer that has missed two announce intervals is no longer defended, so a client without a key that changed address gets through on its second announce from there; a live peer, which re-announces every interval, cannot be taken over.
* **An empty `api_key` no longer opens the API.** `?token=` matched it; an empty token is now always refused.
* **Removed HTTP/2** from the HTTP, API and cluster TLS listeners. actix offered it through ALPN, and the `h2` 0.3 underneath has RUSTSEC-2026-0258 (unbounded empty DATA frames) with no 0.3 fix. Everything a tracker serves is HTTP/1.1.
* **One oversized request no longer disconnects a cluster slave.** The slave forwarded any query string, and the master closed the whole cluster link on a frame over 64 KiB; slaves now apply the 8 KiB query cap before forwarding and the master accepts frames up to 1 MiB.
* **`rtctorrent = false` is now honoured in cluster mode**, where the slave used to forward WebRTC announces without checking it.
* A failure on the cluster master now reaches the client as a `failure reason` (HTTP) or no datagram (UDP), instead of an empty 200 or an empty datagram.
* UDP: a datagram too short to carry a transaction id gets no reply (it used to get 19 bytes back for 1 in, to an unverified source), malformed requests are answered with their own transaction id instead of 0, a refused request keeps its reason (`unknown key`, `torrent not on whitelist`, ...) instead of a generic `bad request`, and a UDP scrape is refused when `keys_enabled` is set, as an unkeyed HTTP scrape is.
* The generated `config.toml` is created owner-only (`0600`); it holds the API key, the cluster token and the database DSN.
* Database and cache connection strings are logged with the password masked.
* `cache.address` now accepts credentials, a host name and a database (`user:pass@host:port`, or a URL such as `redis://:pass@redis:6379/0`), so the Redis the website reads no longer has to run without a password. The key format is unchanged.
* Moved off `actix-web-actors`, which is deprecated upstream, to `actix-ws` for the cluster master's connections.
* Dropped OpenSSL: Sentry's `transport` feature pulled in `native-tls` beside the rustls everything else uses. Sentry now sends over reqwest with rustls, and OpenSSL is no longer a build requirement.
* Added `.cargo/audit.toml`, which ignores four advisories that were checked and found not to apply (`rsa`'s Marvin attack: sqlx only encrypts with the server's public key; three in `zip`, a build-only dependency whose affected functions are never called). The reasons sit next to each entry.

##### Fixes (v4.2.24)
* **The cache (and the website's peer counts) now follows peers leaving.** Peers that expired, and a `stopped` that emptied a torrent, never reached the update queue, so Redis kept showing them until its TTL (24 hours in a typical setup). Both now queue the new counts, or remove the key.
* **A big swarm no longer hands every client the same peers.** The peer list always started at the front of the swarm's map, so in a large swarm everyone got the same 72 peers. It now starts at a uniformly random peer and wraps around. The peer maps are `IndexMap`s instead of `HashMap`s for this: access by position makes the random start O(1), so announce cost stays bounded by `numwant` rather than by swarm size. Measured on `announce_into_populated_swarm`: about 1.7 µs per announce at both 200 and 1000 peers on the test machine, which includes the new peer-identity check.
* **The RtcTorrent signalling response honours `numwant`** (1..=72) like a BitTorrent peer list. It used to send every offer it had, up to 128 of up to 8 KiB each, while the client dials at most 8 per round.
* **Queued key, user, whitelist and blacklist updates can no longer overwrite each other.** They were keyed by the wall-clock nanosecond, which two updates can share (Windows ticks every 100 ns) and which can step backwards; they now use the same sequence counter as torrent updates.
* **The user update queue holds one entry per user**, instead of one full copy of the user per announce until the next flush.
* `torrents_active` entries for torrents a client left without `event=stopped` now expire after the peer timeout, instead of staying forever.
* Bulk `POST`/`DELETE /api/torrents` and `POST /api/users` validate the whole batch first: a bad entry used to return 400 after part of the batch (in map order) had already been applied.
* A UUID is now the same user however it is cased; it was hashed as sent but stored lowercased, so an uppercase UUID became a different user after a restart.
* Non-compact announce responses send `peer id` as the raw 20 bytes BEP 3 specifies (it went out as 40 hex characters) and leave it out for `no_peer_id`.
* io_uring: kernels without `IORING_FEAT_EXT_ARG` (before 5.11) now fall back to recvmmsg instead of every receive thread exiting at its first wait, and the receive buffers are no longer freed while the kernel may still be writing into them.
* `max_connections` under `[[http_server]]` and `[[api_server]]` is now applied; it was read, documented and ignored.
* **Whitelist, blacklist, key and user changes made over the API are saved even while that mode is off.** The API accepted them and queued them for the database, but the queue was only written, and the table only loaded at startup, while `whitelist_enabled` (or `blacklist_enabled`, `keys_enabled`, `users_enabled`) was on. With the mode off the queue grew without limit and the changes were lost at the next restart. Each table is now loaded and saved whenever it is persistent (`[database] persistent`, or the table's own `persistent`); the `*_enabled` switches only decide whether announces are checked against it, as before. A list can be filled first and its mode switched on later, and `DELETE /api/{whitelist,blacklist,keys,users}/clear` no longer answers `400 ... not enabled` while the mode is off. A whitelist that fails to load still stops the tracker while whitelist mode is on, and is logged otherwise.
* **Warnings about invalid environment overrides are shown.** They were logged before the logger was set up, so they never appeared; they now go to stderr, with the rest of the configuration checks.
* `cargo clippy --all-targets` is clean. The flush functions (`save_torrents`, `save_keys`, `save_users`, ... and their `_updates` variants) return the `sqlx::Error` they hit instead of `()`, and log it; the remote-IP lookups return `Option`; request helpers box their ready-made error response. **Library API change.** The UDP scrape parser loses an error branch that could not be reached.

##### Simplification (v4.2.24)
About 3,000 lines of Rust (14%) and four direct dependencies (`uuid`, `sha1`, `async-trait`, `tokio-shutdown`) are gone, with the API status codes, the Redis keys and the cluster wire format unchanged. What you can notice:
* **An unparsable number or boolean in an environment override now keeps the configured value** (with a warning on stderr) instead of resetting it to a built-in default, as `TRACKER__MAX_TORRENTS` already did. `DATABASE_STRUCTURE__*__PERSISTENT` still falls back to unset.
* Pending whitelist, blacklist and key updates hold one entry per hash, as user updates already did, so adding and removing the same hash before a flush writes only the last action. The `whitelist_updates`, `blacklist_updates` and `keys_updates` statistics count pending hashes, not API calls.
* The 400 bodies for a malformed hash are consistent across the API: `bad <field>` for a wrong length and `invalid <field>` for a non-hex character. `GET`/`POST`/`DELETE /api/torrent/{info_hash}` used to answer `bad info_hash` for both, and `DELETE /api/key/{key_hash}` said `invalid key`.
* `receive_method = "auto"` is now an alias of `recvmmsg` (which it always behaved as) rather than a separate value.
* A flush logs one `[SYNC ... UPDATES]` line instead of two, and a cluster master that cannot bind its address logs the reason and exits instead of panicking.

Removed or changed in the library API (**Library API change**):
* Dead code: the UDP response parsers (`Response::from_bytes`, `parse_ipv4_peers`, `parse_ipv6_peers`, `parse_scrape_stats`) and `Request::write`; the cluster `RequestType::ApiCall`/`ProtocolType::Api`, `process_api_call` and the per-encoding encode/decode helpers (`process_cluster_request` no longer takes an encoding); `src/ssl/ssl.rs`, `reload_all`, `reload_certificate_with_paths`; `hex2bin` (use `hex_to_id` or `str::parse::<InfoHash>()`), `validate_info_hash_hex`, `validate_peer_id_hex`, `convert_int_to_bytes`/`convert_bytes_to_int`, and about twenty unused tracker methods and constants.
* The `DatabaseBackend` and `CacheBackend` traits, each with one implementation, are gone; the connectors keep the same methods as inherent ones.
* The `TorrentTracker::save_torrents`/`save_keys`/`save_users`/`save_whitelist`/`save_blacklist` wrappers are removed; the `_updates` flushes call `DatabaseConnector` directly, and `TorrentTracker::save_all_updates` runs all of them (the periodic flush and the final save on shutdown use it). `get_key_updates` and `remove_key_update` are removed.
* `udp_service` and `UdpServer::new` take the `UdpTrackersConfig` instead of twelve arguments. `trusted_proxy_ips` and `proxy_addresses` are parsed straight into typed lists, so the shadow `trusted_proxy_addrs`/`proxy_addrs` fields are gone.
* `api_parse_body` became `api_json_body::<T>()` and `parse_info_hash` became `parse_hex_id::<T>()`; `DynamicCertificateResolver::server_config` builds a listener's rustls config.
* `InfoHash`, `PeerId` and `UserId` implement `Deserialize` from their hex form, and `CustomError` derives `thiserror::Error`.

##### Docker and CI (v4.2.24)
* **The image is built from the checkout it sits in** (`docker build -f docker/Dockerfile .` from the repository root) instead of cloning a git tag from GitHub, in two stages on pinned `rust:1.98-alpine3.24` / `alpine:3.24`: 108 MB instead of an image carrying the Rust toolchain and the whole build tree. A `.dockerignore` keeps `target/`, `config.toml` and databases out of the build context.
* The container runs as an unprivileged `tracker` user, and `init.sh` `exec`s the tracker so `docker stop` reaches it.
* **The healthcheck works.** The image copied `healthcheck.py` under the name of its PyInstaller build but had no Python, so the container was always unhealthy; the PyInstaller build itself was a one-directory build missing its `_internal/` folder, so it could not run either. The image now installs `python3` and runs the script, and the broken binary is removed.
* `docker-compose.yml` takes the API key from the environment (`TRACKER__API_KEY`, required) instead of a hard-coded one, and publishes the API on `127.0.0.1` only.
* GitHub Actions: workflows are read-only by default with write access only for the release job, checkouts no longer leave the token on disk for build scripts to find, third-party actions are pinned to commit SHAs and moved to their current majors (checkout v7, upload-artifact v7, download-artifact v8, which now fails on a hash mismatch, action-gh-release v3; all Node 24, none with an input change this workflow uses), the shell steps pass actionlint and shellcheck, and UPX is pinned to 5.2.1 and checked against its SHA-256. Dependabot targeted a `develop` branch that does not exist, so it never opened a PR; it now targets the default branch.
* `version.bat`/`version.sh` no longer touch the Dockerfile, which has no version in it any more.

##### RtcTorrent (v4.2.24)
* **Pieces from peers are now verified or rejected, never accepted unchecked.** A piece was accepted when the torrent had no v1 hashes (every pure v2 torrent), when its index was out of range, or when hashing failed (always, in the browser bundle outside a secure context). Pure v2 torrents are now checked against their files' `piece layers`; out-of-range or wrongly sized pieces are dropped; and without a hash function pieces are rejected. **Behaviour change:** a page serving the browser bundle over plain `http://` (other than `localhost`) can no longer download, since it has no `crypto.subtle`; serve it over HTTPS.
* A peer no longer decides how much memory a client allocates: piece chunks are only buffered for pieces this client requested, at exactly the piece's size.
* `seed.js --torrent-file` refuses paths that leave the working directory (`../`, absolute paths), which a crafted torrent could use to have the seeder read and serve any file.
* Failed and closed WebRTC connections are dropped, so a seeder that went away can be dialled again, and at most 8 new connections are opened per announce round.
* A stopped torrent clears its timers, so a Node.js process exits once its last torrent stops.
* Seeding from memory joins the files once instead of once per piece served.
* The bundles build without webpack's two "Critical dependency" warnings: the Node.js WebRTC packages are now loaded with plain `require()` calls (externals in the Node bundle, stubbed out in the browser one) instead of passing `require` around as a value.
* The demo server (`npm run serve`) streams files with HTTP range support (video seeking, and webseed fetches past the first piece, failed against it) and listens on `127.0.0.1` only.
* **Multi-file pure v2 torrents use the v2 layout.** BEP 52 starts every file on a piece boundary, and its per-file hashes cover exactly that; this library laid the files out back to back as in v1, so their pieces matched no hash. Seeding (from disk, memory or browser `File`s) and downloading now both use the piece-aligned layout. **Behaviour change:** for multi-file pure v2 torrents only, peers on this version and older ones no longer understand each other's piece numbers.
* **v2 torrents created by this library now follow BEP 52.** A file's final 16 KiB block was zero-padded before hashing, which libtorrent and other clients do not do, so they disagreed with this library's `pieces root` and info-hash for most files. Torrents created before this release still verify. `create()` also returns the info dictionary it actually encoded, so seeding the object it returns lays the data out as the torrent describes.
* **Hybrid (v1 + v2) torrents created by this library are now valid for other clients.** Their v1 file list was in the caller's order with the files back to back, while the v2 file tree is sorted and starts each file on a piece boundary, so libtorrent refused multi-file hybrids outright ("the v1 and v2 file metadata does not match") and found single-file ones inconsistent. The v1 list now follows the file tree with BEP 47 pad files, and the v1 piece hashes cover that layout. Checked with libtorrent 2.1.1: hybrid and v2, single- and multi-file torrents from this release load and verify fully; the same torrents from v4.2.23 were rejected or failed verification. **Behaviour change:** multi-file hybrid torrents made by older versions keep their old layout and still download between peers of this library.
* A seeder drops piece requests beyond twice what a leecher keeps in flight per connection, and ones outside the torrent, instead of queueing them without limit.
* Stopping a seeder while its first WebRTC offer is still being gathered now closes that connection; it used to stay open and keep a Node.js process running.
* `npm test` now runs a piece-verification suite (v1, hybrid, single- and multi-file v2 and hybrid with pad files, BEP 52 roots, the request cap) instead of failing with no tests.

#### v4.2.23
* Bumped versions.
* Fixed `POST /api/torrent/{info_hash}/{completed}` (and the bulk variant) wiping the swarm of an already known info-hash: it handed `add_torrent` a freshly built, peer-less entry, which replaced the live peer maps with empty ones and flushed those zeroes on to the database and the cache.
* Security: bumped `rustls` to 0.23.45 for RUSTSEC-2026-0285 (TLS 1.3 handshake messages accepted across encryption level boundaries).
* Security: the global statistics counters now saturate instead of wrapping. `update_counter` used `fetch_add`/`fetch_sub`, so a client-supplied magnitude — `completed` off the API path, a user's `uploaded`/`downloaded` off an announce — could drive a counter negative; `-value` also overflowed on `i64::MIN`.
* `set_torrent_completed` returns the counts to queue rather than the stored entry, so registering a hot torrent no longer clones its whole swarm under the shard write lock.
* The Swagger page's reported API version no longer lags the release; `version.bat` now bumps it too.

##### Cleanup (v4.2.23)
* **Deleted the `rtctorrent_bridge` module** (9 files). It shelled out to the RtcTorrent node CLI to create, seed and download torrents, and was reachable only through `create_rtctorrent`, which had no callers — as did `seed_torrent` and `download_torrent`. **Library API change.**
* **Deleted `QueryBuilder`** (187 lines). Sixteen of its seventeen methods had no callers at all and the seventeenth was only reached by its own tests; the database layer builds SQL with `format!` + `AssertSqlSafe` directly. **Library API change.**
* **`DatabaseConnector` and `CacheConnector` are enums instead of one `Option` per engine plus an `Option<engine>` discriminant.** Each had exactly one constructor filling exactly one engine, so "engine set but not connected", "two engines at once" and "no engine" were unreachable states that every method still answered for — 36 and 18 dead error arms between them. `database_connector.rs` drops 554 lines to 292 and `cache_connector_cache_backend.rs` 154 to 68, with the invalid combinations now unrepresentable. **Library API change.**
* **Deleted 13 public methods with no callers anywhere, including tests** (214 lines): `batch_contains_peers`, `clean_user_active_torrents`, `get_peers_ref`, `get_multiple_torrents`, `add_torrent_updates`, `add_user_active_torrent`, `create_rtctorrent`, `iter_all_torrents`, `get_torrents`, `backend`, `get_shard_content`, `get_shard` and `has_certificate`. The `#[allow(dead_code)]` on `impl TorrentSharding` that had been hiding most of them is gone too. **Library API change.**
* Deleted `ClusterMode::is_master`/`is_slave`/`is_standalone` — every caller already used `==` or `match` — and the `Ip` marker trait, whose zero methods only bounded two structs that are never instantiated with anything but `Ipv4Addr`/`Ipv6Addr`.
* `bin20_to_hex` hand-rolled a hex lookup table and loop eight lines below `bin2hex`, which already used `hex::encode_to_slice` from the same crate. It uses it now too.

##### Performance (v4.2.23)
* **Announce is no longer O(swarm size).** `AnnounceEntry::from_entry` cloned all six peer maps — up to 768 whole `TorrentPeer` values — inside the shard write lock, while a response reads at most two of them and only wants each peer's address and id. The BitTorrent maps now carry a 56-byte `ResponsePeer` in a `Vec` instead of a 104-byte `TorrentPeer` in a hash map (no per-peer hashing, one exact-size allocation), the caller says which half it needs, and the BitTorrent per-map cap drops from 128 to 73 because `numwant` is clamped to 72. The RtcTorrent maps keep their own `SNAPSHOT_RTC_PEER_CAP` of 128: the signalling response never consults `numwant`, so the number of signalling partners a WebRTC peer can see is unchanged. Measured on the new `announce_into_populated_swarm` benchmark: **about 7x faster at a 1000-peer swarm** (7.96 µs → 1.10 µs) and 2.8x at 200. The more useful figure is the scaling: growing a swarm from 200 to 1000 peers used to take an announce from 3.02 µs to 7.96 µs and now takes it from 1.09 µs to 1.11 µs, because the work is finally bounded by `numwant` rather than by swarm size.
* **The UDP parse queue no longer reserves 312 MB per listener.** `parse_queue_size` is now configurable under `[[udp_server]]` (env `UDP_n_PARSE_QUEUE_SIZE`) and defaults to 65536 slots — about 20 MB, down from a preallocated 1,000,000 — freeing ~292 MB per UDP listener, doubled when IPv4 and IPv6 servers both run.
* Reaching a shard no longer costs an atomic refcount round-trip: `TorrentSharding::shard_for` borrows the shard instead of cloning its `Arc`, on the thirteen call sites that immediately lock and drop it.
* The cluster announce builders used the cloning `get_peers`, so a forwarded announce copied its peers a second time; they now read the snapshot directly. Their unused `tracker` parameter is gone.
* Removed `RtcData::connection_status` and `update_rtc_connection_status`. The field held one of three literals, was allocated per RtcTorrent peer, reallocated on every state change and cloned on every announce — and nothing ever read it. **Library API change.**
* Dropped the dead `is_rtc_request` branches in the HTTP announce response builder; RtcTorrent requests return earlier and never reached them.
* Fixed a bug in `set_torrent_completed`'s statistics delta: converting each side to `i64` separately meant two `completed` values both above `i64::MAX` saturated to the same number and reported no change at all, however far apart they were. The difference is now taken in `u64` and only its magnitude clamped before the sign is applied.
* `parse_query` moved off SipHash to the project's `AHashMap` and skips percent-decoding for values holding no escape: about 11% off an announce query parse (1.49 µs → 1.32 µs). What remains is per-key allocation, which would need a borrowed key type to remove. Safe despite the keys coming off the wire — see below.
* Tried and reverted: giving each statistics counter its own cache line showed **no measurable difference** on an 8-thread announce benchmark (p = 0.91), so the ~3.2 KB and the extra indirection buy nothing at this core count. An earlier run of that benchmark suggested it was 6.5% slower, but the benchmark itself was at fault — every task cycled the whole info-hash set, so shard-lock contention swamped the counter traffic it was supposed to isolate. Fixed to give each task a disjoint slice, which is what produced the honest result.
* `tls_connection_rate` now actually does something. It was plumbed through config, documented and defaulted, but never read by anything. It is the cap on concurrent TLS handshakes per worker thread — the expensive half of a TLS connection — and is now passed to `HttpServer::max_connection_rate` on every TLS listener (HTTP, API and cluster master). **Config change:** `actix-tls` stores this in a single process-global, so three separate keys could never each take effect; `tracker_config.cluster_tls_connection_rate` is now `tracker_config.tls_connection_rate` (env `TRACKER__TLS_CONNECTION_RATE`) and the unreachable `[[http_server]]`/`[[api_server]]` keys of the same name are removed. Existing config files keep parsing — unknown keys are ignored — and pick up the 256 default, which is what they effectively had all along.
* Investigated and found to be a non-issue: `AHashMap` is `BuildHasherDefault<AHasher>`, which ahash's documentation calls "fixed keys" — but with the `std`/`runtime-rng` features (both on by default) those keys come from `getrandom` on first use and live in a process-wide `OnceBox`. "Fixed" means identical across every map within one run, not hardcoded: three runs of the test binary hash the same 20-byte value to three different results. Info-hash and peer-id collisions therefore cannot be precomputed, and no hasher change is needed.

#### v4.2.22
* Bumped versions.
* Security: moved off the yanked `chacha20` 0.10.1 that `rand`, `sqlx` and `tungstenite` pulled in.
* Bumped `rtctorrent`'s npm dependencies and rebuilt the shipped bundles.

#### v4.2.21
* Bumped versions.
* Dropped the unmaintained `rustls-pemfile` (RUSTSEC-2025-0134) for the PEM support already in `rustls-pki-types`; TLS key files may now be PKCS#8, PKCS#1 or SEC1 everywhere, including the cluster master.
* Security: `/scrape` without a key is now refused when `keys_enabled` is set, matching `/announce`.
* Security: cluster WebSocket connections that never complete the handshake are dropped after 30 seconds instead of holding a connection slot forever.
* Fixed two lifetime bugs and an alignment bug in the Windows RIO receive backend.
* The UDP hot path no longer builds a Sentry transaction per datagram when tracing is off.
* `hex2bin` rejects over-long input instead of silently truncating it to the first 20 bytes, and no longer reports malformed client input to Sentry.
* The announce path no longer aborts the process when the system clock sits before the UNIX epoch; it now uses the shared `current_time()` helper.
* Added the official Discord server: https://discord.gg/rC7aEtpwMX

#### v4.2.20
* Applied full audit and security scan on code, and applied recommended solutions.
* Optimization of over-engineered code, applied recommended alternatives.

#### v4.2.19
* Bumped versions.
* Fixed an exploit issue with fast-uri on the RtcTorrent library

#### v4.2.18
* Bugfix: A database connection loss or error, could freeze and lock up the update thread, should be fixed now.

#### v4.2.17
* Full code auditing, and found some possible security issues in the future.
* Applied a README fix about library installation on Linux (Thanks https://github.com/diederikdehaas).
* Some small version bumps, nothing special.

#### v4.2.16
* Added clearer error reporting for invalid hex-based identifiers.
* Tightened UUID and database identifier validation rules.
* Improved BEP 15 UDP request/response encoding and decoding for consistent big-endian behavior.
* Updated application/desktop/container version to 4.2.16 (including Docker image tags) and refreshed bundled dependency versions.
* Updated UDP parsing tests to match the revised packet encoding.

#### v4.2.15
* Did some further performance tweaking
* Bumped versions
* Added full doc blocks

#### v4.2.14
* Hotfix in regard to database handling
* A full audit and security scan of the code, shown some possible vulnerabilities
* Small little performance tweaks
* Adding a better token usage by recommending a header bearer, legacy still works

#### v4.2.13
* Applied a fix for Windows, implemented RIO for Windows
* Further optimization and some refactor work to improve performance and efficiency
* Minimum Rust version is 1.88.0

#### v4.2.12
* Applied UDP traffic control performance and improvements
* Introduced a new optional config for further optimization: receive_method. This can be "auto", "recvmmsg" or "io_uring". By default, "recvmmsg" is used, but io_uring can be used when you received a lot of traffic

#### v4.2.11
* Fixing a database (PostgreSQL) implementation code (Thanks zmiguel)
* Bumping version of SQLx, needed to modify the code to use the newer SQLx functions properly

#### v4.2.10
* Various audit findings and performance fixes

#### v4.2.9
* Bumping versions
* Locking versions, cause of chain attacks, making sure we use "safe" libs

#### v4.2.8
* Hotfix for the loading of data in memory, a SQL query issue

#### v4.2.7
* Added optional "persistent" override for each table
* Did another full audit scan and fixed possible issues

#### v4.2.6
* Hot Fix for the redis/memcache system, instead of having a persistent connection, only connect when needed
* Updated the readme for some information how to use the Cache system

#### v4.2.5
* Fixing the caching mechanism, it wasn't working as expected
* Added an option (it's optional, so it won't break anything) to either split up the seeds/peers list as 2 numbers or as separate numbers in BitTorrent IPv4, IPv6 and RtcTorrent.

#### v4.2.4
* Fixing a TLS/SSL bug where more than 1 provider was available, and server didn't know what to use

#### v4.2.3
* Changed some informative data
* Bug-fix needed for the peer/torrent cleanup thread

#### v4.2.2
* Fixing versioning, added back healthcheck for Docker and fixed some other small bugs
* Added `///` / `//!` doc comments throughout the codebase for docs.rs / crates.io publishing
* Made a large set of `[tracker_config]`, `[sentry_config]`, and `[database_structure.*]` keys optional in `config.toml` — sensible defaults are applied automatically when the keys are absent
  * Optional tracker fields: `whitelist_enabled`, `blacklist_enabled`, `keys_enabled`, `keys_cleanup_interval`, `users_enabled`, `swagger`, `prometheus_id`, all `cluster_*` fields, and all `rtc_*` fields
  * The entire `[sentry_config]` section can now be omitted (defaults to disable)
  * All `[database_structure.*]` subsections can be omitted (default table/column names are used)
* `--create-config` now annotates every optional key with an inline `# Optional: defaults to …` comment so new users can see at a glance what can be left out
* Refactored `impl RtcData` out of the struct file into `src/tracker/impls/rtc_data.rs`, consistent with the rest of the project structure

#### v4.2.1
* Adding LZ4/ZSTD compression for memory objects for the RtcTorrent peer data, enabled by default, disablable through config
* Memory optimization for the peer data
* Some small bug fixes

#### v4.2.0
* Refactoring the whole project structure
* Adding security and anti-malicious validation and checks
* Adding RtcTorrent library and support to the tracker, for web streaming and downloading of BitTorrent. This is a major change from v4.1.0. It uses the default HTTP BitTorrent announce endpoint, with additional parameters

#### v4.1.1
* Added hot reloading of SSL certificates for renewal
* API has an extra endpoint to run the hot reloading
* Some more code optimizations

#### v4.1.0
* Added a full Cluster first version through WebSockets
* Option to run the app in Stand-Alone (which is default, as single server), or using the cluster mode
* When set to Master, it still functions as if being Stand-Alone, but with WebSocket support for clustering
* When set to Slave, it will forward all the requests to the Master server to be handled
* Added configurations to be applied in config.toml and the environment variables
* Added statistics, also showing cluster statistics next to the rest. Slave will only show active requests
* WebSocket data can be sent in 3 different ways, but Master server is the leading what way to talk
* This is a very early version of the WebSocket cluster implementation, and needs thorough testing
* Moved the more database engines additions to another version (and MeiliSearch/ElasticSearch support for v4.2)
* Refactored the database engine to be less massive, more logical and less redundancy
* Implemented a Redis and Memcache cache optionally to push peer data to, for usage on websites (without burdening SQL)
* Added UDP support for Cloudflare's "Simple Proxy Protocol" (https://developers.cloudflare.com/spectrum/how-to/enable-proxy-protocol/#enable-simple-proxy-protocol-for-udp)

#### v4.0.17
* Another little overhaul, changing some memory tools for enhancement and performance
* Less CPU cycles applied when requests are handled
* Preparing for v4.1 to add some more database engines to the mix apart from SQLx

#### v4.0.16
* Small debug and hotfixes
* Fixed the unit test that somehow failed
* Updated this readme file

#### v4.0.15
* More code optimizations thanks to AI scanning further
* UDP performance tweaks (some new config options added)
* Added an initial unit testing for checking if all functions and features work as expected

#### v4.0.14
* Code optimizations thanks to AI scanning
* Huge memory and CPU consumption improvement for UDP, using offloading

#### v4.0.13
* Added further UDP improvement by adding customization, also added to the config:
  * Receive Buffer Size
  * Send Buffer Size
  * Reuse of Address

#### v4.0.12
* Updating libraries and cleanup code

#### v4.0.11
* Updating libraries
* Adding healthcheck for Docker through Python check script

#### v4.0.10
* Updating libraries
* Adding full environment support to override configurations (Thanks tachyon3000 for the idea)

#### v4.0.9
* Updating libraries (Actix 4.9 to 4.10)
* Some critical exploit in ZIP fixed
* Some faulty v4.0.8 deployments fixed with GitHub

#### v4.0.8
* Updating libraries
* Fixing threading for UDP
* Removed a feature from Parking Lot, cause of an unfixed vulnerability
* Update Swagger UI to version v4.0.0 and OpenAPI version v3.1.1

#### v4.0.7
* Cleanup was still broken, did a big rewrite, after testing it works now as expected
* Did some tokio threading correctly for core threads
* Added a new configuration key, to set the threads, default for each shard (256), but can be changed

#### v4.0.6
* Fixed some clippy issues
* Found a performance issue on peers cleanup
* Switched peers cleanup from Tokio spawn to Thread spawn for speedup
* Bumped version of Tokio

#### v4.0.5
* Library bump

#### v4.0.4
* Further implementation of Sentry (trace logging)

#### v4.0.3
* Fixing announce and scrape paths, since it is the wrong way.
* Fixing various smaller bugs that isn't app-breaking, but should be handled better.
* Added support for Sentry.io SaaS and self-hosted setup.
* Preparing work for version v4.1.0, which will introduce LUA support for middleware.

#### v4.0.2
* Added option that the system will remove data from database.
* Added updates variables for the white/black list and keys tables.
* Renaming the "database" naming which should be "tables".
* A lot of fixes and bugs I stumbled upon.

#### v4.0.0
* Completely rebuilt of the tracker code, for readability.
* Moved to Actix v4, thus versioning this software to v4.0.0 as well.
* Rebuilt and remade the way configuration file is created (you need to give the command as argument for it).
* Redone the whole database system, is tested with the latest versions available at this time.
* API has gone through a lot of work and tested.
* Introduced Swagger UI as testing and documentation.
* A lot of improvements in speed and performance applied further.
* Import and Export function added, will dump or import from JSON files, handy for when making a backup from your existing database, or when migrating to an other database engine.
* Removed WebGUI, was outdated and not really useful.

#### v3.2.2
* Bumped library versions significantly, including security patches.
* Fixed changes in libraries to work properly.
* Tuned the non-persistence code to use less memory.

#### v3.2.1
* Bumped library versions, including security patches.
* Fixed a bug in the PostgreSQL handler.
* Some forgotten naming from Torrust-Axum to Torrust-Actix.

#### v3.2.0
* Bumped library versions.
* Modified the way scheduling was done through threads, it could lock up and slow down public trackers with heavy activity.
* Tweaking the SQLite3 database usage and database space consumption.
* Full overhaul on how torrents and peers are used in memory. Using crossbeam skipmap for thread safe non-locking memory sharing.
* Some various improvement on coding performance, readability and linting the files.
* Replaced Tokio Axum web framework for Actix, reason: Missing critical things like a timeout on connect, disconnect, read and write, and support was lackluster.
* Renamed the GitHub repository from torrust-axum to torrust-actix.
* Adding user tracking support with an extra key.

#### v3.1.2
* Bumped library versions.
* Added a Code of Conduct file, as some open source projects need this.
* Added a Maintenance toggle function to API and WebGUI.
* Configuration file is not generated when it doesn't exist, or has invalid data, unless forced with a '--create-config' argument.
* Fixed various small bugs.

#### v3.1.1
* Bumped library versions.
* Database for SQLite3, MySQL and PostgreSQL now works properly with all the tables, and will be used if enabled.
* UDP had a problem in IPv4, fixed the code for correctly parsing byte array.
* Cleanup and refactoring of some redundant code.
* Added some small checks where needed to prevent errors.

#### v3.1.0
* Whitelist System: You can enable this to only allow torrent hashes to be used you specify in the database, or add them through the API.
* Blacklist System: You can enable this to disallow torrent hashes to be used you specify in the database, or add them through the API.
* Keys System: You can enable this to only allow tracking when an activated "key" hash (same as an info_hash, 20 bytes or 40 characters hex) is given. Keys with a timeout of zero "0" will be permanent and won't be purged by the cleanup.
* WebGUI: The API has an available web interface, which can be accessed through https://your.api:8080/webgui/ and giving the correct API Key, which you configure in the configuration file.
* Customizable database structure can be given in the configuration file.
* The system is also now available through Docker Hub at https://hub.docker.com/r/power2all/torrust-axum

#### v3.0.1
* Bugfixes
* SQLite3 support added
* MySQL support added
* PostgresSQL support added

#### v3.0.0
Initial version of Torrust-Axum.

### Credits
This Torrust-Tracker was a joint effort by [Nautilus Cyberneering GmbH](https://nautilus-cyberneering.de/), [Dutch Bits](https://dutchbits.nl) and [Power2All](https://power2all.com).
Also thanks to [Naim A.](https://github.com/naim94a/udpt) and [greatest-ape](https://github.com/greatest-ape/aquatic) for some parts in the Torrust-Tracker code.
This project (Torrust-Actix) is built from scratch by [Power2All](https://power2all.com).
