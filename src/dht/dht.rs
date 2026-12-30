//! A BitTorrent DHT bootstrap node ([BEP 5]).
//!
//! New and restarted clients need a first contact in the DHT. This node answers `ping`,
//! `find_node` and `get_peers` with the nodes in its routing table closest to the target, and
//! refuses `announce_peer`: it stores no peers.
//!
//! The table only holds nodes that answered one of this node's own queries, sent with a random
//! transaction id, so a forged source address does not get in. It keeps one node per network
//! (an IPv4 /24 or an IPv6 /64), so one host or one cheap IPv6 block cannot fill it, and gives
//! IPv4 and IPv6 half of `max_nodes` each on a dual-stack socket. A node not heard from for 15
//! minutes is pinged, and dropped after 20. Until the table is full, every few seconds a few
//! known nodes are asked for a random target, and the nodes they name are pinged; when it is
//! nearly empty, `bootstrap_nodes` are asked. Its own queries carry BEP 43's read-only flag, so
//! other nodes do not put it in their tables and route the DHT's lookups through it.
//!
//! Replies are larger than queries, which makes any DHT node a traffic amplifier for forged
//! sources: each network gets `max_queries_per_network` packets a second, only a known node is
//! given the other address family's nodes (BEP 32 `want`), a transaction id is echoed only up
//! to 16 bytes, and nothing that is not a query is ever answered. This node has at most one
//! query of its own waiting per network, and pings at most 16 of the nodes one reply names, so a
//! node cannot point it at the ports of one host.
//!
//! [BEP 5]: https://www.bittorrent.org/beps/bep_0005.html

use crate::common::common::current_time;
use crate::config::structs::dht_server_config::DhtServerConfig;
use crate::stats::enums::stats_event::StatsEvent;
use crate::stats::structs::stats_atomics::StatsAtomics;
use crate::tracker::structs::announce_entry::AnnounceEntry;
use crate::tracker::structs::peer_id::PeerId;
use crate::tracker::structs::response_peer::ResponsePeer;
use bip_bencode::{
    BDecodeOpt,
    BDictAccess,
    BRefAccess,
    BencodeRef
};
use log::{
    debug,
    info
};
use std::collections::hash_map::Entry;
use std::collections::{
    HashMap,
    HashSet
};
use std::net::{
    IpAddr,
    Ipv4Addr,
    Ipv6Addr,
    SocketAddr
};
use std::sync::atomic::{
    AtomicU64,
    Ordering
};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{
    AsyncRead,
    AsyncReadExt,
    AsyncWrite,
    AsyncWriteExt
};

/// A 160-bit DHT node id, also the key space info hashes live in.
pub type NodeId = [u8; 20];

/// Nodes returned per lookup (BEP 5's `K`).
pub const K: usize = 8;
/// A node not heard from for this long is pinged (BEP 5: "questionable" after 15 minutes).
pub const STALE_SECS: u64 = 15 * 60;
/// A node not heard from for this long is dropped.
pub const DEAD_SECS: u64 = 20 * 60;
/// Seconds between pings to the same stale node.
const PING_RETRY_SECS: u64 = 60;
/// Seconds a query of ours waits for its reply.
const PENDING_SECS: u64 = 30;
/// Most queries of ours waiting for a reply at once.
const MAX_PENDING: usize = 4096;
/// Most nodes pinged of those one reply names: `K` of each family.
const MAX_NAMED: usize = 2 * K;
/// `find_node` queries sent per tick to each address family whose table is not full.
const DISCOVERY_QUERIES: usize = 8;
/// Interval of [`Dht::tick`].
pub const TICK: Duration = Duration::from_secs(5);
/// Longest transaction id echoed back. Clients use 2 to 4 bytes.
const MAX_TID: usize = 16;
/// Most `max_nodes` the configuration accepts: every `find_node` reads the table of its family.
pub const MAX_NODES_LIMIT: usize = 20_000;

struct Node {
    ip: IpAddr,
    port: u16,
    id: NodeId,
    seen: u64,
    pinged: u64,
}

