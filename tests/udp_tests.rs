mod common;

use std::sync::Arc;
use std::net::{
    IpAddr,
    Ipv4Addr,
    SocketAddr
};
use torrust_actix::udp::enums::request::Request;
use torrust_actix::udp::enums::response::Response;
use torrust_actix::udp::structs::transaction_id::TransactionId;
use torrust_actix::udp::udp::PROTOCOL_IDENTIFIER;

#[test]
fn test_udp_connect_request_parsing() {
    let mut packet = vec![];
    packet.extend_from_slice(&PROTOCOL_IDENTIFIER.to_be_bytes());
    packet.extend_from_slice(&0u32.to_be_bytes());
    packet.extend_from_slice(&12345u32.to_be_bytes());
    let result = Request::from_bytes(&packet, 74);
    assert!(result.is_some(), "Should parse valid connect request");
    match result.unwrap() {
        Request::Connect(connect_req) => {
            assert_eq!(connect_req.transaction_id.0, 12345, "Transaction ID should match");
        }
        _ => panic!("Should be Connect request"),
    }
}

#[test]
fn test_udp_malformed_packet() {
    let packet = vec![1, 2, 3];
    let result = Request::from_bytes(&packet, 74);
    assert!(result.is_none(), "Should fail on malformed packet");
}

#[test]
fn test_udp_connect_response_writing() {
    use torrust_actix::udp::structs::connect_response::ConnectResponse;
    use torrust_actix::udp::structs::connection_id::ConnectionId;

    let response = ConnectResponse {
        transaction_id: TransactionId(12345),
        connection_id: ConnectionId(67890),
    };
    let mut buffer = Vec::new();
    let result = Response::Connect(response).write(&mut buffer);
    assert!(result.is_ok(), "Should write connect response successfully");
    assert!(!buffer.is_empty(), "Buffer should contain data");
    assert_eq!(buffer.len(), 16, "Connect response should be 16 bytes");
}

#[test]
fn test_udp_zero_copy_optimization() {
    let packet_data = [0u8; 1496];
    let _data_slice = &packet_data[0..16];
    let mut packet = vec![];
    packet.extend_from_slice(&PROTOCOL_IDENTIFIER.to_be_bytes());
    packet.extend_from_slice(&0u32.to_be_bytes());
    packet.extend_from_slice(&12345u32.to_be_bytes());
    let result = Request::from_bytes(&packet[..], 74);
    assert!(result.is_some(), "Should parse from slice without Vec allocation");
}

#[tokio::test]
async fn test_udp_announce_request_parsing() {
    let mut packet = vec![];
    packet.extend_from_slice(&12345u64.to_be_bytes());
    packet.extend_from_slice(&1u32.to_be_bytes());
    packet.extend_from_slice(&54321u32.to_be_bytes());
    packet.extend_from_slice(&[0u8; 20]);
    packet.extend_from_slice(&[1u8; 20]);
    packet.extend_from_slice(&0u64.to_be_bytes());
    packet.extend_from_slice(&1000u64.to_be_bytes());
    packet.extend_from_slice(&0u64.to_be_bytes());
    packet.extend_from_slice(&0u32.to_be_bytes());
    packet.extend_from_slice(&0u32.to_be_bytes());
    packet.extend_from_slice(&0u32.to_be_bytes());
    packet.extend_from_slice(&(-1i32).to_be_bytes());
    packet.extend_from_slice(&6881u16.to_be_bytes());
    let result = Request::from_bytes(&packet, 74);
    assert!(result.is_some(), "Should parse valid announce request");
    match result.unwrap() {
        Request::Announce(announce_req) => {
            assert_eq!(announce_req.transaction_id.0, 54321);
            assert_eq!(announce_req.port.0, 6881);
        }
        _ => panic!("Should be Announce request"),
    }
}

#[tokio::test]
async fn test_udp_scrape_request_parsing() {
    let mut packet = vec![];
    packet.extend_from_slice(&12345u64.to_be_bytes());
    packet.extend_from_slice(&2u32.to_be_bytes());
    packet.extend_from_slice(&99999u32.to_be_bytes());
    packet.extend_from_slice(&[0u8; 20]);
    let result = Request::from_bytes(&packet, 74);
    assert!(result.is_some(), "Should parse valid scrape request");
    match result.unwrap() {
        Request::Scrape(scrape_req) => {
            assert_eq!(scrape_req.transaction_id.0, 99999);
            assert_eq!(scrape_req.info_hashes.len(), 1);
        }
        _ => panic!("Should be Scrape request"),
    }
}

