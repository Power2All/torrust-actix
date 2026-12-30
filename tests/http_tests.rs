mod common;

use actix_web::{
    test,
    App
};
use std::net::IpAddr;
use std::sync::Arc;
use torrust_actix::http::http::{
    http_service_cors,
    http_service_routes
};
use torrust_actix::http::structs::http_service_data::HttpServiceData;

fn is_failure_response(body: &[u8]) -> bool {
    body.windows(14).any(|w| w == b"failure reason")
}

fn response_has_key(body: &[u8], needle: &[u8]) -> bool {
    body.windows(needle.len()).any(|w| w == needle)
}

macro_rules! make_app {
    ($rtctorrent:expr) => {{
        let tracker = common::create_test_tracker().await;
        let http_config = Arc::new(
            common::create_test_http_config_with_rtctorrent($rtctorrent)
                .as_ref()
                .clone(),
        );
        let app = test::init_service(
            App::new()
                .wrap(http_service_cors())
                .configure(http_service_routes(Arc::new(HttpServiceData {
                    torrent_tracker: tracker.clone(),
                    http_trackers_config: http_config,
                }))),
        )
        .await;
        (app, tracker)
    }};
}

#[actix_web::test]
async fn test_http_announce_endpoint() {
    let tracker: common::TestTracker = common::create_test_tracker().await;
    let http_config = std::sync::Arc::new(common::create_test_http_config().as_ref().clone());
    let app = test::init_service(
        App::new()
            .wrap(http_service_cors())
            .configure(http_service_routes(std::sync::Arc::new(HttpServiceData {
                torrent_tracker: tracker.clone(),
                http_trackers_config: http_config,
            }))),
    )
    .await;
    let info_hash = common::random_info_hash();
    let peer_id = common::random_peer_id();
    let req = test::TestRequest::get()
        .uri(&format!(
            "/announce?info_hash={}&peer_id={}&port=6881&uploaded=0&downloaded=0&left=1000",
            hex::encode(info_hash.0),
            hex::encode(peer_id.0)
        ))
        .to_request();
    let resp = test::call_service(&app, req).await;
    assert!(resp.status().is_success() || resp.status().is_client_error(),
            "Announce endpoint should respond");
}

#[actix_web::test]
async fn test_http_scrape_endpoint() {
    let tracker: common::TestTracker = common::create_test_tracker().await;
    let http_config = std::sync::Arc::new(common::create_test_http_config().as_ref().clone());
    let app = test::init_service(
        App::new()
            .wrap(http_service_cors())
            .configure(http_service_routes(std::sync::Arc::new(HttpServiceData {
                torrent_tracker: tracker.clone(),
                http_trackers_config: http_config,
            }))),
    )
    .await;
    let info_hash = common::random_info_hash();
    let req = test::TestRequest::get()
        .uri(&format!("/scrape?info_hash={}", hex::encode(info_hash.0)))
        .to_request();
    let resp = test::call_service(&app, req).await;
    assert!(resp.status().is_success() || resp.status().is_client_error(),
            "Scrape endpoint should respond");
}

#[actix_web::test]
async fn scrape_without_a_key_is_refused_when_keys_are_enabled() {
    let config = Arc::new(common::build_test_config(|config| {
        config.tracker_config.keys_enabled = true;
    }));
    let tracker = Arc::new(
        torrust_actix::tracker::structs::torrent_tracker::TorrentTracker::new(config, false).await,
    );
    let http_config = Arc::new(common::create_test_http_config().as_ref().clone());
    let app = test::init_service(
        App::new()
            .wrap(http_service_cors())
            .configure(http_service_routes(Arc::new(HttpServiceData {
                torrent_tracker: tracker.clone(),
                http_trackers_config: http_config,
            }))),
    )
    .await;
    let info_hash = common::random_info_hash();

    // `/announce` already answers "missing key" in this mode; `/scrape` used to report swarm
    // sizes for any info-hash to anyone, which is the whole thing keys exist to prevent.
    let peer: std::net::SocketAddr = "127.0.0.1:12345".parse().unwrap();
    let req = test::TestRequest::get()
        .uri(&format!("/scrape?info_hash={}", hex::encode(info_hash.0)))
        .peer_addr(peer)
        .to_request();
    let body = test::call_and_read_body(&app, req).await;
    assert!(
        response_has_key(&body, b"missing key"),
        "got {:?}",
        String::from_utf8_lossy(&body)
    );

    // The keyed route still reaches key validation rather than being swallowed by the guard.
    let req = test::TestRequest::get()
        .uri(&format!(
            "/{}/scrape?info_hash={}",
            "a".repeat(40),
            hex::encode(info_hash.0)
        ))
        .peer_addr(peer)
        .to_request();
    let body = test::call_and_read_body(&app, req).await;
    assert!(
        response_has_key(&body, b"unknown key"),
        "got {:?}",
        String::from_utf8_lossy(&body)
    );
}

