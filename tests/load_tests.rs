//! Heavy-use tests: many threads at once on the announce path, the user, key and list stores,
//! and the update queues, with the database flushing alongside. Each checks the invariants a
//! production tracker relies on once the dust settles: counters equal to what is stored, the
//! database equal to memory, and every lookup index consistent.

mod common;

use percent_encoding::{
    percent_encode,
    NON_ALPHANUMERIC
};
use std::collections::BTreeMap;
use std::net::{
    IpAddr,
    Ipv4Addr
};
use std::sync::atomic::{
    AtomicBool,
    Ordering
};
use std::sync::Arc;
use torrust_actix::common::common::parse_query;
use torrust_actix::config::structs::configuration::Configuration;
use torrust_actix::database::enums::database_drivers::DatabaseDrivers;
use torrust_actix::tracker::structs::info_hash::InfoHash;
use torrust_actix::tracker::structs::torrent_counts::TorrentCounts;
use torrust_actix::tracker::structs::torrent_tracker::TorrentTracker;
use torrust_actix::tracker::structs::user_entry_item::UserEntryItem;
use torrust_actix::tracker::structs::user_id::UserId;

const THREADS: u8 = 8;

fn user(n: u64, key: UserId) -> UserEntryItem {
    UserEntryItem {
        key, user_id: Some(n), user_uuid: None, uploaded: 0, downloaded: 0, completed: 0,
        updated: 0, active: 1, torrents_active: BTreeMap::new(),
    }
}

fn user_key(n: u8) -> UserId {
    UserId([0x40 ^ n; 20])
}