#[tokio::test]
async fn test_udp_packet_size_limits() {
    let mut packet = vec![];
    packet.extend_from_slice(&12345u64.to_be_bytes());
    packet.extend_from_slice(&2u32.to_be_bytes());
    packet.extend_from_slice(&1u32.to_be_bytes());
    for _ in 0..80 {
        packet.extend_from_slice(&[0u8; 20]);
    }
    let result = Request::from_bytes(&packet, 74);
    assert!(result.is_some(), "Should handle excessive scrape requests gracefully");
}

#[test]
fn test_response_estimated_size() {
    use torrust_actix::udp::structs::connect_response::ConnectResponse;
    use torrust_actix::udp::structs::connection_id::ConnectionId;

    let response = Response::Connect(ConnectResponse {
        transaction_id: TransactionId(1),
        connection_id: ConnectionId(2),
    });
    let estimated = response.estimated_size();
    assert!(estimated > 0, "Should estimate response size");
    assert_eq!(estimated, 16, "Connect response size should be 16 bytes");
}

#[tokio::test]
async fn test_connection_id_is_stable_per_client_within_window() {
    use torrust_actix::udp::structs::udp_server::UdpServer;

    // An id must be reproducible per client, or the tracker cannot verify the one echoed back.
    let addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)), 6881);
    let conn_id1 = UdpServer::get_connection_id(&addr).await;
    tokio::time::sleep(tokio::time::Duration::from_millis(10)).await;
    let conn_id2 = UdpServer::get_connection_id(&addr).await;
    assert_eq!(conn_id1.0, conn_id2.0, "Connection ID should be stable within a time window");
}

#[tokio::test]
async fn test_connection_id_differs_per_client() {
    use torrust_actix::udp::structs::udp_server::UdpServer;

    let addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)), 6881);
    let other_port = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)), 6882);
    let other_ip = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(127, 0, 0, 2)), 6881);
    let base = UdpServer::get_connection_id(&addr).await;
    assert_ne!(base.0, UdpServer::get_connection_id(&other_port).await.0);
    assert_ne!(base.0, UdpServer::get_connection_id(&other_ip).await.0);
}

#[tokio::test]
async fn test_connection_id_validation_rejects_forged_ids() {
    use torrust_actix::udp::structs::connection_id::ConnectionId;
    use torrust_actix::udp::structs::udp_server::UdpServer;

    let addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(203, 0, 113, 5)), 6881);
    let issued = UdpServer::get_connection_id(&addr).await;
    assert!(UdpServer::connection_id_valid(&addr, issued), "an id we issued must validate");
    assert!(!UdpServer::connection_id_valid(&addr, ConnectionId(0)), "a guessed id must not validate");
    assert!(
        !UdpServer::connection_id_valid(&addr, ConnectionId(issued.0 ^ 1)),
        "a tampered id must not validate"
    );

    // Ids are bound to their address, which is what stops spoofed announces being answered.
    let victim = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(198, 51, 100, 9)), 6881);
    assert!(
        !UdpServer::connection_id_valid(&victim, issued),
        "an id issued to one address must not validate for another"
    );
}

#[test]
fn test_protocol_identifier_constant() {
    assert_eq!(PROTOCOL_IDENTIFIER, 0x41727101980, "Protocol ID should match BEP 15 spec");
}
/// Builds a BEP 15 announce datagram, optionally with a trailing option-2 (path) field.
fn build_announce_packet(connection_id: i64, path: Option<&[u8]>) -> Vec<u8> {
    let mut packet = Vec::with_capacity(120);
    packet.extend_from_slice(&connection_id.to_be_bytes());
    packet.extend_from_slice(&1i32.to_be_bytes()); // action: announce
    packet.extend_from_slice(&7777i32.to_be_bytes()); // transaction id
    packet.extend_from_slice(&[0xAAu8; 20]); // info_hash
    packet.extend_from_slice(&[0xBBu8; 20]); // peer_id
    packet.extend_from_slice(&0i64.to_be_bytes()); // downloaded
    packet.extend_from_slice(&100i64.to_be_bytes()); // left
    packet.extend_from_slice(&0i64.to_be_bytes()); // uploaded
    packet.extend_from_slice(&0i32.to_be_bytes()); // event
    packet.extend_from_slice(&[0u8; 4]); // ip
    packet.extend_from_slice(&0u32.to_be_bytes()); // key
    packet.extend_from_slice(&72i32.to_be_bytes()); // peers wanted
    packet.extend_from_slice(&6881u16.to_be_bytes()); // port
    if let Some(path) = path {
        packet.push(2); // option: URL data
        packet.push(path.len() as u8);
        packet.extend_from_slice(path);
    }
    packet
}

