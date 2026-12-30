use crate::common::structs::custom_error::CustomError;
use crate::common::structs::number_of_bytes::NumberOfBytes;
use crate::common::types::QueryMap;
use crate::security::security::{
    validate_peer_message,
    MAX_OFFER_ID_LENGTH,
    MAX_SCRAPE_TORRENTS
};
use crate::tracker::enums::announce_event::AnnounceEvent;
use crate::tracker::structs::announce_query_request::AnnounceQueryRequest;
use crate::tracker::structs::info_hash::InfoHash;
use crate::tracker::structs::peer_id::PeerId;
use crate::tracker::structs::peer_timestamp::PeerTimestamp;
use crate::tracker::structs::rtc_data::RtcData;
use crate::tracker::structs::scrape_query_request::ScrapeQueryRequest;
use crate::tracker::structs::announce_entry::AnnounceEntry;
use crate::tracker::structs::torrent_peer::TorrentPeer;
use crate::tracker::structs::torrent_tracker::TorrentTracker;
use crate::tracker::structs::torrent_counts::TorrentCounts;
use crate::tracker::structs::user_entry_item::MAX_USER_TOTAL;
use crate::tracker::structs::user_id::UserId;
use log::debug;
use std::collections::BTreeMap;
use std::net::{
    IpAddr,
    SocketAddr
};
use std::sync::Arc;

