use crate::common::common::{
    load_tls,
    parse_query
};
use crate::config::enums::cluster_mode::ClusterMode;
use crate::config::structs::http_trackers_config::HttpTrackersConfig;
use crate::http::structs::http_service_data::HttpServiceData;
use crate::security::security::validate_remote_ip;
use crate::ssl::enums::server_identifier::ServerIdentifier;
use crate::stats::enums::stats_event::StatsEvent;
use crate::tracker::structs::info_hash::InfoHash;
use crate::tracker::structs::announce_entry::AnnounceEntry;
use crate::tracker::structs::announce_query_request::AnnounceQueryRequest;
use crate::tracker::structs::response_peer::ResponsePeer;
use crate::tracker::structs::torrent_tracker::TorrentTracker;
use crate::tracker::structs::user_id::UserId;
use crate::websocket::enums::protocol_type::ProtocolType;
use crate::websocket::enums::request_type::RequestType;
use crate::websocket::websocket::{
    create_cluster_error_response,
    forward_request
};
use actix_cors::Cors;
use actix_web::dev::ServerHandle;
use actix_web::http::header::ContentType;
use actix_web::web::{
    Data,
    ServiceConfig
};
use actix_web::{
    middleware::Compress,
    middleware::Condition,
    web,
    App,
    HttpRequest,
    HttpResponse,
    HttpServer
};
use bip_bencode::{
    ben_bytes,
    ben_int,
    ben_list,
    ben_map,
    BMutAccess,
    BencodeMut
};
use log::{
    debug,
    error,
    info
};
use std::borrow::Cow;
use std::future::Future;
use std::net::{
    IpAddr,
    SocketAddr
};
use std::process::exit;
use std::str::FromStr;
use std::sync::{
    Arc,
    LazyLock
};
use std::time::Duration;

static ERR_MISSING_KEY: LazyLock<Vec<u8>> = LazyLock::new(|| ben_map!{ "failure reason" => ben_bytes!("missing key") }.encode());
static ERR_UNKNOWN_INFO_HASH: LazyLock<Vec<u8>> = LazyLock::new(|| ben_map!{ "failure reason" => ben_bytes!("unknown info_hash") }.encode());
static ERR_FORBIDDEN_INFO_HASH: LazyLock<Vec<u8>> = LazyLock::new(|| ben_map!{ "failure reason" => ben_bytes!("forbidden info_hash") }.encode());
static ERR_UNKNOWN_REQUEST: LazyLock<Vec<u8>> = LazyLock::new(|| ben_map!{ "failure reason" => ben_bytes!("unknown request") }.encode());
static ERR_UNKNOWN_ORIGIN_IP: LazyLock<Vec<u8>> = LazyLock::new(|| ben_map!{ "failure reason" => ben_bytes!("unknown origin ip") }.encode());
static ERR_INVALID_KEY: LazyLock<Vec<u8>> = LazyLock::new(|| ben_map!{ "failure reason" => ben_bytes!("invalid key") }.encode());
static ERR_UNKNOWN_KEY: LazyLock<Vec<u8>> = LazyLock::new(|| ben_map!{ "failure reason" => ben_bytes!("unknown key") }.encode());
static ERR_INVALID_USER_KEY: LazyLock<Vec<u8>> = LazyLock::new(|| ben_map!{ "failure reason" => ben_bytes!("invalid user key") }.encode());
static ERR_UNKNOWN_USER_KEY: LazyLock<Vec<u8>> = LazyLock::new(|| ben_map!{ "failure reason" => ben_bytes!("unknown user key") }.encode());

/// Builds the permissive CORS policy used by the HTTP tracker endpoints (any origin, GET only).
pub fn http_service_cors() -> Cors
{
    Cors::default()
        .allow_any_origin()
        .send_wildcard()
        .allowed_methods(vec!["GET", "OPTIONS"])
        .allow_any_header()
        .max_age(3600)
}

