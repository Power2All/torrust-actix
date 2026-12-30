use crate::config::structs::dht_server_config::DhtServerConfig;
use crate::dht::dht::{
    add_peer_hint,
    answer_peer_hint,
    bind,
    bind_tcp,
    is_non_public,
    run,
    run_peer_hint,
    Dht,
    HINT_PEER_ID,
    NodeId,
    Outgoing,
    DEAD_SECS,
    K,
    STALE_SECS
};
use crate::stats::enums::stats_event::StatsEvent;
use crate::stats::structs::stats_atomics::StatsAtomics;
use crate::tracker::structs::announce_entry::AnnounceEntry;
use crate::tracker::structs::peer_id::PeerId;
use crate::tracker::structs::response_peer::ResponsePeer;
use bip_bencode::{
    BDecodeOpt,
    BRefAccess,
    BencodeRef
};
use std::net::{
    IpAddr,
    SocketAddr
};
use std::sync::Arc;
use std::time::Duration;

const OUR_ID: NodeId = [0xAA; 20];
const T0: u64 = 1_000_000;

fn config(max_nodes: usize) -> DhtServerConfig {
    DhtServerConfig { enabled: true, max_nodes, max_queries_per_network: 20, ..DhtServerConfig::default() }
}

fn new_dht(max_nodes: usize, dual_stack: bool) -> (Dht, Arc<StatsAtomics>) {
    let stats = Arc::new(StatsAtomics::default());
    (Dht::new(OUR_ID, dual_stack, &config(max_nodes), stats.clone()), stats)
}

fn addr(s: &str) -> SocketAddr { s.parse().unwrap() }

/// A bencoded byte string.
fn bs(bytes: &[u8]) -> Vec<u8> { [format!("{}:", bytes.len()).as_bytes(), bytes].concat() }

/// A query `method` with transaction id `aa`, from node `id`, with extra `a` entries (already
/// bencoded, in key order after `id`) and extra top-level entries (in key order after `q`).
fn query(method: &str, id: &NodeId, args: &[u8], top: &[u8]) -> Vec<u8> {
    [&b"d1:ad2:id"[..], &bs(id), args, b"e1:q", &bs(method.as_bytes()), top, b"1:t2:aa1:y1:qe"].concat()
}

/// A response to transaction `tid`, from node `id`, with extra `r` entries after `id`.
fn response(tid: &[u8], id: &NodeId, extra: &[u8]) -> Vec<u8> {
    [&b"d1:rd2:id"[..], &bs(id), extra, b"e1:t", &bs(tid), b"1:y1:re"].concat()
}

/// Field `key` of the top-level dict, or of its `sub` dict.
fn field(packet: &[u8], sub: Option<&[u8]>, key: &[u8]) -> Option<Vec<u8>> {
    let message = BencodeRef::decode(packet, BDecodeOpt::default()).expect("valid bencode");
    let dict = message.dict()?;
    let dict = match sub { Some(sub) => dict.lookup(sub)?.dict()?, None => dict };
    let value = dict.lookup(key)?;
    value.bytes().map(<[u8]>::to_vec).or_else(|| value.int().map(|i| i.to_string().into_bytes()))
}

fn sent_to(out: &[Outgoing], to: SocketAddr) -> Vec<&[u8]> {
    out.iter().filter(|(_, a)| *a == to).map(|(d, _)| d.as_slice()).collect()
}

fn find(out: &[Outgoing], to: SocketAddr, y: &[u8], q: Option<&[u8]>) -> Option<Vec<u8>> {
    sent_to(out, to).into_iter()
        .find(|p| field(p, None, b"y").as_deref() == Some(y) && (q.is_none() || field(p, None, b"q").as_deref() == q))
        .map(<[u8]>::to_vec)
}

/// Puts node `id` at `at` in the table the way the internet does: it queries us, we ping it,
/// it answers.
fn join(dht: &mut Dht, id: NodeId, at: SocketAddr, now: u64) {
    let out = dht.handle(&query("ping", &id, b"", b""), at, now);
    let ping = find(&out, at, b"q", Some(b"ping")).expect("an unknown node is pinged");
    let tid = field(&ping, None, b"t").unwrap();
    dht.handle(&response(&tid, &id, b""), at, now);
}

