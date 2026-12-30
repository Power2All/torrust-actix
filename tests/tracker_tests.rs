mod common;
use std::net::{
    IpAddr,
    Ipv4Addr,
    Ipv6Addr,
};
use std::time::Duration;
use torrust_actix::common::structs::number_of_bytes::NumberOfBytes;
use torrust_actix::tracker::enums::torrent_peers_type::TorrentPeersType;
use torrust_actix::tracker::structs::torrent_sharding::TorrentSharding;

#[tokio::test]
async fn test_add_peer_to_new_torrent() {
    let tracker: common::TestTracker = common::create_test_tracker().await;
    let info_hash = common::random_info_hash();
    let peer_id = common::random_peer_id();
    let peer = common::create_test_peer(peer_id, IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)), 6881);
    assert!(tracker.get_torrent(info_hash).is_none(), "Should be no previous entry for new torrent");
    let current = tracker.add_torrent_peer(info_hash, peer_id, peer, false).expect("max_torrents is unlimited in this fixture");
    assert_eq!(current.peers.len(), 1, "Should have 1 peer");
    assert_eq!(current.seeds.len(), 0, "Should have 0 seeds (left > 0)");
}

#[tokio::test]
async fn test_add_seed_to_torrent() {
    let tracker: common::TestTracker = common::create_test_tracker().await;
    let info_hash = common::random_info_hash();
    let peer_id = common::random_peer_id();
    let mut seed = common::create_test_peer(peer_id, IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)), 6881);
    seed.left = NumberOfBytes(0);
    let current = tracker.add_torrent_peer(info_hash, peer_id, seed, false).expect("max_torrents is unlimited in this fixture");
    assert_eq!(current.counts.seeds_ipv4, 1, "Should have 1 seed");
    assert_eq!(current.counts.peers_ipv4, 0, "Should have 0 peers");
    assert!(current.seeds.is_empty(), "a seed is sent no seeds, so none are copied for it");
}

#[tokio::test]
async fn test_peer_to_seed_transition() {
    let tracker: common::TestTracker = common::create_test_tracker().await;
    let info_hash = common::random_info_hash();
    let peer_id = common::random_peer_id();
    let peer = common::create_test_peer(peer_id, IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)), 6881);
    tracker.add_torrent_peer(info_hash, peer_id, peer, false);
    let mut seed = common::create_test_peer(peer_id, IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)), 6881);
    seed.left = NumberOfBytes(0);
    let current = tracker.add_torrent_peer(info_hash, peer_id, seed, true).expect("max_torrents is unlimited in this fixture");
    assert_eq!(current.counts.seeds_ipv4, 1, "Current should have 1 seed");
    assert_eq!(current.counts.peers_ipv4, 0, "Current should have 0 peers");
    assert_eq!(current.counts.completed, 1, "Completed count should increment");
}

#[tokio::test]
async fn test_remove_peer_from_torrent() {
    let tracker: common::TestTracker = common::create_test_tracker().await;
    let info_hash = common::random_info_hash();
    let peer_id = common::random_peer_id();
    let peer = common::create_test_peer(peer_id, IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)), 6881);
    tracker.add_torrent_peer(info_hash, peer_id, peer, false);
    let (existed, current) = tracker.remove_torrent_peer(info_hash, peer_id, false, false, None);
    assert!(existed, "Should have previous entry");
    assert!(current.is_none(), "Torrent should be removed when empty (non-persistent)");
}

#[tokio::test]
async fn test_get_peers_with_limit() {
    let tracker: common::TestTracker = common::create_test_tracker().await;
    let info_hash = common::random_info_hash();
    for i in 0..10 {
        let peer_id = common::random_peer_id();
        let peer = common::create_test_peer(peer_id, IpAddr::V4(Ipv4Addr::new(127, 0, 0, i as u8)), 6881);
        tracker.add_torrent_peer(info_hash, peer_id, peer, false);
    }
    let result = tracker.get_torrent_peers(info_hash, 5, TorrentPeersType::IPv4, None);
    assert!(result.is_some(), "Should return peers");
    let peers = result.unwrap();
    assert_eq!(peers.peers_ipv4.len(), 5, "Should return exactly 5 peers (early exit optimization)");
}

#[tokio::test]
async fn test_get_peers_ipv4_filtering() {
    let tracker: common::TestTracker = common::create_test_tracker().await;
    let info_hash = common::random_info_hash();
    let peer_id_v4 = common::random_peer_id();
    let peer_v4 = common::create_test_peer(peer_id_v4, IpAddr::V4(Ipv4Addr::new(192, 168, 1, 1)), 6881);
    tracker.add_torrent_peer(info_hash, peer_id_v4, peer_v4, false);
    let peer_id_v6 = common::random_peer_id();
    let peer_v6 = common::create_test_peer(peer_id_v6, IpAddr::V6("::1".parse().unwrap()), 6881);
    tracker.add_torrent_peer(info_hash, peer_id_v6, peer_v6, false);
    let result = tracker.get_torrent_peers(info_hash, 0, TorrentPeersType::IPv4, None);
    assert!(result.is_some());
    let peers = result.unwrap();
    assert_eq!(peers.peers_ipv4.len(), 1, "Should have 1 IPv4 peer");
    assert_eq!(peers.peers_ipv6.len(), 0, "Should have 0 IPv6 peers");
}

#[tokio::test]
async fn test_torrent_sharding_distribution() {
    let tracker: common::TestTracker = common::create_test_tracker().await;
    for _ in 0..256 {
        let info_hash = common::random_info_hash();
        let peer_id = common::random_peer_id();
        let peer = common::create_test_peer(peer_id, IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)), 6881);
        tracker.add_torrent_peer(info_hash, peer_id, peer, false);
    }
    let total_torrents = tracker.get_stats().torrents;
    assert_eq!(total_torrents, 256, "Should have 256 torrents across shards");
}

#[tokio::test]
async fn test_concurrent_peer_additions() {
    let tracker: common::TestTracker = common::create_test_tracker().await;
    let info_hash = common::random_info_hash();
    let mut handles = vec![];
    for i in 0..100 {
        let tracker_clone = tracker.clone();
        let handle = tokio::spawn(async move {
            let peer_id = common::random_peer_id();
            let peer = common::create_test_peer(peer_id, IpAddr::V4(Ipv4Addr::new(127, 0, 0, i as u8)), 6881);
            tracker_clone.add_torrent_peer(info_hash, peer_id, peer, false);
        });
        handles.push(handle);
    }
    for handle in handles {
        handle.await.expect("Task should complete");
    }
    let result = tracker.get_torrent_peers(info_hash, 0, TorrentPeersType::All, None);
    assert!(result.is_some());
    let peers = result.unwrap();
    assert_eq!(
        peers.peers_ipv4.len() + peers.peers_ipv6.len(),
        100,
        "Should have 100 peers after concurrent additions"
    );
}

#[tokio::test]
async fn test_stats_tracking() {
    let tracker: common::TestTracker = common::create_test_tracker().await;
    let info_hash = common::random_info_hash();
    let initial_stats = tracker.get_stats();
    let initial_torrents = initial_stats.torrents;
    let initial_peers = initial_stats.peers;
    let peer_id = common::random_peer_id();
    let peer = common::create_test_peer(peer_id, IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)), 6881);
    tracker.add_torrent_peer(info_hash, peer_id, peer, false);
    let updated_stats = tracker.get_stats();
    assert_eq!(updated_stats.torrents, initial_torrents + 1, "Torrent count should increment");
    assert_eq!(updated_stats.peers, initial_peers + 1, "Peer count should increment");
}

#[tokio::test]
async fn test_whitelist_filtering() {
    let tracker: common::TestTracker = common::create_test_tracker().await;
    let info_hash = common::random_info_hash();
    tracker.whitelist.add(info_hash);
    let is_whitelisted = tracker.whitelist.check(info_hash);
    assert!(is_whitelisted, "InfoHash should be whitelisted");
}

