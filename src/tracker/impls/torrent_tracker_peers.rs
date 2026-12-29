use crate::common::structs::number_of_bytes::NumberOfBytes;
use crate::stats::enums::stats_event::StatsEvent;
use crate::tracker::enums::snapshot_maps::SnapshotMaps;
use crate::tracker::enums::torrent_peers_type::TorrentPeersType;
use crate::tracker::structs::announce_entry::AnnounceEntry;
use crate::tracker::structs::info_hash::InfoHash;
use crate::tracker::structs::peer_id::PeerId;
use crate::tracker::structs::torrent_entry::TorrentEntry;
use crate::tracker::structs::torrent_peer::TorrentPeer;
use crate::tracker::structs::torrent_peers::TorrentPeers;
use crate::tracker::structs::torrent_tracker::TorrentTracker;
use crate::tracker::enums::updates_action::UpdatesAction;
use crate::tracker::structs::torrent_counts::TorrentCounts;
use crate::tracker::types::peer_map::PeerMap;
use parking_lot::{
    RwLock,
    RwLockWriteGuard
};
use log::{
    debug,
    info
};
use std::collections::hash_map::Entry;
use std::net::{
    IpAddr,
    SocketAddr
};

/// How many entries to sample when choosing an eviction victim.
const EVICTION_SAMPLE: usize = 8;

/// Makes room in a peer map before inserting `peer_id`, evicting an entry when the map is at
/// `cap`. Peer ids are client-chosen, so an uncapped map grows once per id announced.
///
/// Returns the number of entries evicted, so the caller can keep the global counters exact.
///
/// ponytail: samples `EVICTION_SAMPLE` entries and evicts the stalest of them rather than
/// scanning for the true oldest, which would be O(map len) under the shard write lock on
/// exactly the path a flood of made-up peer ids drives. Expiry is the cleanup task's job; this
/// is only a safety valve. If eviction accuracy matters, add an updated-ordered index.
#[inline]
fn enforce_peer_cap(map: &mut PeerMap, peer_id: PeerId, cap: usize) -> i64 {
    if cap == 0 || map.len() < cap || map.contains_key(&peer_id) {
        return 0;
    }
    let mut evicted = 0i64;
    // Normally evicts exactly one entry; loops only if `cap` was lowered at runtime.
    while map.len() >= cap {
        let victim = map
            .iter()
            .take(EVICTION_SAMPLE)
            .min_by_key(|(_, peer)| peer.updated)
            .map(|(id, _)| *id);
        let Some(victim) = victim else {
            break;
        };
        map.swap_remove(&victim);
        evicted += 1;
    }
    evicted
}

impl TorrentTracker {
    /// Returns the configured per-map peer cap (`0` means unlimited).
    #[inline]
    fn peer_cap(&self) -> usize {
        self.config.tracker_config.max_peers_per_torrent as usize
    }

