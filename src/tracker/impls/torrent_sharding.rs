use crate::stats::enums::stats_event::StatsEvent;
use crate::tracker::enums::updates_action::UpdatesAction;
use crate::tracker::structs::info_hash::InfoHash;
use crate::tracker::structs::peer_id::PeerId;
use crate::tracker::structs::peer_timestamp::PeerTimestamp;
use crate::tracker::structs::torrent_entry::TorrentEntry;
use crate::tracker::structs::torrent_sharding::{
    TorrentShard,
    TorrentSharding
};
use crate::tracker::structs::torrent_tracker::TorrentTracker;
use crate::tracker::structs::torrent_counts::TorrentCounts;
use crate::tracker::types::ahash_map::AHashMap;
use crossbeam_utils::CachePadded;
use log::info;
use parking_lot::RwLock;
use std::collections::hash_map::Entry;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;
use tokio::runtime::Builder;
use tokio::task::JoinHandle;
use crate::common::structs::shutdown::Shutdown;

impl Default for TorrentSharding {
    fn default() -> Self {
        Self::new()
    }
}

impl TorrentSharding {
    /// Creates an empty sharded torrent store with 256 independently locked shards.
    ///
    /// Torrents are assigned to a shard by the first byte of their info-hash.
    pub fn new() -> TorrentSharding {
        TorrentSharding {
            shards: std::array::from_fn(|_| Arc::new(CachePadded::new(RwLock::new(AHashMap::default())))),
        }
    }

    /// Runs the periodic peer-cleanup loop until shutdown is signalled.
    ///
    /// Spawns `peers_cleanup_threads` workers on a dedicated runtime; each pass scans all 256
    /// shards and removes peers older than `peer_timeout` (or `rtc_peer_timeout` for WebRTC peers).
    /// When `persistent` is false, torrents left without peers are removed entirely.
    pub async fn cleanup_threads(&self, torrent_tracker: Arc<TorrentTracker>, shutdown: Shutdown, peer_timeout: Duration, rtc_peer_timeout: Duration, persistent: bool) {
        let cleanup_interval = torrent_tracker.config.tracker_config.peers_cleanup_interval;
        let cleanup_threads = torrent_tracker.config.tracker_config.peers_cleanup_threads;
        let cleanup_pool = Builder::new_multi_thread()
            .worker_threads(cleanup_threads as usize)
            .thread_name("cleanup-worker")
            .enable_all()
            .build()
            .unwrap();
        let timer_handle: JoinHandle<()> = cleanup_pool.spawn({
            let torrent_tracker_clone = Arc::clone(&torrent_tracker);
            let shutdown_clone = shutdown.clone();
            async move {
                loop {
                    if tokio::time::timeout(Duration::from_secs(cleanup_interval), shutdown_clone.handle()).await.is_ok() {
                        break;
                    }
                    let mut cleanup_handles = Vec::with_capacity(cleanup_threads as usize);
                    let shards_per_thread = 256 / cleanup_threads as usize;
                    let remainder = 256 % cleanup_threads as usize;
                    for thread_idx in 0..cleanup_threads as usize {
                        let tracker_clone = Arc::clone(&torrent_tracker_clone);
                        let start_shard = thread_idx * shards_per_thread + thread_idx.min(remainder);
                        let extra = usize::from(thread_idx < remainder);
                        let end_shard = start_shard + shards_per_thread + extra;
                        let handle = tokio::spawn(async move {
                            for shard in start_shard..end_shard {
                                Self::cleanup_shard_optimized(
                                    tracker_clone.clone(),
                                    shard as u8,
                                    peer_timeout,
                                    rtc_peer_timeout,
                                    persistent
                                ).await;
                            }
                        });
                        cleanup_handles.push(handle);
                    }
                    for handle in cleanup_handles {
                        let _ = handle.await;
                    }
                    torrent_tracker_clone.clean_user_active_torrents(peer_timeout);
                }
            }
        });
        shutdown.handle().await;
        timer_handle.abort();
        let _ = timer_handle.await;
        cleanup_pool.shutdown_background();
    }

    /// Run a single cleanup pass over all shards synchronously. Intended for tests.
    pub async fn cleanup_once(torrent_tracker: Arc<TorrentTracker>, peer_timeout: Duration, rtc_peer_timeout: Duration, persistent: bool) {
        for shard in 0u8..=255 {
            Self::cleanup_shard_optimized(torrent_tracker.clone(), shard, peer_timeout, rtc_peer_timeout, persistent).await;
        }
        torrent_tracker.clean_user_active_torrents(peer_timeout);
    }

