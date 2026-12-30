mod common;

use actix_web::{
    test,
    web,
    App
};
use std::sync::Arc;
use torrust_actix::api::api_keys::api_service_key_delete;
use torrust_actix::api::api_torrents::api_service_torrent_delete;
use torrust_actix::api::api_lists::api_service_list_delete;
use torrust_actix::api::structs::api_service_data::ApiServiceData;

fn server_is_running(addr: &str) -> bool {
    std::net::TcpStream::connect_timeout(
        &addr.parse().unwrap(),
        std::time::Duration::from_millis(200),
    ).is_ok()
}

const TEST_SERVER_ADDR: &str = "127.0.0.1:8081";
const TEST_API_TOKEN: &str = "MyApiKey";

#[tokio::test]
async fn test_api_stats_prometheus() {
    if !server_is_running(TEST_SERVER_ADDR) {
        println!("SKIP test_api_stats_prometheus: no server running at {TEST_SERVER_ADDR}");
        return;
    }
    let client = reqwest::Client::new();
    let resp = client
        .get(format!("http://{TEST_SERVER_ADDR}/metrics?token={TEST_API_TOKEN}"))
        .send()
        .await
        .expect("Request failed");
    assert!(resp.status().is_success(), "Prometheus metrics endpoint should return 200");
}

#[actix_web::test]
async fn test_api_torrent_delete() {
    let tracker = common::create_test_tracker().await;
    let api_config = common::create_test_api_config();
    let info_hash = common::random_info_hash();
    let peer_id = common::random_peer_id();
    let peer = common::create_test_peer(peer_id, std::net::IpAddr::V4(std::net::Ipv4Addr::new(127, 0, 0, 1)), 6881);
    tracker.add_torrent_peer(info_hash, peer_id, peer, false);
    let service_data = Arc::new(ApiServiceData {
        torrent_tracker: tracker.clone(),
        api_trackers_config: api_config,
    });
    let app = test::init_service(
        App::new()
            .app_data(web::Data::new(service_data))
            .route("/api/torrent/{info_hash}", web::delete().to(api_service_torrent_delete)),
    )
        .await;
    let uri = format!("/api/torrent/{}", info_hash);
    let req = test::TestRequest::delete()
        .uri(&uri)
        .peer_addr("127.0.0.1:8080".parse().unwrap())
        .to_request();
    let resp = test::call_service(&app, req).await;
    assert!(resp.status().as_u16() == 401 || resp.status().as_u16() == 400,
            "Delete torrent should require authentication");
}

#[actix_web::test]
async fn test_api_whitelist_delete() {
    let tracker = common::create_test_tracker().await;
    let api_config = common::create_test_api_config();
    let info_hash = common::random_info_hash();
    tracker.whitelist.add(info_hash);
    let service_data = Arc::new(ApiServiceData {
        torrent_tracker: tracker.clone(),
        api_trackers_config: api_config,
    });
    let app = test::init_service(
        App::new()
            .app_data(web::Data::new(service_data))
            .route("/api/whitelist/{info_hash}", web::delete().to(api_service_list_delete::<true>)),
    )
        .await;
    let uri = format!("/api/whitelist/{}", info_hash);
    let req = test::TestRequest::delete()
        .uri(&uri)
        .peer_addr("127.0.0.1:8080".parse().unwrap())
        .to_request();
    let resp = test::call_service(&app, req).await;
    assert!(resp.status().as_u16() == 401 || resp.status().as_u16() == 400,
            "Delete whitelist should require authentication");
}

#[actix_web::test]
async fn test_api_blacklist_delete() {
    let tracker = common::create_test_tracker().await;
    let api_config = common::create_test_api_config();
    let info_hash = common::random_info_hash();
    tracker.blacklist.add(info_hash);
    let service_data = Arc::new(ApiServiceData {
        torrent_tracker: tracker.clone(),
        api_trackers_config: api_config,
    });
    let app = test::init_service(
        App::new()
            .app_data(web::Data::new(service_data))
            .route("/api/blacklist/{info_hash}", web::delete().to(api_service_list_delete::<false>)),
    )
        .await;
    let uri = format!("/api/blacklist/{}", info_hash);
    let req = test::TestRequest::delete()
        .uri(&uri)
        .peer_addr("127.0.0.1:8080".parse().unwrap())
        .to_request();
    let resp = test::call_service(&app, req).await;
    assert!(resp.status().as_u16() == 401 || resp.status().as_u16() == 400,
            "Delete blacklist should require authentication");
}

