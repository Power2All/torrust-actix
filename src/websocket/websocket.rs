use crate::common::common::{
    load_tls,
    parse_query
};
use crate::common::types::QueryMap;
use crate::http::http::{
    bencode_failure,
    http_announce_peers,
    http_announce_rtc
};
use crate::config::enums::cluster_encoding::ClusterEncoding;
use crate::stats::enums::stats_event::StatsEvent;
use crate::tracker::structs::info_hash::InfoHash;
use crate::tracker::structs::torrent_tracker::TorrentTracker;
use crate::tracker::structs::user_id::UserId;
use crate::udp::structs::udp_server::UdpServer;
use crate::websocket::enums::encoding_error::EncodingError;
use crate::websocket::enums::forward_error::ForwardError;
use crate::websocket::enums::request_type::RequestType;
use crate::websocket::structs::cluster_request::ClusterRequest;
use crate::websocket::structs::cluster_response::ClusterResponse;
use crate::websocket::structs::slave_client_state::SlaveClientState;
use crate::websocket::structs::websocket_service_data::WebSocketServiceData;
use bip_bencode::{
    ben_bytes,
    ben_int,
    ben_map,
    BMutAccess
};
use log::{
    debug,
    error,
    info,
    warn
};
use serde::{
    de::DeserializeOwned,
    Serialize
};
use std::borrow::Cow;
use std::net::{
    IpAddr,
    SocketAddr
};
use std::sync::Arc;

/// Serialises a value using the negotiated cluster wire encoding (MessagePack or JSON).
///
/// # Errors
///
/// Returns an [`EncodingError`] when serialisation fails.
pub fn encode<T: Serialize>(encoding: &ClusterEncoding, value: &T) -> Result<Vec<u8>, EncodingError> {
    match encoding {
        ClusterEncoding::binary | ClusterEncoding::msgpack => rmp_serde::to_vec(value)
            .map_err(|e| EncodingError::SerializationError(e.to_string())),
        ClusterEncoding::json => serde_json::to_vec(value)
            .map_err(|e| EncodingError::SerializationError(e.to_string())),
    }
}

/// Deserialises a value using the negotiated cluster wire encoding (MessagePack or JSON).
///
/// # Errors
///
/// Returns an [`EncodingError`] when the payload is malformed.
pub fn decode<T: DeserializeOwned>(encoding: &ClusterEncoding, data: &[u8]) -> Result<T, EncodingError> {
    match encoding {
        ClusterEncoding::binary | ClusterEncoding::msgpack => rmp_serde::from_slice(data)
            .map_err(|e| EncodingError::DeserializationError(e.to_string())),
        ClusterEncoding::json => serde_json::from_slice(data)
            .map_err(|e| EncodingError::DeserializationError(e.to_string())),
    }
}

/// Master-side dispatcher: routes a decoded [`ClusterRequest`] from a slave to the announce,
/// scrape or raw-UDP processor and returns the response to send back.
pub async fn process_cluster_request(
    tracker: Arc<TorrentTracker>,
    request: ClusterRequest,
) -> ClusterResponse {
    debug!(
        "[WEBSOCKET MASTER] Processing request {} from {}:{} - {:?}",
        request.request_id, request.client_ip, request.client_port, request.request_type
    );
    match request.request_type {
        RequestType::Announce => {
            process_announce(&tracker, &request).await
        }
        RequestType::Scrape => {
            process_scrape(&tracker, &request).await
        }
        RequestType::UdpPacket => {
            process_udp_packet(&tracker, &request).await
        }
    }
}

/// Decodes the query string a slave forwarded. `Err` is the answer to send instead: a cluster
/// error when it is not UTF-8, a bencoded failure when it does not parse.
fn cluster_query(request: &ClusterRequest) -> Result<QueryMap<'_>, ClusterResponse> {
    let query_string = std::str::from_utf8(&request.payload)
        .map_err(|e| ClusterResponse::error(request.request_id, format!("Invalid query string encoding: {e}")))?;
    parse_query(Some(query_string)).map_err(|e| cluster_failure(request, &e.to_string()))
}