impl TorrentTracker {
    /// Parses and validates an announce query string into an [`AnnounceQueryRequest`].
    ///
    /// Enforces required fields (`info_hash`, `peer_id`, `port`), clamps `numwant` to 72 and
    /// bounds the optional WebRTC fields (`rtcoffer`, `rtcanswer`, `rtcanswerfor`).
    ///
    /// # Errors
    ///
    /// Returns a [`CustomError`] describing the first missing or invalid field.
    pub async fn validate_announce(&self, remote_addr: IpAddr, query: QueryMap<'_>) -> Result<AnnounceQueryRequest, CustomError>
    {
        let transaction = crate::utils::sentry_tracing::start_trace_transaction("validate_announce", "tracker");

        let now = std::time::Instant::now();

        #[inline]
        fn get_required_bytes<'a>(query: &'a QueryMap<'_>, field: &str, expected_len: Option<usize>) -> Result<&'a [u8], CustomError> {
            let value = query.get(field)
                .ok_or_else(|| CustomError::new(&format!("missing {field}")))?
                .first()
                .ok_or_else(|| CustomError::new(&format!("no {field} given")))?;
            if let Some(len) = expected_len && value.len() != len {
                return Err(CustomError::new(&format!("invalid {field} size")));
            }
            Ok(value)
        }

        #[inline]
        fn parse_integer<T: std::str::FromStr>(query: &QueryMap<'_>, field: &str) -> Result<T, CustomError> {
            let bytes = get_required_bytes(query, field, None)?;
            let str_value = std::str::from_utf8(bytes)
                .map_err(|_| CustomError::new(&format!("invalid {field}")))?;
            str_value.parse::<T>()
                .map_err(|_| CustomError::new(&format!("missing or invalid {field}")))
        }

        let info_hash_bytes = get_required_bytes(&query, "info_hash", Some(20))?;
        let peer_id_bytes = get_required_bytes(&query, "peer_id", Some(20))?;
        let port_integer = parse_integer::<u16>(&query, "port")?;
        let info_hash = InfoHash::from(info_hash_bytes);
        let peer_id = PeerId::from(peer_id_bytes);
        let uploaded_integer = parse_integer::<u64>(&query, "uploaded").unwrap_or(0);
        let downloaded_integer = parse_integer::<u64>(&query, "downloaded").unwrap_or(0);
        let left_integer = parse_integer::<u64>(&query, "left").unwrap_or(0);
        let compact_bool = query.get("compact")
            .and_then(|v| v.first())
            .and_then(|bytes| std::str::from_utf8(bytes).ok())
            .and_then(|s| s.parse::<u8>().ok())
            .is_some_and(|v| v == 1);
        let event_integer = query.get("event")
            .and_then(|v| v.first())
            .and_then(|bytes| std::str::from_utf8(bytes).ok())
            .map_or(AnnounceEvent::Started, |s| {
                if s.eq_ignore_ascii_case("stopped") {
                    AnnounceEvent::Stopped
                } else if s.eq_ignore_ascii_case("completed") {
                    AnnounceEvent::Completed
                } else {
                    AnnounceEvent::Started
                }
            });
        let no_peer_id_bool = query.contains_key("no_peer_id");
        let numwant_integer = query.get("numwant")
            .and_then(|v| v.first())
            .and_then(|bytes| std::str::from_utf8(bytes).ok())
            .and_then(|s| s.parse::<u64>().ok())
            .map_or(72, |v| if v == 0 || v > 72 { 72 } else { v });
        // HTTP keys are free-form text; fold them to the UDP width with a fixed-seed hash so the
        // comparison in `TorrentPeer::is_same_client` is the same for both protocols.
        let key = query.get("key")
            .and_then(|v| v.first())
            .filter(|bytes| !bytes.is_empty())
            .map(|bytes| ahash::RandomState::with_seeds(1, 2, 3, 4).hash_one(bytes) as u32);
        let rtctorrent_bool = query.get("rtctorrent")
            .and_then(|v| v.first())
            .and_then(|bytes| std::str::from_utf8(bytes).ok())
            .and_then(|s| s.parse::<u8>().ok())
            .map(|v| v == 1);
        let rtcoffer_string = query.get("rtcoffer")
            .and_then(|v| v.first())
            .and_then(|bytes| std::str::from_utf8(bytes).ok())
            .map(std::string::ToString::to_string);
        let rtcanswer_string = query.get("rtcanswer")
            .and_then(|v| v.first())
            .and_then(|bytes| std::str::from_utf8(bytes).ok())
            .map(std::string::ToString::to_string);
        let rtcanswerfor_string = query.get("rtcanswerfor")
            .and_then(|v| v.first())
            .and_then(|bytes| std::str::from_utf8(bytes).ok())
            .map(std::string::ToString::to_string);
        if let Some(ref offer) = rtcoffer_string {
            validate_peer_message(offer).map_err(|_| CustomError::new("rtcoffer exceeds maximum size"))?;
        }
        if let Some(ref answer) = rtcanswer_string {
            validate_peer_message(answer).map_err(|_| CustomError::new("rtcanswer exceeds maximum size"))?;
        }
        if let Some(ref answer_for) = rtcanswerfor_string && answer_for.len() > MAX_OFFER_ID_LENGTH {
            return Err(CustomError::new("rtcanswerfor exceeds maximum size"));
        }
        let elapsed = now.elapsed();
        debug!("[PERF] Announce validation took: {elapsed:?}");

        if let Some(txn) = transaction {
            txn.set_tag("remote_addr", remote_addr.to_string());
            txn.set_tag("info_hash_length", query.get("info_hash").map_or(0, smallvec::SmallVec::len).to_string());
            txn.finish();
        }

        Ok(AnnounceQueryRequest {
            info_hash,
            peer_id,
            port: port_integer,
            uploaded: uploaded_integer,
            downloaded: downloaded_integer,
            left: left_integer,
            compact: compact_bool,
            no_peer_id: no_peer_id_bool,
            event: event_integer,
            remote_addr,
            key,
            numwant: numwant_integer,
            rtctorrent: rtctorrent_bool,
            rtcoffer: rtcoffer_string,
            rtcanswer: rtcanswer_string,
            rtcanswerfor: rtcanswerfor_string,
        })
    }

    /// Applies a validated announce to the swarm and returns the response snapshot.
    ///
    /// `Started`/`None` and `Completed` events insert or refresh the peer (`Completed` also counts a
    /// finished download); `Stopped` removes it.
    /// When enabled, user statistics and the persistence/cache update queues are maintained as
    /// part of the same call. The returned [`AnnounceEntry`] carries bounded peer maps plus
    /// exact swarm counts for building the client response.
    ///
    /// # Errors
    ///
    /// Currently infallible in practice; the `Result` is kept for interface stability.
    pub async fn handle_announce(&self, announce_query: &AnnounceQueryRequest, user_key: Option<UserId>) -> Result<AnnounceEntry, CustomError>
    {
        let data = self;
        let transaction = crate::utils::sentry_tracing::start_trace_transaction("handle_announce", "tracker");

        let now = std::time::Instant::now();
        let torrent_peer = TorrentPeer {
            peer_addr: SocketAddr::new(announce_query.remote_addr, announce_query.port),
            updated: PeerTimestamp::now(),
            uploaded: NumberOfBytes(announce_query.uploaded as i64),
            downloaded: NumberOfBytes(announce_query.downloaded as i64),
            left: NumberOfBytes(announce_query.left as i64),
            key: announce_query.key,
            rtc_data: if announce_query.rtctorrent.unwrap_or(false) {
                Some(Box::new(RtcData::new(announce_query.rtcoffer.as_deref())))
            } else {
                None
            },
        };
        // Gated on `rtctorrent` like the offer path below: the caller only checks its listener's
        // `rtctorrent` setting against this flag, so without it an announce carrying just
        // `rtcanswer` + `rtcanswerfor` writes into RTC state through a listener that has the
        // feature switched off.
        if announce_query.rtctorrent.unwrap_or(false)
            && let Some(ref sdp_answer) = announce_query.rtcanswer
            && let Some(ref target_hex) = announce_query.rtcanswerfor
            && let Ok(bytes) = hex::decode(target_hex)
            && let Some(arr) = bytes.get(..20).and_then(|s| <[u8; 20]>::try_from(s).ok()) {
            let seeder_peer_id = PeerId(arr);
            data.store_rtc_answer(
                announce_query.info_hash,
                seeder_peer_id,
                announce_query.peer_id,
                sdp_answer
            );
        }
        // The offer is stored by `add_torrent_peer` with the rest of the peer, and only when it
        // accepts the announce: anyone may send another client's peer id.
        let is_persistent = data.config.database_structure.torrents.persistent.unwrap_or(data.config.database.persistent);
        // A user change is queued when something reads it: the database, or the cache (`<prefix>u:<id>`).
        // Torrent changes are queued by `add_torrent_peer` / `remove_torrent_peer` themselves.
        let users_need_update = data.config.database_structure.users.persistent.unwrap_or(data.config.database.persistent) || data.cache.is_some();
        let users_enabled = data.config.tracker_config.users_enabled;
        let result = match announce_query.event {
            AnnounceEvent::Started | AnnounceEvent::None | AnnounceEvent::Completed => {
                let completed = announce_query.event == AnnounceEvent::Completed;
                debug!("[HANDLE ANNOUNCE] Adding to infohash {} peerid {}", announce_query.info_hash, announce_query.peer_id);
                // A refused announce returns before any of the work below. Queueing a
                // persistence or cache update for an info-hash the tracker declined to hold
                // would just move an announce flood from memory into the database, and crediting
                // user activity (`completed` in particular) would grow `torrents_active` just as
                // unboundedly.
                let Some(torrent_entry) = data.add_torrent_peer(
                    announce_query.info_hash,
                    announce_query.peer_id,
                    torrent_peer,
                    completed
                ) else {
                    return Err(CustomError::new("torrent limit reached"));
                };
                let torrent_entry = if announce_query.rtctorrent.unwrap_or(false) {
                    data.get_rtctorrent_peers(
                        announce_query.info_hash,
                        completed || announce_query.left == 0,
                        announce_query.peer_id
                    )
                } else {
                    let mut torrent_entry = torrent_entry;
                    crate::dht::dht::add_peer_hint(&data.config.dht_server, &mut torrent_entry, announce_query.left == 0);
                    torrent_entry
                };
                if users_enabled && let Some(user_id) = user_key {
                    let timestamp = crate::common::common::current_time();
                    data.update_user_on_announce(user_id, users_need_update, |user| {
                        user.updated = timestamp;
                        if completed {
                            user.completed = user.completed.saturating_add(1);
                        } else {
                            user.torrents_active.insert(announce_query.info_hash, timestamp);
                        }
                    });
                }
                let elapsed = now.elapsed();
                debug!("[PERF] Announce {:?} handling took: {elapsed:?}", announce_query.event);
                Ok(torrent_entry)
            }
            AnnounceEvent::Stopped => {
                debug!("[HANDLE ANNOUNCE] Removing from infohash {} peerid {}", announce_query.info_hash, announce_query.peer_id);
                let (removed, remaining) = data.remove_torrent_peer(
                    announce_query.info_hash,
                    announce_query.peer_id,
                    is_persistent,
                    false,
                    Some((announce_query.remote_addr, announce_query.key))
                );
                // Credited whether or not the swarm survived: the last peer's `stopped` used to
                // drop its session totals along with the torrent.
                if removed && users_enabled && let Some(user_id) = user_key {
                    let timestamp = crate::common::common::current_time();
                    data.update_user_on_announce(user_id, users_need_update, |user| {
                        // Both values are whatever the client claims, so they saturate
                        // rather than wrap, and stop at what the database can store: a
                        // larger total would fail every later save (PostgreSQL) or stop
                        // the tracker from loading its users at boot (SQLite).
                        user.uploaded = user.uploaded.saturating_add(announce_query.uploaded).min(MAX_USER_TOTAL);
                        user.downloaded = user.downloaded.saturating_add(announce_query.downloaded).min(MAX_USER_TOTAL);
                        user.updated = timestamp;
                        user.torrents_active.remove(&announce_query.info_hash);
                    });
                }
                // `None` when the peer was not removed, or the swarm emptied and was dropped.
                let torrent_entry = remaining.unwrap_or_default();
                let elapsed = now.elapsed();
                debug!("[PERF] Announce Stopped handling took: {elapsed:?}");
                Ok(torrent_entry)
            }
        };

        if let Some(txn) = transaction {
            txn.set_tag("event_type", format!("{:?}", announce_query.event));
            txn.set_tag("info_hash", hex::encode(announce_query.info_hash.0));
            txn.set_tag("has_user_key", user_key.is_some().to_string());
            txn.set_tag("is_rtctorrent", announce_query.rtctorrent.unwrap_or(false).to_string());
            txn.finish();
        }

        result
    }

    /// Parses and validates a scrape query string into a [`ScrapeQueryRequest`].
    ///
    /// Accepts up to `MAX_SCRAPE_TORRENTS` well-formed 20-byte info-hashes.
    ///
    /// # Errors
    ///
    /// Returns a [`CustomError`] when no info-hash is supplied or one has an invalid length.
    pub async fn validate_scrape(&self, query: QueryMap<'_>) -> Result<ScrapeQueryRequest, CustomError>
    {
        let now = std::time::Instant::now();
        match query.get("info_hash") {
            None => Err(CustomError::new("missing info_hash")),
            Some(result) => {
                if result.is_empty() {
                    return Err(CustomError::new("no info_hash given"));
                }
                let cap = result.len().min(MAX_SCRAPE_TORRENTS);
                let mut info_hash_vec = Vec::with_capacity(cap);
                for hash in result.iter().take(MAX_SCRAPE_TORRENTS) {
                    if hash.len() != 20 {
                        return Err(CustomError::new("an invalid info_hash was given"));
                    }
                    info_hash_vec.push(InfoHash::from(&**hash));
                }
                let elapsed = now.elapsed();
                debug!("[PERF] Scrape validation took: {elapsed:?}");
                Ok(ScrapeQueryRequest { info_hash: info_hash_vec })
            }
        }
    }

    /// Returns the seed/peer/completed counters for every requested info-hash.
    ///
    /// Unknown torrents yield all-zero counts, matching BEP 48 expectations.
    pub async fn handle_scrape(&self, data: Arc<TorrentTracker>, scrape_query: &ScrapeQueryRequest) -> BTreeMap<InfoHash, TorrentCounts>
    {
        let transaction = crate::utils::sentry_tracing::start_trace_transaction("handle_scrape", "tracker");

        let now = std::time::Instant::now();
        // A torrent the whitelist or blacklist refuses reports nothing, though it may still be
        // held (persisted, or listed after its peers came). Zeros rather than leaving it out: a
        // UDP scrape answer is read by position.
        let lists = &data.config.tracker_config;
        let result = scrape_query.info_hash.iter()
            .map(|&info_hash| {
                let refused = (lists.whitelist_enabled && !data.whitelist.check(info_hash)) || (lists.blacklist_enabled && data.blacklist.check(info_hash));
                let counts = if refused { TorrentCounts::default() } else { data.get_torrent_counts(info_hash).unwrap_or_default() };
                (info_hash, counts)
            })
            .collect();
        let elapsed = now.elapsed();
        debug!("[PERF] Scrape handling took: {elapsed:?}");

        if let Some(txn) = transaction {
            txn.set_tag("num_info_hashes", scrape_query.info_hash.len().to_string());
            txn.finish();
        }

        result
    }
}