#[tokio::test]
async fn test_blacklist_filtering() {
    let tracker: common::TestTracker = common::create_test_tracker().await;
    let info_hash = common::random_info_hash();
    tracker.blacklist.add(info_hash);
    let is_blacklisted = tracker.blacklist.check(info_hash);
    assert!(is_blacklisted, "InfoHash should be blacklisted");
}

#[tokio::test]
async fn test_rtc_store_and_take_pending_answers() {
    let tracker = common::create_test_tracker().await;
    let info_hash = common::random_info_hash();
    let seeder_id = common::random_peer_id();
    let leecher_id = common::random_peer_id();
    let sdp_answer = "v=0\r\no=- 2 2 IN IP4 127.0.0.1\r\ns=answer\r\n".to_string();
    let answers = tracker.take_rtc_pending_answers(info_hash, seeder_id, IpAddr::V4(Ipv4Addr::LOCALHOST), None);
    assert!(answers.is_empty(), "Should start with no pending answers");
    let seeder_peer = common::create_rtc_peer(
        seeder_id,
        IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)),
        6881,
        Some("v=0\r\no=- 1 1 IN IP4 127.0.0.1\r\ns=offer\r\n".to_string()),
        0,
    );
    tracker.add_torrent_peer(info_hash, seeder_id, seeder_peer, false);
    let stored = tracker.store_rtc_answer(info_hash, seeder_id, leecher_id, &sdp_answer);
    assert!(stored, "store_rtc_answer should succeed when seeder exists");
    let answers = tracker.take_rtc_pending_answers(info_hash, seeder_id, IpAddr::V4(Ipv4Addr::LOCALHOST), None);
    assert_eq!(answers.len(), 1, "Should have exactly 1 pending answer");
    assert_eq!(answers[0].0, leecher_id, "Answer should be from the leecher");
    assert_eq!(answers[0].1, sdp_answer, "Answer SDP should match");
    let answers_again = tracker.take_rtc_pending_answers(info_hash, seeder_id, IpAddr::V4(Ipv4Addr::LOCALHOST), None);
    assert!(answers_again.is_empty(), "Answers should be consumed after take");
}

#[tokio::test]
async fn test_rtc_multiple_answers_queued() {
    let tracker = common::create_test_tracker().await;
    let info_hash = common::random_info_hash();
    let seeder_id = common::random_peer_id();
    let seeder_peer = common::create_rtc_peer(
        seeder_id,
        IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)),
        6881,
        Some("v=0\r\ns=offer\r\n".to_string()),
        0,
    );
    tracker.add_torrent_peer(info_hash, seeder_id, seeder_peer, false);
    for i in 0..3u8 {
        let leecher_id = common::random_peer_id();
        tracker.store_rtc_answer(
            info_hash,
            seeder_id,
            leecher_id,
            &format!("v=0\r\ns=answer{}\r\n", i),
        );
    }
    let answers = tracker.take_rtc_pending_answers(info_hash, seeder_id, IpAddr::V4(Ipv4Addr::LOCALHOST), None);
    assert_eq!(answers.len(), 3, "Should have 3 queued answers");
}

#[tokio::test]
async fn test_rtc_pending_answers_survive_re_announce() {
    let tracker = common::create_test_tracker().await;
    let info_hash = common::random_info_hash();
    let seeder_id = common::random_peer_id();
    let leecher_id = common::random_peer_id();
    let sdp_answer = "v=0\r\ns=answer\r\n".to_string();
    let seeder_peer = common::create_rtc_peer(
        seeder_id,
        IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)),
        6881,
        Some("v=0\r\ns=offer\r\n".to_string()),
        0,
    );
    tracker.add_torrent_peer(info_hash, seeder_id, seeder_peer.clone(), false);
    tracker.store_rtc_answer(info_hash, seeder_id, leecher_id, &sdp_answer);
    tracker.add_torrent_peer(info_hash, seeder_id, seeder_peer, false);
    let answers = tracker.take_rtc_pending_answers(info_hash, seeder_id, IpAddr::V4(Ipv4Addr::LOCALHOST), None);
    assert_eq!(answers.len(), 1, "Pending answer should survive seeder re-announce");
    assert_eq!(answers[0].1, sdp_answer);
}

#[tokio::test]
async fn test_rtc_update_sdp_offer() {
    let tracker = common::create_test_tracker().await;
    let info_hash = common::random_info_hash();
    let peer_id = common::random_peer_id();
    let offer = "v=0\r\no=- 1 1 IN IP4 127.0.0.1\r\ns=offer\r\n".to_string();
    let peer = common::create_rtc_peer(
        peer_id,
        IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)),
        6881,
        None,
        0,
    );
    tracker.add_torrent_peer(info_hash, peer_id, peer, false);
    let updated = tracker.update_rtc_sdp_offer(info_hash, peer_id, &offer);
    assert!(updated, "update_rtc_sdp_offer should succeed when peer exists");
    let entry = tracker.get_torrent(info_hash).expect("Torrent should exist");
    let stored_peer = entry.rtc_seeds().get(&peer_id).expect("Seeder should be in rtc_seeds");
    assert_eq!(
        stored_peer.rtc_sdp_offer().as_deref(),
        Some(offer.as_str()),
        "Stored SDP offer should match"
    );
}

#[tokio::test]
async fn test_rtc_get_peers_leecher_sees_seeders() {
    let tracker = common::create_test_tracker().await;
    let info_hash = common::random_info_hash();
    let seeder_id = common::random_peer_id();
    let leecher_id = common::random_peer_id();
    let offer = "v=0\r\ns=offer\r\n".to_string();
    let seeder_peer = common::create_rtc_peer(
        seeder_id,
        IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)),
        6881,
        Some(offer.clone()),
        0,
    );
    tracker.add_torrent_peer(info_hash, seeder_id, seeder_peer, false);
    tracker.update_rtc_sdp_offer(info_hash, seeder_id, &offer);
    let entry = tracker.get_rtctorrent_peers(info_hash, false, leecher_id);
    assert!(!entry.rtc_seeds.is_empty(), "Leecher should see at least one seeder");
    let peer = entry.rtc_seeds.get(&seeder_id).expect("Seeder should appear in rtc_seeds");
    assert_eq!(peer.rtc_sdp_offer().as_deref(), Some(offer.as_str()));
}

#[tokio::test]
async fn test_rtc_get_peers_seeder_excluded_from_own_list() {
    let tracker = common::create_test_tracker().await;
    let info_hash = common::random_info_hash();
    let seeder_id = common::random_peer_id();
    let seeder_peer = common::create_rtc_peer(
        seeder_id,
        IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)),
        6881,
        Some("v=0\r\ns=offer\r\n".to_string()),
        0,
    );
    tracker.add_torrent_peer(info_hash, seeder_id, seeder_peer, false);
    tracker.update_rtc_sdp_offer(info_hash, seeder_id, "v=0\r\ns=offer\r\n");
    let entry = tracker.get_rtctorrent_peers(info_hash, true, seeder_id);
    assert!(entry.rtc_peers.is_empty(), "No leechers should be present");
}

#[tokio::test]
async fn test_rtc_store_answer_for_nonexistent_peer_returns_false() {
    let tracker = common::create_test_tracker().await;
    let info_hash = common::random_info_hash();
    let seeder_id = common::random_peer_id();
    let leecher_id = common::random_peer_id();
    let stored = tracker.store_rtc_answer(
        info_hash,
        seeder_id,
        leecher_id,
        "v=0\r\ns=answer\r\n",
    );
    assert!(!stored, "store_rtc_answer should fail when seeder does not exist");
}

// --- Peer reaper tests ---

const TIMEOUT: Duration = Duration::from_secs(300);
const AGED: Duration = Duration::from_secs(600); // older than TIMEOUT → should be reaped