/// A bencoded `failure reason` answer to a forwarded request; it reaches the client as is.
fn cluster_failure(request: &ClusterRequest, reason: &str) -> ClusterResponse {
    ClusterResponse::success(request.request_id, bencode_failure(reason))
}

/// Checks the access key and user key a slave forwarded against the master's own lists, as an
/// HTTP request to the master would be checked: the slave only checked that they are well formed,
/// since it may not have the lists loaded, and keys and users added through the master's API never
/// reach it. Returns the user to credit.
fn cluster_keys(tracker: &TorrentTracker, request: &ClusterRequest) -> Result<Option<UserId>, ClusterResponse> {
    let config = &tracker.config.tracker_config;
    if config.keys_enabled {
        match request.key {
            None => return Err(cluster_failure(request, "missing key")),
            Some(key) if !tracker.check_key(InfoHash(key)) => return Err(cluster_failure(request, "unknown key")),
            Some(_) => {}
        }
    }
    match request.user {
        Some(user_key) if config.users_enabled => tracker.check_user_key(UserId(user_key))
            .map(Some)
            .ok_or_else(|| cluster_failure(request, "unknown user key")),
        _ => Ok(None),
    }
}

/// Master-side announce processing for a request forwarded by a slave.
///
/// Parses the forwarded query string, applies whitelist/blacklist rules, updates the swarm
/// and returns the bencoded announce response as a [`ClusterResponse`].
pub async fn process_announce(tracker: &Arc<TorrentTracker>, request: &ClusterRequest) -> ClusterResponse {
    let user = match cluster_keys(tracker, request) {
        Ok(user) => user,
        Err(response) => return response,
    };
    let query_map = match cluster_query(request) {
        Ok(map) => map,
        Err(response) => return response,
    };
    let announce = match tracker.validate_announce(request.client_ip, query_map).await {
        Ok(result) => result,
        Err(e) => return cluster_failure(request, &e.to_string()),
    };
    let tracker_config = &tracker.config.tracker_config;
    if tracker_config.whitelist_enabled && !tracker.whitelist.check(announce.info_hash) {
        return cluster_failure(request, "unknown info_hash");
    }
    if tracker_config.blacklist_enabled && tracker.blacklist.check(announce.info_hash) {
        return cluster_failure(request, "forbidden info_hash");
    }
    let torrent_entry = match tracker.handle_announce(&announce, user).await {
        Ok(result) => result,
        Err(e) => return cluster_failure(request, &e.to_string()),
    };
    if announce.rtctorrent.unwrap_or(false) {
        let rtc_interval = tracker_config.rtc_interval as i64;
        // Counts come from `counts`, never from the peer maps: those are bounded copies.
        let seeds_count  = torrent_entry.counts.rtc_seeds as i64;
        let peers_count  = torrent_entry.counts.rtc_peers as i64;
        let completed_count = torrent_entry.counts.completed as i64;
        let (rtc_peers_list, rtc_answers_list) = http_announce_rtc(tracker, &torrent_entry, &announce);
        let response_bytes = ben_map! {
            "interval"     => ben_int!(tracker_config.request_interval as i64),
            "min interval" => ben_int!(tracker_config.request_interval_minimum as i64),
            "rtc interval" => ben_int!(rtc_interval),
            "complete"     => ben_int!(seeds_count),
            "incomplete"   => ben_int!(peers_count),
            "downloaded"   => ben_int!(completed_count),
            "peers"        => ben_bytes!(b"" as &[u8]),
            "rtc_peers"    => rtc_peers_list,
            "rtc_answers"  => rtc_answers_list
        }.encode();
        return ClusterResponse::success(request.request_id, response_bytes);
    }
    let (peers_key, peers) = http_announce_peers(&torrent_entry, &announce, request.client_ip);
    let response_bytes = ben_map! {
        "interval" => ben_int!(tracker_config.request_interval as i64),
        "min interval" => ben_int!(tracker_config.request_interval_minimum as i64),
        "complete" => ben_int!(torrent_entry.counts.total_seeds() as i64),
        "incomplete" => ben_int!(torrent_entry.counts.total_peers() as i64),
        "downloaded" => ben_int!(torrent_entry.counts.completed as i64),
        peers_key => peers
    }.encode();
    ClusterResponse::success(request.request_id, response_bytes)
}