#[test]
fn test_udp_announce_url_data_option() {
    let path_of = |packet: &[u8]| match Request::from_bytes(packet, 74) {
        Some(Request::Announce(announce)) => announce.path,
        other => panic!("expected an announce, got {other:?}"),
    };
    assert_eq!(path_of(&build_announce_packet(0, None)), "");
    assert_eq!(path_of(&build_announce_packet(0, Some(b"/announce/abc"))), "/announce/abc");
    assert_eq!(path_of(&build_announce_packet(0, Some(b""))), "");
    // Bytes past the declared size are ignored.
    let mut trailing = build_announce_packet(0, Some(b"/a"));
    trailing.extend_from_slice(b"xyz");
    assert_eq!(path_of(&trailing), "/a");
    // A size larger than what is left, a missing size, a non-UTF-8 path and another option type
    // all read as no path.
    let mut truncated = build_announce_packet(0, Some(b"/announce"));
    truncated.pop();
    assert_eq!(path_of(&truncated), "");
    let mut no_size = build_announce_packet(0, None);
    no_size.push(2);
    assert_eq!(path_of(&no_size), "");
    assert_eq!(path_of(&build_announce_packet(0, Some(&[0xFF, 0xFE]))), "");
    let mut other_option = build_announce_packet(0, Some(b"/announce"));
    other_option[98] = 1;
    assert_eq!(path_of(&other_option), "");
}

#[tokio::test]
async fn test_udp_announce_requires_valid_connection_id() {
    use torrust_actix::tracker::structs::torrent_tracker::TorrentTracker;
    use torrust_actix::udp::enums::response::Response;
    use torrust_actix::udp::structs::udp_server::UdpServer;

    let config = Arc::new(common::build_test_config(|_| {}));
    let tracker = Arc::new(TorrentTracker::new(config, false).await);
    let addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(192, 0, 2, 10)), 6881);

    // An id the tracker never issued must be refused, or it acts as a UDP reflector.
    // Not answered either: the source address is unverified.
    let forged = build_announce_packet(0x0123_4567_89ab_cdef, None);
    assert!(UdpServer::handle_packet(addr, &forged, &tracker, false).await.is_none(), "forged connection id must be refused without an answer");
    let mut scrape = 0x0123_4567_89ab_cdef_i64.to_be_bytes().to_vec();
    scrape.extend_from_slice(&[0, 0, 0, 2, 0, 0, 0, 1]);
    scrape.extend_from_slice(&[0xAA; 20]);
    assert!(UdpServer::handle_packet(addr, &scrape, &tracker, false).await.is_none(), "a 36-byte scrape must not draw a 40-byte error to a forged source");
    assert_eq!(tracker.get_stats().udp4_invalid_request, 2, "still counted");

    let issued = UdpServer::get_connection_id(&addr).await;
    let valid = build_announce_packet(issued.0, None);
    let response = UdpServer::handle_packet(addr, &valid, &tracker, false).await.unwrap();
    assert!(matches!(response, Response::AnnounceIpv4(_)), "issued connection id must be accepted, got {response:?}");
}

#[tokio::test]
async fn test_udp_invalid_requests_get_no_answer() {
    // An answer to an invalid datagram went to an unverified source, and the tracker's own
    // "bad request" reply is itself an invalid datagram: two trackers, or a tracker and the UDP
    // proxy in front of it, could be set answering each other for ever with one forged packet.
    use torrust_actix::tracker::structs::torrent_tracker::TorrentTracker;
    use torrust_actix::udp::structs::udp_server::UdpServer;

    let config = Arc::new(common::build_test_config(|_| {}));
    let tracker = Arc::new(TorrentTracker::new(config, false).await);
    let addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(192, 0, 2, 12)), 6881);
    let issued = UdpServer::get_connection_id(&addr).await.0;

    let error_reply = UdpServer::handle_udp_error(torrust_actix::udp::enums::server_error::ServerError::UnknownKey, TransactionId(7)).await.write_to_vec().unwrap();
    let mut unknown_action = issued.to_be_bytes().to_vec();
    unknown_action.extend_from_slice(&[0, 0, 0, 9, 0, 0, 0, 1]);
    let short_announce = build_announce_packet(issued, None)[..60].to_vec();
    let mut empty_scrape = issued.to_be_bytes().to_vec();
    empty_scrape.extend_from_slice(&[0, 0, 0, 2, 0, 0, 0, 1]);
    for (what, packet) in [("its own error reply", error_reply), ("an unknown action", unknown_action), ("a short announce", short_announce), ("a scrape without hashes", empty_scrape)] {
        assert!(UdpServer::handle_packet(addr, &packet, &tracker, false).await.is_none(), "{what} was answered");
    }
    // A valid request still is.
    let mut connect = PROTOCOL_IDENTIFIER.to_be_bytes().to_vec();
    connect.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 1]);
    assert!(UdpServer::handle_packet(addr, &connect, &tracker, false).await.is_some());
}

