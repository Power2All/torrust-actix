#[cfg(test)]
mod tracker_tests {
    use crate::common::structs::number_of_bytes::NumberOfBytes;
    use crate::config::structs::configuration::Configuration;
    use crate::tracker::enums::announce_event::AnnounceEvent;
    use crate::tracker::structs::info_hash::InfoHash;
    use crate::tracker::structs::peer_id::PeerId;
    use crate::tracker::structs::torrent_peer::TorrentPeer;
    use crate::tracker::structs::announce_query_request::AnnounceQueryRequest;
    use crate::tracker::structs::torrent_tracker::TorrentTracker;
    use crate::tracker::structs::user_entry_item::UserEntryItem;
    use crate::tracker::structs::user_id::UserId;
    use std::collections::BTreeMap;
    use std::net::{
        IpAddr,
        SocketAddr
    };
    use std::str::FromStr;
    use std::sync::Arc;

    /// Builds an in-memory tracker. `max_torrents` of 0 keeps the unlimited default.
    async fn tracker(max_torrents: u64) -> TorrentTracker {
        tracker_with(max_torrents, false).await
    }

    /// As [`tracker`], but `persistent` turns on the update queue so a test can assert that a
    /// refused announce never reaches it.
    async fn tracker_with(max_torrents: u64, persistent: bool) -> TorrentTracker {
        let mut config = Configuration::init();
        config.database.path = "sqlite::memory:".to_string();
        config.database.persistent = persistent;
        config.tracker_config.max_torrents = max_torrents;
        config.tracker_config.users_enabled = true;
        TorrentTracker::new(Arc::new(config), false).await
    }

    /// Adds a user and returns its lookup id, for asserting that refused announces leave the
    /// user's activity and counters alone.
    fn add_test_user(tracker: &TorrentTracker) -> UserId {
        let user_id = UserId([7u8; 20]);
        tracker.add_user(user_id, UserEntryItem {
            key: user_id,
            user_id: Some(1),
            user_uuid: None,
            uploaded: 0,
            downloaded: 0,
            completed: 0,
            updated: 0,
            active: 1,
            torrents_active: BTreeMap::new(),
        });
        user_id
    }

    fn announce(info_hash: InfoHash, peer_id: PeerId, event: AnnounceEvent, left: u64) -> AnnounceQueryRequest {
        AnnounceQueryRequest {
            info_hash,
            peer_id,
            port: 6881,
            uploaded: 0,
            downloaded: 0,
            left,
            compact: false,
            no_peer_id: false,
            event,
            remote_addr: IpAddr::from_str("10.0.0.1").unwrap(),
            key: None,
            numwant: 72,
            rtctorrent: None,
            rtcoffer: None,
            rtcanswer: None,
            rtcanswerfor: None,
        }
    }

    fn peer(left: u64) -> TorrentPeer {
        TorrentPeer {
            peer_addr: SocketAddr::from_str("10.0.0.1:6881").unwrap(),
            updated: crate::tracker::structs::peer_timestamp::PeerTimestamp::now(),
            uploaded: NumberOfBytes(0),
            downloaded: NumberOfBytes(0),
            left: NumberOfBytes(left as i64),
            key: None,
            rtc_data: None,
        }
    }

    fn hash(byte: u8) -> InfoHash {
        InfoHash([byte; 20])
    }

    #[tokio::test]
    async fn completed_counts_the_transition_to_seeding_once() {
        let tracker = tracker(0).await;
        let info_hash = hash(1);
        let peer_id = PeerId([1u8; 20]);

        // Leech first, so the torrent exists and the peer is not yet a seed.
        tracker.add_torrent_peer(info_hash, peer_id, peer(100), false);
        assert_eq!(tracker.get_torrent(info_hash).unwrap().completed, 0);

        // Finishing the download counts once.
        tracker.add_torrent_peer(info_hash, peer_id, peer(0), true);
        assert_eq!(tracker.get_torrent(info_hash).unwrap().completed, 1);

        // Replaying `event=completed` must not keep inflating the figure: the peer is already
        // a seed, so there is no new transition to count.
        for _ in 0..10 {
            tracker.add_torrent_peer(info_hash, peer_id, peer(0), true);
        }
        assert_eq!(tracker.get_torrent(info_hash).unwrap().completed, 1);
    }

    #[tokio::test]
    async fn completed_ignores_a_peer_that_is_still_leeching() {
        let tracker = tracker(0).await;
        let info_hash = hash(2);

        // `completed` asserted while `left != 0` is a lie, and used to be counted anyway.
        tracker.add_torrent_peer(info_hash, PeerId([2u8; 20]), peer(500), true);
        assert_eq!(tracker.get_torrent(info_hash).unwrap().completed, 0);
    }