impl Node {
    fn addr(&self) -> SocketAddr { SocketAddr::new(self.ip, self.port) }
}

/// The bootstrap node's state. It does no I/O: [`Dht::handle`] and [`Dht::tick`] return the
/// datagrams to send, and [`run`] moves them between the socket and this.
pub struct Dht {
    id: NodeId,
    /// The socket is IPv6 on every address, and reaches IPv4 through mapped addresses.
    dual_stack: bool,
    max_nodes: usize,
    max_queries_per_network: u32,
    /// The routing table, IPv4 then IPv6: [`network`] → its one node.
    nodes: [HashMap<IpAddr, Node>; 2],
    /// Our queries waiting for a reply: transaction id → (address, sent).
    pending: HashMap<u32, (SocketAddr, u64)>,
    /// The networks those queries went to: one at a time each, to addresses not in the table.
    asked: HashSet<IpAddr>,
    /// Packets per network in the current second.
    queries: HashMap<IpAddr, u32>,
    window: u64,
    token_key: ahash::RandomState,
    stats: Arc<StatsAtomics>,
}

/// One datagram to send.
pub type Outgoing = (Vec<u8>, SocketAddr);

/// The network an address counts as, for the table, the rate limit and the hint peer: its /24
/// for IPv4, its /64 for IPv6.
pub fn network(ip: IpAddr) -> IpAddr {
    match ip.to_canonical() {
        IpAddr::V4(ip) => IpAddr::V4(Ipv4Addr::from_bits(ip.to_bits() & !0xFF)),
        IpAddr::V6(ip) => IpAddr::V6(Ipv6Addr::from_bits(ip.to_bits() & (u128::MAX << 64))),
    }
}

/// 0 for IPv4, 1 for IPv6: the index of an address's table.
fn family(ip: IpAddr) -> usize { usize::from(ip.is_ipv6()) }

impl Dht {
    /// A node with id `id`, on an IPv6 dual-stack socket when `dual_stack`, else on IPv4 or on
    /// one IPv6 address.
    pub fn new(id: NodeId, dual_stack: bool, config: &DhtServerConfig, stats: Arc<StatsAtomics>) -> Dht {
        Dht {
            id,
            dual_stack,
            max_nodes: config.max_nodes,
            max_queries_per_network: config.max_queries_per_network,
            nodes: [HashMap::new(), HashMap::new()],
            pending: HashMap::new(),
            asked: HashSet::new(),
            queries: HashMap::new(),
            window: 0,
            token_key: ahash::RandomState::new(),
            stats,
        }
    }

    /// Nodes in the routing table.
    pub(crate) fn len(&self) -> usize { self.nodes[0].len() + self.nodes[1].len() }

    /// Whether the table of address family `family` is full: on a dual-stack socket each family
    /// has half of `max_nodes`.
    fn full(&self, family: usize) -> bool {
        self.nodes[family].len() >= if self.dual_stack { self.max_nodes.div_ceil(2) } else { self.max_nodes }
    }

    /// The table's node for `addr`'s network, when it is at that very address.
    fn node_at(&self, addr: SocketAddr) -> Option<&Node> {
        self.nodes[family(addr.ip())].get(&network(addr.ip())).filter(|node| node.addr() == addr)
    }

    /// Handles one datagram from `from`, received at `now` (Unix seconds).
    pub fn handle(&mut self, data: &[u8], from: SocketAddr, now: u64) -> Vec<Outgoing> {
        let mut out = Vec::new();
        let src = SocketAddr::new(from.ip().to_canonical(), from.port());
        if now != self.window {
            self.queries.clear();
            self.window = now;
        }
        let count = self.queries.entry(network(src.ip())).or_insert(0);
        *count += 1;
        if *count > self.max_queries_per_network {
            self.stats.update_stats(StatsEvent::DhtRateLimited, 1);
            return out;
        }
        let message = BencodeRef::decode(data, BDecodeOpt::default()).ok();
        let Some(dict) = message.as_ref().and_then(|m| m.dict()) else {
            self.stats.update_stats(StatsEvent::DhtBadRequest, 1);
            return out;
        };
        let tid = dict.lookup(b"t").and_then(|t| t.bytes()).filter(|t| (1..=MAX_TID).contains(&t.len()));
        match (tid, dict.lookup(b"y").and_then(|y| y.bytes())) {
            (Some(tid), Some(b"q")) => self.query(dict, tid, src, now, &mut out),
            (Some(tid), Some(b"r")) => self.response(dict, tid, src, now, &mut out),
            // An error answers one of our queries: it waits out its timeout like a lost reply.
            (Some(_), Some(b"e")) => {}
            _ => self.stats.update_stats(StatsEvent::DhtBadRequest, 1),
        }
        out
    }