#[tokio::test]
async fn test_udp_announce_path_slicing_does_not_panic() {
    use torrust_actix::tracker::structs::torrent_tracker::TorrentTracker;
    use torrust_actix::udp::structs::udp_server::UdpServer;

    // A path whose bytes straddle the key offsets must not panic: under panic = 'abort' one
    // datagram would take the whole tracker down.
    let config = Arc::new(common::build_test_config(|config| {
        config.tracker_config.keys_enabled = true;
        config.tracker_config.users_enabled = true;
    }));
    let tracker = Arc::new(TorrentTracker::new(config, false).await);
    let addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(192, 0, 2, 11)), 6881);
    let issued = UdpServer::get_connection_id(&addr).await;

    let mut paths: Vec<Vec<u8>> = Vec::new();
    // A multi-byte character crossing byte offset 50 (the end of the key field).
    let mut multibyte = b"a".repeat(49);
    multibyte.extend_from_slice("\u{00e9}".as_bytes());
    paths.push(multibyte);
    // A multi-byte character crossing byte offset 91 (the end of the user-key field).
    let mut multibyte_user = b"b".repeat(90);
    multibyte_user.extend_from_slice("\u{00e9}".as_bytes());
    paths.push(multibyte_user);
    // Lengths that land exactly on a field boundary.
    paths.push(b"c".repeat(50));
    paths.push(b"d".repeat(91));
    paths.push(Vec::new());
    paths.push(b"/announce/".to_vec());

    for path in paths {
        let packet = build_announce_packet(issued.0, Some(&path));
        // Any outcome is fine as long as it is a response and not a panic.
        let _ = UdpServer::handle_packet(addr, &packet, &tracker, false).await;
    }
}

#[tokio::test]
async fn test_udp_user_key_path_with_keys_off() {
    use std::collections::BTreeMap;
    use torrust_actix::tracker::structs::torrent_tracker::TorrentTracker;
    use torrust_actix::tracker::structs::user_entry_item::UserEntryItem;
    use torrust_actix::tracker::structs::user_id::UserId;
    use torrust_actix::udp::structs::udp_server::UdpServer;

    let config = Arc::new(common::build_test_config(|config| config.tracker_config.users_enabled = true));
    let tracker = Arc::new(TorrentTracker::new(config, false).await);
    let user_key = UserId([0x12; 20]);
    tracker.add_user(UserId([1; 20]), UserEntryItem {
        key: user_key,
        user_id: Some(1),
        user_uuid: None,
        uploaded: 0,
        downloaded: 0,
        completed: 0,
        updated: 0,
        active: 1,
        torrents_active: BTreeMap::new(),
    });
    let addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(192, 0, 2, 12)), 6881);
    let issued = UdpServer::get_connection_id(&addr).await;
    let key_hex = hex::encode(user_key.0);
    // (path, accepted): `/announce/<user key>` as on HTTP, the old placeholder form, and an unknown key.
    for (path, accepted) in [
        (format!("/announce/{key_hex}"), true),
        (format!("/announce/{}/{key_hex}", "0".repeat(40)), true),
        (format!("/announce/{}", "3".repeat(40)), false),
    ] {
        let packet = build_announce_packet(issued.0, Some(path.as_bytes()));
        let response = UdpServer::handle_packet(addr, &packet, &tracker, false).await.unwrap();
        assert_eq!(matches!(response, Response::AnnounceIpv4(_)), accepted, "{path}: {response:?}");
    }

    // A second segment is the user key even when the first is another user's: the announce is
    // credited to the second user only.
    let other_id = UserId([2; 20]);
    let other_key = UserId([0x34; 20]);
    tracker.add_user(other_id, UserEntryItem {
        key: other_key,
        user_id: Some(2),
        user_uuid: None,
        uploaded: 0,
        downloaded: 0,
        completed: 0,
        updated: 0,
        active: 1,
        torrents_active: BTreeMap::new(),
    });
    let packet = build_announce_packet(issued.0, Some(format!("/announce/{}/{key_hex}", hex::encode(other_key.0)).as_bytes()));
    let response = UdpServer::handle_packet(addr, &packet, &tracker, false).await.unwrap();
    assert!(matches!(response, Response::AnnounceIpv4(_)), "{response:?}");
    assert!(tracker.get_user(other_id).unwrap().torrents_active.is_empty(), "the placeholder's user must not be credited");
}

