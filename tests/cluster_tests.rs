// The slave's link to its master is process-wide state, so these run in their own test binary,
// one test driving both a master and a slave tracker in this process.
mod common;

use std::net::{
    IpAddr,
    Ipv4Addr,
    SocketAddr,
    UdpSocket
};
use std::sync::Arc;
use std::time::Duration;
use torrust_actix::config::enums::cluster_mode::ClusterMode;
use torrust_actix::tracker::structs::info_hash::InfoHash;
use torrust_actix::tracker::structs::torrent_tracker::TorrentTracker;
use torrust_actix::tracker::structs::user_entry_item::UserEntryItem;
use torrust_actix::tracker::structs::user_id::UserId;
use torrust_actix::udp::udp::{
    udp_service,
    PROTOCOL_IDENTIFIER,
    SPP_HEADER_SIZE,
    SPP_MAGIC
};
use torrust_actix::websocket::enums::protocol_type::ProtocolType;
use torrust_actix::websocket::enums::request_type::RequestType;
use torrust_actix::websocket::websocket::{
    forward_request,
    start_slave_client,
    websocket_master_service,
    SLAVE_CLIENT
};

const TOKEN: &str = "cluster-test-token-0123456789abcdef";

fn free_udp_port() -> u16 {
    UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

fn free_tcp_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

/// A Cloudflare Simple Proxy Protocol header for a client at `client`, as Spectrum prepends it.
fn spp_header(client: SocketAddr) -> Vec<u8> {
    let mapped = |ip: IpAddr| match ip {
        IpAddr::V4(v4) => v4.to_ipv6_mapped().octets(),
        IpAddr::V6(v6) => v6.octets(),
    };
    let mut header = Vec::with_capacity(SPP_HEADER_SIZE);
    header.extend_from_slice(&SPP_MAGIC.to_be_bytes());
    header.extend_from_slice(&mapped(client.ip()));
    header.extend_from_slice(&mapped(IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1))));
    header.extend_from_slice(&client.port().to_be_bytes());
    header.extend_from_slice(&6969u16.to_be_bytes());
    header
}

fn connect_packet(transaction: u32) -> Vec<u8> {
    let mut packet = Vec::new();
    packet.extend_from_slice(&PROTOCOL_IDENTIFIER.to_be_bytes());
    packet.extend_from_slice(&0u32.to_be_bytes());
    packet.extend_from_slice(&transaction.to_be_bytes());
    packet
}

fn announce_packet(connection_id: [u8; 8], transaction: u32, info_hash: [u8; 20], peer_id: [u8; 20], port: u16) -> Vec<u8> {
    let mut packet = Vec::new();
    packet.extend_from_slice(&connection_id);
    packet.extend_from_slice(&1u32.to_be_bytes());
    packet.extend_from_slice(&transaction.to_be_bytes());
    packet.extend_from_slice(&info_hash);
    packet.extend_from_slice(&peer_id);
    packet.extend_from_slice(&0u64.to_be_bytes());
    packet.extend_from_slice(&100u64.to_be_bytes());
    packet.extend_from_slice(&0u64.to_be_bytes());
    packet.extend_from_slice(&2u32.to_be_bytes());
    packet.extend_from_slice(&0u32.to_be_bytes());
    packet.extend_from_slice(&0u32.to_be_bytes());
    packet.extend_from_slice(&10i32.to_be_bytes());
    packet.extend_from_slice(&port.to_be_bytes());
    packet
}

/// Sends `body` (behind `prefix`) and returns the reply with `prefix` checked and removed.
fn exchange(client: &UdpSocket, prefix: &[u8], body: &[u8]) -> Vec<u8> {
    let mut datagram = prefix.to_vec();
    datagram.extend_from_slice(body);
    client.send(&datagram).unwrap();
    let mut reply = [0u8; 2048];
    let len = client.recv(&mut reply).expect("no reply through the slave");
    assert!(len >= prefix.len(), "reply shorter than the SPP header");
    assert_eq!(reply[..prefix.len()], *prefix, "the reply must start with the SPP header it answers");
    reply[prefix.len()..len].to_vec()
}