/// Runs `body` on `THREADS` OS threads, each with its own single-threaded runtime, like the
/// tracker's request threads.
fn on_threads(body: impl Fn(u8, &tokio::runtime::Runtime) + Sync) {
    std::thread::scope(|scope| {
        for thread in 0..THREADS {
            let body = &body;
            scope.spawn(move || {
                let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
                body(thread, &runtime);
            });
        }
    });
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_announces_under_load_with_flushes_persist_exactly() {
    // HTTP-style announces through the parser, validation, user check and handler, on many
    // threads, over 64 torrents in many shards, while the database flushes run alongside as they
    // do every `persistent_interval`. After a last flush the database must equal memory.
    let temp_dir = tempfile::tempdir().unwrap();
    let db_path = temp_dir.path().join("load.db");
    let mut config: Configuration = Configuration::init();
    config.database.engine = DatabaseDrivers::sqlite3;
    config.database.persistent = true;
    config.database.path = db_path.to_str().unwrap().to_string();
    config.database.insert_vacant = true;
    config.database.update_peers = true;
    config.database_structure.users.id_uuid = false;
    config.tracker_config.users_enabled = true;
    let tracker = Arc::new(TorrentTracker::new(Arc::new(config), true).await);
    let users: Vec<UserId> = (0..20u8).map(|n| UserId([n + 1; 20])).collect();
    for (n, id) in users.iter().enumerate() {
        tracker.add_user(*id, user(n as u64, user_key(n as u8)));
    }
    let hashes: Vec<InfoHash> = (0..64u8).map(|n| { let mut h = [n.wrapping_mul(37); 20]; h[1] = n; InfoHash(h) }).collect();

    let done = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let flusher = scope.spawn(|| {
            let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
            while !done.load(Ordering::Relaxed) {
                runtime.block_on(async {
                    tracker.save_torrent_updates(tracker.clone()).await.unwrap();
                    tracker.save_user_updates(tracker.clone()).await.unwrap();
                });
            }
        });
        on_threads(|thread, runtime| {
            let peers: Vec<[u8; 20]> = (0..12u8).map(|n| { let mut p = *b"-LT0001-000000000000"; p[18] = thread; p[19] = n; p }).collect();
            for round in 0..3_000usize {
                // Each peer goes through started, completed, stopped and a re-announce on one
                // torrent, then moves on; its `key` keeps it the same client across addresses.
                let step = round / 4;
                let info_hash = hashes[(step * 13 + thread as usize) % hashes.len()];
                let peer_id = peers[step % peers.len()];
                let event = ["started", "completed", "stopped", ""][round % 4];
                let query = format!(
                    "info_hash={}&peer_id={}&port={}&uploaded={}&downloaded={}&left={}&event={event}&compact=1&numwant=50&key={thread}x{}",
                    percent_encode(&info_hash.0, NON_ALPHANUMERIC),
                    percent_encode(&peer_id, NON_ALPHANUMERIC),
                    6881 + round % 100,
                    round * 3,
                    round,
                    if event == "started" { 500 } else { 0 },
                    step % peers.len(),
                );
                let ip = IpAddr::V4(Ipv4Addr::new(10, thread, (round % 250) as u8, 1));
                let user_id = tracker.check_user_key(user_key(((round + thread as usize) % users.len()) as u8));
                assert!(user_id.is_some(), "every user key resolves");
                runtime.block_on(async {
                    let announce = tracker.validate_announce(ip, parse_query(Some(&query)).unwrap()).await.unwrap();
                    tracker.handle_announce(&announce, user_id).await.unwrap();
                });
            }
        });
        done.store(true, Ordering::Relaxed);
        flusher.join().unwrap();
    });
    tracker.save_torrent_updates(tracker.clone()).await.unwrap();
    tracker.save_user_updates(tracker.clone()).await.unwrap();

    // Counters equal the swarms.
    let stats = tracker.get_stats();
    let (mut torrents, mut seeds, mut peers, mut completed) = (0i64, 0i64, 0i64, 0i64);
    let mut memory: BTreeMap<InfoHash, TorrentCounts> = BTreeMap::new();
    for info_hash in &hashes {
        if let Some(counts) = tracker.get_torrent_counts(*info_hash) {
            torrents += 1;
            seeds += (counts.seeds_ipv4 + counts.seeds_ipv6) as i64;
            peers += (counts.peers_ipv4 + counts.peers_ipv6) as i64;
            completed += counts.completed as i64;
            memory.insert(*info_hash, counts);
        }
    }
    assert_eq!((stats.torrents, stats.seeds, stats.peers, stats.completed), (torrents, seeds, peers, completed));
    assert!(torrents > 0 && completed > 0, "the load must have built swarms");
    assert_eq!((stats.torrents_updates, stats.users_updates), (0, 0), "the last flush emptied both queues");

    // The database equals memory: every torrent's seeds, peers and completed, every user's totals.
    let pool = sqlx::SqlitePool::connect_with(sqlx::sqlite::SqliteConnectOptions::new().filename(&db_path)).await.unwrap();
    let rows: Vec<(Vec<u8>, i64, i64, i64)> = sqlx::query_as("SELECT infohash, seeds, peers, completed FROM torrents").fetch_all(&pool).await.unwrap();
    let stored: BTreeMap<InfoHash, (i64, i64, i64)> = rows.into_iter().map(|(h, s, p, c)| (InfoHash(h.try_into().unwrap()), (s, p, c))).collect();
    for (info_hash, counts) in &memory {
        let expected = ((counts.seeds_ipv4 + counts.seeds_ipv6) as i64, (counts.peers_ipv4 + counts.peers_ipv6) as i64, counts.completed as i64);
        assert_eq!(stored.get(info_hash), Some(&expected), "torrent {info_hash} in the database");
    }
    let rows: Vec<(i64, i64, i64, i64)> = sqlx::query_as("SELECT id, uploaded, downloaded, completed FROM users").fetch_all(&pool).await.unwrap();
    assert_eq!(rows.len(), users.len());
    let mut credited = 0;
    for (id, uploaded, downloaded, completed) in rows {
        let live = tracker.get_users().into_values().find(|u| u.user_id == Some(id as u64)).unwrap();
        assert_eq!((uploaded, downloaded, completed), (live.uploaded as i64, live.downloaded as i64, live.completed as i64), "user {id} in the database");
        credited += live.uploaded;
    }
    assert!(credited > 0, "the load must have credited users");
}