/// Returns the Actix route configuration for the tracker: `/announce`, `/scrape`, their
/// key/user-key variants, and a catch-all 404 handler.
pub fn http_service_routes(data: Arc<HttpServiceData>) -> Box<dyn Fn(&mut ServiceConfig)>
{
    Box::new(move |cfg: &mut ServiceConfig| {
        cfg.app_data(Data::new(data.clone()));
        cfg.service(web::resource("/announce")
            .route(web::get().to(http_service_announce))
        );
        cfg.service(web::resource("/{key}/announce")
            .route(web::get().to(http_service_announce_key))
        );
        cfg.service(web::resource("/{key}/{userkey}/announce")
            .route(web::get().to(http_service_announce_userkey))
        );
        // Slash-less variant kept for clients built against earlier releases.
        cfg.service(web::resource("/{key}/{userkey}announce")
            .route(web::get().to(http_service_announce_userkey))
        );
        cfg.service(web::resource("/scrape")
            .route(web::get().to(http_service_scrape))
        );
        cfg.service(web::resource("/{key}/scrape")
            .route(web::get().to(http_service_scrape_key))
        );
        cfg.default_service(web::route().to(http_service_not_found));
    })
}

/// Starts an HTTP (or HTTPS, when `ssl` is set) tracker listener on `addr`.
///
/// Returns the Actix [`ServerHandle`] for shutdown plus the server future to await.
///
/// # Panics / exit
///
/// Exits the process when the address cannot be bound or the TLS material is missing;
/// panics when the certificate cannot be loaded.
pub async fn http_service(
    addr: SocketAddr,
    data: Arc<TorrentTracker>,
    http_server_object: HttpTrackersConfig,
) -> (ServerHandle, impl Future<Output=Result<(), std::io::Error>>)
{
    let tls_config = http_server_object.ssl.then(|| load_tls(
        "HTTPS",
        &format!("Starting server listener with SSL on {addr}"),
        &data.certificate_store,
        ServerIdentifier::HttpTracker(addr.to_string()),
        &http_server_object.ssl_cert,
        &http_server_object.ssl_key
    ));
    let tag = if tls_config.is_some() { "HTTPS" } else { "HTTP" };
    if tls_config.is_none() {
        info!("[HTTP] Starting server listener on {addr}");
    }
    let service_data = Arc::new(HttpServiceData {
        torrent_tracker: data.clone(),
        http_trackers_config: Arc::new(http_server_object.clone())
    });
    let sentry_enabled = data.config.sentry_config.enabled;
    let server = HttpServer::new(move || {
        App::new()
            .wrap(Compress::default())
            .wrap(Condition::new(sentry_enabled, sentry_actix::Sentry::new()))
            .wrap(http_service_cors())
            .configure(http_service_routes(service_data.clone()))
    })
        .keep_alive(Duration::from_secs(http_server_object.keep_alive))
        .client_request_timeout(Duration::from_secs(http_server_object.request_timeout))
        .client_disconnect_timeout(Duration::from_secs(http_server_object.disconnect_timeout))
        .workers(http_server_object.threads as usize)
        .max_connections(http_server_object.max_connections as usize);
    let server = match tls_config {
        Some(tls_config) => server
            .max_connection_rate(data.config.tracker_config.tls_connection_rate as usize)
            .bind_rustls_0_23((addr.ip(), addr.port()), tls_config),
        None => server.bind((addr.ip(), addr.port())),
    }
        .unwrap_or_else(|e| {
            error!("[{tag}] Unable to bind to {addr}: {e}");
            exit(1);
        })
        .disable_signals()
        .run();
    (server.handle(), server)
}

/// `GET /{key}/announce` — announce with an access key (and, when keys are disabled but
/// users are enabled, a user key) in the path.
pub async fn http_service_announce_key(request: HttpRequest, path: web::Path<String>, data: Data<Arc<HttpServiceData>>) -> HttpResponse
{
    let segment = path.into_inner();
    // One path segment: the access key when keys are on, otherwise the user key.
    let user_key = (!data.torrent_tracker.config.tracker_config.keys_enabled).then(|| segment.clone());
    http_service_announce_with_keys(request, data, segment, user_key).await
}

/// `GET /{key}/{userkey}announce` — announce carrying both an access key and a user key.
pub async fn http_service_announce_userkey(request: HttpRequest, path: web::Path<(String, String)>, data: Data<Arc<HttpServiceData>>) -> HttpResponse
{
    let (key, user_key) = path.into_inner();
    http_service_announce_with_keys(request, data, key, Some(user_key)).await
}

