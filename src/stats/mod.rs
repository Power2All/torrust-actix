/// The tracker's statistics counters as `field: Event` pairs, the one list that `StatsEvent`,
/// `StatsAtomics`, `Stats`, `TorrentTracker::get_stats` and the event-to-counter mapping are
/// generated from. Pass it the name of a macro taking `$($(#[$doc:meta])* $field:ident: $event:ident,)*`.
macro_rules! stats_counters {
    ($callback:ident) => {
        $callback! {
            /// Unix timestamp of the last database save run.
            timestamp_run_save: TimestampSave,
            /// Unix timestamp of the last key-timeout cleanup run.
            timestamp_run_keys_timeout: TimestampKeysTimeout,
            /// Number of torrents currently tracked in memory.
            torrents: Torrents,
            /// Number of torrent stat changes pending the next database flush.
            torrents_updates: TorrentsUpdates,
            /// Number of registered users in memory.
            users: Users,
            /// Number of user stat changes pending the next database flush.
            users_updates: UsersUpdates,
            /// Total number of active seeders across all torrents.
            seeds: Seeds,
            /// Total number of active leechers across all torrents.
            peers: Peers,
            /// Cumulative number of completed downloads recorded by the tracker.
            completed: Completed,
            /// Number of info-hashes on the whitelist.
            whitelist: Whitelist,
            /// Number of pending whitelist changes.
            whitelist_updates: WhitelistUpdates,
            /// Number of info-hashes on the blacklist.
            blacklist: Blacklist,
            /// Number of pending blacklist changes.
            blacklist_updates: BlacklistUpdates,
            /// Number of active announce keys.
            keys: Key,
            /// Number of pending key changes.
            keys_updates: KeyUpdates,
            /// IPv4 HTTP requests that returned a 404 response.
            tcp4_not_found: Tcp4NotFound,
            /// IPv4 HTTP requests that resulted in a tracker error response.
            tcp4_failure: Tcp4Failure,
            /// Total IPv4 HTTP connections handled.
            tcp4_connections_handled: Tcp4ConnectionsHandled,
            /// IPv4 HTTP API requests handled.
            tcp4_api_handled: Tcp4ApiHandled,
            /// IPv4 HTTP announce requests handled.
            tcp4_announces_handled: Tcp4AnnouncesHandled,
            /// IPv4 HTTP scrape requests handled.
            tcp4_scrapes_handled: Tcp4ScrapesHandled,
            /// IPv6 HTTP requests that returned a 404 response.
            tcp6_not_found: Tcp6NotFound,
            /// IPv6 HTTP requests that resulted in a tracker error response.
            tcp6_failure: Tcp6Failure,
            /// Total IPv6 HTTP connections handled.
            tcp6_connections_handled: Tcp6ConnectionsHandled,
            /// IPv6 HTTP API requests handled.
            tcp6_api_handled: Tcp6ApiHandled,
            /// IPv6 HTTP announce requests handled.
            tcp6_announces_handled: Tcp6AnnouncesHandled,
            /// IPv6 HTTP scrape requests handled.
            tcp6_scrapes_handled: Tcp6ScrapesHandled,
            /// IPv4 UDP packets rejected as malformed.
            udp4_bad_request: Udp4BadRequest,
            /// IPv4 UDP packets rejected as invalid (e.g. wrong connection ID).
            udp4_invalid_request: Udp4InvalidRequest,
            /// Total IPv4 UDP connections handled.
            udp4_connections_handled: Udp4ConnectionsHandled,
            /// IPv4 UDP announce requests handled.
            udp4_announces_handled: Udp4AnnouncesHandled,
            /// IPv4 UDP scrape requests handled.
            udp4_scrapes_handled: Udp4ScrapesHandled,
            /// IPv6 UDP packets rejected as malformed.
            udp6_bad_request: Udp6BadRequest,
            /// IPv6 UDP packets rejected as invalid.
            udp6_invalid_request: Udp6InvalidRequest,
            /// Total IPv6 UDP connections handled.
            udp6_connections_handled: Udp6ConnectionsHandled,
            /// IPv6 UDP announce requests handled.
            udp6_announces_handled: Udp6AnnouncesHandled,
            /// IPv6 UDP scrape requests handled.
            udp6_scrapes_handled: Udp6ScrapesHandled,
            /// Current length of the UDP packet processing queue.
            udp_queue_len: UdpQueueLen,
            /// UDP packets dropped because the processing queue was full (`parse_queue_size`).
            /// Drops in the kernel, before the tracker reads a packet, show as `RcvbufErrors` in
            /// `/proc/net/snmp` instead.
            udp_queue_dropped: UdpQueueDropped,
            /// Nodes in the DHT bootstrap node's routing table.
            dht_nodes: DhtNodes,
            /// DHT queries answered (`ping`, `find_node`, `get_peers`).
            dht_queries_handled: DhtQueriesHandled,
            /// DHT packets dropped as malformed, and queries refused (`announce_peer`, unknown methods).
            dht_bad_request: DhtBadRequest,
            /// DHT packets dropped by the `max_queries_per_network` limit.
            dht_rate_limited: DhtRateLimited,
            /// Number of active WebSocket cluster connections.
            ws_connections_active: WsConnectionsActive,
            /// Cumulative WebSocket messages sent to peer nodes.
            ws_requests_sent: WsRequestsSent,
            /// Cumulative WebSocket messages received from peer nodes.
            ws_requests_received: WsRequestsReceived,
            /// Cumulative WebSocket response messages sent.
            ws_responses_sent: WsResponsesSent,
            /// Cumulative WebSocket response messages received.
            ws_responses_received: WsResponsesReceived,
            /// Number of WebSocket connections that timed out.
            ws_timeouts: WsTimeouts,
            /// Number of WebSocket reconnect attempts made by slave nodes.
            ws_reconnects: WsReconnects,
            /// Successful WebSocket cluster authentication handshakes.
            ws_auth_success: WsAuthSuccess,
            /// Failed WebSocket cluster authentication attempts.
            ws_auth_failed: WsAuthFailed,
        }
    };
}

pub mod enums;
pub mod impls;
pub mod structs;