    async fn cleanup_shard_optimized(
        torrent_tracker: Arc<TorrentTracker>,
        shard: u8,
        peer_timeout: Duration,
        rtc_peer_timeout: Duration,
        persistent: bool
    ) {
        let (mut torrents_removed, mut seeds_removed, mut peers_removed) = (0i64, 0i64, 0i64);
        if let Some(shard_arc) = torrent_tracker.torrents_sharding.shards.get(shard as usize) {
            let now = std::time::Instant::now();
            // `Instant`'s origin is boot time on Linux, so a cutoff underflows while uptime is
            // below its timeout. The two are independent: `rtc_peer_timeout` is typically much
            // shorter, so RTC peers must still expire while the longer BT cutoff is unavailable.
            let cutoff = now.checked_sub(peer_timeout);
            let rtc_cutoff = now.checked_sub(rtc_peer_timeout);
            if cutoff.is_none() && rtc_cutoff.is_none() {
                return;
            }
            // An unavailable cutoff means nothing of that kind can have expired yet.
            let expired = |rtc: bool, updated: std::time::Instant| {
                if rtc { rtc_cutoff } else { cutoff }.is_some_and(|c| updated < c)
            };
            let (peer_cutoff, rtc_peer_cutoff) = (cutoff.map(PeerTimestamp::from), rtc_cutoff.map(PeerTimestamp::from));
            let peer_expired = |rtc: bool, updated: PeerTimestamp| {
                if rtc { rtc_peer_cutoff } else { peer_cutoff }.is_some_and(|c| updated < c)
            };
            let queue = persistent || torrent_tracker.config.cache.as_ref().is_some_and(|c| c.enabled);
            // Torrents this pass emptied, dropped under the shard's write lock afterwards.
            let mut emptied: Vec<InfoHash> = Vec::new();
            {
                // Peers expire under the shard's read lock, one torrent locked at a time, so
                // announces to the shard's other torrents carry on meanwhile.
                let shard_read = shard_arc.read();
                for (info_hash, entry_lock) in shard_read.iter() {
                    let mut torrent_entry = entry_lock.write();
                    // A torrent nobody announced to within the timeout loses every peer at once.
                    let idle = expired(false, torrent_entry.updated);
                    let mut cleared = 0i64;
                    for (map, is_seed, rtc) in torrent_entry.maps_mut().into_iter().flatten() {
                        let before = map.len();
                        if idle {
                            map.clear();
                        } else {
                            map.retain(|_, peer| !peer_expired(rtc, peer.updated));
                        }
                        let removed = (before - map.len()) as i64;
                        if is_seed { seeds_removed += removed } else { peers_removed += removed }
                        cleared += removed;
                    }
                    if cleared == 0 && !(idle && !persistent) {
                        // `updated` is left as it is, so an idle persistent torrent stays expired
                        // and comes back every pass: only queue it when this pass emptied it.
                        continue;
                    }
                    torrent_entry.shrink_extra();
                    if !persistent && torrent_entry.is_empty() {
                        emptied.push(*info_hash);
                    } else if queue {
                        // Every torrent this pass changes is queued, or the cache (which the
                        // website reads peer counts from) kept showing peers that had left until
                        // its TTL ran out. Under the torrent's lock, like an announce, so the two
                        // cannot reach the queue in the wrong order.
                        torrent_tracker.add_torrent_update(*info_hash, TorrentCounts::from(&*torrent_entry), UpdatesAction::Add);
                    }
                }
            }
            if !emptied.is_empty() {
                let mut shard_write = shard_arc.write();
                for info_hash in emptied {
                    // An announce may have refilled it since; it queued its own counts then.
                    if let Entry::Occupied(mut entry) = shard_write.entry(info_hash)
                        && entry.get_mut().get_mut().is_empty() {
                        entry.remove();
                        torrents_removed += 1;
                        if queue {
                            torrent_tracker.add_torrent_update(info_hash, TorrentCounts::default(), UpdatesAction::Remove);
                        }
                    }
                }
            }
        }
        torrent_tracker.update_stats(StatsEvent::Torrents, -torrents_removed);
        torrent_tracker.update_stats(StatsEvent::Seeds, -seeds_removed);
        torrent_tracker.update_stats(StatsEvent::Peers, -peers_removed);
        if seeds_removed > 0 || peers_removed > 0 || torrents_removed > 0 {
            info!("[PEERS] Shard: {shard} - Torrents: {torrents_removed} - Seeds: {seeds_removed} - Peers: {peers_removed}");
        }
    }

    /// Returns `true` when the given peer id is present in any peer map of the torrent.
    #[inline]
    pub fn contains_peer(&self, info_hash: InfoHash, peer_id: PeerId) -> bool {
        self.shard_for(info_hash).read().get(&info_hash)
            .is_some_and(|entry| entry.read().maps().iter().any(|(map, ..)| map.contains_key(&peer_id)))
    }

    /// Borrows the shard holding `info_hash`, without touching a refcount.
    ///
    /// `shards` is a fixed `[_; 256]` indexed by the info-hash's first byte, so the lookup cannot
    /// fail and there is no `Option` to unwrap. Mirrors `TorrentUpdateQueue::shard`, which does
    /// the same thing over the same 256-shard layout.
    #[inline]
    pub fn shard_for(&self, info_hash: InfoHash) -> &TorrentShard {
        &self.shards[info_hash.0[0] as usize]
    }

    /// Returns a cloned, ordered snapshot of every tracked torrent across all shards.
    ///
    /// This clones the full swarm state; intended for export/persistence, not per-request use.
    pub fn get_all_content(&self) -> BTreeMap<InfoHash, TorrentEntry> {
        let mut torrents_return = BTreeMap::new();
        for shard in &self.shards {
            let shard_data = shard.read();
            for (k, v) in shard_data.iter() {
                torrents_return.insert(*k, v.read().clone());
            }
        }
        torrents_return
    }

}