/// The (id, address) pairs of a compact `nodes` or `nodes6` value.
fn compact_nodes(bytes: &[u8], v6: bool) -> Vec<(NodeId, SocketAddr)> {
    bytes.chunks_exact(if v6 { 38 } else { 26 }).map(|c| {
        let ip = if v6 { IpAddr::from(<[u8; 16]>::try_from(&c[20..36]).unwrap()) } else { IpAddr::from(<[u8; 4]>::try_from(&c[20..24]).unwrap()) };
        (c[..20].try_into().unwrap(), SocketAddr::new(ip, u16::from_be_bytes([c[c.len() - 2], c[c.len() - 1]])))
    }).collect()
}

#[test]
fn test_ping_is_answered_and_the_unknown_sender_is_verified() {
    let (mut dht, stats) = new_dht(100, false);
    let client = addr("203.0.113.5:4000");
    let out = dht.handle(&query("ping", &[1; 20], b"", b""), client, T0);
    let reply = find(&out, client, b"r", None).expect("ping answered");
    assert_eq!(field(&reply, Some(b"r"), b"id").unwrap(), OUR_ID);
    assert_eq!(field(&reply, None, b"t").unwrap(), b"aa");
    assert_eq!(field(&reply, None, b"ip").unwrap(), [203, 0, 113, 5, 0x0F, 0xA0], "BEP 42 ip field: the asker's address");
    let ping = find(&out, client, b"q", Some(b"ping")).expect("the sender is pinged before it is trusted");
    assert_eq!(field(&ping, Some(b"a"), b"id").unwrap(), OUR_ID);
    assert_eq!(field(&ping, None, b"ro").unwrap(), b"1", "our queries are read-only (BEP 43)");
    assert_eq!(dht.len(), 0, "a query alone does not put its sender in the table");
    assert_eq!(stats.get(StatsEvent::DhtQueriesHandled), 1);

    let tid = field(&ping, None, b"t").unwrap();
    // The reply must come from where the ping went: anyone else is guessing.
    dht.handle(&response(&tid, &[1; 20], b""), addr("203.0.113.6:4000"), T0);
    assert_eq!(dht.len(), 0, "a reply from another address is ignored");
    dht.handle(&response(&tid, &[1; 20], b""), client, T0);
    assert_eq!(dht.len(), 1, "the node that answered is in the table");
    dht.handle(&response(&tid, &[1; 20], b""), client, T0);
    assert_eq!(dht.len(), 1, "a transaction id is used once");
    // A read-only node (BEP 43) is never pinged: it answers nothing.
    let out = dht.handle(&query("ping", &[2; 20], b"", b"2:roi1e"), addr("203.0.113.7:4000"), T0);
    assert!(find(&out, addr("203.0.113.7:4000"), b"q", None).is_none());
}

#[test]
fn test_find_node_returns_the_closest_nodes() {
    let (mut dht, _) = new_dht(1000, false);
    let mut nodes = Vec::new();
    for i in 0..60u8 {
        // Distinct ids: the first byte runs through 60 different values.
        let id: NodeId = std::array::from_fn(|j| if j == 0 { i.wrapping_mul(97) } else { i.wrapping_mul(31) ^ (j as u8).wrapping_mul(53) });
        let at = SocketAddr::new(IpAddr::from([198, 51, i, 7]), 6881);
        join(&mut dht, id, at, T0);
        nodes.push((id, at));
    }
    assert_eq!(dht.len(), 60);
    let target: NodeId = [0x5C; 20];
    let asker = nodes[3].1;
    let out = dht.handle(&query("find_node", &[9; 20], &[&bs(b"target")[..], &bs(&target)].concat(), b""), asker, T0);
    let reply = find(&out, asker, b"r", None).unwrap();
    let got = compact_nodes(&field(&reply, Some(b"r"), b"nodes").unwrap(), false);
    let distance = |id: &NodeId| -> NodeId { std::array::from_fn(|i| id[i] ^ target[i]) };
    let mut expected: Vec<(NodeId, SocketAddr)> = nodes.iter().copied().filter(|(_, at)| *at != asker).collect();
    expected.sort_by_key(|(id, _)| distance(id));
    expected.truncate(K);
    assert_eq!(got, expected, "the K closest by XOR distance, nearest first, without the asker");
    assert!(field(&reply, Some(b"r"), b"nodes6").is_none(), "an IPv4 asker gets IPv4 nodes only");
}