    /// Claims a slot for a torrent that is not tracked yet, incrementing the torrent counter.
    ///
    /// `max_peers_per_torrent` bounds each swarm but nothing bounds how many swarms exist, and
    /// info-hashes are client-chosen: without a whitelist, an announce flood of random hashes
    /// grows the sharded map until `peers_timeout` catches up. `0` keeps the old unlimited
    /// behaviour.
    ///
    /// The check and the increment are one atomic step, because announces for distinct
    /// info-hashes land on distinct shards and so hold distinct locks — a plain read-then-insert
    /// lets every thread sitting at `cap - 1` pass at once. The caller inserts unconditionally
    /// once this returns `true`, so a claim never has to be handed back; callers that gain a
    /// failure path between here and the insert must release it.
    #[inline]
    fn try_claim_torrent_slot(&self) -> bool {
        use std::sync::atomic::Ordering;
        let cap = self.config.tracker_config.max_torrents;
        if cap == 0 {
            self.stats.base.torrents.fetch_add(1, Ordering::Release);
            return true;
        }
        self.stats.base.torrents
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |current| {
                ((current as u64) < cap).then_some(current + 1)
            })
            .is_ok()
    }

    /// Returns up to `amount` seeds and peers of a torrent, filtered by IP family and excluding
    /// `self_peer_id`. Returns `None` when the torrent is unknown.
    pub fn get_torrent_peers(&self, info_hash: InfoHash, amount: usize, ip_type: TorrentPeersType, self_peer_id: Option<PeerId>) -> Option<TorrentPeers>
    {
        self.get_torrent(info_hash).map(|data| {
            let mut returned_data = TorrentPeers {
                seeds_ipv4: PeerMap::default(),
                seeds_ipv6: PeerMap::default(),
                peers_ipv4: PeerMap::default(),
                peers_ipv6: PeerMap::default()
            };
            match ip_type {
                TorrentPeersType::All => {
                    returned_data.seeds_ipv4 = self.get_peers(&data.seeds, TorrentPeersType::IPv4, self_peer_id, amount);
                    returned_data.seeds_ipv6 = self.get_peers(data.seeds_ipv6(), TorrentPeersType::IPv6, self_peer_id, amount);
                    returned_data.peers_ipv4 = self.get_peers(&data.peers, TorrentPeersType::IPv4, self_peer_id, amount);
                    returned_data.peers_ipv6 = self.get_peers(data.peers_ipv6(), TorrentPeersType::IPv6, self_peer_id, amount);
                }
                TorrentPeersType::IPv4 => {
                    returned_data.seeds_ipv4 = self.get_peers(&data.seeds, TorrentPeersType::IPv4, self_peer_id, amount);
                    returned_data.peers_ipv4 = self.get_peers(&data.peers, TorrentPeersType::IPv4, self_peer_id, amount);
                }
                TorrentPeersType::IPv6 => {
                    returned_data.seeds_ipv6 = self.get_peers(data.seeds_ipv6(), TorrentPeersType::IPv6, self_peer_id, amount);
                    returned_data.peers_ipv6 = self.get_peers(data.peers_ipv6(), TorrentPeersType::IPv6, self_peer_id, amount);
                }
            }
            returned_data
        })
    }

    /// Copies up to `amount` peers out of a peer map, filtered by IP family and excluding
    /// `self_peer_id`. An `amount` of 0 means unlimited.
    #[inline]
    pub fn get_peers(&self, peers: &PeerMap, type_ip: TorrentPeersType, self_peer_id: Option<PeerId>, amount: usize) -> PeerMap
    {
        let should_include = |peer_id: &PeerId, peer_addr: &SocketAddr| -> bool {
            let ip_type_match = match type_ip {
                TorrentPeersType::All => peer_addr.is_ipv4() || peer_addr.is_ipv6(),
                TorrentPeersType::IPv4 => peer_addr.is_ipv4(),
                TorrentPeersType::IPv6 => peer_addr.is_ipv6(),
            };
            ip_type_match && self_peer_id.is_none_or(|id| id != *peer_id)
        };
        let mut result = PeerMap::default();
        result.reserve(amount.min(peers.len()));
        for (peer_id, torrent_peer) in peers {
            if amount != 0 && result.len() >= amount {
                break;
            }
            if should_include(peer_id, &torrent_peer.peer_addr) {
                result.insert(*peer_id, torrent_peer.clone());
            }
        }
        result
    }

    /// Inserts or refreshes a peer in the torrent's swarm, creating the torrent when needed.
    ///
    /// The peer is classified as seed or leecher (`left == 0` -> seed), IPv4/IPv6 or RTC, and any
    /// previous classification of the same peer id is removed first so statistics stay exact.
    /// Pending RTC answers survive re-announces. Set `completed` to also count a finished download.
    ///
    /// When torrents are persistent or a cache is on, the torrent's new counts are queued for the
    /// next flush before its lock is released, so the queue receives one torrent's updates in the
    /// order they happened and an older snapshot can never replace a newer one.
    ///
    /// Returns a bounded [`AnnounceEntry`] snapshot for building the response, or `None` when
    /// the announce named an untracked info-hash and `max_torrents` is already reached.
    ///
    /// `None` is distinct from an empty snapshot on purpose: the caller must not treat a refused
    /// announce as a tracked torrent with no peers, or it will queue persistence and user
    /// updates for an info-hash this tracker deliberately declined to hold.
    pub fn add_torrent_peer(&self, info_hash: InfoHash, peer_id: PeerId, torrent_peer: TorrentPeer, completed: bool) -> Option<AnnounceEntry>
    {
        // Decided before the lock and before `torrent_peer` moves into the map.
        let snapshot = if torrent_peer.is_rtctorrent() {
            SnapshotMaps::Counts
        } else {
            SnapshotMaps::Bt { ipv6: torrent_peer.peer_addr.is_ipv6(), seeds: torrent_peer.left != NumberOfBytes(0) }
        };
        let shard_lock = self.torrents_sharding.shard_for(info_hash);
        let shard = {
            let shard = shard_lock.read();
            if shard.contains_key(&info_hash) {
                shard
            } else {
                drop(shard);
                let mut shard = shard_lock.write();
                if let Entry::Vacant(v) = shard.entry(info_hash) {
                    // Claims the slot and bumps the torrent counter in one step; the insert
                    // cannot fail, so the claim is never released.
                    if !self.try_claim_torrent_slot() {
                        debug!("[PEERS] Refusing new torrent {info_hash}: max_torrents reached");
                        return None;
                    }
                    v.insert(RwLock::new(TorrentEntry::new()));
                }
                RwLockWriteGuard::downgrade(shard)
            }
        };
        let mut entry_lock = shard[&info_hash].write();
        let entry = &mut *entry_lock;
        // Another client reusing this peer id leaves the stored peer alone, and still gets
        // its peer list; see `TorrentPeer::is_same_client`. A stored peer that has missed two
        // announce intervals is no longer defended: a live client re-announces every interval,
        // so none can be taken over, while a client without a `key` that changed address gets
        // through on its second announce from there instead of waiting out the peer timeout.
        let stale_after = std::time::Duration::from_secs(self.config.tracker_config.request_interval.saturating_mul(2));
        if find_peer(entry, &peer_id).is_some_and(|stored| {
            !stored.is_same_client(torrent_peer.peer_addr.ip(), torrent_peer.key) && stored.updated.elapsed() <= stale_after
        }) {
            return Some(self.announce_snapshot(info_hash, entry, snapshot));
        }
        let old_rtc_pending_answers = entry.rtc_seeds().get(&peer_id)
            .or_else(|| entry.rtc_peers().get(&peer_id))
            .and_then(|p| p.rtc_data.as_ref())
            .map(|rtc| rtc.pending_answers.clone())
            .unwrap_or_default();
        // Every map is cleared regardless of the address this announce arrived on: a peer that
        // switches between IPv4 and IPv6 would otherwise stay in the map it left, counted twice
        // and served to clients at a stale address. The completion check below reads
        // `seeds_removed` to decide whether this peer was already seeding.
        let (seeds_removed, peers_removed) = entry.remove_peer(&peer_id);
        // Count a download only when this peer actually crosses into seeding. `completed`
        // comes from a client-supplied `event=completed`, so without the checks a single client
        // could drive the figure up without limit.
        if completed && torrent_peer.left == NumberOfBytes(0) && seeds_removed == 0 {
            self.update_stats(StatsEvent::Completed, 1);
            entry.completed = entry.completed.saturating_add(1);
        }
        let cap = self.peer_cap();
        let is_seed = torrent_peer.left == NumberOfBytes(0);
        let target = if torrent_peer.is_rtctorrent() {
            let extra = entry.extra_mut();
            if is_seed { &mut extra.rtc_seeds } else { &mut extra.rtc_peers }
        } else {
            match (is_seed, torrent_peer.peer_addr.is_ipv4()) {
                (true, true) => &mut entry.seeds,
                (true, false) => &mut entry.extra_mut().seeds_ipv6,
                (false, true) => &mut entry.peers,
                (false, false) => &mut entry.extra_mut().peers_ipv6,
            }
        };
        let mut new_peer = torrent_peer;
        if !old_rtc_pending_answers.is_empty()
            && let Some(ref mut rtc) = new_peer.rtc_data {
            rtc.pending_answers = old_rtc_pending_answers;
        }
        let evicted = enforce_peer_cap(target, peer_id, cap);
        target.insert(peer_id, new_peer);
        // Net changes only: a re-announce removes and re-adds the same peer, which nets to zero
        // and so leaves the counters every announce thread shares alone.
        let added = 1 - evicted;
        self.update_stats(StatsEvent::Seeds, if is_seed { added } else { 0 } - seeds_removed);
        self.update_stats(StatsEvent::Peers, if is_seed { 0 } else { added } - peers_removed);
        entry.updated = std::time::Instant::now();
        Some(self.announce_snapshot(info_hash, entry, snapshot))
    }

    /// `true` when torrent changes are queued for the database or the cache.
    #[inline]
    pub fn queues_torrent_updates(&self) -> bool
    {
        self.config.database_structure.torrents.persistent.unwrap_or(self.config.database.persistent)
            || self.config.cache.as_ref().is_some_and(|c| c.enabled)
    }

    /// Takes the announce snapshot of a locked torrent and queues its counts when updates are
    /// queued at all. Called with the torrent still locked; see `add_torrent_peer`.
    #[inline]
    fn announce_snapshot(&self, info_hash: InfoHash, entry: &TorrentEntry, maps: SnapshotMaps) -> AnnounceEntry
    {
        let snapshot = AnnounceEntry::from_entry(entry, maps);
        if self.queues_torrent_updates() {
            self.add_torrent_update(info_hash, snapshot.counts, UpdatesAction::Add);
        }
        snapshot
    }

    /// Removes a peer from a torrent. Returns `(existed, remaining)` where `existed` is true
    /// when the torrent entry was found, and `remaining` is a snapshot of the torrent after
    /// removal (or `None` when the torrent itself was removed because it became empty and is
    /// not persistent).
    ///
    /// `requester` is the IP and announce key of a client's `stopped`; the peer is then only removed
    /// when that client is the one stored (`TorrentPeer::is_same_client`). `None` removes it
    /// unconditionally, for the tracker's own cleanup.
    ///
    /// Queues the torrent's new counts, or its removal, like `add_torrent_peer`.
    pub fn remove_torrent_peer(&self, info_hash: InfoHash, peer_id: PeerId, persistent: bool, cleanup: bool, requester: Option<(IpAddr, Option<u32>)>) -> (bool, Option<AnnounceEntry>)
    {
        let shard_lock = self.torrents_sharding.shard_for(info_hash);
        {
            let shard = shard_lock.read();
            let Some(entry_lock) = shard.get(&info_hash) else {
                return (false, None);
            };
            let mut entry = entry_lock.write();
            if let Some((ip, key)) = requester
                && find_peer(&entry, &peer_id).is_some_and(|stored| !stored.is_same_client(ip, key)) {
                return (false, None);
            }
            let (seeds_removed, peers_removed) = entry.remove_peer(&peer_id);
            if seeds_removed + peers_removed == 0 {
                return (false, None);
            }
            if cleanup {
                info!("[PEERS] Removing from torrent {info_hash} peer {peer_id}");
            }
            // A `stopped` is not followed by a re-announce, so this cannot churn the maps.
            entry.shrink_extra();
            self.update_stats(StatsEvent::Seeds, -seeds_removed);
            self.update_stats(StatsEvent::Peers, -peers_removed);
            if persistent || !entry.is_empty() {
                return (true, Some(self.announce_snapshot(info_hash, &entry, SnapshotMaps::Both)));
            }
        }
        // The swarm emptied. Removing it takes the shard's write lock, so the torrent's lock was
        // let go first; an announce may have refilled it in between, which keeps it.
        let mut shard = shard_lock.write();
        let Entry::Occupied(mut o) = shard.entry(info_hash) else {
            // Removed meanwhile by the cleanup, which queued the removal itself.
            return (true, None);
        };
        if !o.get_mut().get_mut().is_empty() {
            return (true, Some(self.announce_snapshot(info_hash, o.get_mut().get_mut(), SnapshotMaps::Both)));
        }
        o.remove();
        self.update_stats(StatsEvent::Torrents, -1);
        if self.queues_torrent_updates() {
            // The swarm is gone: without this its last counts stayed in the cache until the TTL ran out.
            self.add_torrent_update(info_hash, TorrentCounts::default(), UpdatesAction::Remove);
        }
        (true, None)
    }
}

/// The stored entry for `peer_id`, in whichever of the six maps holds it.
fn find_peer<'a>(entry: &'a TorrentEntry, peer_id: &PeerId) -> Option<&'a TorrentPeer> {
    entry.maps().into_iter().find_map(|(map, ..)| map.get(peer_id))
}