#[test]
fn test_a_slave_forwards_udp_and_http_to_its_master_concurrently() {
    const CLIENTS: u16 = 24;
    const ANNOUNCES: u16 = 40;
    let cluster_port = free_tcp_port();
    let slave_udp_port = free_udp_port();
    let slave_udp = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), slave_udp_port);

    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(4).enable_all().build().unwrap();
    let udp_runtime = Arc::new(tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap());

    let master_config = Arc::new(common::build_test_config(|config| {
        config.tracker_config.cluster = ClusterMode::master;
        config.tracker_config.cluster_token = TOKEN.to_string();
        config.tracker_config.cluster_bind_address = format!("127.0.0.1:{cluster_port}");
        config.tracker_config.cluster_threads = 2;
    }));
    let slave_config = Arc::new(common::build_test_config(|config| {
        config.tracker_config.cluster = ClusterMode::slave;
        config.tracker_config.cluster_token = TOKEN.to_string();
        config.tracker_config.cluster_master_address = format!("127.0.0.1:{cluster_port}");
        config.tracker_config.cluster_reconnect_interval = 1;
        let udp = &mut config.udp_server[0];
        udp.enabled = true;
        udp.bind_address = slave_udp.to_string();
        udp.worker_threads = 2;
        udp.simple_proxy_protocol = true;
        udp.proxy_addresses = vec![IpAddr::V4(Ipv4Addr::LOCALHOST).into()];
    }));
    let master = Arc::new(runtime.block_on(TorrentTracker::new(master_config.clone(), false)));
    let slave = Arc::new(runtime.block_on(TorrentTracker::new(slave_config.clone(), false)));

    runtime.block_on(async {
        let address: SocketAddr = master_config.tracker_config.cluster_bind_address.parse().unwrap();
        let (_handle, server) = websocket_master_service(address, master.clone()).await;
        tokio::spawn(server);
        tokio::spawn(start_slave_client(slave.clone()));
    });
    let (shutdown, rx) = tokio::sync::watch::channel(false);
    runtime.block_on(udp_service(&slave_config.udp_server[0], slave.clone(), rx, udp_runtime.clone()));
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while SLAVE_CLIENT.link.read().is_none() {
        assert!(std::time::Instant::now() < deadline, "the slave never connected to the master");
        std::thread::sleep(Duration::from_millis(50));
    }

    // UDP through the slave, half the clients behind Cloudflare's Simple Proxy Protocol: the
    // master must see the address in the header, and each reply carry that header back.
    let info_hash = [9u8; 20];
    std::thread::scope(|scope| {
        for index in 0..CLIENTS {
            scope.spawn(move || {
                let client = UdpSocket::bind("127.0.0.1:0").unwrap();
                client.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
                client.connect(slave_udp).unwrap();
                let behind_proxy = index % 2 == 0;
                let real_client = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 1, 0, index as u8)), 40000 + index);
                let prefix = if behind_proxy { spp_header(real_client) } else { Vec::new() };

                let transaction = u32::from(index) << 16;
                let reply = exchange(&client, &prefix, &connect_packet(transaction));
                assert_eq!(reply.len(), 16);
                assert_eq!(reply[..8], [0, 0, 0, 0, (transaction >> 24) as u8, (transaction >> 16) as u8, 0, 0]);
                let connection_id: [u8; 8] = reply[8..16].try_into().unwrap();
                for round in 0..ANNOUNCES {
                    let transaction = transaction | u32::from(round + 1);
                    let mut peer_id = [0u8; 20];
                    peer_id[..2].copy_from_slice(&index.to_be_bytes());
                    peer_id[2..4].copy_from_slice(&round.to_be_bytes());
                    let reply = exchange(&client, &prefix, &announce_packet(connection_id, transaction, info_hash, peer_id, 6881));
                    assert!(reply.len() >= 20);
                    assert_eq!(reply[..4], 1u32.to_be_bytes(), "not an announce reply");
                    assert_eq!(reply[4..8], transaction.to_be_bytes(), "reply to another request");
                }
            });
        }
    });
    let stats = master.get_stats();
    assert_eq!(stats.udp4_connections_handled, i64::from(CLIENTS));
    assert_eq!(stats.udp4_announces_handled, i64::from(CLIENTS * ANNOUNCES));
    let torrent = master.get_torrent(InfoHash(info_hash)).expect("the master has the swarm");
    let addresses: std::collections::HashSet<IpAddr> = torrent.peers.values().map(|peer| peer.peer_addr.ip()).collect();
    for index in (0..CLIENTS).step_by(2) {
        assert!(addresses.contains(&IpAddr::V4(Ipv4Addr::new(10, 1, 0, index as u8))), "the master must record the address from the SPP header");
    }
    assert!(addresses.contains(&IpAddr::V4(Ipv4Addr::LOCALHOST)), "clients without a header are recorded as themselves");

    // HTTP announces and scrapes the slave forwards, many at once.
    runtime.block_on(async {
        let mut tasks = Vec::new();
        for index in 0..500u32 {
            let slave = slave.clone();
            tasks.push(tokio::spawn(async move {
                let query = format!(
                    "info_hash=%01%02%03%04%05%06%07%08%09%10%11%12%13%14%15%16%17%18%19%20&peer_id=-HT0001-{index:012}&port=6881&uploaded=0&downloaded=0&left=0&compact=1"
                );
                let response = forward_request(&slave, ProtocolType::Http, RequestType::Announce, IpAddr::V4(Ipv4Addr::new(10, 2, (index >> 8) as u8, index as u8)), 6881, query.into_bytes(), (None, None)).await.expect("forwarded announce");
                assert!(response.payload.starts_with(b"d") && response.payload.windows(8).any(|w| w == b"interval"), "a bencoded announce answer");
                let scrape = "info_hash=%01%02%03%04%05%06%07%08%09%10%11%12%13%14%15%16%17%18%19%20".as_bytes().to_vec();
                let response = forward_request(&slave, ProtocolType::Http, RequestType::Scrape, IpAddr::V4(Ipv4Addr::LOCALHOST), 6881, scrape, (None, None)).await.expect("forwarded scrape");
                assert!(response.payload.windows(5).any(|w| w == b"files"), "a bencoded scrape answer");
            }));
        }
        for task in tasks {
            task.await.unwrap();
        }
    });
    assert_eq!(master.get_stats().tcp4_announces_handled + master.get_stats().tcp6_announces_handled, 0, "forwarded HTTP is counted by the slave, not as HTTP on the master");
    assert_eq!(master.get_stats().seeds, 500, "every forwarded HTTP announce reached the master");
    assert_eq!(SLAVE_CLIENT.in_flight.load(std::sync::atomic::Ordering::Relaxed), 0, "every forwarded request was answered and released");

    let slave_stats = slave.get_stats();
    assert_eq!(slave_stats.ws_requests_sent, slave_stats.ws_responses_received);
    assert_eq!(slave_stats.ws_timeouts, 0);

    shutdown.send(true).unwrap();
    std::thread::sleep(Duration::from_millis(100));
    if let Ok(udp_runtime) = Arc::try_unwrap(udp_runtime) {
        udp_runtime.shutdown_background();
    }
    runtime.shutdown_background();
}

