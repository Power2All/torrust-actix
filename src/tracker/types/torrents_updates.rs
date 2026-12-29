use crate::tracker::enums::updates_action::UpdatesAction;
use crate::tracker::structs::info_hash::InfoHash;
use crate::tracker::structs::torrent_counts::TorrentCounts;
use crate::tracker::types::ahash_map::AHashMap;
use crate::tracker::types::shards::{
    ShardKey,
    Shards
};
use std::collections::hash_map::Entry;
use std::collections::BTreeMap;
use std::hash::Hash;
use std::sync::Arc;

/// A pending update: its sequence number within its shard, the data to write and what to do
/// with it.
pub type PendingUpdate<V> = (u64, V, UpdatesAction);

/// One shard of an [`UpdateQueue`]: its pending updates and the last sequence number it gave out.
#[derive(Debug)]
pub struct QueueShard<K, V> {
    pending: AHashMap<K, PendingUpdate<V>>,
    seq: u64,
}

impl<K, V> Default for QueueShard<K, V> {
    fn default() -> Self {
        QueueShard { pending: AHashMap::default(), seq: 0 }
    }
}

/// Changes awaiting the next database/cache flush, at most one per key: a newer update replaces
/// the queued one, which bounds the queue by distinct keys touched rather than by announces
/// served between flushes.
///
/// Sharded like the stores it mirrors, so the announce path does not serialise on one lock.
/// Sequence numbers are counted per shard, under its lock: a key always lands in the same shard,
/// so they order its updates without a counter every core shares, and the insert that takes the
/// lock last is the newest.
#[derive(Debug)]
pub struct UpdateQueue<K, V> {
    shards: Shards<QueueShard<K, V>>,
}

impl<K, V> Default for UpdateQueue<K, V> {
    fn default() -> Self {
        UpdateQueue { shards: Shards::default() }
    }
}

impl<K: ShardKey + Copy + Eq + Hash + Ord, V: Clone> UpdateQueue<K, V> {
    /// Queues an update for `key`, replacing any pending one.
    ///
    /// Returns `true` when this created a new queue slot, so the caller can keep the queue's
    /// statistic equal to the number of pending entries.
    #[inline]
    pub fn insert(&self, key: K, data: V, action: UpdatesAction) -> bool {
        let mut shard = self.shards.of(&key).write();
        shard.seq += 1;
        let seq = shard.seq;
        shard.pending.insert(key, (seq, data, action)).is_none()
    }

    /// Removes and returns every pending update.
    pub fn drain(&self) -> BTreeMap<K, PendingUpdate<V>> {
        let mut drained = BTreeMap::new();
        for shard in self.shards.iter() {
            drained.extend(shard.write().pending.drain());
        }
        drained
    }

    /// Puts drained updates back after a failed flush, skipping any key that has since been
    /// given a newer update.
    ///
    /// Returns how many entries were restored.
    pub fn restore(&self, updates: BTreeMap<K, PendingUpdate<V>>) -> i64 {
        let mut restored = 0i64;
        for (key, update) in updates {
            if let Entry::Vacant(v) = self.shards.of(&key).write().pending.entry(key) {
                v.insert(update);
                restored += 1;
            }
        }
        restored
    }

    /// Returns a copy of the pending updates without removing them.
    pub fn snapshot(&self) -> BTreeMap<K, PendingUpdate<V>> {
        let mut out = BTreeMap::new();
        for shard in self.shards.iter() {
            out.extend(shard.read().pending.iter().map(|(k, v)| (*k, v.clone())));
        }
        out
    }

    /// Removes a flushed snapshot from the queue. An entry whose sequence number changed while
    /// the flush ran was replaced by a newer update, so it stays for the next flush.
    ///
    /// Returns how many entries were removed.
    pub fn retire(&self, flushed: &BTreeMap<K, PendingUpdate<V>>) -> i64 {
        let mut removed = 0i64;
        for (key, (seq, ..)) in flushed {
            let mut shard = self.shards.of(key).write();
            if let Entry::Occupied(o) = shard.pending.entry(*key)
                && o.get().0 == *seq {
                o.remove();
                removed += 1;
            }
        }
        removed
    }

    /// Drops every pending update.
    pub fn clear(&self) {
        for shard in self.shards.iter() {
            shard.write().pending.clear();
        }
    }
}

/// Queue of torrent stat changes awaiting the next database/cache flush.
pub type TorrentUpdateQueue = UpdateQueue<InfoHash, TorrentCounts>;

pub type TorrentsUpdates = Arc<TorrentUpdateQueue>;