/// Master-side scrape processing for a request forwarded by a slave; returns the bencoded
/// `files` dictionary as a [`ClusterResponse`].
pub async fn process_scrape(tracker: &Arc<TorrentTracker>, request: &ClusterRequest) -> ClusterResponse {
    if let Err(response) = cluster_keys(tracker, request) {
        return response;
    }
    let query_map = match cluster_query(request) {
        Ok(map) => map,
        Err(response) => return response,
    };
    let scrape = match tracker.validate_scrape(query_map).await {
        Ok(result) => result,
        Err(e) => return cluster_failure(request, &e.to_string()),
    };
    let data_scrape = tracker.handle_scrape(tracker.clone(), &scrape).await;
    let mut files_map = ben_map!();
    let files_map_mut = files_map.dict_mut().unwrap();
    for (info_hash, counts) in &data_scrape {
        files_map_mut.insert(
            Cow::from(info_hash.0.to_vec()),
            ben_map! {
                "complete" => ben_int!(counts.total_seeds() as i64),
                "downloaded" => ben_int!(counts.completed as i64),
                "incomplete" => ben_int!(counts.total_peers() as i64)
            }
        );
    }
    let response_bytes = ben_map! {
        "files" => files_map
    }.encode();
    ClusterResponse::success(request.request_id, response_bytes)
}

/// Master-side handling of a raw UDP tracker packet forwarded by a slave; runs the normal
/// UDP request pipeline and returns the encoded UDP response bytes.
pub async fn process_udp_packet(tracker: &Arc<TorrentTracker>, request: &ClusterRequest) -> ClusterResponse {
    let remote_addr = SocketAddr::new(request.client_ip, request.client_port);
    let Some(response) = UdpServer::handle_packet(
        remote_addr,
        &request.payload,
        tracker,
        false,
    ).await else {
        // Nothing to send back: the slave then sends no datagram either.
        return ClusterResponse::error(request.request_id, "Unparseable UDP packet".to_string());
    };
    match response.write_to_vec() {
        Ok(buffer) => ClusterResponse::success(request.request_id, buffer),
        Err(e) => {
            error!("[WEBSOCKET MASTER] Failed to encode UDP response: {e}");
            ClusterResponse::error(request.request_id, format!("Failed to encode UDP response: {e}"))
        }
    }
}

/// Starts the cluster master WebSocket listener (optionally over TLS) that slaves connect to.
///
/// Returns the Actix [`ServerHandle`](actix_web::dev::ServerHandle) for shutdown plus the server future to await.
pub async fn websocket_master_service(
    addr: SocketAddr,
    tracker: Arc<TorrentTracker>,
) -> (actix_web::dev::ServerHandle, impl std::future::Future<Output = Result<(), std::io::Error>>) {
    use actix_web::{
        web,
        App,
        HttpServer
    };
    use crate::ssl::enums::server_identifier::ServerIdentifier;
    use log::error;
    use std::process::exit;
    use std::time::Duration;

    let config = tracker.config.clone();
    let master_id = format!("{:032x}", rand::random::<u128>());
    info!("[WEBSOCKET MASTER] Master UUID: {master_id}");
    let cluster = &config.tracker_config;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .thread_name("cluster")
        .worker_threads(cluster.cluster_threads.max(1) as usize)
        .enable_all()
        .build()
        .unwrap_or_else(|e| {
            error!("[WEBSOCKET MASTER] Unable to start the request runtime: {e}");
            exit(1);
        });
    let handle = runtime.handle().clone();
    // Lives until the process exits, like `main`'s runtimes: dropping one inside async code panics.
    std::mem::forget(runtime);
    let service_data = Arc::new(WebSocketServiceData {
        tracker: tracker.clone(),
        config: config.clone(),
        master_id,
        runtime: handle,
    });
    let tls_config = cluster.cluster_ssl.then(|| load_tls(
        "WEBSOCKET MASTER",
        &format!("Starting WSS server on {addr}"),
        &tracker.certificate_store,
        ServerIdentifier::WebSocketMaster(addr.to_string()),
        &cluster.cluster_ssl_cert,
        &cluster.cluster_ssl_key
    ));
    if tls_config.is_none() {
        info!("[WEBSOCKET MASTER] Starting WS server on {addr}");
    }
    let server = HttpServer::new(move || {
        App::new()
            .app_data(web::Data::new(service_data.clone()))
            .route("/cluster", web::get().to(websocket_handler))
    })
    .keep_alive(Duration::from_secs(cluster.cluster_keep_alive))
    .client_request_timeout(Duration::from_secs(cluster.cluster_request_timeout))
    .client_disconnect_timeout(Duration::from_secs(cluster.cluster_disconnect_timeout))
    .workers(cluster.cluster_threads as usize)
    .max_connections(cluster.cluster_max_connections as usize);
    let server = match tls_config {
        Some(tls_config) => server
            .max_connection_rate(cluster.tls_connection_rate as usize)
            .bind_rustls_0_23((addr.ip(), addr.port()), tls_config),
        None => server.bind((addr.ip(), addr.port())),
    }
    .unwrap_or_else(|e| {
        error!("[WEBSOCKET MASTER] Unable to bind to {addr}: {e}");
        exit(1);
    })
    .disable_signals()
    .run();
    (server.handle(), server)
}