#[tokio::test]
async fn test_udp_replies_only_where_a_reply_belongs() {
    use torrust_actix::tracker::structs::torrent_tracker::TorrentTracker;
    use torrust_actix::udp::structs::udp_server::UdpServer;

    let addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)), 6881);
    let tracker = common::create_test_tracker().await;
    // Too short to carry a transaction id: no reply, rather than 19 bytes to a forged source.
    assert!(UdpServer::handle_packet(addr, &[0u8], &tracker, false).await.is_none());
    // Nor to an unknown action, though it names its transaction: see
    // test_udp_invalid_requests_get_no_answer.
    let mut unknown = 0i64.to_be_bytes().to_vec();
    unknown.extend_from_slice(&99i32.to_be_bytes());
    unknown.extend_from_slice(&4242i32.to_be_bytes());
    assert!(UdpServer::handle_packet(addr, &unknown, &tracker, false).await.is_none());

    // With keys on, a UDP scrape (which cannot carry one) is refused like an unkeyed HTTP scrape.
    let config = Arc::new(common::build_test_config(|config| config.tracker_config.keys_enabled = true));
    let tracker = Arc::new(TorrentTracker::new(config, false).await);
    let issued = UdpServer::get_connection_id(&addr).await;
    let mut scrape = issued.0.to_be_bytes().to_vec();
    scrape.extend_from_slice(&2i32.to_be_bytes());
    scrape.extend_from_slice(&7i32.to_be_bytes());
    scrape.extend_from_slice(&[0xAAu8; 20]);
    match UdpServer::handle_packet(addr, &scrape, &tracker, false).await {
        Some(Response::Error(error)) => assert_eq!(error.message, "unknown key", "the refusal keeps its reason"),
        other => panic!("expected an error reply, got {other:?}"),
    }
}

#[tokio::test]
async fn test_a_full_parse_queue_counts_the_packets_it_drops() {
    // Packets that do not fit the queue between the receive threads and the workers used to be
    // dropped with only a debug log line; `udp_queue_dropped` now counts them. No workers are
    // started, so nothing drains the queue.
    use smallvec::SmallVec;
    use torrust_actix::udp::enums::udp_reply::UdpReply;
    use torrust_actix::udp::structs::parse_pool::ParsePool;
    use torrust_actix::udp::structs::udp_packet::UdpPacket;

    let tracker = common::create_test_tracker().await;
    let socket = Arc::new(tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap());
    let pool = ParsePool::new(4, tracker.stats.clone());
    for port in 0..10u16 {
        pool.push(UdpPacket {
            remote_addr: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 1000 + port),
            data: SmallVec::from_slice(&[0u8; 16]),
            reply: UdpReply::Socket(socket.clone()),
        });
    }
    assert_eq!(pool.payload.len(), 4);
    assert_eq!(tracker.get_stats().udp_queue_dropped, 6);
}

/// One BEP 15 request/reply over a client socket; panics on a timeout.
fn udp_exchange(client: &std::net::UdpSocket, request: &[u8], reply: &mut [u8]) -> usize {
    client.send(request).unwrap();
    client.recv(reply).expect("no reply from the tracker")
}