#[test]
fn test_get_peers_gives_nodes_and_a_token_and_announces_are_refused() {
    let (mut dht, stats) = new_dht(100, false);
    join(&mut dht, [7; 20], addr("198.51.100.7:6881"), T0);
    let client = addr("203.0.113.5:4000");
    let out = dht.handle(&query("get_peers", &[1; 20], &[&bs(b"info_hash")[..], &bs(&[3; 20])].concat(), b""), client, T0);
    let reply = find(&out, client, b"r", None).unwrap();
    assert_eq!(compact_nodes(&field(&reply, Some(b"r"), b"nodes").unwrap(), false), vec![([7; 20], addr("198.51.100.7:6881"))]);
    assert_eq!(field(&reply, Some(b"r"), b"token").unwrap().len(), 8);
    assert!(field(&reply, Some(b"r"), b"values").is_none(), "a bootstrap node has no peers to give");

    let announce = query("announce_peer", &[1; 20], &[&bs(b"info_hash")[..], &bs(&[3; 20]), b"4:porti6881e5:token8:abcdefgh"].concat(), b"");
    let out = dht.handle(&announce, client, T0);
    let error = find(&out, client, b"e", None).expect("announce_peer gets an error");
    assert!(String::from_utf8_lossy(&error).contains("i203e"));
    let out = dht.handle(&query("vote", &[1; 20], b"", b""), client, T0);
    assert!(String::from_utf8_lossy(&find(&out, client, b"e", None).unwrap()).contains("i204e"), "unknown method: 204");
    let out = dht.handle(&query("find_node", &[1; 20], b"", b""), client, T0);
    assert!(String::from_utf8_lossy(&find(&out, client, b"e", None).unwrap()).contains("i203e"), "find_node without a target: 203");
    assert_eq!(stats.get(StatsEvent::DhtBadRequest), 3);
}

#[test]
fn test_only_queries_are_answered() {
    let (mut dht, stats) = new_dht(100, false);
    let peer = addr("203.0.113.5:4000");
    // Not bencode, not a dict, no transaction id, an over-long one, an unknown type, and an
    // error or a reply nobody asked for: none is answered, so two nodes cannot loop.
    for packet in [
        &b"\x00\x00\x04\x17\x27\x10\x19\x80"[..], b"i42e", b"d1:y1:qe",
        b"d1:ad2:id20:aaaaaaaaaaaaaaaaaaaae1:q4:ping1:t17:aaaaaaaaaaaaaaaaa1:y1:qe",
        b"d1:t2:aa1:y1:xe", b"d1:eli201e5:Errore1:t2:aa1:y1:ee", &response(b"aaaa", &[1; 20], b""),
    ] {
        assert!(dht.handle(packet, peer, T0).is_empty(), "{}", String::from_utf8_lossy(packet));
    }
    assert_eq!(stats.get(StatsEvent::DhtBadRequest), 5);
    assert_eq!(dht.len(), 0);
}

#[test]
fn test_ipv6_and_want() {
    let (mut dht, _) = new_dht(100, true);
    join(&mut dht, [4; 20], addr("198.51.100.4:6881"), T0);
    join(&mut dht, [6; 20], addr("[2001:db8::6]:6881"), T0);
    // An IPv4 client on the dual-stack socket arrives IPv4-mapped, and is answered there.
    let mapped = addr("[::ffff:203.0.113.5]:4000");
    let out = dht.handle(&query("find_node", &[1; 20], &[&bs(b"target")[..], &bs(&[0; 20])].concat(), b""), mapped, T0);
    let reply = find(&out, addr("203.0.113.5:4000"), b"r", None).expect("answered, as the IPv4 address it is");
    assert_eq!(compact_nodes(&field(&reply, Some(b"r"), b"nodes").unwrap(), false), vec![([4; 20], addr("198.51.100.4:6881"))]);
    assert!(field(&reply, Some(b"r"), b"nodes6").is_none());
    assert_eq!(dht.wire(addr("198.51.100.4:6881")), addr("[::ffff:198.51.100.4]:6881"));

    let v6 = addr("[2001:db8:9::9]:4000");
    let want_both = [&bs(b"target")[..], &bs(&[0; 20]), b"4:wantl2:n42:n6e"].concat();
    let reply = find(&dht.handle(&query("find_node", &[1; 20], &want_both, b"2:roi1e"), v6, T0), v6, b"r", None).unwrap();
    assert_eq!(compact_nodes(&field(&reply, Some(b"r"), b"nodes6").unwrap(), true), vec![([6; 20], addr("[2001:db8::6]:6881"))]);
    assert!(field(&reply, Some(b"r"), b"nodes").is_none(), "an unknown asker, maybe a forged one, gets its own family only");
    join(&mut dht, [9; 20], v6, T0);
    let reply = find(&dht.handle(&query("find_node", &[9; 20], &want_both, b""), v6, T0), v6, b"r", None).unwrap();
    assert_eq!(compact_nodes(&field(&reply, Some(b"r"), b"nodes").unwrap(), false).len(), 1, "a known node gets want n4 too");

    // An IPv4-only socket neither pings nor hands out IPv6 nodes.
    let (mut v4_only, _) = new_dht(100, false);
    let out = v4_only.handle(&query("ping", &[1; 20], b"", b""), v6, T0);
    assert!(find(&out, v6, b"r", None).is_some());
    assert!(find(&out, v6, b"q", None).is_none());
}