/// Actix route handler upgrading an incoming master-side connection to the cluster
/// WebSocket protocol.
///
/// # Errors
///
/// Returns the Actix error when the WebSocket handshake fails.
pub async fn websocket_handler(
    req: actix_web::HttpRequest,
    stream: actix_web::web::Payload,
    data: actix_web::web::Data<Arc<WebSocketServiceData>>,
) -> Result<actix_web::HttpResponse, actix_web::Error> {
    use crate::websocket::structs::cluster_connection::ClusterConnection;

    let (response, session, messages) = actix_ws::handle(&req, stream)?;
    // Slaves cap what they forward at 8 KiB of query string, but an encoded request is several times
    // that and the 64 KiB default closes the whole cluster link on overflow; 1 MiB leaves room,
    // including for slaves still on an older version during a rolling upgrade.
    let messages = messages
        .max_frame_size(1 << 20)
        .aggregate_continuations()
        .max_continuation_size(1 << 20);
    actix_web::rt::spawn(ClusterConnection::new(data.get_ref().clone()).run(session, messages));
    Ok(response)
}

pub static SLAVE_CLIENT: std::sync::LazyLock<SlaveClientState> = std::sync::LazyLock::new(SlaveClientState::default);

/// Assigns a request id, sends a client request (announce, scrape or raw UDP packet) to the
/// cluster master and awaits the matching response.
///
/// # Errors
///
/// Returns a [`ForwardError`] when not connected, the request times out, encoding fails or the
/// master answers with an error.
pub async fn forward_request(
    tracker: &Arc<TorrentTracker>,
    protocol: crate::websocket::enums::protocol_type::ProtocolType,
    request_type: RequestType,
    client_ip: IpAddr,
    client_port: u16,
    payload: Vec<u8>,
    keys: (Option<InfoHash>, Option<UserId>),
) -> Result<ClusterResponse, ForwardError> {
    if SLAVE_CLIENT.link.read().is_none() {
        return Err(ForwardError::NotConnected);
    }
    let request_id = SLAVE_CLIENT.next_request_id();
    let (tx, rx) = tokio::sync::oneshot::channel();
    // Registered before it is sent, so the answer always finds it.
    if !SLAVE_CLIENT.register(request_id, tx) {
        return Err(ForwardError::Overloaded);
    }
    let sent = match SLAVE_CLIENT.link.read().as_ref() {
        None => Err(ForwardError::NotConnected),
        Some((encoding, sender)) => {
            let mut request = ClusterRequest::new(request_id, protocol, request_type, client_ip, client_port, payload);
            request.key = keys.0.map(|key| key.0);
            request.user = keys.1.map(|user_key| user_key.0);
            match encode(encoding, &request) {
                Ok(encoded) => sender.send(encoded).map_err(|_| ForwardError::ConnectionLost),
                Err(e) => Err(ForwardError::EncodingError(e.to_string())),
            }
        }
    };
    if let Err(e) = sent {
        SLAVE_CLIENT.take(request_id);
        return Err(e);
    }
    tracker.update_stats(StatsEvent::WsRequestsSent, 1);
    let timeout_duration = std::time::Duration::from_secs(tracker.config.tracker_config.cluster_request_timeout);
    match tokio::time::timeout(timeout_duration, rx).await {
        Ok(Ok(response)) => {
            tracker.update_stats(StatsEvent::WsResponsesReceived, 1);
            // A failure on the master arrives as an ordinary response; returned as `Ok`, its empty
            // payload went out as an empty 200 (HTTP) or an empty datagram (UDP).
            if response.success {
                Ok(response)
            } else {
                Err(ForwardError::MasterError(response.error_message.unwrap_or_else(|| "Cluster master error".to_string())))
            }
        }
        Ok(Err(_)) => {
            tracker.update_stats(StatsEvent::WsTimeouts, 1);
            Err(ForwardError::ConnectionLost)
        }
        Err(_) => {
            SLAVE_CLIENT.take(request_id);
            tracker.update_stats(StatsEvent::WsTimeouts, 1);
            Err(ForwardError::Timeout)
        }
    }
}