#[tokio::test]
async fn test_reaper_removes_expired_ipv4_peer() {
    let tracker = common::create_test_tracker().await;
    let info_hash = common::random_info_hash();
    let peer_id = common::random_peer_id();
    tracker.add_torrent_peer(info_hash, peer_id, common::create_aged_peer(peer_id, IpAddr::V4(Ipv4Addr::new(1, 2, 3, 4)), 6881, AGED), false);
    TorrentSharding::cleanup_once(tracker.clone(), TIMEOUT, TIMEOUT, false).await;
    let entry = tracker.get_torrent(info_hash);
    assert!(entry.is_none(), "Torrent should be gone after all IPv4 peers expire (non-persistent)");
}

#[tokio::test]
async fn test_reaper_queues_the_new_counts() {
    // Expired peers used to leave the queue untouched, so the cache the website reads kept
    // showing them until its TTL ran out.
    use torrust_actix::tracker::enums::updates_action::UpdatesAction;
    let tracker = common::create_test_tracker().await;
    let info_hash = common::random_info_hash();
    let (gone, stays) = (common::random_peer_id(), common::random_peer_id());
    tracker.add_torrent_peer(info_hash, gone, common::create_aged_peer(gone, IpAddr::V4(Ipv4Addr::new(1, 2, 3, 4)), 6881, AGED), false);
    tracker.add_torrent_peer(info_hash, stays, common::create_test_peer(stays, IpAddr::V4(Ipv4Addr::new(1, 2, 3, 5)), 6881), false);
    tracker.clear_torrent_updates();
    TorrentSharding::cleanup_once(tracker.clone(), TIMEOUT, TIMEOUT, true).await;
    let (data, action) = tracker.get_torrent_updates().remove(&info_hash).expect("cleanup must queue the torrent");
    assert_eq!((data.peers_ipv4, action), (1, UpdatesAction::Add));

    TorrentSharding::cleanup_once(tracker.clone(), Duration::ZERO, Duration::ZERO, true).await;
    assert_eq!(tracker.get_torrent_updates().remove(&info_hash).map(|(data, _)| data.peers_ipv4), Some(0));

    // Now empty and still expired: later passes must not queue it again, or every idle torrent is
    // rewritten to the database and the cache on every pass.
    tracker.clear_torrent_updates();
    TorrentSharding::cleanup_once(tracker.clone(), Duration::ZERO, Duration::ZERO, true).await;
    assert!(tracker.get_torrent_updates().is_empty());
}

#[tokio::test]
async fn test_reaper_removes_expired_ipv6_peer() {
    let tracker = common::create_test_tracker().await;
    let info_hash = common::random_info_hash();
    let peer_id = common::random_peer_id();
    tracker.add_torrent_peer(info_hash, peer_id, common::create_aged_peer(peer_id, IpAddr::V6(Ipv6Addr::new(0x20, 1, 0, 0, 0, 0, 0, 1)), 6881, AGED), false);
    TorrentSharding::cleanup_once(tracker.clone(), TIMEOUT, TIMEOUT, false).await;
    let entry = tracker.get_torrent(info_hash);
    assert!(entry.is_none(), "Torrent should be gone after all IPv6 peers expire (non-persistent)");
}

#[tokio::test]
async fn test_reaper_removes_expired_ipv4_seed() {
    let tracker = common::create_test_tracker().await;
    let info_hash = common::random_info_hash();
    let peer_id = common::random_peer_id();
    tracker.add_torrent_peer(info_hash, peer_id, common::create_aged_seed(peer_id, IpAddr::V4(Ipv4Addr::new(1, 2, 3, 4)), 6881, AGED), false);
    TorrentSharding::cleanup_once(tracker.clone(), TIMEOUT, TIMEOUT, false).await;
    let entry = tracker.get_torrent(info_hash);
    assert!(entry.is_none(), "Torrent should be gone after all IPv4 seeds expire (non-persistent)");
}

#[tokio::test]
async fn test_reaper_removes_expired_ipv6_seed() {
    let tracker = common::create_test_tracker().await;
    let info_hash = common::random_info_hash();
    let peer_id = common::random_peer_id();
    tracker.add_torrent_peer(info_hash, peer_id, common::create_aged_seed(peer_id, IpAddr::V6(Ipv6Addr::new(0x20, 1, 0, 0, 0, 0, 0, 1)), 6881, AGED), false);
    TorrentSharding::cleanup_once(tracker.clone(), TIMEOUT, TIMEOUT, false).await;
    let entry = tracker.get_torrent(info_hash);
    assert!(entry.is_none(), "Torrent should be gone after all IPv6 seeds expire (non-persistent)");
}

#[tokio::test]
async fn test_reaper_stats_decremented_for_ipv4_peer() {
    let tracker = common::create_test_tracker().await;
    let info_hash = common::random_info_hash();
    let peer_id = common::random_peer_id();
    tracker.add_torrent_peer(info_hash, peer_id, common::create_aged_peer(peer_id, IpAddr::V4(Ipv4Addr::new(1, 2, 3, 4)), 6881, AGED), false);
    let before = tracker.get_stats();
    TorrentSharding::cleanup_once(tracker.clone(), TIMEOUT, TIMEOUT, false).await;
    let after = tracker.get_stats();
    assert_eq!(after.peers, before.peers - 1, "Peers stat should decrement by 1 after IPv4 peer reap");
    assert_eq!(after.torrents, before.torrents - 1, "Torrents stat should decrement after torrent removed");
}

#[tokio::test]
async fn test_reaper_stats_decremented_for_ipv6_peer() {
    let tracker = common::create_test_tracker().await;
    let info_hash = common::random_info_hash();
    let peer_id = common::random_peer_id();
    tracker.add_torrent_peer(info_hash, peer_id, common::create_aged_peer(peer_id, IpAddr::V6(Ipv6Addr::new(0x20, 1, 0, 0, 0, 0, 0, 1)), 6881, AGED), false);
    let before = tracker.get_stats();
    TorrentSharding::cleanup_once(tracker.clone(), TIMEOUT, TIMEOUT, false).await;
    let after = tracker.get_stats();
    assert_eq!(after.peers, before.peers - 1, "Peers stat should decrement by 1 after IPv6 peer reap");
    assert_eq!(after.torrents, before.torrents - 1, "Torrents stat should decrement after torrent removed");
}

#[tokio::test]
async fn test_reaper_stats_decremented_for_ipv6_seed() {
    let tracker = common::create_test_tracker().await;
    let info_hash = common::random_info_hash();
    let peer_id = common::random_peer_id();
    tracker.add_torrent_peer(info_hash, peer_id, common::create_aged_seed(peer_id, IpAddr::V6(Ipv6Addr::new(0x20, 1, 0, 0, 0, 0, 0, 1)), 6881, AGED), false);
    let before = tracker.get_stats();
    TorrentSharding::cleanup_once(tracker.clone(), TIMEOUT, TIMEOUT, false).await;
    let after = tracker.get_stats();
    assert_eq!(after.seeds, before.seeds - 1, "Seeds stat should decrement by 1 after IPv6 seed reap");
    assert_eq!(after.torrents, before.torrents - 1, "Torrents stat should decrement after torrent removed");
}

#[tokio::test]
async fn test_reaper_keeps_fresh_peers() {
    let tracker = common::create_test_tracker().await;
    let info_hash = common::random_info_hash();
    let peer_id = common::random_peer_id();
    // Fresh peer — not aged, should survive the reap
    let fresh = common::create_test_peer(peer_id, IpAddr::V4(Ipv4Addr::new(1, 2, 3, 4)), 6881);
    tracker.add_torrent_peer(info_hash, peer_id, fresh, false);
    TorrentSharding::cleanup_once(tracker.clone(), TIMEOUT, TIMEOUT, false).await;
    let entry = tracker.get_torrent(info_hash);
    assert!(entry.is_some(), "Torrent should still exist when peer is still fresh");
    assert_eq!(entry.unwrap().peers.len(), 1, "Fresh IPv4 peer should not be reaped");
}