#[test]
fn test_the_master_stops_reading_a_slave_that_does_not_read_its_answers() {
    // A slave (or whoever has the token) that sends requests and never reads the answers must
    // be held back by TCP: past a few batches in flight the master stops reading the socket,
    // rather than taking every request into a task that waits to send.
    use futures_util::SinkExt;
    use tokio_tungstenite::tungstenite::Message;
    use torrust_actix::websocket::structs::cluster_request::ClusterRequest;
    use torrust_actix::websocket::structs::handshake_request::HandshakeRequest;
    use torrust_actix::websocket::websocket::encode;
    const REQUESTS: usize = 12_000;

    let cluster_port = free_tcp_port();
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(4).enable_all().build().unwrap();
    let config = Arc::new(common::build_test_config(|config| {
        config.tracker_config.cluster = ClusterMode::master;
        config.tracker_config.cluster_token = TOKEN.to_string();
        config.tracker_config.cluster_bind_address = format!("127.0.0.1:{cluster_port}");
        config.tracker_config.cluster_threads = 2;
    }));
    let master = Arc::new(runtime.block_on(TorrentTracker::new(config.clone(), false)));
    // 72 seeds, so each (non-compact) answer is a few KiB and the answers back up quickly.
    let info_hash = InfoHash([7; 20]);
    for i in 0..72u8 {
        let peer_id = torrust_actix::tracker::structs::peer_id::PeerId([i; 20]);
        let mut peer = common::create_test_peer(peer_id, IpAddr::V4(Ipv4Addr::new(10, 3, 0, i)), 6881);
        peer.left = torrust_actix::common::structs::number_of_bytes::NumberOfBytes(0);
        master.add_torrent_peer(info_hash, peer_id, peer, false);
    }
    let sent = runtime.block_on(async {
        let address: SocketAddr = config.tracker_config.cluster_bind_address.parse().unwrap();
        let (_handle, server) = websocket_master_service(address, master.clone()).await;
        tokio::spawn(server);
        let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://{address}/cluster")).await.unwrap();
        ws.send(Message::Binary(serde_json::to_vec(&HandshakeRequest::new(TOKEN.to_string(), "greedy".to_string())).unwrap().into())).await.unwrap();
        let query = format!(
            "info_hash={}&peer_id=-GR0001-000000000000&port=6881&uploaded=0&downloaded=0&left=1&compact=0&numwant=72&pad={}",
            "%07".repeat(20), "a".repeat(7000)
        );
        let request = ClusterRequest::new(1, ProtocolType::Http, RequestType::Announce, IpAddr::V4(Ipv4Addr::LOCALHOST), 6881, query.into_bytes());
        let frame = encode(&config.tracker_config.cluster_encoding, &request).unwrap();
        let mut sent = 0;
        let _ = tokio::time::timeout(Duration::from_secs(5), async {
            while sent < REQUESTS {
                ws.send(Message::Binary(frame.clone().into())).await.unwrap();
                sent += 1;
            }
        }).await;
        sent
    });
    assert!(master.get_stats().ws_requests_received > 0, "the master answered at first");
    assert!(sent < REQUESTS, "the master read all {sent} requests of a slave that reads nothing");
    runtime.shutdown_background();
}