#[test]
fn test_udp_server_answers_every_client_from_its_receive_threads() {
    // The default receive path answers in the receive loops themselves, one socket each with
    // SO_REUSEPORT. Many clients at once spread over those sockets; every request must still get
    // its own answer, from the server's address, and be counted once.
    use std::sync::atomic::{AtomicU32, Ordering};
    use torrust_actix::udp::udp::udp_service;

    const CLIENTS: u32 = 32;
    const ANNOUNCES: u32 = 50;
    let port = std::net::UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let server_addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port);
    let config = Arc::new(common::build_test_config(|config| {
        let udp = &mut config.udp_server[0];
        udp.enabled = true;
        udp.bind_address = server_addr.to_string();
        udp.udp_threads = 1;
        udp.worker_threads = 4;
    }));
    let main_runtime = tokio::runtime::Runtime::new().unwrap();
    let udp_runtime = Arc::new(tokio::runtime::Builder::new_multi_thread().worker_threads(4).enable_all().build().unwrap());
    let tracker = main_runtime.block_on(torrust_actix::tracker::structs::torrent_tracker::TorrentTracker::new(config.clone(), false));
    let tracker = Arc::new(tracker);
    let (shutdown, rx) = tokio::sync::watch::channel(false);
    main_runtime.block_on(udp_service(&config.udp_server[0], tracker.clone(), rx, udp_runtime.clone()));
    std::thread::sleep(std::time::Duration::from_millis(200));

    let info_hash = [7u8; 20];
    let transaction = AtomicU32::new(1);
    std::thread::scope(|scope| {
        for client_index in 0..CLIENTS {
            let transaction = &transaction;
            scope.spawn(move || {
                let client = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
                client.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
                client.connect(server_addr).unwrap();
                let mut reply = [0u8; 2048];

                let tx = transaction.fetch_add(1, Ordering::Relaxed);
                let mut connect = Vec::new();
                connect.extend_from_slice(&PROTOCOL_IDENTIFIER.to_be_bytes());
                connect.extend_from_slice(&0u32.to_be_bytes());
                connect.extend_from_slice(&tx.to_be_bytes());
                assert_eq!(udp_exchange(&client, &connect, &mut reply), 16);
                assert_eq!(reply[..8], [0, 0, 0, 0, tx.to_be_bytes()[0], tx.to_be_bytes()[1], tx.to_be_bytes()[2], tx.to_be_bytes()[3]]);
                let connection_id: [u8; 8] = reply[8..16].try_into().unwrap();

                for round in 0..ANNOUNCES {
                    let tx = transaction.fetch_add(1, Ordering::Relaxed);
                    let mut peer_id = [0u8; 20];
                    peer_id[..4].copy_from_slice(&client_index.to_be_bytes());
                    peer_id[4..8].copy_from_slice(&round.to_be_bytes());
                    let mut announce = Vec::new();
                    announce.extend_from_slice(&connection_id);
                    announce.extend_from_slice(&1u32.to_be_bytes());
                    announce.extend_from_slice(&tx.to_be_bytes());
                    announce.extend_from_slice(&info_hash);
                    announce.extend_from_slice(&peer_id);
                    announce.extend_from_slice(&0u64.to_be_bytes());
                    announce.extend_from_slice(&100u64.to_be_bytes());
                    announce.extend_from_slice(&0u64.to_be_bytes());
                    announce.extend_from_slice(&2u32.to_be_bytes());
                    announce.extend_from_slice(&0u32.to_be_bytes());
                    announce.extend_from_slice(&0u32.to_be_bytes());
                    announce.extend_from_slice(&5i32.to_be_bytes());
                    announce.extend_from_slice(&6881u16.to_be_bytes());
                    let len = udp_exchange(&client, &announce, &mut reply);
                    assert!(len >= 20, "short announce reply: {len} bytes");
                    assert_eq!(reply[..4], 1u32.to_be_bytes(), "not an announce reply");
                    assert_eq!(reply[4..8], tx.to_be_bytes(), "reply to another request");
                }

                // A connection id the tracker never issued is refused, not answered as an
                // announce: the anti-spoofing check still runs on this path.
                let mut forged = connect.clone();
                forged[..8].copy_from_slice(&u64::from_be_bytes(connection_id).wrapping_add(1).to_be_bytes());
                forged[8..12].copy_from_slice(&1u32.to_be_bytes());
                forged.resize(98, 0);
                client.send(&forged).unwrap();
                client.set_read_timeout(Some(std::time::Duration::from_millis(300))).unwrap();
                assert!(client.recv(&mut reply).is_err(), "a forged connection id must get no answer");
            });
        }
    });

    let stats = tracker.get_stats();
    assert_eq!(stats.udp4_connections_handled, CLIENTS as i64);
    assert_eq!(stats.udp4_announces_handled, (CLIENTS * ANNOUNCES) as i64);
    assert_eq!(stats.peers, (CLIENTS * ANNOUNCES) as i64);
    assert_eq!(stats.udp_queue_dropped, 0);
    shutdown.send(true).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(100));
    if let Ok(udp_runtime) = Arc::try_unwrap(udp_runtime) {
        udp_runtime.shutdown_background();
    }
    main_runtime.shutdown_background();
}