#[test]
fn test_rate_limit_per_network_and_second() {
    let (mut dht, stats) = new_dht(100, false);
    let client = addr("203.0.113.5:4000");
    let ping = query("ping", &[1; 20], b"", b"2:roi1e");
    for _ in 0..20 {
        assert_eq!(dht.handle(&ping, client, T0).len(), 1);
    }
    assert!(dht.handle(&ping, addr("203.0.113.77:4001"), T0).is_empty(), "the 21st packet of the second from that /24");
    assert_eq!(dht.handle(&ping, addr("203.0.114.6:4000"), T0).len(), 1, "another network has its own allowance");
    let (mut dht, _) = new_dht(100, true);
    for i in 0..20u16 {
        assert_eq!(dht.handle(&ping, SocketAddr::new(IpAddr::from([0x2001, 0xdb8, 0, 1, 0, 0, 0, i]), 4000), T0).len(), 1);
    }
    assert!(dht.handle(&ping, addr("[2001:db8:0:1:ffff::1]:4000"), T0).is_empty(), "an IPv6 /64 is one network");
    assert_eq!(dht.handle(&ping, client, T0 + 1).len(), 1, "a new second, a new allowance");
    assert_eq!(stats.get(StatsEvent::DhtRateLimited), 1);
}

#[test]
fn test_named_nodes_are_pinged_unless_they_point_inwards() {
    let (mut dht, _) = new_dht(100, false);
    let router = addr("198.51.100.1:6881");
    let (find_node, to) = dht.find_node(router, T0).unwrap();
    assert_eq!(to, router);
    assert_eq!(field(&find_node, None, b"q").unwrap(), b"find_node");
    assert_eq!(field(&find_node, Some(b"a"), b"target").unwrap().len(), 20);
    let tid = field(&find_node, None, b"t").unwrap();
    let mut named = Vec::new();
    for (i, ip) in ["198.51.20.1", "127.0.0.1", "10.1.2.3", "192.168.1.1", "169.254.1.1", "198.51.21.1", "0.0.0.0", "224.0.0.1", "100.100.100.200", "198.18.0.1", "240.0.0.1", "255.255.255.255"].iter().enumerate() {
        named.extend_from_slice(&[i as u8 + 1; 20]);
        named.extend_from_slice(&ip.parse::<std::net::Ipv4Addr>().unwrap().octets());
        named.extend_from_slice(&6881u16.to_be_bytes());
    }
    named.extend_from_slice(&OUR_ID);
    named.extend_from_slice(&[198, 51, 100, 99, 0x1A, 0xE1]);
    let out = dht.handle(&response(&tid, &[0xBB; 20], &[&bs(b"nodes")[..], &bs(&named)].concat()), router, T0);
    let pinged: Vec<SocketAddr> = out.iter().filter(|(p, _)| field(p, None, b"q").as_deref() == Some(b"ping")).map(|(_, a)| *a).collect();
    assert_eq!(pinged, vec![addr("198.51.20.1:6881"), addr("198.51.21.1:6881")],
        "a public node may not point us at non-public, unspecified, multicast or broadcast addresses, or at ourselves");
    assert_eq!(dht.len(), 1, "the router answered, so it is a node too");

    // On a private network, its neighbours are fair game.
    let (mut lan, _) = new_dht(100, false);
    let neighbour = addr("192.168.1.10:6881");
    let tid = field(&lan.find_node(neighbour, T0).unwrap().0, None, b"t").unwrap();
    let mut named = [7; 20].to_vec();
    named.extend_from_slice(&[192, 168, 2, 11, 0x1A, 0xE1]);
    let out = lan.handle(&response(&tid, &[0xBB; 20], &[&bs(b"nodes")[..], &bs(&named)].concat()), neighbour, T0);
    assert!(find(&out, addr("192.168.2.11:6881"), b"q", Some(b"ping")).is_some());
}