    fn query(&mut self, dict: &dyn BDictAccess<&[u8], BencodeRef>, tid: &[u8], src: SocketAddr, now: u64, out: &mut Vec<Outgoing>) {
        let args = dict.lookup(b"a").and_then(|a| a.dict());
        let arg = |key: &[u8]| args.and_then(|a| a.lookup(key)).and_then(|v| v.bytes()).and_then(|v| <&NodeId>::try_from(v).ok());
        let Some(id) = arg(b"id") else {
            return self.error(tid, src, 203, "Protocol Error: missing or bad id", out);
        };
        // The other family's nodes only for a node we know: they double a reply, which a forged
        // source address would turn on someone else.
        let (v4, v6) = match args.and_then(|a| a.lookup(b"want")).and_then(|w| w.list()) {
            Some(want) if self.node_at(src).is_some() => (0..want.len()).filter_map(|i| want.get(i).and_then(|w| w.bytes())).fold((false, false), |(v4, v6), w| (v4 || w == b"n4", v6 || w == b"n6")),
            _ => (src.is_ipv4(), src.is_ipv6()),
        };
        let reply = match dict.lookup(b"q").and_then(|q| q.bytes()) {
            Some(b"ping") => self.reply(tid, src, |_| {}),
            Some(b"find_node") => {
                let Some(target) = arg(b"target") else {
                    return self.error(tid, src, 203, "Protocol Error: missing or bad target", out);
                };
                self.reply(tid, src, |b| self.put_nodes(b, target, src, v4, v6, now))
            }
            Some(b"get_peers") => {
                let Some(info_hash) = arg(b"info_hash") else {
                    return self.error(tid, src, 203, "Protocol Error: missing or bad info_hash", out);
                };
                let token = self.token_key.hash_one(src.ip()).to_be_bytes();
                self.reply(tid, src, |b| {
                    self.put_nodes(b, info_hash, src, v4, v6, now);
                    put_bytes(b, b"token");
                    put_bytes(b, &token);
                })
            }
            Some(b"announce_peer") => return self.error(tid, src, 203, "This node is a bootstrap node and stores no peers", out),
            _ => return self.error(tid, src, 204, "Method Unknown", out),
        };
        self.stats.update_stats(StatsEvent::DhtQueriesHandled, 1);
        out.push((reply, src));
        // A client that answers is a node to hand out. Ask it rather than take the query's
        // word: its source address may be forged. A read-only node (BEP 43) answers nothing.
        // A network's node is asked again when it restarted (same address, new port or id), and
        // replaced by another of its network when it went stale.
        let read_only = dict.lookup(b"ro").and_then(|r| r.int()) == Some(1);
        let wanted = match self.nodes[family(src.ip())].get(&network(src.ip())) {
            Some(node) => (node.ip == src.ip() && (node.port != src.port() || node.id != *id)) || now.saturating_sub(node.seen) >= STALE_SECS,
            None => !self.full(family(src.ip())),
        };
        if !read_only && *id != self.id && wanted {
            out.extend(self.ping(src, now));
        }
    }