/// Runs the slave-side cluster client: connects to the master, performs the token handshake,
/// then pumps forwarded requests/responses, reconnecting on failure until shutdown.
pub async fn start_slave_client(tracker: Arc<TorrentTracker>) {
    let config = tracker.config.clone();
    let master_address = &config.tracker_config.cluster_master_address;
    let token = &config.tracker_config.cluster_token;
    let use_ssl = config.tracker_config.cluster_ssl;
    let reconnect_interval = config.tracker_config.cluster_reconnect_interval;
    let protocol = if use_ssl { "wss" } else { "ws" };
    let websocket_url = format!("{protocol}://{master_address}/cluster");
    let slave_id = format!("{:032x}", rand::random::<u128>());
    info!("[WEBSOCKET SLAVE] Starting slave client, connecting to {websocket_url}");
    info!("[WEBSOCKET SLAVE] Slave UUID: {slave_id}");
    loop {
        match connect_to_master(
            &tracker,
            &websocket_url,
            token,
            &slave_id,
        ).await {
            Ok(()) => {
                info!("[WEBSOCKET SLAVE] Disconnected from master");
            }
            Err(e) => {
                error!("[WEBSOCKET SLAVE] Connection error: {e}");
            }
        }
        *SLAVE_CLIENT.link.write() = None;
        SLAVE_CLIENT.fail_all();
        tracker.update_stats(StatsEvent::WsReconnects, 1);
        info!(
            "[WEBSOCKET SLAVE] Reconnecting in {reconnect_interval} seconds..."
        );
        tokio::time::sleep(std::time::Duration::from_secs(reconnect_interval)).await;
    }
}

