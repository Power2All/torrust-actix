use crate::stats::enums::stats_event::StatsEvent;
use crate::stats::structs::stats_atomics::StatsAtomics;
use crate::tracker::enums::updates_action::UpdatesAction;
use crate::tracker::impls::torrent_tracker_torrents_updates::next_seq;
use crate::tracker::structs::info_hash::InfoHash;
use crate::tracker::structs::info_hash_list::InfoHashList;
use crate::tracker::structs::torrent_tracker::TorrentTracker;
use log::{
    error,
    info
};
use std::sync::Arc;

impl InfoHashList {
    /// Creates an empty list whose sizes are reported through `list_event` and `updates_event`.
    pub fn new(name: &'static str, stats: Arc<StatsAtomics>, list_event: StatsEvent, updates_event: StatsEvent) -> Self
    {
        InfoHashList { name, list: Default::default(), updates: Default::default(), stats, list_event, updates_event }
    }

    /// Awaits `loaded`, the database load that fills this list, and logs its outcome.
    ///
    /// With `fatal` set a failure exits the process instead of starting with an empty list: an
    /// empty whitelist in whitelist mode would reject every announce.
    pub async fn load(&self, loaded: impl Future<Output = Result<u64, sqlx::Error>>, fatal: bool)
    {
        match loaded.await {
            Ok(count) => info!("Loaded {count} {}s", self.name),
            Err(e) => {
                error!("Unable to load the {} from the database: {e}", self.name);
                if fatal {
                    std::process::exit(1);
                }
            }
        }
    }

    /// Adds an info-hash; returns `true` when it was newly inserted.
    #[inline]
    pub fn add(&self, info_hash: InfoHash) -> bool
    {
        if self.list.of(&info_hash).write().insert(info_hash) {
            self.stats.update_stats(self.list_event, 1);
            return true;
        }
        false
    }

    /// Returns all info-hashes on the list.
    pub fn get(&self) -> Vec<InfoHash>
    {
        self.list.iter().flat_map(|shard| shard.read().iter().copied().collect::<Vec<_>>()).collect()
    }

    /// Returns `true` when the info-hash is on the list (checked on every announce while the
    /// list's mode is on).
    #[inline]
    pub fn check(&self, info_hash: InfoHash) -> bool
    {
        self.list.of(&info_hash).read().contains(&info_hash)
    }

    /// Removes an info-hash; returns `true` when it existed.
    #[inline]
    pub fn remove(&self, info_hash: InfoHash) -> bool
    {
        if self.list.of(&info_hash).write().remove(&info_hash) {
            self.stats.update_stats(self.list_event, -1);
            true
        } else {
            false
        }
    }

    /// Removes every entry and resets the list counter.
    pub fn clear(&self)
    {
        let mut shards: Vec<_> = self.list.iter().map(|shard| shard.write()).collect();
        shards.iter_mut().for_each(|shard| shard.clear());
        self.stats.set_stats(self.list_event, 0);
    }

    /// Queues a change for the next database flush, replacing any change still queued for that
    /// info-hash; returns `true` when it had nothing queued yet.
    pub fn add_update(&self, info_hash: InfoHash, updates_action: UpdatesAction) -> bool
    {
        let mut lock = self.updates.write();
        if lock.insert(info_hash, (next_seq(), updates_action)).is_none() {
            self.stats.update_stats(self.updates_event, 1);
            true
        } else {
            false
        }
    }

    /// Drops all queued changes and resets the queue counter.
    pub fn clear_updates(&self)
    {
        let mut lock = self.updates.write();
        lock.clear();
        self.stats.set_stats(self.updates_event, 0);
    }

    /// Hands a snapshot of the update queue to `save`, the database write, and removes the flushed
    /// entries only after it succeeds.
    ///
    /// # Errors
    ///
    /// Returns the database error when the flush fails; the queued updates remain intact.
    pub async fn save_updates(&self, tracker: &TorrentTracker, save: impl AsyncFnOnce(Vec<(InfoHash, UpdatesAction)>) -> Result<u64, sqlx::Error>) -> Result<(), sqlx::Error>
    {
        let updates = self.updates.read().clone();
        if updates.is_empty() {
            return Ok(());
        }
        let mapping_len = updates.len();
        let tag = self.name.to_uppercase();
        match save(updates.iter().map(|(info_hash, (_, updates_action))| (*info_hash, *updates_action)).collect()).await {
            Ok(_) => {
                info!("[SYNC {tag} UPDATES] Synced {mapping_len} {}s", self.name);
                tracker.retire_flushed(&self.updates, &updates, |(seq, _)| *seq, self.updates_event);
                Ok(())
            }
            Err(e) => {
                error!("[SYNC {tag} UPDATES] Unable to sync {mapping_len} {}s: {e}", self.name);
                Err(e)
            }
        }
    }
}