#[tokio::test]
async fn test_reaper_only_removes_expired_peers_mixed() {
    let tracker = common::create_test_tracker().await;
    let info_hash = common::random_info_hash();
    let aged_id = common::random_peer_id();
    let fresh_id = common::random_peer_id();
    tracker.add_torrent_peer(info_hash, aged_id,  common::create_aged_peer(aged_id,  IpAddr::V4(Ipv4Addr::new(1, 2, 3, 4)), 6881, AGED), false);
    tracker.add_torrent_peer(info_hash, fresh_id, common::create_test_peer(fresh_id, IpAddr::V4(Ipv4Addr::new(5, 6, 7, 8)), 6882), false);
    TorrentSharding::cleanup_once(tracker.clone(), TIMEOUT, TIMEOUT, false).await;
    let entry = tracker.get_torrent(info_hash).expect("Torrent should still exist (has a fresh peer)");
    assert_eq!(entry.peers.len(), 1, "Only the fresh peer should remain");
    assert!(!entry.peers.contains_key(&aged_id), "Aged peer should have been removed");
    assert!(entry.peers.contains_key(&fresh_id), "Fresh peer should still be present");
}

#[tokio::test]
async fn test_reaper_persistent_clears_maps_but_keeps_torrent() {
    let tracker = common::create_test_tracker().await;
    let info_hash = common::random_info_hash();
    let peer_id = common::random_peer_id();
    tracker.add_torrent_peer(info_hash, peer_id, common::create_aged_peer(peer_id, IpAddr::V4(Ipv4Addr::new(1, 2, 3, 4)), 6881, AGED), false);
    // Use persistent=true so the torrent entry itself is retained even when empty
    TorrentSharding::cleanup_once(tracker.clone(), TIMEOUT, TIMEOUT, true).await;
    let entry = tracker.get_torrent(info_hash);
    assert!(entry.is_some(), "Torrent entry should be kept in persistent mode");
    let entry = entry.unwrap();
    assert!(entry.peers.is_empty(), "Expired peers should be cleared even in persistent mode");
}

#[tokio::test]
async fn test_announce_entry_counts_exact_when_peer_map_capped() {
    use torrust_actix::tracker::structs::announce_entry::SNAPSHOT_PEER_CAP;
    let tracker = common::create_test_tracker().await;
    let info_hash = common::random_info_hash();
    let total = SNAPSHOT_PEER_CAP + 25;
    let mut snapshot = None;
    for i in 0..total {
        let peer_id = common::random_peer_id();
        let peer = common::create_test_peer(
            peer_id,
            IpAddr::V4(Ipv4Addr::new(10, 0, (i / 256) as u8, (i % 256) as u8)),
            6881,
        );
        snapshot = tracker.add_torrent_peer(info_hash, peer_id, peer, false);
    }
    let snapshot = snapshot.unwrap();
    assert_eq!(snapshot.counts.peers_ipv4, total as u64, "counts must reflect the full swarm, not the cap");
    assert_eq!(snapshot.counts.total_peers(), total as u64, "total_peers must be exact");
    assert!(snapshot.peers.len() <= SNAPSHOT_PEER_CAP, "returned peer map must be capped");
    assert!(snapshot.peers.len() >= 72, "bounded map must still cover a full response");
}
#[tokio::test]
async fn test_peer_map_is_capped_per_torrent() {
    use std::sync::Arc;
    use torrust_actix::tracker::structs::torrent_tracker::TorrentTracker;

    // Peer ids are client-chosen, so an uncapped map grows once per id announced.
    const CAP: u64 = 8;
    let config = Arc::new(common::build_test_config(|config| {
        config.tracker_config.max_peers_per_torrent = CAP;
    }));
    let tracker = Arc::new(TorrentTracker::new(config, false).await);
    let info_hash = common::random_info_hash();

    // Seed the torrent so later announces take the "existing torrent" path.
    let first = common::random_peer_id();
    tracker.add_torrent_peer(info_hash, first, common::create_test_peer(first, IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)), 6881), false);

    for _ in 0..(CAP * 5) {
        let peer_id = common::random_peer_id();
        let peer = common::create_test_peer(peer_id, IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)), 6881);
        tracker.add_torrent_peer(info_hash, peer_id, peer, false);
    }

    let entry = tracker.get_torrent(info_hash).expect("torrent should exist");
    assert_eq!(entry.peers.len() as u64, CAP, "leecher map must stay at the cap");

    // The global counter has to track evictions or it drifts.
    let stats = tracker.get_stats();
    assert_eq!(stats.peers, CAP as i64, "peer statistic must match the peers actually held");
}

#[tokio::test]
async fn test_peer_cap_refreshes_existing_peer_without_evicting() {
    use std::sync::Arc;
    use torrust_actix::tracker::structs::torrent_tracker::TorrentTracker;

    const CAP: u64 = 4;
    let config = Arc::new(common::build_test_config(|config| {
        config.tracker_config.max_peers_per_torrent = CAP;
    }));
    let tracker = Arc::new(TorrentTracker::new(config, false).await);
    let info_hash = common::random_info_hash();

    let peer_ids: Vec<_> = (0..CAP).map(|_| common::random_peer_id()).collect();
    for peer_id in &peer_ids {
        let peer = common::create_test_peer(*peer_id, IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)), 6881);
        tracker.add_torrent_peer(info_hash, *peer_id, peer, false);
    }
    assert_eq!(tracker.get_torrent(info_hash).unwrap().peers.len() as u64, CAP);

    // A peer already in the map is a refresh, not an insert, so nobody is pushed out.
    let peer = common::create_test_peer(peer_ids[0], IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)), 6882);
    tracker.add_torrent_peer(info_hash, peer_ids[0], peer, false);
    let entry = tracker.get_torrent(info_hash).unwrap();
    assert_eq!(entry.peers.len() as u64, CAP, "a refresh must not change the map size");
    for peer_id in &peer_ids {
        assert!(entry.peers.contains_key(peer_id), "no peer should have been evicted");
    }
    assert_eq!(tracker.get_stats().peers, CAP as i64);
}

#[tokio::test]
async fn test_rtc_pending_answers_are_capped() {
    use std::sync::Arc;
    use torrust_actix::tracker::structs::torrent_tracker::TorrentTracker;

    // Filled by *other* peers naming this one, so the cap is what stops anyone making the
    // tracker hold arbitrary SDP on a victim's behalf.
    const CAP: u64 = 4;
    let config = Arc::new(common::build_test_config(|config| {
        config.tracker_config.max_rtc_pending_answers = CAP;
    }));
    let tracker = Arc::new(TorrentTracker::new(config, false).await);
    let info_hash = common::random_info_hash();
    let seeder_id = common::random_peer_id();

    let mut seeder = common::create_test_peer(seeder_id, IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)), 6881);
    seeder.left = NumberOfBytes(0);
    seeder.rtc_data = Some(Box::new(torrust_actix::tracker::structs::rtc_data::RtcData::new(Some("v=0"))));
    tracker.add_torrent_peer(info_hash, seeder_id, seeder, false);

    for _ in 0..(CAP * 10) {
        assert!(tracker.store_rtc_answer(info_hash, seeder_id, common::random_peer_id(), "v=0\r\nanswer"));
    }
    let queued = tracker.take_rtc_pending_answers(info_hash, seeder_id, IpAddr::V4(Ipv4Addr::LOCALHOST), None);
    assert_eq!(queued.len() as u64, CAP, "pending answers must not grow past the cap");

    assert!(tracker.take_rtc_pending_answers(info_hash, seeder_id, IpAddr::V4(Ipv4Addr::LOCALHOST), None).is_empty());
}