    #[tokio::test]
    async fn max_torrents_refuses_new_swarms_but_not_known_ones() {
        let tracker = tracker(2).await;

        tracker.add_torrent_peer(hash(1), PeerId([1u8; 20]), peer(0), false);
        tracker.add_torrent_peer(hash(2), PeerId([2u8; 20]), peer(0), false);
        assert!(tracker.get_torrent(hash(1)).is_some());
        assert!(tracker.get_torrent(hash(2)).is_some());

        // At the cap: a third info-hash is not created.
        tracker.add_torrent_peer(hash(3), PeerId([3u8; 20]), peer(0), false);
        assert!(tracker.get_torrent(hash(3)).is_none());

        // Torrents already tracked keep accepting peers, or the cap would freeze the swarm.
        tracker.add_torrent_peer(hash(1), PeerId([9u8; 20]), peer(50), false);
        let entry = tracker.get_torrent(hash(1)).unwrap();
        assert_eq!(entry.seeds.len() + entry.peers.len(), 2);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 8)]
    async fn max_torrents_holds_under_concurrent_distinct_info_hashes() {
        // A cap of 1 puts every task on the boundary at once, which is what makes the race
        // observable: distinct info-hashes land on distinct shards, so nothing serialises the
        // admission check behind a shared lock. Read-then-increment lets most of these through.
        const CAP: u64 = 1;
        const TASKS: u8 = 128;
        // Repeated because a lost race is probabilistic, not guaranteed on any single pass.
        for round in 0..20u8 {
            let tracker = Arc::new(tracker(CAP).await);
            let barrier = Arc::new(tokio::sync::Barrier::new(TASKS as usize));
            let mut tasks = Vec::with_capacity(TASKS as usize);
            for slot in 0..TASKS {
                let tracker = Arc::clone(&tracker);
                let barrier = Arc::clone(&barrier);
                tasks.push(tokio::spawn(async move {
                    let mut raw = [0u8; 20];
                    raw[0] = slot;
                    barrier.wait().await;
                    tracker.add_torrent_peer(InfoHash(raw), PeerId(raw), peer(0), false);
                }));
            }
            for task in tasks {
                task.await.unwrap();
            }

            let tracked = (0..TASKS)
                .filter(|&slot| {
                    let mut raw = [0u8; 20];
                    raw[0] = slot;
                    tracker.get_torrent(InfoHash(raw)).is_some()
                })
                .count() as u64;
            assert_eq!(tracked, CAP, "round {round}: admitted {tracked} torrents against a cap of {CAP}");
            assert_eq!(tracker.get_stats().torrents, CAP as i64, "round {round}: counter drifted from the map");
        }
    }

    #[tokio::test]
    async fn refused_started_announce_touches_no_persistence_or_user_state() {
        let tracker = tracker_with(1, true).await;
        let user_id = add_test_user(&tracker);

        // Fill the single slot, then measure from there.
        tracker.handle_announce(&announce(hash(1), PeerId([1u8; 20]), AnnounceEvent::Started, 100), Some(user_id)).await.unwrap();
        let updates_before = tracker.get_stats().torrents_updates;

        let refused = tracker.handle_announce(&announce(hash(2), PeerId([2u8; 20]), AnnounceEvent::Started, 100), Some(user_id)).await;
        assert!(refused.is_err(), "an announce past max_torrents must be reported to the client");

        assert!(tracker.get_torrent(hash(2)).is_none());
        // The whole point of the cap: a refused announce must not turn into a queued database
        // write, or a flood just moves from memory into the persistence queue.
        assert_eq!(tracker.get_stats().torrents_updates, updates_before, "refused announce queued a persistence update");
        let user = tracker.get_user(user_id).unwrap();
        assert!(!user.torrents_active.contains_key(&hash(2)), "refused announce recorded user activity");
        assert_eq!(user.torrents_active.len(), 1, "only the admitted torrent belongs in torrents_active");
    }

    #[tokio::test]
    async fn refused_completed_announce_credits_nothing() {
        let tracker = tracker_with(1, true).await;
        let user_id = add_test_user(&tracker);

        tracker.handle_announce(&announce(hash(1), PeerId([1u8; 20]), AnnounceEvent::Started, 100), Some(user_id)).await.unwrap();
        let updates_before = tracker.get_stats().torrents_updates;
        let completed_before = tracker.get_stats().completed;

        let refused = tracker.handle_announce(&announce(hash(2), PeerId([2u8; 20]), AnnounceEvent::Completed, 0), Some(user_id)).await;
        assert!(refused.is_err());

        assert!(tracker.get_torrent(hash(2)).is_none());
        assert_eq!(tracker.get_stats().torrents_updates, updates_before);
        assert_eq!(tracker.get_stats().completed, completed_before, "refused announce counted a download");
        assert_eq!(tracker.get_user(user_id).unwrap().completed, 0, "refused announce credited the user");
    }

    #[tokio::test]
    async fn user_totals_stop_at_what_the_database_stores() {
        // A total above i64::MAX fails every later PostgreSQL save and, written to SQLite as a
        // float, stopped the tracker from loading its users at boot.
        let tracker = tracker_with(0, false).await;
        let user_id = add_test_user(&tracker);
        for _ in 0..2 {
            tracker.handle_announce(&announce(hash(1), PeerId([1u8; 20]), AnnounceEvent::Started, 100), Some(user_id)).await.unwrap();
            let mut stopped = announce(hash(1), PeerId([1u8; 20]), AnnounceEvent::Stopped, 100);
            stopped.uploaded = u64::MAX;
            stopped.downloaded = u64::MAX / 2 + 7;
            tracker.handle_announce(&stopped, Some(user_id)).await.unwrap();
        }
        let user = tracker.get_user(user_id).unwrap();
        assert_eq!(user.uploaded, i64::MAX as u64);
        assert_eq!(user.downloaded, i64::MAX as u64);
    }

    #[tokio::test]
    async fn max_torrents_zero_is_unlimited() {
        let tracker = tracker(0).await;
        for i in 0..16u8 {
            tracker.add_torrent_peer(hash(i), PeerId([i; 20]), peer(0), false);
            assert!(tracker.get_torrent(hash(i)).is_some());
        }
    }

    /// `POST /api/torrent/{info_hash}/{completed}` re-registering a known info-hash used to hand
    /// `add_torrent` a freshly built, peer-less entry, which replaced the whole swarm with empty
    /// maps and reset `completed`. A client re-registering on a timer therefore wiped the peer
    /// counts on every pass, and flushed the zeroes on to the database and the cache.
    #[tokio::test]
    async fn registering_a_known_torrent_keeps_its_swarm() {
        let tracker = tracker(0).await;
        let info_hash = hash(3);

        tracker.add_torrent_peer(info_hash, PeerId([1u8; 20]), peer(0), false);   // seeder
        tracker.add_torrent_peer(info_hash, PeerId([2u8; 20]), peer(100), false); // leecher
        let seeds_before = tracker.get_stats().seeds;
        let peers_before = tracker.get_stats().peers;

        let (update, inserted) = tracker.set_torrent_completed(info_hash, 7);
        assert!(!inserted, "known info-hash reported as a fresh insert");
        assert_eq!(update.seeds_ipv4, 1, "seeder dropped by the re-registration");
        assert_eq!(update.peers_ipv4, 1, "leecher dropped by the re-registration");
        assert_eq!(update.completed, 7);

        // The returned counts are what get queued for the database and the cache, so they have to
        // be the live ones rather than zeroes.
        let stored = tracker.get_torrent(info_hash).unwrap();
        assert_eq!(stored.seeds.len(), 1);
        assert_eq!(stored.peers.len(), 1);
        assert_eq!(tracker.get_stats().seeds, seeds_before, "swarm stats drifted");
        assert_eq!(tracker.get_stats().peers, peers_before, "swarm stats drifted");
        assert_eq!(tracker.get_stats().completed, 7);

        // An unknown info-hash still registers, and still reports the insert.
        let (fresh, inserted) = tracker.set_torrent_completed(hash(4), 2);
        assert!(inserted);
        assert_eq!(fresh.completed, 2);
        assert_eq!(fresh.seeds_ipv4, 0);

        // A client-supplied `completed` past i64::MAX must not wrap the global counter negative.
        tracker.set_torrent_completed(hash(5), u64::MAX);
        assert!(tracker.get_stats().completed > 0, "completed counter wrapped negative");

        // Both sides above i64::MAX: converting each separately saturates them to the same
        // number and reports no change at all, however far apart they really are.
        let before = tracker.get_stats().completed;
        tracker.set_torrent_completed(hash(5), u64::MAX - 1000);
        assert!(
            tracker.get_stats().completed < before,
            "a decrease between two values past i64::MAX must still move the counter down"
        );
    }

    #[tokio::test]
    async fn only_the_same_client_can_move_or_stop_a_peer() {
        // Peer ids are no secret, so an announce under someone else's id must neither stop that
        // peer nor repoint it; the same client may still move, proving itself with its key.
        let tracker = tracker(0).await;
        let info_hash = hash(1);
        let peer_id = PeerId([1u8; 20]);
        let from = |ip: &str, key: Option<u32>, event: AnnounceEvent| {
            let mut request = announce(info_hash, peer_id, event, 100);
            request.remote_addr = IpAddr::from_str(ip).unwrap();
            request.key = key;
            request
        };
        let stored_ip = |tracker: &TorrentTracker| tracker.get_torrent(info_hash)
            .and_then(|entry| entry.peers.get(&peer_id).map(|peer| peer.peer_addr.ip().to_string()));

        tracker.handle_announce(&from("10.0.0.1", None, AnnounceEvent::Started), None).await.unwrap();
        tracker.handle_announce(&from("10.0.0.2", None, AnnounceEvent::Stopped), None).await.unwrap();
        tracker.handle_announce(&from("10.0.0.2", None, AnnounceEvent::Started), None).await.unwrap();
        assert_eq!(stored_ip(&tracker).as_deref(), Some("10.0.0.1"), "a keyless peer is tied to its IP");

        tracker.handle_announce(&from("10.0.0.1", Some(7), AnnounceEvent::Started), None).await.unwrap();
        tracker.handle_announce(&from("10.0.0.3", Some(7), AnnounceEvent::Started), None).await.unwrap();
        assert_eq!(stored_ip(&tracker).as_deref(), Some("10.0.0.3"), "the same key may move the peer");
        tracker.handle_announce(&from("10.0.0.9", Some(8), AnnounceEvent::Stopped), None).await.unwrap();
        assert!(stored_ip(&tracker).is_some(), "another key must not stop the peer");
        tracker.handle_announce(&from("10.0.0.9", Some(7), AnnounceEvent::Stopped), None).await.unwrap();
        assert!(stored_ip(&tracker).is_none(), "the same key stops it from anywhere");

        // A keyless peer that missed two announce intervals may be replaced from a new address.
        tracker.handle_announce(&from("10.0.0.1", None, AnnounceEvent::Started), None).await.unwrap();
        let interval = tracker.config.tracker_config.request_interval;
        tracker.torrents_sharding.shard_for(info_hash).write().get_mut(&info_hash).unwrap().get_mut()
            .peers.get_mut(&peer_id).unwrap().updated = (std::time::Instant::now() - std::time::Duration::from_secs(2 * interval + 1)).into();
        tracker.handle_announce(&from("10.0.0.4", None, AnnounceEvent::Started), None).await.unwrap();
        assert_eq!(stored_ip(&tracker).as_deref(), Some("10.0.0.4"), "a stale keyless peer can move");
    }

    #[tokio::test]
    async fn update_queue_keeps_one_entry_per_hash_and_retires_only_unchanged_ones() {
        use crate::stats::enums::stats_event::StatsEvent;
        use crate::tracker::enums::updates_action::UpdatesAction;
        let tracker = tracker(0).await;
        assert!(tracker.whitelist.add_update(hash(1), UpdatesAction::Add));
        assert!(!tracker.whitelist.add_update(hash(1), UpdatesAction::Remove));
        assert!(tracker.whitelist.add_update(hash(2), UpdatesAction::Add));
        assert_eq!(tracker.get_stats().whitelist_updates, 2);
        let flushed = tracker.whitelist.updates.read().clone();
        assert_eq!(flushed[&hash(1)].1, UpdatesAction::Remove);
        // hash(2) is replaced while the snapshot is being saved, so it must survive the retire.
        tracker.whitelist.add_update(hash(2), UpdatesAction::Remove);
        tracker.retire_flushed(&tracker.whitelist.updates, &flushed, |(seq, _)| *seq, StatsEvent::WhitelistUpdates);
        let left = tracker.whitelist.updates.read().clone();
        assert_eq!(left.len(), 1);
        assert_eq!(left[&hash(2)].1, UpdatesAction::Remove);
        assert_eq!(tracker.get_stats().whitelist_updates, 1);
    }

    #[tokio::test]
    async fn import_types_read_what_export_writes() {
        let tracker = tracker(0).await;
        tracker.set_torrent_completed(hash(1), 3);
        let torrents = serde_json::to_vec(&tracker.torrents_sharding.get_all_content()).unwrap();
        let torrents: BTreeMap<InfoHash, serde_json::Value> = serde_json::from_slice(&torrents).unwrap();
        assert_eq!(torrents[&hash(1)]["completed"].as_u64(), Some(3));
        let list: Vec<InfoHash> = serde_json::from_slice(&serde_json::to_vec(&vec![hash(2)]).unwrap()).unwrap();
        assert_eq!(list, vec![hash(2)]);
        let keys: BTreeMap<InfoHash, i64> = serde_json::from_slice(&serde_json::to_vec(&BTreeMap::from([(hash(3), 9i64)])).unwrap()).unwrap();
        assert_eq!(keys[&hash(3)], 9);
        let user_id = add_test_user(&tracker);
        tracker.update_user_on_announce(user_id, false, |user| { user.torrents_active.insert(hash(1), 5); });
        let users = serde_json::to_vec(&tracker.get_users()).unwrap();
        let users: BTreeMap<UserId, UserEntryItem> = serde_json::from_slice(&users).unwrap();
        assert_eq!(users[&user_id].user_id, Some(1));
        assert!(users[&user_id].torrents_active.is_empty(), "import starts users with no active torrents");
    }
}