#[test]
fn test_stale_nodes_are_pinged_dead_ones_dropped_and_the_table_capped() {
    let (mut dht, stats) = new_dht(3, false);
    for i in 1..=3u8 {
        join(&mut dht, [i; 20], SocketAddr::new(IpAddr::from([198, 51, i, 1]), 6881), T0);
    }
    assert_eq!(dht.len(), 3);
    let out = dht.handle(&query("ping", &[9; 20], b"", b""), addr("198.51.9.1:6881"), T0);
    assert!(find(&out, addr("198.51.9.1:6881"), b"q", None).is_none(), "a full table (max_nodes) pings no newcomers");
    // Same IP, new port and id: the node restarted. One entry per network.
    join(&mut dht, [0x11; 20], addr("198.51.1.1:7000"), T0 + 60);
    assert_eq!(dht.len(), 3);

    assert!(dht.tick(T0 + 60).is_empty(), "a full table sends no discovery queries, and fresh nodes need no ping");
    assert_eq!(stats.get(StatsEvent::DhtNodes), 3);

    let out = dht.tick(T0 + STALE_SECS);
    let pinged: Vec<SocketAddr> = out.iter().map(|(_, a)| *a).collect();
    assert_eq!(pinged.len(), 2, "the two nodes silent for 15 minutes are pinged");
    assert!(!pinged.contains(&addr("198.51.1.1:7000")), "the one heard from later is not");
    assert!(dht.tick(T0 + STALE_SECS + 20).is_empty(), "and not pinged again for a minute");
    // A stale node is no longer handed out.
    let asker = addr("203.0.113.5:4000");
    let ro = b"2:roi1e";
    let reply = find(&dht.handle(&query("find_node", &[1; 20], &[&bs(b"target")[..], &bs(&[0; 20])].concat(), ro), asker, T0 + STALE_SECS + 20), asker, b"r", None).unwrap();
    assert_eq!(compact_nodes(&field(&reply, Some(b"r"), b"nodes").unwrap(), false).len(), 1);

    // One of the two answers its ping; the other stays silent until it is dropped.
    let ping = out.iter().find(|(_, a)| *a == addr("198.51.2.1:6881")).unwrap();
    let tid = field(&ping.0, None, b"t").unwrap();
    dht.handle(&response(&tid, &[2; 20], b""), addr("198.51.2.1:6881"), T0 + STALE_SECS + 21);
    // The other one is dropped; with room again, discovery asks the known nodes for more.
    let out = dht.tick(T0 + DEAD_SECS);
    assert_eq!(dht.len(), 2);
    assert_eq!(stats.get(StatsEvent::DhtNodes), 2);
    assert!(out.iter().any(|(p, _)| field(p, None, b"q").as_deref() == Some(b"find_node")));
}