#[tokio::test]
async fn test_rtc_pending_answer_replaces_same_peer() {
    use std::sync::Arc;
    use torrust_actix::tracker::structs::torrent_tracker::TorrentTracker;

    let config = Arc::new(common::build_test_config(|config| {
        config.tracker_config.max_rtc_pending_answers = 4;
    }));
    let tracker = Arc::new(TorrentTracker::new(config, false).await);
    let info_hash = common::random_info_hash();
    let seeder_id = common::random_peer_id();
    let answerer_id = common::random_peer_id();

    let mut seeder = common::create_test_peer(seeder_id, IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)), 6881);
    seeder.left = NumberOfBytes(0);
    seeder.rtc_data = Some(Box::new(torrust_actix::tracker::structs::rtc_data::RtcData::new(Some("v=0"))));
    tracker.add_torrent_peer(info_hash, seeder_id, seeder, false);

    tracker.store_rtc_answer(info_hash, seeder_id, answerer_id, "first");
    tracker.store_rtc_answer(info_hash, seeder_id, answerer_id, "second");
    let queued = tracker.take_rtc_pending_answers(info_hash, seeder_id, IpAddr::V4(Ipv4Addr::LOCALHOST), None);
    assert_eq!(queued.len(), 1, "the same answerer must occupy one slot");
    assert_eq!(queued[0].1, "second", "the newest answer must win");
}

#[tokio::test]
async fn test_cleanup_survives_timeout_longer_than_uptime() {
    use std::sync::Arc;
    use torrust_actix::tracker::structs::torrent_tracker::TorrentTracker;

    let config = Arc::new(common::build_test_config(|_| {}));
    let tracker = Arc::new(TorrentTracker::new(config, false).await);
    let info_hash = common::random_info_hash();
    let peer_id = common::random_peer_id();
    tracker.add_torrent_peer(info_hash, peer_id, common::create_test_peer(peer_id, IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)), 6881), false);

    // `Instant` counts from boot on Linux, so a timeout longer than uptime underflows.
    let absurd_timeout = Duration::from_secs(60 * 60 * 24 * 365 * 100);
    TorrentSharding::cleanup_once(tracker.clone(), absurd_timeout, absurd_timeout, false).await;

    let entry = tracker.get_torrent(info_hash).expect("torrent must survive the skipped pass");
    assert_eq!(entry.peers.len(), 1, "no peer should have been removed");
}

#[tokio::test]
async fn test_torrent_updates_dedupe_per_info_hash() {
    use torrust_actix::tracker::enums::updates_action::UpdatesAction;
    use torrust_actix::tracker::structs::torrent_counts::TorrentCounts;

    let tracker: common::TestTracker = common::create_test_tracker().await;
    let info_hash = common::random_info_hash();

    // Repeat updates for one torrent collapse, so queue size tracks distinct torrents.
    assert!(tracker.add_torrent_update(info_hash, TorrentCounts { seeds_ipv4: 1, ..Default::default() }, UpdatesAction::Add));
    for seeds in 2..50u64 {
        assert!(!tracker.add_torrent_update(info_hash, TorrentCounts { seeds_ipv4: seeds, ..Default::default() }, UpdatesAction::Add));
    }
    let pending = tracker.get_torrent_updates();
    assert_eq!(pending.len(), 1, "one torrent must occupy one queue slot");
    assert_eq!(pending[&info_hash].0.seeds_ipv4, 49, "the newest update must win");
    assert_eq!(tracker.get_stats().torrents_updates, 1, "statistic must match the queue length");

    let other = common::random_info_hash();
    assert!(tracker.add_torrent_update(other, TorrentCounts::default(), UpdatesAction::Add));
    assert_eq!(tracker.get_torrent_updates().len(), 2, "distinct torrents get distinct slots");
    assert_eq!(tracker.get_stats().torrents_updates, 2);

    tracker.clear_torrent_updates();
    assert!(tracker.get_torrent_updates().is_empty());
    assert_eq!(tracker.get_stats().torrents_updates, 0);
}

#[tokio::test]
async fn test_keys_loaded_from_database_keep_absolute_expiry() {
    use torrust_actix::common::common::current_time;

    let tracker: common::TestTracker = common::create_test_tracker().await;

    // Database rows store an absolute expiry. Feeding one through the relative `add_key` would
    // add it to the current time, pushing a valid key decades out and turning a permanent key
    // (0) into one that expired the instant it loaded.
    let permanent = common::random_info_hash();
    tracker.add_key_absolute(permanent, 0);
    assert_eq!(tracker.get_key(permanent).unwrap().1, 0, "expiry must be stored verbatim");
    assert!(tracker.check_key(permanent), "a stored expiry of 0 means permanent");

    let future = common::random_info_hash();
    let future_expiry = current_time() as i64 + 600;
    tracker.add_key_absolute(future, future_expiry);
    assert_eq!(tracker.get_key(future).unwrap().1, future_expiry);
    assert!(tracker.check_key(future));

    let past = common::random_info_hash();
    tracker.add_key_absolute(past, current_time() as i64 - 600);
    assert!(!tracker.check_key(past), "an already-expired stored key must not validate");

    // The relative form stays relative for callers that pass a duration.
    let relative = common::random_info_hash();
    tracker.add_key(relative, 600);
    assert!(tracker.get_key(relative).unwrap().1 >= current_time() as i64 + 599);
    assert!(tracker.check_key(relative));
}

#[tokio::test]
async fn test_key_expiry_permanent_and_saturating() {
    use torrust_actix::tracker::structs::torrent_tracker::TorrentTracker;
    // `POST /api/key/{hash}/0` is documented as permanent but stored "now", so the key was dead
    // on arrival; a huge timeout wrapped, or overflowed the date conversion and read back as 1970.
    let tracker: common::TestTracker = common::create_test_tracker().await;
    assert_eq!(TorrentTracker::key_expiry(0), 0);
    let permanent = common::random_info_hash();
    tracker.add_key(permanent, 0);
    assert!(tracker.check_key(permanent), "timeout 0 must mean permanent");
    let far = common::random_info_hash();
    tracker.add_key(far, u64::MAX);
    assert_eq!(tracker.get_key(far).unwrap().1, i64::MAX);
    assert!(tracker.check_key(far));
    tracker.clean_keys();
    assert!(tracker.get_key(far).is_some(), "a far-future key must survive cleanup");
}

#[tokio::test]
async fn test_permanent_keys_survive_cleanup() {
    let tracker: common::TestTracker = common::create_test_tracker().await;
    let permanent = common::random_info_hash();
    let expired = common::random_info_hash();
    tracker.add_key_absolute(permanent, 0);
    tracker.add_key_absolute(expired, 1);

    tracker.clean_keys();

    assert!(tracker.get_key(permanent).is_some(), "permanent keys must not be swept");
    assert!(tracker.get_key(expired).is_none(), "expired keys must be swept");
}

#[tokio::test]
async fn test_rtc_peers_expire_while_bt_cutoff_unavailable() {
    use std::sync::Arc;
    use torrust_actix::tracker::structs::rtc_data::RtcData;
    use torrust_actix::tracker::structs::torrent_tracker::TorrentTracker;

    // `rtc_peers_timeout` is far shorter than `peers_timeout`, so shortly after boot the BT
    // cutoff underflows while the RTC one is fine. RTC peers must still be swept then.
    let config = Arc::new(common::build_test_config(|_| {}));
    let tracker = Arc::new(TorrentTracker::new(config, false).await);
    let info_hash = common::random_info_hash();

    let bt_peer_id = common::random_peer_id();
    tracker.add_torrent_peer(info_hash, bt_peer_id, common::create_test_peer(bt_peer_id, IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)), 6881), false);

    let rtc_peer_id = common::random_peer_id();
    let mut rtc_peer = common::create_test_peer(rtc_peer_id, IpAddr::V4(Ipv4Addr::new(127, 0, 0, 2)), 6882);
    rtc_peer.rtc_data = Some(Box::new(RtcData::new(Some("v=0"))));
    tracker.add_torrent_peer(info_hash, rtc_peer_id, rtc_peer, false);

    tokio::time::sleep(Duration::from_millis(20)).await;

    let unavailable_bt_timeout = Duration::from_secs(60 * 60 * 24 * 365 * 100);
    TorrentSharding::cleanup_once(tracker.clone(), unavailable_bt_timeout, Duration::from_millis(1), false).await;

    let entry = tracker.get_torrent(info_hash).expect("torrent must survive");
    assert!(entry.rtc_peers().is_empty(), "RTC peers must expire on their own cutoff");
    assert_eq!(entry.peers.len(), 1, "BT peers must survive an unavailable BT cutoff");
}