#[actix_web::test]
async fn test_http_cors_headers() {
    let tracker: common::TestTracker = common::create_test_tracker().await;
    let http_config = std::sync::Arc::new(common::create_test_http_config().as_ref().clone());
    let app = test::init_service(
        App::new()
            .wrap(http_service_cors())
            .configure(http_service_routes(std::sync::Arc::new(HttpServiceData {
                torrent_tracker: tracker,
                http_trackers_config: http_config,
            }))),
    )
    .await;
    let req = test::TestRequest::default()
        .method(actix_web::http::Method::OPTIONS)
        .uri("/announce")
        .insert_header(("Origin", "http://localhost"))
        .insert_header(("Access-Control-Request-Method", "GET"))
        .to_request();
    let resp = test::call_service(&app, req).await;
    assert!(resp.headers().contains_key("access-control-allow-origin") ||
            resp.headers().contains_key("access-control-allow-methods"),
            "CORS headers should be present");
}

#[actix_web::test]
async fn test_http_invalid_endpoint() {
    let tracker: common::TestTracker = common::create_test_tracker().await;
    let http_config = std::sync::Arc::new(common::create_test_http_config().as_ref().clone());
    let app = test::init_service(
        App::new()
            .wrap(http_service_cors())
            .configure(http_service_routes(std::sync::Arc::new(HttpServiceData {
                torrent_tracker: tracker,
                http_trackers_config: http_config,
            }))),
    )
    .await;
    let req = test::TestRequest::get()
        .uri("/nonexistent")
        .peer_addr("127.0.0.1:12345".parse().unwrap())
        .to_request();
    let resp = test::call_service(&app, req).await;
    assert!(resp.status().is_client_error(), "Should return 404 for invalid endpoint");
}

#[actix_web::test]
async fn test_http_announce_with_ipv6() {
    let tracker: common::TestTracker = common::create_test_tracker().await;
    let info_hash = common::random_info_hash();
    let peer_id = common::random_peer_id();
    let ipv6_peer = common::create_test_peer(
        peer_id,
        IpAddr::V6("2001:db8::1".parse().unwrap()),
        6881,
    );
    tracker.add_torrent_peer(info_hash, peer_id, ipv6_peer, false);
    let result = tracker.get_torrent_peers(
        info_hash,
        0,
        torrust_actix::tracker::enums::torrent_peers_type::TorrentPeersType::IPv6,
        None,
    );
    assert!(result.is_some());
    let peers = result.unwrap();
    assert_eq!(peers.peers_ipv6.len(), 1, "Should have 1 IPv6 peer");
}

#[actix_web::test]
async fn test_http_server_cleanup_optimization() {
    let tracker: common::TestTracker = common::create_test_tracker().await;
    let http_config = std::sync::Arc::new(common::create_test_http_config().as_ref().clone());
    let service_data = std::sync::Arc::new(HttpServiceData {
        torrent_tracker: tracker.clone(),
        http_trackers_config: http_config.clone(),
    });
    let app = test::init_service(
        App::new()
            .wrap(http_service_cors())
            .configure(http_service_routes(service_data)),
    )
    .await;
    let req = test::TestRequest::get()
        .uri("/scrape")
        .to_request();
    let resp = test::call_service(&app, req).await;
    assert!(resp.status().is_success() || resp.status().is_client_error(),
            "Refactored server should work correctly");
}

#[actix_web::test]
async fn test_rtc_disabled_rejects_rtctorrent_request() {
    let (app, _tracker) = make_app!(false);
    let info_hash = common::random_info_hash();
    let peer_id   = common::random_peer_id();
    let req = test::TestRequest::get()
        .uri(&format!(
            "/announce?info_hash={}&peer_id={}&port=6881&uploaded=0&downloaded=0&left=0&compact=1&rtctorrent=1",
            common::percent_encode(&info_hash.0),
            common::percent_encode(&peer_id.0),
        ))
        .peer_addr("127.0.0.1:0".parse().unwrap())
        .to_request();
    let resp = test::call_service(&app, req).await;
    let body = test::read_body(resp).await;
    assert!(is_failure_response(&body), "RTC request with rtctorrent=false config should return failure");
    assert!(body.windows(22).any(|w| w == b"rtctorrent not enabled"),
            "Failure reason should say 'rtctorrent not enabled'");
}