    fn response(&mut self, dict: &dyn BDictAccess<&[u8], BencodeRef>, tid: &[u8], src: SocketAddr, now: u64, out: &mut Vec<Outgoing>) {
        // Only the reply to a query of ours, from where it was sent: nobody else knows the id.
        let Some(tid) = <[u8; 4]>::try_from(tid).ok().map(u32::from_be_bytes) else { return };
        if self.pending.get(&tid).is_none_or(|(to, _)| *to != src) { return; }
        self.pending.remove(&tid);
        self.asked.remove(&network(src.ip()));
        let reply = dict.lookup(b"r").and_then(|r| r.dict());
        let field = |key: &[u8]| reply.and_then(|r| r.lookup(key)).and_then(|v| v.bytes());
        let Some(id) = field(b"id").and_then(|id| <NodeId>::try_from(id).ok()) else { return };
        self.add(id, src, now);
        let named = field(b"nodes").unwrap_or_default().as_chunks::<26>().0.iter().map(|c| &c[..])
            .chain(field(b"nodes6").unwrap_or_default().as_chunks::<38>().0.iter().map(|c| &c[..]));
        let mut pinged = 0;
        for compact in named {
            if pinged == MAX_NAMED { break; }
            let (ip, port) = compact[20..].split_at(compact.len() - 22);
            let ip = match <[u8; 4]>::try_from(ip) {
                Ok(v4) => IpAddr::from(v4),
                Err(_) => IpAddr::from(<[u8; 16]>::try_from(ip).unwrap()).to_canonical(),
            };
            let addr = SocketAddr::new(ip, u16::from_be_bytes([port[0], port[1]]));
            if compact[..20] != self.id && self.worth_asking(addr, src) && !self.full(family(ip))
                && let Some(ping) = self.ping(addr, now) {
                out.push(ping);
                pinged += 1;
            }
        }
    }

    /// Pings stale nodes, drops dead ones and expired queries, and while a table is not full,
    /// asks a few random known nodes for a random target. Call every [`TICK`].
    pub fn tick(&mut self, now: u64) -> Vec<Outgoing> {
        self.pending.retain(|_, (_, sent)| now.saturating_sub(*sent) < PENDING_SECS);
        self.asked = self.pending.values().map(|(to, _)| network(to.ip())).collect();
        for table in &mut self.nodes {
            table.retain(|_, node| now.saturating_sub(node.seen) < DEAD_SECS);
        }
        let stale: Vec<SocketAddr> = self.nodes.iter().flat_map(HashMap::values)
            .filter(|node| now.saturating_sub(node.seen) >= STALE_SECS && now.saturating_sub(node.pinged) >= PING_RETRY_SECS)
            .map(Node::addr)
            .collect();
        let mut out: Vec<Outgoing> = stale.into_iter().filter_map(|addr| self.ping(addr, now)).collect();
        for family in 0..2 {
            let len = self.nodes[family].len();
            if len == 0 || self.full(family) { continue; }
            for _ in 0..DISCOVERY_QUERIES {
                let index = rand::RngExt::random_range(&mut rand::rng(), 0..len);
                let addr = self.nodes[family].values().nth(index).unwrap().addr();
                out.extend(self.find_node(addr, now));
            }
        }
        self.stats.set_stats(StatsEvent::DhtNodes, self.len() as i64);
        out
    }

    /// A `find_node` for a random target to `to`, unless too many queries are waiting, one to
    /// its network is, or the socket cannot reach its address family.
    pub fn find_node(&mut self, to: SocketAddr, now: u64) -> Option<Outgoing> {
        let target: NodeId = rand::random();
        self.send_query(to, now, b"find_node", Some(&target))
    }

    fn ping(&mut self, to: SocketAddr, now: u64) -> Option<Outgoing> {
        let ping = self.send_query(to, now, b"ping", None)?;
        // Only a ping to the node itself counts: one to another port of its address, which a
        // forged query asks for, must not hold off the pings that keep the node.
        let to = ping.1;
        if let Some(node) = self.nodes[family(to.ip())].get_mut(&network(to.ip())).filter(|node| node.addr() == to) {
            node.pinged = now;
        }
        Some(ping)
    }