/// The RtcTorrent signalling response in `http.rs` never consults `numwant` — it emits every RTC
/// seeder holding an offer — so its snapshot cap is a separate contract from the BitTorrent one,
/// which is bounded at `numwant + 1`. Unifying the two constants would silently cut how many
/// signalling partners a WebRTC peer can see, which is what this guards.
#[tokio::test]
async fn test_rtc_snapshot_cap_is_independent_of_the_bittorrent_cap() {
    use torrust_actix::tracker::structs::announce_entry::{SNAPSHOT_PEER_CAP, SNAPSHOT_RTC_PEER_CAP};

    let tracker = common::create_test_tracker().await;
    let info_hash = common::random_info_hash();
    let leecher_id = common::random_peer_id();
    let offer = "v=0 s=offer".to_string();

    // More seeders than the BitTorrent cap would allow through.
    let total = SNAPSHOT_PEER_CAP + 20;
    for i in 0..total {
        let seeder_id = common::random_peer_id();
        let peer = common::create_rtc_peer(
            seeder_id,
            IpAddr::V4(Ipv4Addr::new(10, 9, (i / 256) as u8, (i % 256) as u8)),
            6881,
            Some(offer.clone()),
            0,
        );
        tracker.add_torrent_peer(info_hash, seeder_id, peer, false);
    }

    let entry = tracker.get_rtctorrent_peers(info_hash, false, leecher_id);
    assert!(
        entry.rtc_seeds.len() > SNAPSHOT_PEER_CAP,
        "RTC snapshot was clipped to the BitTorrent cap: got {} seeders",
        entry.rtc_seeds.len()
    );
    assert!(
        entry.rtc_seeds.len() <= SNAPSHOT_RTC_PEER_CAP,
        "RTC snapshot exceeded its own cap"
    );
}

#[tokio::test]
async fn test_user_queue_holds_one_update_per_user_and_stale_activity_expires() {
    use std::collections::BTreeMap;
    use torrust_actix::tracker::enums::updates_action::UpdatesAction;
    use torrust_actix::tracker::structs::user_entry_item::UserEntryItem;
    use torrust_actix::tracker::structs::user_id::UserId;

    let tracker: common::TestTracker = common::create_test_tracker().await;
    let now = torrust_actix::common::common::current_time();
    let (fresh, stale) = (common::random_info_hash(), common::random_info_hash());
    let user = UserEntryItem {
        key: UserId([2; 20]), user_id: Some(1), user_uuid: None, uploaded: 0, downloaded: 0, completed: 0,
        updated: now, active: 1, torrents_active: BTreeMap::from([(fresh, now), (stale, now - 10_000)]),
    };
    let user_id = UserId([1; 20]);
    tracker.add_user(user_id, user.clone());

    // One queued write per user, however often they announce; the newest wins.
    for uploaded in 1..=100 {
        tracker.add_user_update(user_id, UserEntryItem { uploaded, ..user.clone() }, UpdatesAction::Add);
    }
    let queued = tracker.get_user_updates();
    assert_eq!(queued.len(), 1);
    assert_eq!(queued[&user_id].1.uploaded, 100);
    assert!(queued[&user_id].1.torrents_active.is_empty(), "the queue does not copy the map");
    assert_eq!(tracker.get_user(user_id).unwrap().torrents_active.len(), 2, "the live user keeps it");

    // A torrent left without `event=stopped` drops out after the peer timeout.
    tracker.clean_user_active_torrents(Duration::from_secs(2700));
    let active = tracker.get_user(user_id).unwrap().torrents_active;
    assert!(active.contains_key(&fresh) && !active.contains_key(&stale));
}

#[tokio::test]
async fn test_users_in_different_shards_are_all_found_listed_and_cleared() {
    use std::collections::BTreeMap;
    use torrust_actix::tracker::structs::user_entry_item::UserEntryItem;
    use torrust_actix::tracker::structs::user_id::UserId;

    let tracker: common::TestTracker = common::create_test_tracker().await;
    // First bytes 0, 1 and 255: three different shards.
    let ids: Vec<UserId> = [0u8, 1, 255].iter().map(|&b| UserId([b; 20])).collect();
    for (n, id) in ids.iter().enumerate() {
        tracker.add_user(*id, UserEntryItem {
            key: UserId([0x40 + n as u8; 20]), user_id: Some(n as u64), user_uuid: None, uploaded: 0, downloaded: 0,
            completed: 0, updated: 0, active: 1, torrents_active: BTreeMap::new(),
        });
    }
    for (n, id) in ids.iter().enumerate() {
        assert_eq!(tracker.check_user_key(UserId([0x40 + n as u8; 20])), Some(*id));
    }
    assert_eq!(tracker.get_users().keys().copied().collect::<Vec<_>>(), ids);
    assert_eq!(tracker.get_stats().users, 3);

    tracker.update_user_on_announce(ids[2], false, |user| user.uploaded = 7);
    assert_eq!(tracker.get_user(ids[2]).unwrap().uploaded, 7);
    assert!(tracker.remove_user(ids[1]).is_some());
    assert_eq!(tracker.get_users().len(), 2);

    tracker.clear_users();
    assert!(tracker.get_users().is_empty() && tracker.check_user_key(UserId([0x40; 20])).is_none());
    assert_eq!(tracker.get_stats().users, 0);
}

#[tokio::test]
async fn test_snapshots_spread_over_the_whole_swarm() {
    // A snapshot used to start at the front of the map, so every client of a big swarm got the
    // same 73 peers. 100 snapshots of 73 from 1000 peers now cover nearly all of them.
    use std::collections::HashSet;
    use torrust_actix::tracker::enums::snapshot_maps::SnapshotMaps;
    use torrust_actix::tracker::structs::announce_entry::AnnounceEntry;
    let tracker: common::TestTracker = common::create_test_tracker().await;
    let info_hash = common::random_info_hash();
    for i in 0..1000u32 {
        let peer_id = common::random_peer_id();
        tracker.add_torrent_peer(info_hash, peer_id, common::create_test_peer(peer_id, IpAddr::V4(Ipv4Addr::from(0x0a00_0000 + i)), 6881), false);
    }
    let entry = tracker.get_torrent(info_hash).unwrap();
    let seen: HashSet<_> = (0..100)
        .flat_map(|_| AnnounceEntry::from_entry(&entry, SnapshotMaps::Bt { ipv6: false, seeds: true }).peers)
        .map(|peer| peer.peer_id)
        .collect();
    assert!(seen.len() > 900, "only {} of 1000 peers were ever advertised", seen.len());
}