#[actix_web::test]
async fn test_standard_announce_unaffected_by_rtctorrent_flag() {
    for rtctorrent_flag in [false, true] {
        let (app, _tracker) = make_app!(rtctorrent_flag);
        let info_hash = common::random_info_hash();
        let peer_id   = common::random_peer_id();
        let req = test::TestRequest::get()
            .uri(&format!(
                "/announce?info_hash={}&peer_id={}&port=6881&uploaded=0&downloaded=0&left=1000&compact=1",
                common::percent_encode(&info_hash.0),
                common::percent_encode(&peer_id.0),
            ))
            .peer_addr("127.0.0.1:0".parse().unwrap())
            .to_request();
        let resp = test::call_service(&app, req).await;
        let body = test::read_body(resp).await;
        assert!(
            !is_failure_response(&body),
            "Standard announce should succeed regardless of rtctorrent config (flag={})", rtctorrent_flag
        );
        assert!(response_has_key(&body, b"interval"), "Standard response must contain 'interval'");
    }
}

#[actix_web::test]
async fn test_rtc_enabled_seeder_announce_returns_rtc_fields() {
    let (app, _tracker) = make_app!(true);
    let info_hash = common::random_info_hash();
    let peer_id   = common::random_peer_id();
    let offer     = "v=0\r\no=- 1 1 IN IP4 127.0.0.1\r\ns=offer\r\n";
    let encoded_offer = common::percent_encode(offer.as_bytes());
    let req = test::TestRequest::get()
        .uri(&format!(
            "/announce?info_hash={}&peer_id={}&port=6881&uploaded=0&downloaded=0&left=0&compact=1&rtctorrent=1&rtcoffer={}",
            common::percent_encode(&info_hash.0),
            common::percent_encode(&peer_id.0),
            encoded_offer,
        ))
        .peer_addr("127.0.0.1:0".parse().unwrap())
        .to_request();
    let resp = test::call_service(&app, req).await;
    let body = test::read_body(resp).await;
    assert!(!is_failure_response(&body), "RTC seeder announce should succeed");
    assert!(response_has_key(&body, b"rtc_peers"),   "Response must contain 'rtc_peers'");
    assert!(response_has_key(&body, b"rtc_answers"), "Response must contain 'rtc_answers'");
    assert!(response_has_key(&body, b"rtc interval"), "Response must contain 'rtc interval'");
}

#[actix_web::test]
async fn test_rtc_leecher_receives_seeder_offer() {
    let (app, _tracker) = make_app!(true);
    let info_hash  = common::random_info_hash();
    let seeder_id  = common::random_peer_id();
    let leecher_id = common::random_peer_id();
    let offer      = "v=0\r\no=- 1 1 IN IP4 127.0.0.1\r\ns=offer\r\n";
    let req = test::TestRequest::get()
        .uri(&format!(
            "/announce?info_hash={}&peer_id={}&port=6881&uploaded=0&downloaded=0&left=0&compact=1&rtctorrent=1&rtcoffer={}",
            common::percent_encode(&info_hash.0),
            common::percent_encode(&seeder_id.0),
            common::percent_encode(offer.as_bytes()),
        ))
        .peer_addr("127.0.0.1:0".parse().unwrap())
        .to_request();
    test::call_service(&app, req).await;
    let req = test::TestRequest::get()
        .uri(&format!(
            "/announce?info_hash={}&peer_id={}&port=6882&uploaded=0&downloaded=0&left=1000&compact=1&rtctorrent=1&rtcrequest=1",
            common::percent_encode(&info_hash.0),
            common::percent_encode(&leecher_id.0),
        ))
        .peer_addr("127.0.0.1:0".parse().unwrap())
        .to_request();
    let resp = test::call_service(&app, req).await;
    let body = test::read_body(resp).await;
    assert!(!is_failure_response(&body), "Leecher announce should succeed");
    assert!(response_has_key(&body, b"rtc_peers"), "Leecher response must contain 'rtc_peers'");
    assert!(
        body.windows(20).any(|w| w == seeder_id.0),
        "Seeder peer_id should appear inside rtc_peers list"
    );
}