/// The keyed announce routes: checks `key` when keys are enabled and `user_key` when users are,
/// then delegates to [`http_service_announce_handler`].
async fn http_service_announce_with_keys(request: HttpRequest, data: Data<Arc<HttpServiceData>>, key: String, user_key: Option<String>) -> HttpResponse
{
    let Some(ip) = http_validate_ip(&request, &data, StatsEvent::Tcp4AnnouncesHandled, StatsEvent::Tcp6AnnouncesHandled) else {
        return http_bencode(ERR_UNKNOWN_ORIGIN_IP.clone());
    };
    let tracker_config = &data.torrent_tracker.config.tracker_config;
    let tracker = &data.torrent_tracker;
    let fail = |body: &[u8]| {
        tracker.update_stats_by_family(ip, StatsEvent::Tcp4Failure, StatsEvent::Tcp6Failure, 1);
        http_bencode(body.to_vec())
    };
    let key = match tracker_config.keys_enabled.then(|| http_check_key(tracker, &key)).transpose() {
        Ok(key) => key,
        Err(body) => return fail(body),
    };
    let user = match user_key.filter(|_| tracker_config.users_enabled).map(|user_key| http_check_user_key(tracker, &user_key)).transpose() {
        Ok(user) => user,
        Err(body) => return fail(body),
    };
    http_service_announce_handler(request, ip, tracker.clone(), user, key, data.http_trackers_config.rtctorrent).await
}

/// `GET /announce` — plain announce without any key.
///
/// Rejected with `missing key` when the tracker runs in keys-required mode.
pub async fn http_service_announce(request: HttpRequest, data: Data<Arc<HttpServiceData>>) -> HttpResponse
{
    let Some(ip) = http_validate_ip(&request, &data, StatsEvent::Tcp4AnnouncesHandled, StatsEvent::Tcp6AnnouncesHandled) else {
        return http_bencode(ERR_UNKNOWN_ORIGIN_IP.clone());
    };
    if data.torrent_tracker.config.tracker_config.keys_enabled {
        data.torrent_tracker.update_stats_by_family(ip, StatsEvent::Tcp4Failure, StatsEvent::Tcp6Failure, 1);
        return http_bencode(ERR_MISSING_KEY.clone());
    }
    http_service_announce_handler(request, ip, data.torrent_tracker.clone(), None, None, data.http_trackers_config.rtctorrent).await
}

/// The peer list of a BitTorrent announce response for a client at `client_ip`: up to `numwant`
/// peers of the client's address family, seeds first unless the client is a seed itself, never the
/// client, as compact bytes or BEP 3 dictionaries. Returns the key to file it under (`peers` or
/// `peers6`). Shared by direct announces and ones a cluster master answers for a slave.
pub fn http_announce_peers(entry: &AnnounceEntry, announce: &AnnounceQueryRequest, client_ip: IpAddr) -> (&'static str, BencodeMut<'static>) {
    let (seeds, peers, key) = if client_ip.is_ipv4() {
        (&entry.seeds, &entry.peers, "peers")
    } else {
        (&entry.seeds_ipv6, &entry.peers_ipv6, "peers6")
    };
    let seeds: &[ResponsePeer] = if announce.left != 0 { seeds } else { &[] };
    // Already clamped to 1..=72 by `validate_announce`, so it is safe to size buffers with.
    let want = announce.numwant as usize;
    let chosen = seeds.iter().chain(peers).filter(|peer| peer.peer_id != announce.peer_id).take(want);
    if announce.compact {
        let mut bytes = Vec::with_capacity(want * if client_ip.is_ipv4() { 6 } else { 18 });
        for peer in chosen {
            match peer.peer_addr.ip() {
                IpAddr::V4(ip) => bytes.extend_from_slice(&ip.octets()),
                IpAddr::V6(ip) => bytes.extend_from_slice(&ip.octets()),
            }
            bytes.extend_from_slice(&peer.peer_addr.port().to_be_bytes());
        }
        (key, ben_bytes!(bytes))
    } else {
        let mut list = ben_list!();
        if let Some(entries) = list.list_mut() {
            for peer in chosen {
                entries.push(http_peer_dict(peer, announce.no_peer_id));
            }
        }
        (key, list)
    }
}