#[tokio::test]
async fn test_announce_snapshot_holds_only_what_a_response_uses() {
    // A leecher's response lists seeds then leechers of its own address family, at most 72, so
    // the snapshot copies 73 of those in all (one spare for the client itself) and nothing else.
    use torrust_actix::tracker::structs::announce_entry::SNAPSHOT_PEER_CAP;
    let tracker: common::TestTracker = common::create_test_tracker().await;
    let info_hash = common::random_info_hash();
    for i in 0..100u32 {
        let seed_id = common::random_peer_id();
        let mut seed = common::create_test_peer(seed_id, IpAddr::V4(Ipv4Addr::from(0x0a00_0000 + i)), 6881);
        seed.left = NumberOfBytes(0);
        tracker.add_torrent_peer(info_hash, seed_id, seed, false);
        let peer_id = common::random_peer_id();
        tracker.add_torrent_peer(info_hash, peer_id, common::create_test_peer(peer_id, IpAddr::V4(Ipv4Addr::from(0x0b00_0000 + i)), 6881), false);
        let v6_id = common::random_peer_id();
        tracker.add_torrent_peer(info_hash, v6_id, common::create_test_peer(v6_id, IpAddr::V6(Ipv6Addr::new(0x20, 1, 0, 0, 0, 0, 0, i as u16)), 6881), false);
    }
    let leecher = common::random_peer_id();
    let snapshot = tracker.add_torrent_peer(info_hash, leecher, common::create_test_peer(leecher, IpAddr::V4(Ipv4Addr::new(1, 2, 3, 4)), 6881), false).unwrap();
    assert_eq!(snapshot.seeds.len() + snapshot.peers.len(), SNAPSHOT_PEER_CAP);
    assert_eq!(snapshot.seeds.len(), SNAPSHOT_PEER_CAP, "seeds come first");
    assert!(snapshot.seeds_ipv6.is_empty() && snapshot.peers_ipv6.is_empty(), "no other family");
    assert_eq!(snapshot.counts.total_peers(), 201, "counts stay exact");

    let seeder = common::random_peer_id();
    let mut seed = common::create_test_peer(seeder, IpAddr::V6(Ipv6Addr::new(0x20, 2, 0, 0, 0, 0, 0, 1)), 6881);
    seed.left = NumberOfBytes(0);
    let snapshot = tracker.add_torrent_peer(info_hash, seeder, seed, false).unwrap();
    assert!(snapshot.seeds_ipv6.is_empty(), "a seed is sent no seeds");
    assert_eq!(snapshot.peers_ipv6.len(), SNAPSHOT_PEER_CAP);
    assert!(snapshot.seeds.is_empty() && snapshot.peers.is_empty(), "no other family");
}

#[tokio::test]
async fn test_ipv6_and_rtc_maps_exist_only_while_used() {
    let tracker: common::TestTracker = common::create_test_tracker().await;
    let info_hash = common::random_info_hash();
    let v4 = common::random_peer_id();
    tracker.add_torrent_peer(info_hash, v4, common::create_test_peer(v4, IpAddr::V4(Ipv4Addr::new(1, 2, 3, 4)), 6881), false);
    assert!(tracker.get_torrent(info_hash).unwrap().extra.is_none(), "an IPv4-only torrent has no extra maps");

    let v6 = common::random_peer_id();
    let v6_peer = common::create_test_peer(v6, IpAddr::V6(Ipv6Addr::new(0x20, 1, 0, 0, 0, 0, 0, 1)), 6881);
    tracker.add_torrent_peer(info_hash, v6, v6_peer, false);
    let entry = tracker.get_torrent(info_hash).unwrap();
    assert_eq!(entry.peers_ipv6().len(), 1);
    assert_eq!(entry.maps().iter().map(|(map, ..)| map.len()).sum::<usize>(), 2);

    tracker.remove_torrent_peer(info_hash, v6, true, false, None);
    let entry = tracker.get_torrent(info_hash).unwrap();
    assert!(entry.extra.is_none(), "dropped once its last peer left");
    assert_eq!(entry.peers.len(), 1);
}

#[tokio::test]
async fn test_update_queue_keeps_what_changed_during_a_flush() {
    use torrust_actix::tracker::enums::updates_action::UpdatesAction;
    use torrust_actix::tracker::structs::torrent_counts::TorrentCounts;
    use torrust_actix::tracker::types::torrents_updates::TorrentUpdateQueue;

    let queue = TorrentUpdateQueue::default();
    let (changed, unchanged) = (common::random_info_hash(), common::random_info_hash());
    let counts = |seeds| TorrentCounts { seeds_ipv4: seeds, ..Default::default() };
    assert!(queue.insert(changed, counts(1), UpdatesAction::Add));
    assert!(queue.insert(unchanged, counts(1), UpdatesAction::Add));
    assert!(!queue.insert(changed, counts(2), UpdatesAction::Add), "one slot per key");

    // A flush saves a snapshot; `changed` is updated again while it runs.
    let flushed = queue.snapshot();
    queue.insert(changed, counts(3), UpdatesAction::Add);
    assert_eq!(queue.retire(&flushed), 1, "only the untouched entry is retired");
    let left = queue.snapshot();
    assert_eq!(left.len(), 1);
    assert_eq!(left[&changed].1.seeds_ipv4, 3);

    // A failed flush restores what it drained, unless the key got a newer update meanwhile.
    let drained = queue.drain();
    queue.insert(changed, counts(4), UpdatesAction::Add);
    assert_eq!(queue.restore(drained), 0);
    assert_eq!(queue.snapshot()[&changed].1.seeds_ipv4, 4);
}

#[tokio::test]
async fn test_concurrent_announces_stops_and_cleanup_keep_counts_and_queue_exact() {
    // Each torrent has its own lock under a shared shard lock. Threads announce, stop and re-join
    // peers on torrents of one shard while the cleanup empties them, and torrents are dropped and
    // re-created all the while. Afterwards the counters must match the swarms, and each torrent's
    // queued update must be its final state: an update is queued under the lock that made it.
    use std::sync::atomic::{AtomicBool, Ordering};
    use torrust_actix::tracker::enums::updates_action::UpdatesAction;
    use torrust_actix::tracker::structs::info_hash::InfoHash;
    use torrust_actix::tracker::structs::torrent_counts::TorrentCounts;
    use torrust_actix::tracker::structs::torrent_tracker::TorrentTracker;

    let config = common::build_test_config(|c| c.database_structure.torrents.persistent = Some(true));
    let tracker = std::sync::Arc::new(TorrentTracker::new(std::sync::Arc::new(config), false).await);
    // One shard, so every thread contends on the same shard lock.
    let hashes: Vec<InfoHash> = (0..4u8).map(|i| { let mut h = [7u8; 20]; h[1] = i; InfoHash(h) }).collect();
    let done = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let cleaner = scope.spawn(|| {
            let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
            while !done.load(Ordering::Relaxed) {
                runtime.block_on(TorrentSharding::cleanup_once(tracker.clone(), Duration::ZERO, Duration::ZERO, true));
            }
        });
        let workers: Vec<_> = (0..8u8).map(|thread| {
            let (tracker, hashes) = (&tracker, &hashes);
            scope.spawn(move || {
                let peers: Vec<_> = (0..16).map(|_| common::random_peer_id()).collect();
                for round in 0..20_000usize {
                    let info_hash = hashes[round % hashes.len()];
                    let peer_id = peers[(round * 7 + thread as usize) % peers.len()];
                    if round % 3 == 2 {
                        tracker.remove_torrent_peer(info_hash, peer_id, false, false, None);
                    } else {
                        let mut peer = common::create_test_peer(peer_id, IpAddr::V4(Ipv4Addr::new(10, 0, thread, 1)), 6881);
                        if round % 2 == 0 {
                            peer.left = torrust_actix::common::structs::number_of_bytes::NumberOfBytes(0);
                        }
                        tracker.add_torrent_peer(info_hash, peer_id, peer, round % 5 == 0);
                    }
                }
            })
        }).collect();
        workers.into_iter().for_each(|w| w.join().unwrap());
        done.store(true, Ordering::Relaxed);
        cleaner.join().unwrap();
    });

    let stats = tracker.get_stats();
    let (mut torrents, mut seeds, mut peers) = (0i64, 0i64, 0i64);
    let updates = tracker.get_torrent_updates();
    for info_hash in &hashes {
        match tracker.get_torrent(*info_hash) {
            Some(entry) => {
                let counts = TorrentCounts::from(&entry);
                torrents += 1;
                seeds += (counts.seeds_ipv4 + counts.seeds_ipv6) as i64;
                peers += (counts.peers_ipv4 + counts.peers_ipv6) as i64;
                assert_eq!(updates.get(info_hash), Some(&(counts, UpdatesAction::Add)), "queued update is the final state");
            }
            None => assert_eq!(updates.get(info_hash).map(|(_, action)| *action), Some(UpdatesAction::Remove)),
        }
    }
    assert_eq!((stats.torrents, stats.seeds, stats.peers), (torrents, seeds, peers));
}