#[actix_web::test]
async fn test_rtc_seeder_receives_leecher_answer() {
    let (app, _tracker) = make_app!(true);
    let info_hash  = common::random_info_hash();
    let seeder_id  = common::random_peer_id();
    let leecher_id = common::random_peer_id();
    let offer  = "v=0\r\ns=offer\r\n";
    let answer = "v=0\r\ns=answer\r\n";
    let req = test::TestRequest::get()
        .uri(&format!(
            "/announce?info_hash={}&peer_id={}&port=6881&uploaded=0&downloaded=0&left=0&compact=1&rtctorrent=1&rtcoffer={}",
            common::percent_encode(&info_hash.0),
            common::percent_encode(&seeder_id.0),
            common::percent_encode(offer.as_bytes()),
        ))
        .peer_addr("127.0.0.1:0".parse().unwrap())
        .to_request();
    test::call_service(&app, req).await;
    let seeder_hex = hex::encode(seeder_id.0);
    let req = test::TestRequest::get()
        .uri(&format!(
            "/announce?info_hash={}&peer_id={}&port=6882&uploaded=0&downloaded=0&left=1000&compact=1&rtctorrent=1&rtcanswer={}&rtcanswerfor={}",
            common::percent_encode(&info_hash.0),
            common::percent_encode(&leecher_id.0),
            common::percent_encode(answer.as_bytes()),
            seeder_hex,
        ))
        .peer_addr("127.0.0.1:0".parse().unwrap())
        .to_request();
    test::call_service(&app, req).await;
    let req = test::TestRequest::get()
        .uri(&format!(
            "/announce?info_hash={}&peer_id={}&port=6881&uploaded=0&downloaded=0&left=0&compact=1&rtctorrent=1",
            common::percent_encode(&info_hash.0),
            common::percent_encode(&seeder_id.0),
        ))
        .peer_addr("127.0.0.1:0".parse().unwrap())
        .to_request();
    let resp = test::call_service(&app, req).await;
    let body = test::read_body(resp).await;
    assert!(!is_failure_response(&body), "Seeder poll should succeed");
    assert!(response_has_key(&body, b"rtc_answers"), "Response must contain 'rtc_answers'");
    assert!(
        body.windows(20).any(|w| w == leecher_id.0),
        "Leecher peer_id should appear inside rtc_answers list"
    );
}

#[actix_web::test]
async fn test_rtc_answers_consumed_after_poll() {
    let (app, _tracker) = make_app!(true);
    let info_hash  = common::random_info_hash();
    let seeder_id  = common::random_peer_id();
    let leecher_id = common::random_peer_id();
    let req = test::TestRequest::get()
        .uri(&format!(
            "/announce?info_hash={}&peer_id={}&port=6881&uploaded=0&downloaded=0&left=0&compact=1&rtctorrent=1&rtcoffer={}",
            common::percent_encode(&info_hash.0),
            common::percent_encode(&seeder_id.0),
            common::percent_encode(b"v=0\r\ns=offer\r\n"),
        ))
        .peer_addr("127.0.0.1:0".parse().unwrap())
        .to_request();
    test::call_service(&app, req).await;
    let req = test::TestRequest::get()
        .uri(&format!(
            "/announce?info_hash={}&peer_id={}&port=6882&uploaded=0&downloaded=0&left=1000&compact=1&rtctorrent=1&rtcanswer={}&rtcanswerfor={}",
            common::percent_encode(&info_hash.0),
            common::percent_encode(&leecher_id.0),
            common::percent_encode(b"v=0\r\ns=answer\r\n"),
            hex::encode(seeder_id.0),
        ))
        .peer_addr("127.0.0.1:0".parse().unwrap())
        .to_request();
    test::call_service(&app, req).await;
    let req = test::TestRequest::get()
        .uri(&format!(
            "/announce?info_hash={}&peer_id={}&port=6881&uploaded=0&downloaded=0&left=0&compact=1&rtctorrent=1",
            common::percent_encode(&info_hash.0),
            common::percent_encode(&seeder_id.0),
        ))
        .peer_addr("127.0.0.1:0".parse().unwrap())
        .to_request();
    let resp = test::call_service(&app, req).await;
    let body = test::read_body(resp).await;
    assert!(
        body.windows(20).any(|w| w == leecher_id.0),
        "First poll: leecher answer should be present"
    );
    let req = test::TestRequest::get()
        .uri(&format!(
            "/announce?info_hash={}&peer_id={}&port=6881&uploaded=0&downloaded=0&left=0&compact=1&rtctorrent=1",
            common::percent_encode(&info_hash.0),
            common::percent_encode(&seeder_id.0),
        ))
        .peer_addr("127.0.0.1:0".parse().unwrap())
        .to_request();
    let resp = test::call_service(&app, req).await;
    let body = test::read_body(resp).await;
    assert!(
        !body.windows(20).any(|w| w == leecher_id.0),
        "Second poll: leecher answer should be consumed and absent"
    );
}