/// Two nodes and a client over real sockets: A bootstraps from B, learns B from its reply and
/// hands it to the client. (B does not learn A: A's queries are read-only.)
#[tokio::test]
async fn test_a_node_bootstraps_from_another_and_hands_it_out() {
    let socket_a = bind("127.0.0.1:0").unwrap();
    let a = socket_a.local_addr().unwrap();
    let socket_b = bind("127.0.0.1:0").unwrap();
    let b = socket_b.local_addr().unwrap();
    let node_a = tokio::spawn(run(socket_a, DhtServerConfig { bootstrap_nodes: vec![b.to_string()], ..config(100) }, Arc::new(StatsAtomics::default())));
    let node_b = tokio::spawn(run(socket_b, DhtServerConfig { bootstrap_nodes: Vec::new(), ..config(100) }, Arc::new(StatsAtomics::default())));

    let client = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let find_node = query("find_node", &[1; 20], &[&bs(b"target")[..], &bs(&[0; 20])].concat(), b"2:roi1e");
    let mut handed_out = Vec::new();
    for _ in 0..50 {
        client.send_to(&find_node, a).await.unwrap();
        let mut buffer = [0u8; 1500];
        if let Ok(Ok((size, _))) = tokio::time::timeout(Duration::from_millis(100), client.recv_from(&mut buffer)).await {
            handed_out = compact_nodes(&field(&buffer[..size], Some(b"r"), b"nodes").unwrap(), false);
            if !handed_out.is_empty() { break; }
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    node_a.abort();
    node_b.abort();
    assert_eq!(handed_out.iter().map(|(_, at)| *at).collect::<Vec<_>>(), vec![b], "A learned B from its reply and hands it out");
}

#[test]
fn test_peer_hint_goes_first_in_one_in_n_replies() {
    // The only test that sets a hint: the reply counter is process-wide.
    let hint = |address: &str, one_in: u32| DhtServerConfig { peer_hint_address: address.to_string(), peer_hint_one_in: one_in, ..config(10) };
    let real = ResponsePeer { peer_id: PeerId([1; 20]), peer_addr: addr("203.0.113.1:6881") };
    let entry = || AnnounceEntry { seeds: vec![real], peers: vec![real], ..AnnounceEntry::default() };

    let mut none = entry();
    add_peer_hint(&[config(10), hint("", 1)], &mut none, false);
    assert_eq!(none.seeds, vec![real], "no hint address: replies untouched");

    let nodes = [hint("198.51.100.1:6881", 1), hint("[2001:db8::1]:6881", 1)];
    let mut leecher = entry();
    add_peer_hint(&nodes, &mut leecher, false);
    let hint_v4 = ResponsePeer { peer_id: HINT_PEER_ID, peer_addr: addr("198.51.100.1:6881") };
    let hint_v6 = ResponsePeer { peer_id: HINT_PEER_ID, peer_addr: addr("[2001:db8::1]:6881") };
    assert_eq!(leecher.seeds, vec![hint_v4, real], "first, so numwant cannot cut it");
    assert_eq!(leecher.seeds_ipv6, vec![hint_v6], "each family in its own list");
    assert_eq!(leecher.peers, vec![real]);
    let mut seed = entry();
    add_peer_hint(&nodes, &mut seed, true);
    assert_eq!(seed.peers, vec![hint_v4, real], "a seed is sent no seeds, so it goes among the peers");
    assert_eq!(seed.peers_ipv6, vec![hint_v6]);
    assert_eq!(seed.counts, AnnounceEntry::default().counts, "swarm counts are left alone");

    let mut hinted = 0;
    for _ in 0..300 {
        let mut reply = entry();
        add_peer_hint(&[hint("198.51.100.1:6881", 100)], &mut reply, false);
        hinted += usize::from(reply.seeds.len() == 2);
    }
    assert_eq!(hinted, 3, "1 in 100 replies");
}

#[tokio::test]
async fn test_hint_peer_answers_a_handshake_with_port() {
    let (mut client, server) = tokio::io::duplex(256);
    let answering = tokio::spawn(answer_peer_hint(server, 6881));
    let mut handshake = b"\x13BitTorrent protocol".to_vec();
    handshake.extend_from_slice(&[0, 0, 0, 0, 0, 0x10, 0, 0x05]);
    handshake.extend_from_slice(&[0x42; 20]);
    handshake.extend_from_slice(b"-qB5000-abcdefghijkl");
    tokio::io::AsyncWriteExt::write_all(&mut client, &handshake).await.unwrap();
    let mut reply = Vec::new();
    tokio::io::AsyncReadExt::read_to_end(&mut client, &mut reply).await.unwrap();
    answering.await.unwrap().unwrap();
    assert_eq!(reply.len(), 68 + 7);
    assert_eq!(&reply[..20], b"\x13BitTorrent protocol");
    assert_eq!(reply[27] & 0x01, 0x01, "the DHT bit, or a client ignores PORT");
    assert_eq!(&reply[28..48], &[0x42; 20], "the info hash it asked for");
    assert_eq!(&reply[48..68], &HINT_PEER_ID.0);
    assert_eq!(&reply[68..], &[0, 0, 0, 3, 9, 0x1A, 0xE1], "PORT 6881");

    // An encrypted handshake, or anything else: closed without a byte.
    let (mut client, server) = tokio::io::duplex(256);
    let answering = tokio::spawn(answer_peer_hint(server, 6881));
    tokio::io::AsyncWriteExt::write_all(&mut client, &[0x5A; 96]).await.unwrap();
    let mut reply = Vec::new();
    tokio::io::AsyncReadExt::read_to_end(&mut client, &mut reply).await.unwrap();
    answering.await.unwrap().unwrap();
    assert!(reply.is_empty());
}

#[test]
fn test_transaction_ids_are_not_predictable() {
    // A counter lets anyone who saw one of our queries forge the reply to the next.
    let (mut dht, _) = new_dht(100, false);
    let tids: Vec<u32> = (0..50u8).map(|i| {
        let (query, _) = dht.find_node(SocketAddr::new(IpAddr::from([198, 51, i, 1]), 6881), T0).unwrap();
        u32::from_be_bytes(field(&query, None, b"t").unwrap().try_into().unwrap())
    }).collect();
    assert!(tids.windows(2).filter(|w| w[1] == w[0].wrapping_add(1)).count() < 2, "{tids:?}");
}

#[test]
fn test_one_node_per_network_and_half_the_table_per_family() {
    let (mut dht, _) = new_dht(4, true);
    join(&mut dht, [1; 20], addr("198.51.7.1:6881"), T0);
    let out = dht.handle(&query("ping", &[2; 20], b"", b""), addr("198.51.7.2:6881"), T0);
    assert!(find(&out, addr("198.51.7.2:6881"), b"q", None).is_none(), "the /24 already has its node");
    join(&mut dht, [3; 20], addr("[2001:db8:1::1]:6881"), T0);
    let out = dht.handle(&query("ping", &[4; 20], b"", b""), addr("[2001:db8:1::2]:6881"), T0);
    assert!(find(&out, addr("[2001:db8:1::2]:6881"), b"q", None).is_none(), "the /64 already has its node");
    // On [::], max_nodes 4 is 2 IPv4 and 2 IPv6: one family cannot crowd out the other.
    join(&mut dht, [5; 20], addr("198.51.8.1:6881"), T0);
    let out = dht.handle(&query("ping", &[6; 20], b"", b""), addr("198.51.9.1:6881"), T0);
    assert!(find(&out, addr("198.51.9.1:6881"), b"q", None).is_none(), "IPv4 has its half");
    join(&mut dht, [7; 20], addr("[2001:db8:2::1]:6881"), T0);
    assert_eq!(dht.len(), 4);
    // A stale node gives way to another of its network.
    let later = T0 + STALE_SECS;
    let out = dht.handle(&query("ping", &[8; 20], b"", b""), addr("198.51.7.2:6881"), later);
    let ping = find(&out, addr("198.51.7.2:6881"), b"q", Some(b"ping")).expect("the stale node's network is open again");
    dht.handle(&response(&field(&ping, None, b"t").unwrap(), &[8; 20], b""), addr("198.51.7.2:6881"), later);
    assert_eq!(dht.len(), 4);
    let asker = addr("203.0.113.5:4000");
    let reply = find(&dht.handle(&query("find_node", &[9; 20], &[&bs(b"target")[..], &bs(&[8; 20])].concat(), b"2:roi1e"), asker, later), asker, b"r", None).unwrap();
    assert_eq!(compact_nodes(&field(&reply, Some(b"r"), b"nodes").unwrap(), false), vec![([8; 20], addr("198.51.7.2:6881"))]);
}

#[test]
fn test_a_forged_query_to_another_port_does_not_stop_the_stale_ping() {
    let (mut dht, _) = new_dht(100, false);
    let node = addr("198.51.7.1:6881");
    join(&mut dht, [1; 20], node, T0);
    let later = T0 + STALE_SECS;
    // From the node's address, another port: maybe the node restarted, maybe forged.
    let out = dht.handle(&query("ping", &[1; 20], b"", b""), addr("198.51.7.1:7000"), later);
    assert!(find(&out, addr("198.51.7.1:7000"), b"q", Some(b"ping")).is_some());
    let out = dht.tick(later);
    assert!(find(&out, node, b"q", Some(b"ping")).is_some(), "the node itself is still pinged");
}

#[test]
fn test_one_reply_cannot_point_us_at_the_ports_of_one_host() {
    let (mut dht, _) = new_dht(1000, false);
    let attacker = addr("198.51.7.1:6881");
    let tid = field(&dht.find_node(attacker, T0).unwrap().0, None, b"t").unwrap();
    let mut named = Vec::new();
    for port in 1000..1053u16 {
        named.extend_from_slice(&[port as u8; 20]);
        named.extend_from_slice(&[203, 0, 113, 9]);
        named.extend_from_slice(&port.to_be_bytes());
    }
    let out = dht.handle(&response(&tid, &[0xBB; 20], &[&bs(b"nodes")[..], &bs(&named)].concat()), attacker, T0);
    assert_eq!(out.len(), 1, "one query at a time to a network");

    let tid = field(&dht.find_node(addr("198.51.8.1:6881"), T0).unwrap().0, None, b"t").unwrap();
    let mut named = Vec::new();
    for i in 0..40u8 {
        named.extend_from_slice(&[i; 20]);
        named.extend_from_slice(&[198, 51, 100 + i, 1, 0x1A, 0xE1]);
    }
    let out = dht.handle(&response(&tid, &[0xBC; 20], &[&bs(b"nodes")[..], &bs(&named)].concat()), addr("198.51.8.1:6881"), T0);
    assert_eq!(out.len(), 16, "at most 16 of the nodes one reply names");
}

#[test]
fn test_non_public_addresses() {
    for ip in ["0.1.2.3", "10.0.0.1", "100.64.0.1", "100.127.255.255", "127.0.0.1", "169.254.0.1", "172.16.0.1", "192.0.0.8", "192.168.0.1", "198.18.0.1", "198.19.255.1", "240.0.0.1", "255.255.255.255",
               "::", "::1", "::10.0.0.1", "::ffff:10.0.0.1", "fc00::1", "fe80::1", "fec0::1", "2002:c633:6401::1", "64:ff9b::c633:6401"] {
        assert!(is_non_public(ip.parse().unwrap()), "{ip}");
    }
    for ip in ["1.1.1.1", "100.63.255.255", "100.128.0.1", "198.17.0.1", "198.20.0.1", "198.51.100.1", "2001:db8::1", "2606:4700::1111", "::ffff:1.1.1.1"] {
        assert!(!is_non_public(ip.parse().unwrap()), "{ip}");
    }
}

#[tokio::test]
async fn test_hint_peer_takes_eight_connections_per_network() {
    let listener = bind_tcp("127.0.0.1:0").unwrap();
    let at = listener.local_addr().unwrap();
    let server = tokio::spawn(run_peer_hint(listener, 6881));
    // Eight idle connections from one network take its share...
    let mut idle = Vec::new();
    for _ in 0..8 {
        idle.push(tokio::net::TcpStream::connect(at).await.unwrap());
    }
    tokio::time::sleep(Duration::from_millis(100)).await;
    // ...so the ninth is closed unanswered,
    let mut ninth = tokio::net::TcpStream::connect(at).await.unwrap();
    let mut handshake = b"\x13BitTorrent protocol".to_vec();
    handshake.extend_from_slice(&[0; 48]);
    let _ = tokio::io::AsyncWriteExt::write_all(&mut ninth, &handshake).await;
    let mut reply = Vec::new();
    let _ = tokio::time::timeout(Duration::from_secs(2), tokio::io::AsyncReadExt::read_to_end(&mut ninth, &mut reply)).await.expect("closed at once");
    assert!(reply.is_empty());
    // ...until one of them finishes.
    tokio::io::AsyncWriteExt::write_all(&mut idle[0], &handshake).await.unwrap();
    let mut reply = Vec::new();
    tokio::io::AsyncReadExt::read_to_end(&mut idle[0], &mut reply).await.unwrap();
    assert_eq!(reply.len(), 75);
    tokio::time::sleep(Duration::from_millis(100)).await;
    let mut tenth = tokio::net::TcpStream::connect(at).await.unwrap();
    tokio::io::AsyncWriteExt::write_all(&mut tenth, &handshake).await.unwrap();
    let mut reply = Vec::new();
    tokio::io::AsyncReadExt::read_to_end(&mut tenth, &mut reply).await.unwrap();
    assert_eq!(reply.len(), 75);
    server.abort();
}