#[tokio::test]
async fn test_a_torrent_refilled_while_it_is_being_dropped_is_kept() {
    // Four peers join and leave one torrent over and over, so it keeps emptying (and being
    // dropped) while other threads refill it. A torrent with a peer in it must never be dropped.
    use torrust_actix::tracker::structs::info_hash::InfoHash;
    let tracker: common::TestTracker = common::create_test_tracker().await;
    let info_hash = InfoHash([9; 20]);
    let peers: Vec<_> = (0..4).map(|_| common::random_peer_id()).collect();
    std::thread::scope(|scope| {
        for (n, peer_id) in peers.iter().enumerate() {
            let tracker = &tracker;
            scope.spawn(move || {
                for _ in 0..50_000 {
                    let peer = common::create_test_peer(*peer_id, IpAddr::V4(Ipv4Addr::new(10, 0, 0, n as u8)), 6881);
                    tracker.add_torrent_peer(info_hash, *peer_id, peer, false);
                    tracker.remove_torrent_peer(info_hash, *peer_id, false, false, None);
                }
            });
        }
    });
    // Every peer left last, so the torrent is gone and nothing is counted.
    let stats = tracker.get_stats();
    assert!(tracker.get_torrent(info_hash).is_none());
    assert_eq!((stats.torrents, stats.seeds, stats.peers), (0, 0, 0));
}

#[tokio::test]
async fn test_http_announce_carries_the_dht_hint_first() {
    use torrust_actix::common::common::parse_query;
    use torrust_actix::tracker::structs::torrent_tracker::TorrentTracker;
    let config = std::sync::Arc::new(common::build_test_config(|c| {
        c.dht_server[0].enabled = true;
        c.dht_server[0].peer_hint_address = "198.51.100.1:6881".to_string();
        c.dht_server[0].peer_hint_one_in = 1;
    }));
    let tracker = std::sync::Arc::new(TorrentTracker::new(config, false).await);
    let query = format!("info_hash={}&peer_id={}&port=6881&uploaded=0&downloaded=0&left=10&compact=1&numwant=1", "%AA".repeat(20), "%BB".repeat(20));
    let ip = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 14));
    let announce = tracker.validate_announce(ip, parse_query(Some(&query)).unwrap()).await.unwrap();
    let entry = tracker.handle_announce(&announce, None).await.unwrap();
    let (key, peers) = torrust_actix::http::http::http_announce_peers(&entry, &announce, ip);
    assert_eq!(key, "peers");
    assert_eq!(peers.encode(), b"6:\xc6\x33\x64\x01\x1a\xe1", "198.51.100.1:6881, kept by numwant=1");
}

#[tokio::test]
async fn test_scrape_reports_nothing_for_listed_torrents() {
    // A torrent can be held while the lists refuse it (persisted, or listed after its peers
    // came): every scrape path reports it as empty, as the cluster master already did.
    use torrust_actix::common::common::parse_query;
    use torrust_actix::tracker::structs::torrent_tracker::TorrentTracker;
    let config = std::sync::Arc::new(common::build_test_config(|c| c.tracker_config.blacklist_enabled = true));
    let tracker = std::sync::Arc::new(TorrentTracker::new(config, false).await);
    let (listed, open) = (common::random_info_hash(), common::random_info_hash());
    for info_hash in [listed, open] {
        let peer_id = common::random_peer_id();
        tracker.add_torrent_peer(info_hash, peer_id, common::create_test_peer(peer_id, IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1)), 6881), false);
    }
    tracker.blacklist.add(listed);
    let query = format!("info_hash={}&info_hash={}", common::percent_encode(&listed.0), common::percent_encode(&open.0));
    let scrape = tracker.validate_scrape(parse_query(Some(&query)).unwrap()).await.unwrap();
    let counts = tracker.handle_scrape(tracker.clone(), &scrape).await;
    assert_eq!(counts[&listed].total_peers(), 0, "a blacklisted torrent reports nothing");
    assert_eq!(counts[&open].total_peers(), 1);
}

#[tokio::test]
async fn test_the_master_checks_the_keys_a_slave_forwards() {
    // The keys are in the URL path, which a slave does not forward, and the slave does not check
    // them: it may not have the lists loaded, and keys and users added through the master's API
    // never reach it. It sends them along, and the master checks them against its own lists.
    use std::collections::BTreeMap;
    use torrust_actix::tracker::structs::torrent_tracker::TorrentTracker;
    use torrust_actix::tracker::structs::user_entry_item::UserEntryItem;
    use torrust_actix::tracker::structs::user_id::UserId;
    use torrust_actix::websocket::enums::protocol_type::ProtocolType;
    use torrust_actix::websocket::enums::request_type::RequestType;
    use torrust_actix::websocket::structs::cluster_request::ClusterRequest;
    use torrust_actix::tracker::structs::info_hash::InfoHash;
    use torrust_actix::websocket::websocket::{process_announce, process_scrape};
    let config = std::sync::Arc::new(common::build_test_config(|c| {
        c.tracker_config.users_enabled = true;
        c.tracker_config.keys_enabled = true;
    }));
    let master = std::sync::Arc::new(TorrentTracker::new(config, false).await);
    let key = InfoHash([7; 20]);
    master.add_key(key, 0);
    let (user_id, user_key) = (UserId([5; 20]), UserId([6; 20]));
    master.add_user(user_id, UserEntryItem {
        key: user_key, user_id: Some(5), user_uuid: None, uploaded: 0, downloaded: 0, completed: 0,
        updated: 0, active: 1, torrents_active: BTreeMap::new(),
    });
    let info_hash = common::random_info_hash();
    let announce = |key: Option<InfoHash>, user: Option<UserId>| {
        let query = format!("info_hash={}&peer_id={}&port=6881&uploaded=0&downloaded=0&left=10&compact=1",
            common::percent_encode(&info_hash.0), common::percent_encode(&common::random_peer_id().0));
        let mut request = ClusterRequest::new(1, ProtocolType::Http, RequestType::Announce, IpAddr::V4(Ipv4Addr::new(10, 0, 0, 9)), 6881, query.into_bytes());
        request.key = key.map(|key| key.0);
        request.user = user.map(|user| user.0);
        request
    };
    let answer = |request: &ClusterRequest, master: &std::sync::Arc<TorrentTracker>| {
        let master = master.clone();
        let request = request.clone();
        async move { String::from_utf8_lossy(&process_announce(&master, &request).await.payload).into_owned() }
    };
    assert!(answer(&announce(None, None), &master).await.contains("missing key"));
    assert!(answer(&announce(Some(InfoHash([8; 20])), None), &master).await.contains("unknown key"));
    assert!(answer(&announce(Some(key), Some(UserId([9; 20]))), &master).await.contains("unknown user key"));
    assert!(master.get_torrent(info_hash).is_none(), "a refused announce adds no peer");

    let accepted = answer(&announce(Some(key), Some(user_key)), &master).await;
    assert!(accepted.contains("interval"), "{accepted}");
    assert!(master.get_user(user_id).unwrap().torrents_active.contains_key(&info_hash), "the user the key belongs to is credited");

    let scrape = |key: Option<InfoHash>| {
        let mut request = ClusterRequest::new(2, ProtocolType::Http, RequestType::Scrape, IpAddr::V4(Ipv4Addr::LOCALHOST), 6881,
            format!("info_hash={}", common::percent_encode(&info_hash.0)).into_bytes());
        request.key = key.map(|key| key.0);
        request
    };
    assert!(String::from_utf8_lossy(&process_scrape(&master, &scrape(Some(InfoHash([8; 20])))).await.payload).contains("unknown key"));
    assert!(String::from_utf8_lossy(&process_scrape(&master, &scrape(Some(key))).await.payload).contains("files"));
}