#[test]
fn test_a_standalone_server_answers_cloudflare_spp_with_the_header() {
    // Cloudflare: "your origin must also prepend packets meant for the client with the same
    // header". The tracker records the client from the header and echoes the header back.
    use torrust_actix::udp::udp::{udp_service, SPP_MAGIC};

    let port = std::net::UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let server_addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port);
    let config = Arc::new(common::build_test_config(|config| {
        let udp = &mut config.udp_server[0];
        udp.enabled = true;
        udp.bind_address = server_addr.to_string();
        udp.worker_threads = 2;
        udp.simple_proxy_protocol = true;
        udp.proxy_addresses = vec![IpAddr::V4(Ipv4Addr::LOCALHOST).into()];
    }));
    let main_runtime = tokio::runtime::Runtime::new().unwrap();
    let udp_runtime = Arc::new(tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap());
    let tracker = Arc::new(main_runtime.block_on(torrust_actix::tracker::structs::torrent_tracker::TorrentTracker::new(config.clone(), false)));
    let (shutdown, rx) = tokio::sync::watch::channel(false);
    main_runtime.block_on(udp_service(&config.udp_server[0], tracker.clone(), rx, udp_runtime.clone()));

    let client = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    client.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
    client.connect(server_addr).unwrap();
    let mut header = Vec::new();
    header.extend_from_slice(&SPP_MAGIC.to_be_bytes());
    header.extend_from_slice(&Ipv4Addr::new(10, 9, 8, 7).to_ipv6_mapped().octets());
    header.extend_from_slice(&Ipv4Addr::new(192, 0, 2, 1).to_ipv6_mapped().octets());
    header.extend_from_slice(&51413u16.to_be_bytes());
    header.extend_from_slice(&6969u16.to_be_bytes());
    let mut reply = [0u8; 2048];

    let mut connect = header.clone();
    connect.extend_from_slice(&PROTOCOL_IDENTIFIER.to_be_bytes());
    connect.extend_from_slice(&0u32.to_be_bytes());
    connect.extend_from_slice(&77u32.to_be_bytes());
    let len = udp_exchange(&client, &connect, &mut reply);
    assert_eq!(len, header.len() + 16);
    assert_eq!(reply[..header.len()], header[..], "the reply starts with the header it answers");
    assert_eq!(reply[header.len()..header.len() + 8], [0, 0, 0, 0, 0, 0, 0, 77]);
    let connection_id: [u8; 8] = reply[header.len() + 8..header.len() + 16].try_into().unwrap();

    let info_hash = [3u8; 20];
    let mut announce = header.clone();
    announce.extend_from_slice(&connection_id);
    announce.extend_from_slice(&1u32.to_be_bytes());
    announce.extend_from_slice(&78u32.to_be_bytes());
    announce.extend_from_slice(&info_hash);
    announce.extend_from_slice(&[5u8; 20]);
    announce.extend_from_slice(&0u64.to_be_bytes());
    announce.extend_from_slice(&100u64.to_be_bytes());
    announce.extend_from_slice(&0u64.to_be_bytes());
    announce.extend_from_slice(&2u32.to_be_bytes());
    announce.extend_from_slice(&0u32.to_be_bytes());
    announce.extend_from_slice(&0u32.to_be_bytes());
    announce.extend_from_slice(&10i32.to_be_bytes());
    announce.extend_from_slice(&6881u16.to_be_bytes());
    let len = udp_exchange(&client, &announce, &mut reply);
    assert!(len >= header.len() + 20);
    assert_eq!(reply[..header.len()], header[..]);
    assert_eq!(reply[header.len()..header.len() + 4], 1u32.to_be_bytes());

    let torrent = tracker.get_torrent(torrust_actix::tracker::structs::info_hash::InfoHash(info_hash)).unwrap();
    let peer = torrent.peers.values().next().unwrap();
    assert_eq!(peer.peer_addr.ip(), IpAddr::V4(Ipv4Addr::new(10, 9, 8, 7)), "the peer is the client in the header, not the proxy");

    // Without a header the same server answers plainly.
    let mut plain = [0u8; 16];
    plain[..8].copy_from_slice(&PROTOCOL_IDENTIFIER.to_be_bytes());
    plain[12..].copy_from_slice(&79u32.to_be_bytes());
    let len = udp_exchange(&client, &plain, &mut reply);
    assert_eq!(len, 16);
    assert_eq!(reply[..8], [0, 0, 0, 0, 0, 0, 0, 79]);

    shutdown.send(true).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(100));
    if let Ok(udp_runtime) = Arc::try_unwrap(udp_runtime) {
        udp_runtime.shutdown_background();
    }
    main_runtime.shutdown_background();
}