#[tokio::test]
async fn test_users_keys_and_lists_stay_consistent_under_churn() {
    // Users are added, re-keyed and removed while other threads resolve keys; announce keys and
    // whitelist entries are added, removed and checked the same way. Every index and counter
    // must agree with the stores afterwards.
    let tracker: common::TestTracker = common::create_test_tracker().await;
    let ids: Vec<UserId> = (0..64u8).map(|n| UserId([n.wrapping_mul(53); 20].map(|b| b ^ n))).collect();
    let keys = |generation: u8, n: u8| UserId([generation, n, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7]);
    let hashes: Vec<InfoHash> = (0..64u8).map(|n| InfoHash([n.wrapping_mul(29); 20].map(|b| b ^ n))).collect();
    on_threads(|thread, _| {
        for round in 0..5_000usize {
            let n = (round * 7 + thread as usize) % ids.len();
            let id = ids[n];
            match (round + thread as usize) % 5 {
                0 | 1 => { tracker.add_user(id, user(n as u64, keys((round % 3) as u8, n as u8))); }
                2 => { tracker.remove_user(id); }
                _ => {
                    // A resolved key belongs to a user that has it, at least at that moment.
                    if let Some(found) = tracker.check_user_key(keys((round % 3) as u8, n as u8)) {
                        assert_eq!(found, id);
                    }
                }
            }
            let hash = hashes[n];
            match round % 4 {
                0 => { tracker.add_key(hash, 0); tracker.whitelist.add(hash); }
                1 => { tracker.remove_key(hash); tracker.whitelist.remove(hash); }
                _ => { let _ = (tracker.check_key(hash), tracker.whitelist.check(hash)); }
            }
        }
    });
    let users = tracker.get_users();
    let stats = tracker.get_stats();
    assert_eq!(stats.users, users.len() as i64);
    for (id, entry) in &users {
        assert_eq!(tracker.check_user_key(entry.key), Some(*id), "a stored user's key resolves to it");
    }
    for generation in 0..3 {
        for n in 0..ids.len() as u8 {
            if let Some(found) = tracker.check_user_key(keys(generation, n)) {
                assert_eq!(users.get(&found).map(|u| u.key), Some(keys(generation, n)), "no key points at a user without it");
            }
        }
    }
    assert_eq!(stats.keys, tracker.get_keys().len() as i64);
    assert_eq!(stats.whitelist, tracker.whitelist.get().len() as i64);
    for hash in &hashes {
        assert_eq!(tracker.check_key(*hash), tracker.get_keys().contains_key(hash));
    }
}

#[tokio::test]
async fn test_a_users_queued_update_is_its_latest_state_under_contention() {
    // Announces of one user from many threads queue a copy of the user each. The queued copy
    // is taken under the user's lock, so the one left in the queue is always the final state.
    let config = common::build_test_config(|c| {
        c.database_structure.users.persistent = Some(true);
        c.tracker_config.users_enabled = true;
    });
    let tracker = Arc::new(TorrentTracker::new(Arc::new(config), false).await);
    let ids: Vec<UserId> = (0..4u8).map(|n| UserId([n + 1; 20])).collect();
    for (n, id) in ids.iter().enumerate() {
        tracker.add_user(*id, user(n as u64, user_key(n as u8)));
    }
    on_threads(|thread, _| {
        for round in 0..20_000u64 {
            let id = ids[(round as usize + thread as usize) % ids.len()];
            tracker.update_user_on_announce(id, true, |user| {
                user.uploaded += round;
                user.downloaded += 1;
                user.updated = round;
            });
        }
    });
    let queued = tracker.get_user_updates();
    let mut downloaded = 0;
    for id in &ids {
        let live = tracker.get_user(*id).unwrap();
        let (_, copy, _) = &queued[id];
        assert_eq!((copy.uploaded, copy.downloaded, copy.updated), (live.uploaded, live.downloaded, live.updated));
        downloaded += live.downloaded;
    }
    assert_eq!(downloaded, THREADS as u64 * 20_000, "no update was lost");
}