    fn send_query(&mut self, to: SocketAddr, now: u64, method: &[u8], target: Option<&NodeId>) -> Option<Outgoing> {
        let to = SocketAddr::new(to.ip().to_canonical(), to.port());
        if self.pending.len() >= MAX_PENDING || !self.reachable(to) { return None; }
        // One query at a time to a network not in the table, so a node cannot point this one at
        // the ports of a host. The table's own nodes are always asked: a forged query naming
        // another port of a node's address must not hold off the pings that keep it.
        if self.node_at(to).is_none() && !self.asked.insert(network(to.ip())) { return None; }
        // Random, so a reply cannot be forged by guessing the next id.
        let tid = loop {
            let tid: u32 = rand::random();
            if !self.pending.contains_key(&tid) { break tid; }
        };
        self.pending.insert(tid, (to, now));
        let mut b = Vec::with_capacity(128);
        b.extend_from_slice(b"d1:ad2:id");
        put_bytes(&mut b, &self.id);
        if let Some(target) = target {
            put_bytes(&mut b, b"target");
            put_bytes(&mut b, target);
            if self.dual_stack { b.extend_from_slice(b"4:wantl2:n42:n6e"); }
        }
        b.extend_from_slice(b"e1:q");
        put_bytes(&mut b, method);
        b.extend_from_slice(b"2:roi1e1:t");
        put_bytes(&mut b, &tid.to_be_bytes());
        b.extend_from_slice(b"1:y1:qe");
        Some((b, to))
    }

    /// Puts the node that answered in the table: in place of its network's node when that is at
    /// the same address (it restarted) or has gone stale, else only into a free slot.
    fn add(&mut self, id: NodeId, addr: SocketAddr, now: u64) {
        if id == self.id { return; }
        let full = self.full(family(addr.ip()));
        let node = Node { ip: addr.ip(), port: addr.port(), id, seen: now, pinged: 0 };
        match self.nodes[family(addr.ip())].entry(network(addr.ip())) {
            Entry::Occupied(mut held) => {
                if held.get().ip == addr.ip() || now.saturating_sub(held.get().seen) >= STALE_SECS {
                    held.insert(node);
                }
            }
            Entry::Vacant(free) => {
                if !full { free.insert(node); }
            }
        }
    }

    /// Whether to ping `addr`, named by the node at `from`: of a network not in the table, a
    /// plausible unicast address the socket can reach, and not on a private network unless
    /// `from` is too, so a node on the internet cannot point this one at the hosts around it.
    fn worth_asking(&self, addr: SocketAddr, from: SocketAddr) -> bool {
        let ip = addr.ip();
        addr.port() != 0 && !ip.is_unspecified() && !ip.is_multicast() && ip != IpAddr::V4(Ipv4Addr::BROADCAST)
            && (!is_non_public(ip) || is_non_public(from.ip()))
            && self.reachable(addr) && !self.nodes[family(ip)].contains_key(&network(ip))
    }

    fn reachable(&self, addr: SocketAddr) -> bool {
        self.dual_stack || addr.is_ipv4()
    }

    /// `addr` as the socket sends to it: IPv4 goes to an IPv6 socket IPv4-mapped.
    pub fn wire(&self, addr: SocketAddr) -> SocketAddr {
        match addr {
            SocketAddr::V4(v4) if self.dual_stack => SocketAddr::new(IpAddr::V6(v4.ip().to_ipv6_mapped()), v4.port()),
            _ => addr,
        }
    }

    /// Writes `nodes` and `nodes6`: the `K` nodes of each family wanted closest to `target`, of
    /// those heard from in the last 15 minutes, leaving out the one asking.
    fn put_nodes(&self, b: &mut Vec<u8>, target: &NodeId, asking: SocketAddr, v4: bool, v6: bool, now: u64) {
        for (wanted, family, key) in [(v4, 0, &b"nodes"[..]), (v6, 1, &b"nodes6"[..])] {
            if !wanted { continue; }
            let mut best: Vec<(NodeId, SocketAddr, NodeId)> = Vec::with_capacity(K + 1);
            for node in self.nodes[family].values() {
                if node.addr() == asking || now.saturating_sub(node.seen) >= STALE_SECS { continue; }
                let distance: NodeId = std::array::from_fn(|i| node.id[i] ^ target[i]);
                if best.len() == K && distance >= best[K - 1].0 { continue; }
                let at = best.partition_point(|(d, _, _)| *d < distance);
                best.insert(at, (distance, node.addr(), node.id));
                best.truncate(K);
            }
            let mut compact = Vec::with_capacity(best.len() * 38);
            for (_, addr, id) in best {
                compact.extend_from_slice(&id);
                put_addr(&mut compact, addr);
            }
            put_bytes(b, key);
            put_bytes(b, &compact);
        }
    }