#[test]
fn test_keys_and_users_added_on_the_master_work_through_a_slave_at_once() {
    // A slave sends the access key and user key along unchecked, and the master checks them: so a
    // key or user added through the master's API after the slave connected works straight away,
    // through a slave that never loaded either. Over a real cluster connection, so the new fields
    // cross the wire.
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message;
    use torrust_actix::websocket::structs::cluster_request::ClusterRequest;
    use torrust_actix::websocket::structs::cluster_response::ClusterResponse;
    use torrust_actix::websocket::structs::handshake_request::HandshakeRequest;
    use torrust_actix::websocket::websocket::{decode, encode};

    let cluster_port = free_tcp_port();
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let config = Arc::new(common::build_test_config(|config| {
        config.tracker_config.cluster = ClusterMode::master;
        config.tracker_config.cluster_token = TOKEN.to_string();
        config.tracker_config.cluster_bind_address = format!("127.0.0.1:{cluster_port}");
        config.tracker_config.cluster_threads = 2;
        config.tracker_config.keys_enabled = true;
        config.tracker_config.users_enabled = true;
    }));
    let master = Arc::new(runtime.block_on(TorrentTracker::new(config.clone(), false)));
    let encoding = config.tracker_config.cluster_encoding.clone();
    let (key, user_id, user_key) = (InfoHash([7; 20]), UserId([5; 20]), UserId([6; 20]));
    runtime.block_on(async {
        let address: SocketAddr = config.tracker_config.cluster_bind_address.parse().unwrap();
        let (_handle, server) = websocket_master_service(address, master.clone()).await;
        tokio::spawn(server);
        let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://{address}/cluster")).await.unwrap();
        ws.send(Message::Binary(serde_json::to_vec(&HandshakeRequest::new(TOKEN.to_string(), "slave".to_string())).unwrap().into())).await.unwrap();
        ws.next().await.expect("handshake answer").unwrap();

        // Added after the slave connected.
        master.add_key(key, 0);
        master.add_user(user_id, UserEntryItem {
            key: user_key, user_id: Some(5), user_uuid: None, uploaded: 0, downloaded: 0, completed: 0,
            updated: 0, active: 1, torrents_active: std::collections::BTreeMap::new(),
        });
        let mut ask = async |id: u64, key: InfoHash, user: UserId| {
            let query = "info_hash=%AA%AA%AA%AA%AA%AA%AA%AA%AA%AA%AA%AA%AA%AA%AA%AA%AA%AA%AA%AA&peer_id=-HT0001-user00000001&port=6881&uploaded=0&downloaded=0&left=0&compact=1";
            let mut request = ClusterRequest::new(id, ProtocolType::Http, RequestType::Announce, IpAddr::V4(Ipv4Addr::new(10, 3, 0, 1)), 6881, query.as_bytes().to_vec());
            request.key = Some(key.0);
            request.user = Some(user.0);
            ws.send(Message::Binary(encode(&encoding, &request).unwrap().into())).await.unwrap();
            let Message::Binary(frame) = ws.next().await.expect("an answer").unwrap() else { panic!("not a binary frame") };
            let response: ClusterResponse = decode(&encoding, &frame).unwrap();
            String::from_utf8_lossy(&response.payload).into_owned()
        };
        assert!(ask(1, InfoHash([8; 20]), user_key).await.contains("unknown key"));
        assert!(ask(2, key, UserId([1; 20])).await.contains("unknown user key"));
        let answer = ask(3, key, user_key).await;
        assert!(answer.contains("interval"), "{answer}");
    });
    assert!(master.get_user(user_id).unwrap().torrents_active.contains_key(&InfoHash([0xAA; 20])), "the master credited the user");
    runtime.shutdown_background();
}