/// The `rtc_peers` and `rtc_answers` lists of an RtcTorrent announce response: the SDP offers of
/// up to `numwant` seeds other than the client, and the answers waiting for the client (taken, so
/// each is delivered once). Shared by direct announces and ones a cluster master answers.
pub fn http_announce_rtc(tracker: &TorrentTracker, entry: &AnnounceEntry, announce: &AnnounceQueryRequest) -> (BencodeMut<'static>, BencodeMut<'static>) {
    let mut offers = ben_list!();
    if let Some(list) = offers.list_mut() {
        // At most 10 offers, fewer with a smaller `numwant`: each is up to 8 KiB, and the client
        // dials at most 8 per round.
        let chosen = entry.rtc_seeds.iter()
            .filter(|(peer_id, _)| **peer_id != announce.peer_id)
            .filter_map(|(peer_id, peer)| Some((peer_id, peer.rtc_sdp_offer().filter(|offer| !offer.is_empty())?)))
            .take((announce.numwant as usize).min(MAX_RTC_OFFERS));
        for (peer_id, offer) in chosen {
            list.push(ben_map! {
                "peer_id" => ben_bytes!(peer_id.0.to_vec()),
                "sdp_offer" => ben_bytes!(offer.into_bytes())
            });
        }
    }
    let mut answers = ben_list!();
    if let Some(list) = answers.list_mut() {
        for (answerer_peer_id, sdp_answer) in tracker.take_rtc_pending_answers(announce.info_hash, announce.peer_id, announce.remote_addr, announce.key) {
            list.push(ben_map! {
                "peer_id" => ben_bytes!(answerer_peer_id.0.to_vec()),
                "sdp_answer" => ben_bytes!(sdp_answer.into_bytes())
            });
        }
    }
    (offers, answers)
}

/// Most SDP offers in one RtcTorrent announce reply.
pub const MAX_RTC_OFFERS: usize = 10;

/// A bencoded `failure reason` dictionary, the error answer of an announce or scrape.
pub fn bencode_failure(reason: &str) -> Vec<u8> {
    ben_map! { "failure reason" => ben_bytes!(reason) }.encode()
}

/// A `200 text/plain` response with a bencoded body; BitTorrent clients get errors as 200s too.
fn http_bencode(body: Vec<u8>) -> HttpResponse {
    HttpResponse::Ok().content_type(ContentType::plaintext()).body(body)
}

/// Slave mode: forwards the request to the cluster master and relays its answer, or the cluster
/// error (counted as a failure).
async fn http_forward(request: &HttpRequest, ip: IpAddr, data: &Arc<TorrentTracker>, request_type: RequestType, keys: (Option<InfoHash>, Option<UserId>)) -> HttpResponse {
    let protocol = if request.connection_info().scheme() == "https" {
        ProtocolType::Https
    } else {
        ProtocolType::Http
    };
    let client_port = request.peer_addr().map_or(0, |a| a.port());
    match forward_request(data, protocol, request_type, ip, client_port, request.query_string().as_bytes().to_vec(), keys).await {
        Ok(response) => http_bencode(response.payload),
        Err(e) => {
            data.update_stats_by_family(ip, StatsEvent::Tcp4Failure, StatsEvent::Tcp6Failure, 1);
            http_bencode(create_cluster_error_response(&e))
        }
    }
}

/// One entry of a dictionary (non-compact, BEP 3) peer list. `peer id` is the raw 20 bytes BEP 3
/// specifies (it used to go out as 40 hex characters), and is left out when the client sent
/// `no_peer_id`.
pub fn http_peer_dict(peer: &ResponsePeer, no_peer_id: bool) -> BencodeMut<'static> {
    let mut dict = ben_map! {
        "ip" => ben_bytes!(peer.peer_addr.ip().to_string()),
        "port" => ben_int!(i64::from(peer.peer_addr.port()))
    };
    if !no_peer_id && let Some(entries) = dict.dict_mut() {
        entries.insert(std::borrow::Cow::Borrowed(b"peer id"), ben_bytes!(peer.peer_id.0.to_vec()));
    }
    dict
}