    /// A response: `ip` (the asker's address, BEP 42), then `r` with our id and what `body` adds.
    fn reply(&self, tid: &[u8], to: SocketAddr, body: impl FnOnce(&mut Vec<u8>)) -> Vec<u8> {
        let mut b = Vec::with_capacity(512);
        b.extend_from_slice(b"d2:ip");
        let mut ip = Vec::with_capacity(18);
        put_addr(&mut ip, to);
        put_bytes(&mut b, &ip);
        b.extend_from_slice(b"1:rd2:id");
        put_bytes(&mut b, &self.id);
        body(&mut b);
        b.extend_from_slice(b"e1:t");
        put_bytes(&mut b, tid);
        b.extend_from_slice(b"1:y1:re");
        b
    }

    fn error(&self, tid: &[u8], to: SocketAddr, code: u16, message: &str, out: &mut Vec<Outgoing>) {
        self.stats.update_stats(StatsEvent::DhtBadRequest, 1);
        let mut b = format!("d1:eli{code}e").into_bytes();
        put_bytes(&mut b, message.as_bytes());
        b.extend_from_slice(b"e1:t");
        put_bytes(&mut b, tid);
        b.extend_from_slice(b"1:y1:ee");
        out.push((b, to));
    }
}

/// A bencoded byte string.
fn put_bytes(b: &mut Vec<u8>, bytes: &[u8]) {
    b.extend_from_slice(bytes.len().to_string().as_bytes());
    b.push(b':');
    b.extend_from_slice(bytes);
}

/// The compact form of an address: 4 or 16 address bytes, then the port.
fn put_addr(b: &mut Vec<u8>, addr: SocketAddr) {
    match addr.ip() {
        IpAddr::V4(ip) => b.extend_from_slice(&ip.octets()),
        IpAddr::V6(ip) => b.extend_from_slice(&ip.octets()),
    }
    b.extend_from_slice(&addr.port().to_be_bytes());
}

/// Whether `ip` is not a public internet address: unspecified, loopback, private, link-local,
/// carrier-grade NAT (100.64.0.0/10), IETF or benchmarking ranges, reserved or broadcast, or an
/// IPv6 address that only wraps an IPv4 one (compatible, NAT64, 6to4) or is site-local.
pub fn is_non_public(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(ip) => {
            let [a, b, c, _] = ip.octets();
            ip.is_loopback() || ip.is_private() || ip.is_link_local() || a == 0 || a >= 240
                || (a == 100 && (64..128).contains(&b)) || (a == 198 && (b == 18 || b == 19)) || (a == 192 && b == 0 && c == 0)
        }
        IpAddr::V6(ip) => {
            let [first, second, ..] = ip.segments();
            ip.is_unspecified() || ip.is_loopback() || ip.is_unique_local() || ip.is_unicast_link_local()
                || first & 0xFFC0 == 0xFEC0 || first == 0x2002 || (first == 0x64 && second == 0xFF9B) || ip.to_ipv4().is_some()
        }
    }
}

/// The peer id of the hint peer: compact replies carry no id, dictionary ones do.
pub const HINT_PEER_ID: PeerId = PeerId(*b"-TA0000-DHTBOOTSTRAP");