#[actix_web::test]
async fn test_api_key_delete() {
    let tracker = common::create_test_tracker().await;
    let api_config = common::create_test_api_config();
    let info_hash = common::random_info_hash();
    tracker.add_key(info_hash, 12345);
    let service_data = Arc::new(ApiServiceData {
        torrent_tracker: tracker.clone(),
        api_trackers_config: api_config,
    });
    let app = test::init_service(
        App::new()
            .app_data(web::Data::new(service_data))
            .route("/api/key/{info_hash}", web::delete().to(api_service_key_delete)),
    )
        .await;
    let uri = format!("/api/key/{}", info_hash);
    let req = test::TestRequest::delete()
        .uri(&uri)
        .peer_addr("127.0.0.1:8080".parse().unwrap())
        .to_request();
    let resp = test::call_service(&app, req).await;
    assert!(resp.status().as_u16() == 401 || resp.status().as_u16() == 400,
            "Delete key should require authentication");
}

#[tokio::test]
async fn test_api_cors_headers() {
    if !server_is_running(TEST_SERVER_ADDR) {
        println!("SKIP test_api_cors_headers: no server running at {TEST_SERVER_ADDR}");
        return;
    }
    let client = reqwest::Client::new();
    let resp = client
        .get(format!("http://{TEST_SERVER_ADDR}/metrics?token={TEST_API_TOKEN}"))
        .header("Origin", "http://example.com")
        .send()
        .await
        .expect("Request failed");
    assert!(resp.status().is_success(), "CORS request should succeed");
}

#[actix_web::test]
async fn test_api_invalid_endpoint_404() {
    let tracker = common::create_test_tracker().await;
    let api_config = common::create_test_api_config();
    let service_data = Arc::new(ApiServiceData {
        torrent_tracker: tracker.clone(),
        api_trackers_config: api_config,
    });
    let app = test::init_service(
        App::new()
            .app_data(web::Data::new(service_data))
            .route("/metrics", web::get().to(torrust_actix::api::api_stats::api_service_prom_get)),
    )
        .await;
    let req = test::TestRequest::get()
        .uri("/invalid/endpoint")
        .peer_addr("127.0.0.1:8080".parse().unwrap())
        .to_request();
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status().as_u16(), 404, "Invalid endpoint should return 404");
}

#[tokio::test]
async fn test_api_stats_content_type() {
    if !server_is_running(TEST_SERVER_ADDR) {
        println!("SKIP test_api_stats_content_type: no server running at {TEST_SERVER_ADDR}");
        return;
    }
    let client = reqwest::Client::new();
    let resp = client
        .get(format!("http://{TEST_SERVER_ADDR}/metrics?token={TEST_API_TOKEN}"))
        .send()
        .await
        .expect("Request failed");
    assert!(resp.status().is_success(), "Stats endpoint should succeed");
    assert!(resp.headers().get("content-type").is_some(), "Content-Type header should be present");
}

#[tokio::test]
async fn test_api_concurrent_operations() {
    if !server_is_running(TEST_SERVER_ADDR) {
        println!("SKIP test_api_concurrent_operations: no server running at {TEST_SERVER_ADDR}");
        return;
    }
    let client = reqwest::Client::new();
    for _ in 0..10 {
        let resp = client
            .get(format!("http://{TEST_SERVER_ADDR}/metrics?token={TEST_API_TOKEN}"))
            .send()
            .await
            .expect("Request failed");
        assert!(resp.status().is_success(), "API requests should succeed");
    }
}