/// Core announce logic shared by all announce routes.
///
/// In slave cluster mode the request is forwarded to the master. Otherwise the query is
/// parsed and validated, whitelist/blacklist rules applied, the swarm updated via
/// [`TorrentTracker::handle_announce`], and a bencoded response built: compact peer
/// strings, a dictionary peer list, or an RtcTorrent offer/answer exchange.
///
/// `user_key` is the user to credit, and `key` the access key, as [`http_check_user_key`] and
/// [`http_check_key`] give them: on a slave, the keys themselves, which the master checks.
pub async fn http_service_announce_handler(request: HttpRequest, ip: IpAddr, data: Arc<TorrentTracker>, user_key: Option<UserId>, key: Option<InfoHash>, rtctorrent_enabled: bool) -> HttpResponse
{
    // Every announce route ends up here. `/announce`, and `/{key}/announce` with keys enabled,
    // arrive without a user key; with users enabled they must be refused, as UDP already does.
    if data.config.tracker_config.users_enabled && user_key.is_none() {
        data.update_stats_by_family(ip, StatsEvent::Tcp4Failure, StatsEvent::Tcp6Failure, 1);
        return http_bencode(ERR_UNKNOWN_USER_KEY.clone());
    }
    let query_map = match parse_query(Some(request.query_string())) {
        Ok(result) => result,
        Err(e) => {
            data.update_stats_by_family(ip, StatsEvent::Tcp4Failure, StatsEvent::Tcp6Failure, 1);
            return http_bencode(bencode_failure(&e.to_string()));
        }
    };
    let announce = data.validate_announce(ip, query_map).await;
    let announce_unwrapped = match announce {
        Ok(result) => { result }
        Err(e) => {
            return http_bencode(bencode_failure(&e.to_string()));
        }
    };
    let is_rtc_request = announce_unwrapped.rtctorrent.unwrap_or(false);
    // Must precede `handle_announce`, which stores the client's SDP offer/answer, and forwarding.
    if is_rtc_request && !rtctorrent_enabled {
        return http_bencode(bencode_failure("rtctorrent not enabled"));
    }
    // A slave forwards only after the checks above: the master never sees the listener's
    // `rtctorrent` setting, and its websocket drops the whole cluster link on an oversized frame,
    // which `parse_query`'s length cap now rules out.
    if data.config.tracker_config.cluster == ClusterMode::slave {
        return http_forward(&request, ip, &data, RequestType::Announce, (key, user_key)).await;
    }
    let tracker_config = &data.config.tracker_config;
    if tracker_config.whitelist_enabled && !data.whitelist.check(announce_unwrapped.info_hash) {
        return http_bencode(ERR_UNKNOWN_INFO_HASH.clone());
    }
    if tracker_config.blacklist_enabled && data.blacklist.check(announce_unwrapped.info_hash) {
        return http_bencode(ERR_FORBIDDEN_INFO_HASH.clone());
    }
    let torrent_entry = match data.handle_announce(&announce_unwrapped, user_key).await {
        Ok(result) => { result }
        Err(e) => {
            data.update_stats_by_family(ip, StatsEvent::Tcp4Failure, StatsEvent::Tcp6Failure, 1);
            return http_bencode(bencode_failure(&e.to_string()));
        }
    };
    let request_interval = tracker_config.request_interval as i64;
    let request_interval_minimum = tracker_config.request_interval_minimum as i64;
    let rtc_interval = tracker_config.rtc_interval as i64;
    // Counts come from `counts`, never from the peer maps: those are bounded copies.
    let seeds_count = if is_rtc_request {
        torrent_entry.counts.rtc_seeds as i64
    } else {
        torrent_entry.counts.total_seeds() as i64
    };
    let peers_count = if is_rtc_request {
        torrent_entry.counts.rtc_peers as i64
    } else {
        torrent_entry.counts.total_peers() as i64
    };
    let completed_count = torrent_entry.counts.completed as i64;
    if is_rtc_request {
        let (rtc_peers_list, rtc_answers_list) = http_announce_rtc(&data, &torrent_entry, &announce_unwrapped);
        return http_bencode(ben_map! {
            "rtc interval" => ben_int!(rtc_interval),
            "complete" => ben_int!(seeds_count),
            "incomplete" => ben_int!(peers_count),
            "rtc_peers" => rtc_peers_list,
            "rtc_answers" => rtc_answers_list
        }.encode());
    }

    let (peers_key, peers) = http_announce_peers(&torrent_entry, &announce_unwrapped, ip);
    http_bencode(ben_map! {
        "interval" => ben_int!(request_interval),
        "min interval" => ben_int!(request_interval_minimum),
        "rtc interval" => ben_int!(rtc_interval),
        "complete" => ben_int!(seeds_count),
        "incomplete" => ben_int!(peers_count),
        "downloaded" => ben_int!(completed_count),
        peers_key => peers
    }.encode())
}