/// Announce replies counted for `peer_hint_one_in`.
static HINT_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Adds each node's `peer_hint_address` to 1 in `peer_hint_one_in` announce replies, as the first
/// peer of its address family, so it survives `numwant`: among the seeds for a leecher, among the
/// peers for a seed, which is given no seeds. The swarm counts are left alone.
pub fn add_peer_hint(nodes: &[DhtServerConfig], entry: &mut AnnounceEntry, seed: bool) {
    if nodes.iter().all(|node| node.peer_hint_address.is_empty()) { return; }
    let count = HINT_COUNTER.fetch_add(1, Ordering::Relaxed);
    for node in nodes {
        if node.peer_hint_address.is_empty() || !count.is_multiple_of(u64::from(node.peer_hint_one_in.max(1))) { continue; }
        // Validated at startup.
        let Ok(peer_addr) = node.peer_hint_address.parse::<SocketAddr>() else { continue };
        let list = match (peer_addr.is_ipv4(), seed) {
            (true, false) => &mut entry.seeds,
            (true, true) => &mut entry.peers,
            (false, false) => &mut entry.seeds_ipv6,
            (false, true) => &mut entry.peers_ipv6,
        };
        list.insert(0, ResponsePeer { peer_id: HINT_PEER_ID, peer_addr });
    }
}

/// Answers one connection to the hint peer: reads the client's BitTorrent handshake, answers it
/// with the DHT bit set, sends a `PORT` message naming `dht_port` (BEP 5) and closes. A DHT
/// client then pings this node and adds it to its routing table. Anything else is closed unread:
/// an encrypted (MSE) handshake makes the client retry in plain text.
///
/// # Errors
///
/// Returns the I/O error of the connection.
pub async fn answer_peer_hint(mut stream: impl AsyncRead + AsyncWrite + Unpin, dht_port: u16) -> std::io::Result<()> {
    const PROTOCOL: &[u8; 20] = b"\x13BitTorrent protocol";
    let mut handshake = [0u8; 68];
    stream.read_exact(&mut handshake).await?;
    if handshake[..20] != PROTOCOL[..] { return Ok(()); }
    let mut reply = Vec::with_capacity(75);
    reply.extend_from_slice(PROTOCOL);
    reply.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 0x01]); // reserved: DHT
    reply.extend_from_slice(&handshake[28..48]); // the info hash it asked for
    reply.extend_from_slice(&HINT_PEER_ID.0);
    reply.extend_from_slice(&[0, 0, 0, 3, 9]); // PORT: length 3, id 9
    reply.extend_from_slice(&dht_port.to_be_bytes());
    stream.write_all(&reply).await?;
    stream.shutdown().await
}

/// Serves the hint peer on `listener` until the task is dropped: at most 1024 connections at
/// once, 8 from one network, 3 seconds each (the client sends its 68-byte handshake at once).
///
/// # Errors
///
/// Returns the error when the listener cannot be registered with the runtime.
pub async fn run_peer_hint(listener: std::net::TcpListener, dht_port: u16) -> std::io::Result<()> {
    const PER_NETWORK: u8 = 8;
    let listener = tokio::net::TcpListener::from_std(listener)?;
    let slots = Arc::new(tokio::sync::Semaphore::new(1024));
    let open: Arc<parking_lot::Mutex<HashMap<IpAddr, u8>>> = Arc::default();
    loop {
        let Ok(slot) = slots.clone().acquire_owned().await else { return Ok(()) };
        match listener.accept().await {
            Ok((stream, from)) => {
                let from = network(from.ip());
                {
                    let mut open = open.lock();
                    let count = open.entry(from).or_insert(0);
                    // Closed unanswered: the client tries again later.
                    if *count >= PER_NETWORK { continue; }
                    *count += 1;
                }
                let open = open.clone();
                tokio::spawn(async move {
                    let _ = tokio::time::timeout(Duration::from_secs(3), answer_peer_hint(stream, dht_port)).await;
                    let mut open = open.lock();
                    if let Entry::Occupied(mut count) = open.entry(from) {
                        *count.get_mut() -= 1;
                        if *count.get() == 0 { count.remove(); }
                    }
                    drop(slot);
                });
            }
            // Out of file descriptors and the like: wait rather than spin.
            Err(e) => {
                debug!("[DHT] hint peer accept failed: {e}");
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }
    }
}

/// A non-blocking socket of `kind` bound to `address`; an IPv6 one also serves IPv4.
fn bind_socket(address: &str, kind: socket2::Type) -> std::io::Result<socket2::Socket> {
    let address: SocketAddr = address.parse().map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidInput, e))?;
    let socket = socket2::Socket::new(socket2::Domain::for_address(address), kind, None)?;
    if address.is_ipv6() { socket.set_only_v6(false)?; }
    // For a quick restart of a listener. Not on Windows, where it lets a second socket take a
    // port that is in use.
    #[cfg(not(windows))]
    if kind == socket2::Type::STREAM { socket.set_reuse_address(true)?; }
    socket.set_nonblocking(true)?;
    socket.bind(&address.into())?;
    Ok(socket)
}