async fn connect_to_master(
    tracker: &Arc<TorrentTracker>,
    websocket_url: &str,
    token: &str,
    slave_id: &str,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    use crate::websocket::structs::handshake_request::{
        HandshakeRequest,
        CLUSTER_PROTOCOL_VERSION,
    };
    use crate::websocket::structs::handshake_response::HandshakeResponse;
    use futures_util::{
        SinkExt,
        StreamExt
    };
    use tokio_tungstenite::{
        connect_async,
        tungstenite::Message
    };

    debug!("[WEBSOCKET SLAVE] Connecting to master: {websocket_url}");
    let (ws_stream, _) = connect_async(websocket_url).await?;
    let (mut write, mut read) = ws_stream.split();
    info!("[WEBSOCKET SLAVE] Connected, sending handshake...");
    let handshake = HandshakeRequest::new(token.to_string(), slave_id.to_string());
    let handshake_data = serde_json::to_vec(&handshake)?;
    write.send(Message::Binary(handshake_data.into())).await?;
    let handshake_response: HandshakeResponse = match read.next().await {
        Some(Ok(Message::Binary(data))) => serde_json::from_slice(&data)?,
        Some(Ok(Message::Text(text))) => serde_json::from_str(&text)?,
        Some(Err(e)) => return Err(format!("WebSocket error during handshake: {e}").into()),
        None => return Err("Connection closed during handshake".into()),
        _ => return Err("Unexpected message type during handshake".into()),
    };
    if !handshake_response.success {
        let error_msg = handshake_response.error.unwrap_or_else(|| "Unknown error".to_string());
        error!("[WEBSOCKET SLAVE] Handshake failed: {error_msg}");
        tracker.update_stats(StatsEvent::WsAuthFailed, 1);
        return Err(format!("Handshake failed: {error_msg}").into());
    }
    if handshake_response.version != CLUSTER_PROTOCOL_VERSION {
        warn!(
            "[WEBSOCKET SLAVE] Protocol version mismatch: master={}, slave={}",
            handshake_response.version, CLUSTER_PROTOCOL_VERSION
        );
    }
    let encoding = handshake_response.encoding.unwrap_or(ClusterEncoding::binary);
    let master_id = handshake_response.master_id.unwrap_or_else(|| "unknown".to_string());
    info!(
        "[WEBSOCKET SLAVE] Handshake successful, connected to master UUID: {master_id}, using encoding: {encoding:?}"
    );
    tracker.update_stats(StatsEvent::WsAuthSuccess, 1);
    tracker.update_stats(StatsEvent::WsConnectionsActive, 1);
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Vec<u8>>();
    *SLAVE_CLIENT.link.write() = Some((encoding.clone(), tx));
    // Writes every request queued by the time it gets to run, then flushes once: one write to
    // the socket (and one TLS record) per batch instead of per request.
    let write_handle = tokio::spawn(async move {
        'writer: while let Some(data) = rx.recv().await {
            if write.feed(Message::Binary(data.into())).await.is_err() {
                break;
            }
            while let Ok(data) = rx.try_recv() {
                if write.feed(Message::Binary(data.into())).await.is_err() {
                    break 'writer;
                }
            }
            if write.flush().await.is_err() {
                break;
            }
        }
    });
    let encoding_for_read = encoding.clone();
    while let Some(msg) = read.next().await {
        match msg {
            Ok(Message::Binary(data)) => {
                handle_response(&encoding_for_read, &data);
            }
            Ok(Message::Ping(data)) => {
                debug!("[WEBSOCKET SLAVE] Received ping");

                let _ = data;
            }
            Ok(Message::Pong(_)) => {
                debug!("[WEBSOCKET SLAVE] Received pong");
            }
            Ok(Message::Close(_)) => {
                info!("[WEBSOCKET SLAVE] Received close from master");
                break;
            }
            Err(e) => {
                error!("[WEBSOCKET SLAVE] WebSocket error: {e}");
                break;
            }
            _ => {}
        }
    }
    write_handle.abort();
    tracker.update_stats(StatsEvent::WsConnectionsActive, -1);
    Ok(())
}

fn handle_response(encoding: &ClusterEncoding, data: &[u8]) {
    let response: ClusterResponse = match decode(encoding, data) {
        Ok(r) => r,
        Err(e) => {
            error!("[WEBSOCKET SLAVE] Failed to decode response: {e}");
            return;
        }
    };
    if let Some(sender) = SLAVE_CLIENT.take(response.request_id) {
        let _ = sender.send(response);
    } else {
        warn!(
            "[WEBSOCKET SLAVE] Received response for unknown request: {}",
            response.request_id
        );
    }
}

/// Builds the bencoded `failure reason` body sent to BitTorrent clients when cluster
/// forwarding fails.
pub fn create_cluster_error_response(error: &ForwardError) -> Vec<u8> {
    let message = match error {
        ForwardError::NotConnected => "Cluster connection lost",
        ForwardError::Timeout => "Cluster timeout",
        ForwardError::MasterError(msg) => msg.as_str(),
        ForwardError::ConnectionLost => "Cluster connection lost",
        ForwardError::EncodingError(_) => "Cluster encoding error",
        ForwardError::Overloaded => "Cluster overloaded",
    };
    bencode_failure(message)
}