#[tokio::test]
async fn test_no_connection_id_looks_like_a_spp_header() {
    // A direct client's announce starts with its connection id; one starting with the SPP magic
    // would be taken for a Cloudflare proxy header and misread. About 1 in 65,536 raw ids does,
    // so 400,000 addresses would meet several.
    use torrust_actix::udp::structs::udp_server::UdpServer;
    use torrust_actix::udp::udp::has_spp_magic;

    for i in 0..400_000u32 {
        let address = SocketAddr::new(IpAddr::V4(Ipv4Addr::from(i.wrapping_mul(2_654_435_761))), (i % 60_000) as u16 + 1024);
        let connection_id = UdpServer::get_connection_id(&address).await;
        assert!(!has_spp_magic(&connection_id.0.to_be_bytes()), "connection id {:016x} for {address} starts with the SPP magic", connection_id.0);
        assert!(UdpServer::connection_id_valid(&address, connection_id));
    }
}

#[tokio::test]
async fn test_udp_announce_carries_the_dht_hint_first() {
    use torrust_actix::tracker::structs::torrent_tracker::TorrentTracker;
    use torrust_actix::udp::structs::udp_server::UdpServer;

    let config = Arc::new(common::build_test_config(|c| {
        c.dht_server[0].enabled = true;
        c.dht_server[0].peer_hint_address = "198.51.100.1:6881".to_string();
        c.dht_server[0].peer_hint_one_in = 1;
    }));
    let tracker = Arc::new(TorrentTracker::new(config, false).await);
    let addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(192, 0, 2, 13)), 6881);
    let issued = UdpServer::get_connection_id(&addr).await;
    let response = UdpServer::handle_packet(addr, &build_announce_packet(issued.0, None), &tracker, false).await.unwrap();
    let Response::AnnounceIpv4(announce) = response else { panic!("{response:?}") };
    assert_eq!(announce.peers.len(), 1, "the swarm has only the client, which is never sent itself");
    assert_eq!(announce.peers[0].ip_address, Ipv4Addr::new(198, 51, 100, 1));
    assert_eq!(announce.peers[0].port.0, 6881);
    assert_eq!((announce.seeders.0, announce.leechers.0), (0, 1), "the hint is not counted");
}

#[tokio::test]
async fn test_udp_ipv4_mapped_client_is_an_ipv4_peer() {
    // An IPv4 client of a `[::]` socket arrives as ::ffff:a.b.c.d. It must be stored and answered
    // as IPv4: 18-byte IPv6 peer entries on an IPv4 connection are misread by clients.
    use torrust_actix::tracker::structs::info_hash::InfoHash;
    use torrust_actix::tracker::structs::torrent_tracker::TorrentTracker;
    use torrust_actix::udp::structs::udp_server::UdpServer;

    let tracker = Arc::new(TorrentTracker::new(Arc::new(common::build_test_config(|_| {})), false).await);
    let mapped = SocketAddr::new(IpAddr::V6(Ipv4Addr::new(192, 0, 2, 20).to_ipv6_mapped()), 6881);
    // The connect request goes through the same path, so its id is the IPv4 address's.
    let mut connect = PROTOCOL_IDENTIFIER.to_be_bytes().to_vec();
    connect.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 1]);
    let Some(Response::Connect(connected)) = UdpServer::handle_packet(mapped, &connect, &tracker, false).await else { panic!("connect not answered") };
    let issued = connected.connection_id;
    let response = UdpServer::handle_packet(mapped, &build_announce_packet(issued.0, None), &tracker, false).await.unwrap();
    assert!(matches!(response, Response::AnnounceIpv4(_)), "{response:?}");
    let torrent = tracker.get_torrent(InfoHash([0xAA; 20])).unwrap();
    assert_eq!(torrent.peers.values().next().unwrap().peer_addr.ip(), IpAddr::V4(Ipv4Addr::new(192, 0, 2, 20)));
}

#[tokio::test]
async fn test_udp_checks_the_key_before_the_whitelist() {
    // As over HTTP: a client without a key learns nothing about what is listed.
    use torrust_actix::tracker::structs::torrent_tracker::TorrentTracker;
    use torrust_actix::udp::structs::udp_server::UdpServer;
    let config = Arc::new(common::build_test_config(|config| {
        config.tracker_config.keys_enabled = true;
        config.tracker_config.whitelist_enabled = true;
    }));
    let tracker = Arc::new(TorrentTracker::new(config, false).await);
    let addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(192, 0, 2, 21)), 6881);
    let issued = UdpServer::get_connection_id(&addr).await;
    match UdpServer::handle_packet(addr, &build_announce_packet(issued.0, None), &tracker, false).await {
        Some(Response::Error(error)) => assert_eq!(error.message, "unknown key"),
        other => panic!("expected an error reply, got {other:?}"),
    }
}