#[actix_web::test]
async fn test_announce_without_user_key_refused_when_users_enabled() {
    // `/announce`, and `/{key}/announce` with keys enabled, carry no user key and used to be
    // served anyway; UDP already refused them.
    use torrust_actix::tracker::structs::torrent_tracker::TorrentTracker;
    for keys_enabled in [false, true] {
        let config = Arc::new(common::build_test_config(|c| {
            c.tracker_config.users_enabled = true;
            c.tracker_config.keys_enabled = keys_enabled;
        }));
        let tracker = Arc::new(TorrentTracker::new(config, false).await);
        let access_key = common::random_info_hash();
        tracker.add_key_absolute(access_key, 0);
        let app = test::init_service(App::new().configure(http_service_routes(Arc::new(HttpServiceData {
            torrent_tracker: tracker,
            http_trackers_config: common::create_test_http_config(),
        })))).await;
        let query = format!(
            "announce?info_hash={}&peer_id={}&port=6881&uploaded=0&downloaded=0&left=1000&compact=1",
            common::percent_encode(&common::random_info_hash().0),
            common::percent_encode(&common::random_peer_id().0),
        );
        let paths = if keys_enabled { vec![format!("/{access_key}/{query}")] } else { vec![format!("/{query}")] };
        for path in paths {
            let req = test::TestRequest::get().uri(&path).peer_addr("127.0.0.1:0".parse().unwrap()).to_request();
            let body = test::read_body(test::call_service(&app, req).await).await;
            assert!(response_has_key(&body, b"unknown user key"), "{path} must be refused without a user key");
        }
    }
}