#[actix_web::test]
async fn test_empty_api_key_never_authenticates() {
    use torrust_actix::tracker::structs::torrent_tracker::TorrentTracker;
    let config = Arc::new(common::build_test_config(|c| c.tracker_config.api_key = String::new()));
    let tracker = Arc::new(TorrentTracker::new(config, false).await);
    let service_data = Arc::new(ApiServiceData {
        torrent_tracker: tracker,
        api_trackers_config: common::create_test_api_config(),
    });
    let app = test::init_service(
        App::new()
            .app_data(web::Data::new(service_data))
            .route("/api/torrent/{info_hash}", web::delete().to(api_service_torrent_delete)),
    ).await;
    let uri = format!("/api/torrent/{}?token=", common::random_info_hash());
    let resp = test::call_service(&app, test::TestRequest::delete().uri(&uri).peer_addr("127.0.0.1:0".parse().unwrap()).to_request()).await;
    let body = test::read_body(resp).await;
    assert!(body.windows(13).any(|w| w == b"invalid token"), "an empty token must not match an empty api_key");
}

#[actix_web::test]
async fn test_bulk_torrent_post_with_a_bad_entry_changes_nothing() {
    use torrust_actix::api::api_torrents::api_service_torrents_post;
    let tracker = common::create_test_tracker().await;
    let service_data = Arc::new(ApiServiceData {
        torrent_tracker: tracker.clone(),
        api_trackers_config: common::create_test_api_config(),
    });
    let app = test::init_service(
        App::new()
            .app_data(web::Data::new(service_data))
            .route("/api/torrents", web::post().to(api_service_torrents_post)),
    ).await;
    let good = common::random_info_hash();
    let body = format!(r#"{{"{good}": 5, "{}": 1}}"#, "z".repeat(40));
    let uri = format!("/api/torrents?token={}", tracker.config.tracker_config.api_key);
    let req = test::TestRequest::post().uri(&uri).peer_addr("127.0.0.1:0".parse().unwrap()).set_payload(body).to_request();
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), 400);
    assert!(tracker.get_torrent(good).is_none(), "a rejected batch must not be partly applied");
}

#[actix_web::test]
async fn test_parse_hex_id_status_strings() {
    use torrust_actix::api::api::parse_hex_id;
    use torrust_actix::tracker::structs::info_hash::InfoHash;
    let status = |r: Box<actix_web::HttpResponse>| async move {
        let body = actix_web::body::to_bytes(r.into_body()).await.unwrap();
        serde_json::from_slice::<serde_json::Value>(&body).unwrap()["status"].as_str().unwrap().to_string()
    };
    let ok: InfoHash = parse_hex_id("AABBCCDDEEFF00112233445566778899aabbccdd", "info_hash").unwrap();
    assert_eq!(ok.0[0], 0xAA);
    assert_eq!(status(parse_hex_id::<InfoHash>("aabb", "info_hash").unwrap_err()).await, "bad info_hash");
    assert_eq!(status(parse_hex_id::<InfoHash>(&"zz".repeat(20), "key_hash").unwrap_err()).await, "invalid key_hash");
}

#[tokio::test]
async fn test_api_prom_text_layout() {
    let tracker = common::create_test_tracker().await;
    let text = torrust_actix::api::api_stats::api_service_prom_text("torrust", &tracker.get_stats());
    // 50 metrics in 6 groups, each group opened by a `# HELP` / `# TYPE` pair.
    assert_eq!(text.lines().count(), 50 + 2 * 6);
    assert_eq!(text.lines().filter(|line| line.starts_with("# HELP ")).count(), 6);
    assert!(text.starts_with("# HELP torrust_gauge torrust gauge metrics\n# TYPE torrust_gauge gauge\ntorrust_gauge{metric=\"torrents\"} "));
    assert!(text.contains("\ntorrust_counter{metric=\"udp4_bad_request\"} "));
    assert!(text.contains("\ntorrust_gauge{metric=\"udp_queue_len\"} "));
    assert!(text.contains("\ntorrust_counter{metric=\"udp_queue_dropped\"} "));
    assert!(text.contains("\ntorrust_gauge{metric=\"dht_nodes\"} "));
    assert!(text.contains("\ntorrust_counter{metric=\"dht_queries_handled\"} "));
    assert!(text.contains("\ntorrust_counter{metric=\"dht_rate_limited\"} "));
    assert!(text.contains("# HELP torrust_counter torrust WebSocket counter metrics\n# TYPE torrust_counter counter\ntorrust_counter{metric=\"ws_connections_active\"} "));
    assert!(text.ends_with("\n"));
}