/// Binds the hint peer's TCP listener; an IPv6 address also serves IPv4.
///
/// # Errors
///
/// Returns the error when the address does not parse or cannot be bound.
pub fn bind_tcp(address: &str) -> std::io::Result<std::net::TcpListener> {
    let socket = bind_socket(address, socket2::Type::STREAM)?;
    socket.listen(1024)?;
    Ok(socket.into())
}

/// Binds the node's UDP socket; an IPv6 address also serves IPv4.
///
/// # Errors
///
/// Returns the error when the address does not parse or cannot be bound.
pub fn bind(address: &str) -> std::io::Result<std::net::UdpSocket> {
    Ok(bind_socket(address, socket2::Type::DGRAM)?.into())
}

/// Runs the bootstrap node on `socket` until the task is dropped.
///
/// # Errors
///
/// Returns the error when the socket cannot be registered with the runtime.
pub async fn run(socket: std::net::UdpSocket, config: DhtServerConfig, stats: Arc<StatsAtomics>) -> std::io::Result<()> {
    let socket = tokio::net::UdpSocket::from_std(socket)?;
    let local = socket.local_addr()?;
    // Only `[::]` reaches IPv4 too; one IPv6 address does not.
    let dual_stack = matches!(local.ip(), IpAddr::V6(ip) if ip.is_unspecified());
    let mut dht = Dht::new(rand::random(), dual_stack, &config, stats);
    info!("[DHT] Bootstrap node {} listening on {local}", hex::encode(dht.id));
    let mut buffer = [0u8; 1500];
    let mut tick = tokio::time::interval(TICK);
    // `bootstrap_nodes` are resolved apart, so slow DNS does not hold up the node.
    let (resolved_tx, mut resolved) = tokio::sync::mpsc::channel::<Vec<SocketAddr>>(1);
    let mut resolving = false;
    loop {
        let out = tokio::select! {
            received = socket.recv_from(&mut buffer) => match received {
                Ok((size, from)) => dht.handle(&buffer[..size], from, current_time()),
                // Windows reports an earlier send's ICMP "port unreachable" here.
                Err(e) => { debug!("[DHT] receive failed: {e}"); continue; }
            },
            Some(addresses) = resolved.recv() => {
                resolving = false;
                let now = current_time();
                addresses.into_iter().filter_map(|address| dht.find_node(address, now)).collect()
            }
            _ = tick.tick() => {
                if dht.len() < K && !resolving {
                    resolving = true;
                    let hosts = config.bootstrap_nodes.clone();
                    let resolved_tx = resolved_tx.clone();
                    tokio::spawn(async move {
                        let mut addresses = Vec::new();
                        for host in hosts {
                            match tokio::net::lookup_host(host.as_str()).await {
                                Ok(found) => addresses.extend(found),
                                Err(e) => debug!("[DHT] cannot resolve {host}: {e}"),
                            }
                        }
                        let _ = resolved_tx.send(addresses).await;
                    });
                }
                dht.tick(current_time())
            }
        };
        for (data, to) in out {
            if let Err(e) = socket.send_to(&data, dht.wire(to)).await {
                debug!("[DHT] send to {to} failed: {e}");
            }
        }
    }
}