#[actix_web::test]
async fn test_user_stats_are_credited_over_http() {
    // The HTTP route resolved the key but handed the key itself on as the user id, so the user
    // was never found and nothing was credited. The only peer stopping also drops the torrent,
    // which used to skip the credit as well.
    use std::collections::BTreeMap;
    use torrust_actix::tracker::structs::torrent_tracker::TorrentTracker;
    use torrust_actix::tracker::structs::user_entry_item::UserEntryItem;
    use torrust_actix::tracker::structs::user_id::UserId;
    let config = Arc::new(common::build_test_config(|c| c.tracker_config.users_enabled = true));
    let tracker = Arc::new(TorrentTracker::new(config, false).await);
    let (user_id, user_key) = (UserId([1; 20]), UserId([0x12; 20]));
    tracker.add_user(user_id, UserEntryItem {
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
    let app = test::init_service(App::new().configure(http_service_routes(Arc::new(HttpServiceData {
        torrent_tracker: tracker.clone(),
        http_trackers_config: common::create_test_http_config(),
    })))).await;
    let info_hash = common::percent_encode(&common::random_info_hash().0);
    let peer_id = common::percent_encode(&common::random_peer_id().0);
    for (event, uploaded, downloaded) in [("started", 0, 0), ("stopped", 500, 300)] {
        let req = test::TestRequest::get()
            .uri(&format!("/{}/announce?info_hash={info_hash}&peer_id={peer_id}&port=6881&uploaded={uploaded}&downloaded={downloaded}&left=1000&compact=1&event={event}", hex::encode(user_key.0)))
            .peer_addr("127.0.0.1:0".parse().unwrap())
            .to_request();
        let body = test::read_body(test::call_service(&app, req).await).await;
        assert!(!is_failure_response(&body), "{event}: {}", String::from_utf8_lossy(&body));
    }
    let user = tracker.get_user(user_id).unwrap();
    assert_eq!((user.uploaded, user.downloaded), (500, 300));
}

#[actix_web::test]
async fn test_dictionary_peer_list_follows_bep3() {
    // `peer id` is the raw 20 bytes (it went out as 40 hex characters), and `no_peer_id` drops it.
    let (app, tracker) = make_app!(false);
    let info_hash = common::random_info_hash();
    let seed_id = common::random_peer_id();
    let mut seed = common::create_test_peer(seed_id, "10.0.0.7".parse().unwrap(), 6881);
    seed.left = torrust_actix::common::structs::number_of_bytes::NumberOfBytes(0);
    tracker.add_torrent_peer(info_hash, seed_id, seed, false);
    for (extra, expect_id) in [("", true), ("&no_peer_id=1", false)] {
        let req = test::TestRequest::get()
            .uri(&format!(
                "/announce?info_hash={}&peer_id={}&port=6881&uploaded=0&downloaded=0&left=1000&compact=0{extra}",
                common::percent_encode(&info_hash.0),
                common::percent_encode(&common::random_peer_id().0),
            ))
            .peer_addr("127.0.0.1:0".parse().unwrap())
            .to_request();
        let body = test::read_body(test::call_service(&app, req).await).await;
        let raw = [b"7:peer id20:".as_slice(), &seed_id.0].concat();
        assert_eq!(response_has_key(&body, &raw), expect_id, "{extra}");
        assert!(!response_has_key(&body, hex::encode(seed_id.0).as_bytes()), "never as hex");
    }
}

#[actix_web::test]
async fn test_rtc_offers_are_capped_by_numwant() {
    let (app, tracker) = make_app!(true);
    let info_hash = common::random_info_hash();
    for i in 0..15u8 {
        let seed_id = common::random_peer_id();
        let seed = common::create_rtc_peer(seed_id, std::net::IpAddr::from([10, 0, 0, i]), 6881, Some(format!("v=0 offer {i}")), 0);
        tracker.add_torrent_peer(info_hash, seed_id, seed, false);
    }
    // At most `numwant`, and never more than 10: each offer is up to 8 KiB.
    for (numwant, expected) in [(2, 2), (50, torrust_actix::http::http::MAX_RTC_OFFERS)] {
        let req = test::TestRequest::get()
            .uri(&format!(
                "/announce?info_hash={}&peer_id={}&port=6881&uploaded=0&downloaded=0&left=100&compact=1&rtctorrent=1&rtcrequest=1&numwant={numwant}",
                common::percent_encode(&info_hash.0),
                common::percent_encode(&common::random_peer_id().0),
            ))
            .peer_addr("127.0.0.1:0".parse().unwrap())
            .to_request();
        let body = test::read_body(test::call_service(&app, req).await).await;
        assert_eq!(body.windows(9).filter(|w| w == b"sdp_offer").count(), expected, "numwant={numwant}");
    }
}

#[actix_web::test]
async fn test_rtc_seed_signalling_cannot_be_taken_over_with_its_peer_id() {
    // Every leecher is sent the seeds' peer ids. Announcing with one from another address must
    // neither replace that seed's offer nor collect the answers queued for it, which carry the
    // answering leechers' addresses.
    let (app, tracker) = make_app!(true);
    let info_hash = common::random_info_hash();
    let seed_id = common::random_peer_id();
    let announce = |from: &str, offer: &str| test::TestRequest::get()
        .uri(&format!(
            "/announce?info_hash={}&peer_id={}&port=6881&uploaded=0&downloaded=0&left=0&compact=1&rtctorrent=1&rtcoffer={offer}",
            common::percent_encode(&info_hash.0),
            common::percent_encode(&seed_id.0),
        ))
        .peer_addr(from.parse().unwrap())
        .to_request();
    test::read_body(test::call_service(&app, announce("127.0.0.1:0", "GOODOFFER")).await).await;
    assert!(tracker.store_rtc_answer(info_hash, seed_id, common::random_peer_id(), "LEECHERANSWER"));

    let body = test::read_body(test::call_service(&app, announce("127.0.0.2:0", "EVILOFFER")).await).await;
    assert!(!body.windows(13).any(|w| w == b"LEECHERANSWER"), "the answers went to another client");
    let seeds = tracker.get_rtctorrent_peers(info_hash, false, common::random_peer_id()).rtc_seeds;
    assert_eq!(seeds[&seed_id].rtc_sdp_offer().as_deref(), Some("GOODOFFER"), "the offer was replaced");

    let body = test::read_body(test::call_service(&app, announce("127.0.0.1:0", "GOODOFFER")).await).await;
    assert!(body.windows(13).any(|w| w == b"LEECHERANSWER"), "the seed itself still gets them");
}

/// The query parser before it borrowed from the query string, kept as the reference the current
/// one must match: every key and value owned, otherwise the same steps.
fn reference_parse_query(query: &str) -> Result<std::collections::HashMap<String, Vec<Vec<u8>>>, String> {
    use torrust_actix::security::security::{MAX_PERCENT_DECODED_SIZE, MAX_QUERY_STRING_LENGTH};
    let mut queries: std::collections::HashMap<String, Vec<Vec<u8>>> = std::collections::HashMap::new();
    if query.len() > MAX_QUERY_STRING_LENGTH {
        return Err("too long".into());
    }
    for query_item in query.split('&') {
        if query_item.is_empty() {
            continue;
        }
        let (key_name_raw, value_data_raw) = query_item.split_once('=').unwrap_or((query_item, ""));
        let key_name = if key_name_raw.contains('%') {
            percent_encoding::percent_decode_str(key_name_raw).decode_utf8_lossy().to_lowercase()
        } else {
            key_name_raw.to_ascii_lowercase()
        };
        if key_name.is_empty() {
            continue;
        }
        let value_data = if value_data_raw.contains('%') {
            percent_encoding::percent_decode_str(value_data_raw).collect::<Vec<u8>>()
        } else {
            value_data_raw.as_bytes().to_vec()
        };
        if value_data.len() > MAX_PERCENT_DECODED_SIZE {
            return Err("value too big".into());
        }
        queries.entry(key_name).or_default().push(value_data);
    }
    Ok(queries)
}

#[actix_web::test]
async fn test_query_parser_matches_the_reference_on_random_input() {
    // Random query strings built from the characters that matter to the parser: separators,
    // escapes (valid, truncated and invalid), mixed case, multi-byte UTF-8 and repeated keys.
    use rand::RngExt;
    use torrust_actix::common::common::parse_query;
    let pieces = ["&", "=", "%", "%2", "%41", "%e2%82%ac", "%ZZ", "%00", "%ff", "info_hash", "INFO_hash",
        "peer_id", "Port", "a", "Z", "0", "9", "+", "€", "é", "-", "_", ".", "~", "%26", "%3D", "%25"];
    let mut rng = rand::rng();
    for round in 0..200_000 {
        let len = rng.random_range(0..40);
        let query: String = (0..len).map(|_| pieces[rng.random_range(0..pieces.len())]).collect();
        let query = if round % 1000 == 0 { query.repeat(400) } else { query };
        let expected = reference_parse_query(&query);
        let actual = parse_query(Some(&query)).map(|map| {
            map.into_iter()
                .map(|(key, values)| (key.into_owned(), values.into_iter().map(|v| v.into_owned()).collect::<Vec<_>>()))
                .collect::<std::collections::HashMap<_, _>>()
        });
        match (expected, actual) {
            (Ok(expected), Ok(actual)) => assert_eq!(actual, expected, "query: {query:?}"),
            (Err(_), Err(_)) => {}
            (expected, actual) => panic!("query {query:?}: expected {expected:?}, got {actual:?}"),
        }
    }
}

#[actix_web::test]
async fn test_a_plain_announce_query_is_parsed_without_copying() {
    use std::borrow::Cow;
    use torrust_actix::common::common::parse_query;
    let query = "info_hash=%12%34abcdefghijklmnopqr&peer_id=-TR3000-abcdefghijkl&port=6881&uploaded=0&downloaded=0&left=0&event=started&compact=1";
    let map = parse_query(Some(query)).unwrap();
    assert!(map.keys().all(|key| matches!(key, Cow::Borrowed(_))));
    let copied: Vec<_> = map.iter().filter(|(_, v)| matches!(v[0], Cow::Owned(_))).map(|(k, _)| k.as_ref()).collect();
    assert_eq!(copied, ["info_hash"], "only the escaped value is decoded into a copy");
    assert_eq!(&*map["info_hash"][0], b"\x12\x34abcdefghijklmnopqr");
    assert_eq!(&*map["port"][0], b"6881");
}

#[actix_web::test]
async fn test_ipv4_mapped_clients_and_proxies_are_their_ipv4_address() {
    // A `[::]` listener sees IPv4 clients as ::ffff:a.b.c.d: the trusted proxy list must still
    // match them, and a client is stored as the IPv4 address it is.
    use torrust_actix::http::http::retrieve_remote_ip;
    let proxy: std::net::IpAddr = "127.0.0.1".parse().unwrap();
    let request = test::TestRequest::default()
        .peer_addr("[::ffff:127.0.0.1]:4000".parse().unwrap())
        .insert_header(("X-Real-IP", "203.0.113.9"))
        .to_http_request();
    assert_eq!(retrieve_remote_ip(&request, true, &[proxy], "X-Real-IP"), Some("203.0.113.9".parse().unwrap()));
    let request = test::TestRequest::default().peer_addr("[::ffff:198.51.100.4]:4000".parse().unwrap()).to_http_request();
    assert_eq!(retrieve_remote_ip(&request, false, &[], "X-Real-IP"), Some("198.51.100.4".parse().unwrap()));
}

#[actix_web::test]
async fn test_a_slave_forwards_keys_it_does_not_know_and_refuses_malformed_ones() {
    // A slave's key and user lists may be empty or stale: the master owns them. So a slave only
    // checks that the keys are well formed and forwards them; a standalone tracker checks them.
    use torrust_actix::config::enums::cluster_mode::ClusterMode;
    use torrust_actix::tracker::structs::torrent_tracker::TorrentTracker;
    let key = "07".repeat(20);
    let user_key = "06".repeat(20);
    let info_hash = common::percent_encode(&common::random_info_hash().0);
    let announce = format!("/{key}/{user_key}/announce?info_hash={info_hash}&peer_id=-HT0001-000000000001&port=6881&uploaded=0&downloaded=0&left=0");
    for (mode, expected_announce, expected_scrape) in [
        (ClusterMode::slave, "Cluster connection lost", "Cluster connection lost"),
        (ClusterMode::standalone, "unknown key", "unknown key"),
    ] {
        let config = Arc::new(common::build_test_config(|config| {
            config.tracker_config.cluster = mode.clone();
            config.tracker_config.keys_enabled = true;
            config.tracker_config.users_enabled = true;
        }));
        let tracker = Arc::new(TorrentTracker::new(config, false).await);
        let app = test::init_service(App::new().configure(http_service_routes(Arc::new(HttpServiceData {
            torrent_tracker: tracker,
            http_trackers_config: Arc::new(common::create_test_http_config().as_ref().clone()),
        })))).await;
        let get = |uri: String| test::TestRequest::get().uri(&uri).peer_addr("127.0.0.1:40000".parse().unwrap()).to_request();
        let body = test::call_and_read_body(&app, get(announce.clone())).await;
        assert!(response_has_key(&body, expected_announce.as_bytes()), "{mode:?} announce: {}", String::from_utf8_lossy(&body));
        let body = test::call_and_read_body(&app, get(format!("/{key}/scrape?info_hash={info_hash}"))).await;
        assert!(response_has_key(&body, expected_scrape.as_bytes()), "{mode:?} scrape: {}", String::from_utf8_lossy(&body));
        let body = test::call_and_read_body(&app, get(format!("/{}/{user_key}/announce?info_hash={info_hash}", "zz".repeat(20)))).await;
        assert!(response_has_key(&body, b"invalid key"), "{mode:?}: a malformed key never leaves the slave");
        if mode == ClusterMode::slave {
            // (A standalone tracker refuses the unknown access key before it reads the user key.)
            let body = test::call_and_read_body(&app, get(format!("/{key}/{}/announce?info_hash={info_hash}", "zz".repeat(20)))).await;
            assert!(response_has_key(&body, b"invalid user key"), "a malformed user key never leaves the slave");
        }
    }

    // With a link to a master, the keys go out with the request, and the master's answer comes back.
    use torrust_actix::websocket::structs::cluster_request::ClusterRequest;
    use torrust_actix::websocket::structs::cluster_response::ClusterResponse;
    use torrust_actix::websocket::websocket::{decode, SLAVE_CLIENT};
    let config = Arc::new(common::build_test_config(|config| {
        config.tracker_config.cluster = ClusterMode::slave;
        config.tracker_config.keys_enabled = true;
        config.tracker_config.users_enabled = true;
    }));
    let encoding = config.tracker_config.cluster_encoding.clone();
    let app = test::init_service(App::new().configure(http_service_routes(Arc::new(HttpServiceData {
        torrent_tracker: Arc::new(TorrentTracker::new(config, false).await),
        http_trackers_config: Arc::new(common::create_test_http_config().as_ref().clone()),
    })))).await;
    let (sender, mut frames) = tokio::sync::mpsc::unbounded_channel();
    *SLAVE_CLIENT.link.write() = Some((encoding.clone(), sender));
    let master = tokio::spawn(async move {
        let mut keys = Vec::new();
        for _ in 0..2 {
            let request: ClusterRequest = decode(&encoding, &frames.recv().await.unwrap()).unwrap();
            let _ = SLAVE_CLIENT.take(request.request_id).unwrap().send(ClusterResponse::success(request.request_id, b"d8:intervali1ee".to_vec()));
            keys.push((request.key, request.user));
        }
        keys
    });
    let get = |uri: String| test::TestRequest::get().uri(&uri).peer_addr("127.0.0.1:40000".parse().unwrap()).to_request();
    let body = test::call_and_read_body(&app, get(announce)).await;
    test::call_and_read_body(&app, get(format!("/{key}/scrape?info_hash={info_hash}"))).await;
    *SLAVE_CLIENT.link.write() = None;
    assert_eq!(master.await.unwrap(), [(Some([7; 20]), Some([6; 20])), (Some([7; 20]), None)], "the slave sends the keys to the master");
    assert_eq!(&body[..], b"d8:intervali1ee", "and the master's answer back");
}