#[actix_web::test]
async fn test_certificate_reload_reads_the_body_after_the_token() {
    use torrust_actix::api::api_certificate::api_service_certificate_reload;
    let tracker = common::create_test_tracker().await;
    let service_data = Arc::new(ApiServiceData {
        torrent_tracker: tracker.clone(),
        api_trackers_config: common::create_test_api_config(),
    });
    let app = test::init_service(
        App::new()
            .app_data(web::Data::new(service_data))
            .route("/api/certificate/reload", web::post().to(api_service_certificate_reload)),
    ).await;
    let call = |token: String, body: &'static str| {
        let req = test::TestRequest::post()
            .uri(&format!("/api/certificate/reload?token={token}"))
            .peer_addr("127.0.0.1:0".parse().unwrap())
            .insert_header(("content-type", "application/json"))
            .set_payload(body)
            .to_request();
        test::call_service(&app, req)
    };
    let status = |body: actix_web::web::Bytes| serde_json::from_slice::<serde_json::Value>(&body).unwrap()["status"].as_str().unwrap().to_string();
    let key = tracker.config.tracker_config.api_key.clone();

    let resp = call("wrong".to_string(), r#"{"server_type": "http"}"#).await;
    assert_eq!(status(test::read_body(resp).await), "invalid token");
    // A malformed filter used to be dropped, reloading every certificate.
    let resp = call(key.clone(), "{not json").await;
    assert_eq!(resp.status(), 400);
    assert_eq!(status(test::read_body(resp).await), "bad json body");
    for body in ["", r#"{"server_type": "http"}"#] {
        let resp = call(key.clone(), body).await;
        assert_eq!(resp.status(), 200, "body {body:?}");
        assert_eq!(status(test::read_body(resp).await), "no_certificates");
    }
}

#[actix_web::test]
async fn test_api_keeps_numbers_within_what_the_database_stores() {
    // One value out of range fails its whole batch of database writes, again at every flush.
    use torrust_actix::api::api_torrents::api_service_torrent_post;
    use torrust_actix::api::api_users::api_service_user_post;
    let tracker = common::create_test_tracker().await;
    let service_data = Arc::new(ApiServiceData {
        torrent_tracker: tracker.clone(),
        api_trackers_config: common::create_test_api_config(),
    });
    let app = test::init_service(
        App::new()
            .app_data(web::Data::new(service_data))
            .route("/api/torrent/{info_hash}/{completed}", web::post().to(api_service_torrent_post))
            .route("/api/user/{id}/{key}/{uploaded}/{downloaded}/{completed}/{updated}/{active}", web::post().to(api_service_user_post)),
    ).await;
    let token = tracker.config.tracker_config.api_key.clone();
    let post = |uri: String| test::TestRequest::post().uri(&format!("{uri}?token={token}")).peer_addr("127.0.0.1:0".parse().unwrap()).to_request();
    let max = u64::MAX;

    let info_hash = common::random_info_hash();
    let resp = test::call_service(&app, post(format!("/api/torrent/{info_hash}/{max}"))).await;
    assert!(resp.status().is_success(), "{}", resp.status());
    assert_eq!(tracker.get_torrent(info_hash).unwrap().completed, i64::MAX as u64);

    let key = "ab".repeat(20);
    let uuid = "0b6f1c9e-1d2a-4b3c-8d4e-5f6a7b8c9d0e";
    let resp = test::call_service(&app, post(format!("/api/user/{uuid}/{key}/{max}/{max}/{max}/{max}/1"))).await;
    assert!(resp.status().is_success(), "{}", resp.status());
    let user = tracker.get_users().into_values().next().expect("the user was added");
    assert_eq!([user.uploaded, user.downloaded, user.completed, user.updated], [i64::MAX as u64; 4]);
    for (what, uri) in [
        ("active above 1 (a signed TINYINT in MySQL)", format!("/api/user/{uuid}/{key}/0/0/0/0/200")),
        ("an id above i64::MAX", format!("/api/user/{max}/{key}/0/0/0/0/1")),
    ] {
        assert_eq!(test::call_service(&app, post(uri)).await.status(), 400, "{what}");
    }
}