/// `GET /{key}/scrape` — scrape with an access key in the path.
///
/// Validates the key before delegating to [`http_service_scrape_handler`].
pub async fn http_service_scrape_key(request: HttpRequest, path: web::Path<String>, data: Data<Arc<HttpServiceData>>) -> HttpResponse
{
    let Some(ip) = http_validate_ip(&request, &data, StatsEvent::Tcp4ScrapesHandled, StatsEvent::Tcp6ScrapesHandled) else {
        return http_bencode(ERR_UNKNOWN_ORIGIN_IP.clone());
    };
    debug!("[DEBUG] Request from {ip}: Scrape with Key");
    let tracker = &data.torrent_tracker;
    let key = match tracker.config.tracker_config.keys_enabled.then(|| http_check_key(tracker, &path.into_inner())).transpose() {
        Ok(key) => key,
        Err(body) => return http_bencode(body.to_vec()),
    };
    http_service_scrape_handler(request, ip, tracker.clone(), key).await
}

/// Core scrape logic shared by the scrape routes.
///
/// In slave cluster mode the request is forwarded to the master; otherwise returns the
/// bencoded `files` dictionary with seed/completed/leech counts per requested info-hash.
pub async fn http_service_scrape_handler(request: HttpRequest, ip: IpAddr, data: Arc<TorrentTracker>, key: Option<InfoHash>) -> HttpResponse
{
    let query_map = match parse_query(Some(request.query_string())) {
        Ok(result) => result,
        Err(e) => {
            data.update_stats_by_family(ip, StatsEvent::Tcp4Failure, StatsEvent::Tcp6Failure, 1);
            return http_bencode(bencode_failure(&e.to_string()));
        }
    };
    // Parsed first so the length cap applies before forwarding too: the master's websocket drops
    // the whole cluster link on an oversized frame.
    if data.config.tracker_config.cluster == ClusterMode::slave {
        return http_forward(&request, ip, &data, RequestType::Scrape, (key, None)).await;
    }
    let scrape = match data.validate_scrape(query_map).await {
        Ok(scrape) => scrape,
        Err(e) => {
            data.update_stats_by_family(ip, StatsEvent::Tcp4Failure, StatsEvent::Tcp6Failure, 1);
            return http_bencode(bencode_failure(&e.to_string()));
        }
    };
    let tracker_config = &data.config.tracker_config;
    let data_scrape = data.handle_scrape(data.clone(), &scrape).await;
    let mut scrape_list = ben_map!();
    let scrape_list_mut = scrape_list.dict_mut().unwrap();
    for (info_hash, counts) in &data_scrape {
        scrape_list_mut.insert(Cow::from(info_hash.0.to_vec()), ben_map! {
            "complete" => ben_int!(counts.total_seeds() as i64),
            "downloaded" => ben_int!(counts.completed as i64),
            "incomplete" => ben_int!(counts.total_peers() as i64)
        });
    }
    http_bencode(ben_map! {
        "interval" => ben_int!(tracker_config.request_interval as i64),
        "min interval" => ben_int!(tracker_config.request_interval_minimum as i64),
        "files" => scrape_list
    }.encode())
}

/// `GET /scrape` — scrape without an access key.
pub async fn http_service_scrape(request: HttpRequest, data: Data<Arc<HttpServiceData>>) -> HttpResponse
{
    let Some(ip) = http_validate_ip(&request, &data, StatsEvent::Tcp4ScrapesHandled, StatsEvent::Tcp6ScrapesHandled) else {
        return http_bencode(ERR_UNKNOWN_ORIGIN_IP.clone());
    };
    debug!("[DEBUG] Request from {ip}: Scrape");
    // Same gate as `http_service_announce`: with keys on, an unkeyed scrape would be the one
    // route that still reports swarm sizes for arbitrary info-hashes to anyone who asks.
    // Keyed clients have `/{key}/scrape`.
    if data.torrent_tracker.config.tracker_config.keys_enabled {
        data.torrent_tracker.update_stats_by_family(ip, StatsEvent::Tcp4Failure, StatsEvent::Tcp6Failure, 1);
        return http_bencode(ERR_MISSING_KEY.clone());
    }
    http_service_scrape_handler(request, ip, data.torrent_tracker.clone(), None).await
}

/// Catch-all handler returning a bencoded `unknown request` failure with HTTP 404.
pub async fn http_service_not_found(request: HttpRequest, data: Data<Arc<HttpServiceData>>) -> HttpResponse
{
    let Some(ip) = http_validate_ip(&request, &data, StatsEvent::Tcp4NotFound, StatsEvent::Tcp6NotFound) else {
        return http_bencode(ERR_UNKNOWN_ORIGIN_IP.clone());
    };
    debug!("[DEBUG] Request from {ip}: 404 Not Found");
    HttpResponse::NotFound().content_type(ContentType::plaintext()).body(ERR_UNKNOWN_REQUEST.clone())
}

/// Determines the client IP, honouring the configured `real_ip` header when trusted
/// proxies are enabled and the request came from a configured proxy; falls back to the
/// socket peer address.
///
/// # Errors
///
/// Returns `None` when no peer address is available.
pub fn retrieve_remote_ip(request: &HttpRequest, trusted_proxies: bool, trusted_proxy_addrs: &[IpAddr], real_ip: &str) -> Option<IpAddr>
{
    // An IPv4 client of a `[::]` listener arrives IPv4-mapped: compared, stored and answered as
    // the IPv4 address it is.
    let origin_ip = request.peer_addr().map(|addr| addr.ip().to_canonical())?;
    if !trusted_proxies {
        return Some(origin_ip);
    }
    let explicit_proxies = !trusted_proxy_addrs.is_empty();
    if explicit_proxies && !trusted_proxy_addrs.contains(&origin_ip) {
        return Some(origin_ip);
    }
    request.headers()
        .get(real_ip)
        .and_then(|header| header.to_str().ok())
        .and_then(|ip_str| {
            // Without an allowlist a proxy is indistinguishable from a client, so private
            // address claims are refused; a configured proxy may legitimately forward them.
            validate_remote_ip(ip_str, explicit_proxies).ok()?;
            IpAddr::from_str(ip_str).ok().map(|ip| ip.to_canonical())
        })
        .or(Some(origin_ip))
}

/// Resolves the client IP and records the connection statistic, then the route's own
/// (`handled_v4` / `handled_v6`, by the client's family). `None` when no IP can be determined,
/// to be answered with `unknown origin ip`.
pub fn http_validate_ip(request: &HttpRequest, data: &HttpServiceData, handled_v4: StatsEvent, handled_v6: StatsEvent) -> Option<IpAddr>
{
    let config = &data.http_trackers_config;
    let ip = retrieve_remote_ip(request, config.trusted_proxies, &config.trusted_proxy_ips, &config.real_ip)?;
    data.torrent_tracker.update_stats_by_family(ip, StatsEvent::Tcp4ConnectionsHandled, StatsEvent::Tcp6ConnectionsHandled, 1);
    data.torrent_tracker.update_stats_by_family(ip, handled_v4, handled_v6, 1);
    Some(ip)
}

/// Parses a 40-character hex access key and checks it against the key list. A slave only parses
/// it: its master checks it against its own list, which a slave may not have loaded and which keys
/// added through the master's API never reach.
///
/// # Errors
///
/// Returns the bencoded failure when the key is malformed or unknown.
pub fn http_check_key(tracker: &TorrentTracker, key: &str) -> Result<InfoHash, &'static [u8]> {
    let key = key.parse::<InfoHash>().map_err(|_| ERR_INVALID_KEY.as_slice())?;
    if tracker.config.tracker_config.cluster != ClusterMode::slave && !tracker.check_key(key) {
        return Err(&ERR_UNKNOWN_KEY);
    }
    Ok(key)
}

/// Parses a 40-character hex user key and resolves it to the user's id. A slave returns the key
/// itself, for its master to resolve: see [`http_check_key`].
///
/// # Errors
///
/// Returns the bencoded failure when the key is malformed or unknown.
pub fn http_check_user_key(tracker: &TorrentTracker, user_key: &str) -> Result<UserId, &'static [u8]> {
    let user_key = user_key.parse::<UserId>().map_err(|_| ERR_INVALID_USER_KEY.as_slice())?;
    if tracker.config.tracker_config.cluster == ClusterMode::slave {
        return Ok(user_key);
    }
    // Users are stored under their id hash, not their announce key: returning the key itself made
    // every HTTP announce credit a user that does not exist, so HTTP never recorded user stats.
    tracker.check_user_key(user_key).ok_or(&ERR_UNKNOWN_USER_KEY)
}

/// Windows-only sanity check that a TCP bind address is available before spawning the server.
///
/// # Errors
///
/// Returns the bind error when the address is already in use.
pub fn http_check_host_and_port_used(bind_address: &str) -> std::io::Result<()> {
    if cfg!(target_os = "windows")
        && let Err(e) = std::net::TcpListener::bind(bind_address)
    {
        log::error!("Unable to bind TCP listener to {bind_address}: {e}");
        return Err(e);
    }
    Ok(())
}
