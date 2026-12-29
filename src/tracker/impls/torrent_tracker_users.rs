use crate::stats::enums::stats_event::StatsEvent;
use crate::tracker::structs::torrent_tracker::TorrentTracker;
use crate::tracker::structs::user_entry_item::UserEntryItem;
use crate::tracker::structs::user_id::UserId;
use crate::tracker::enums::updates_action::UpdatesAction;
use crate::tracker::types::ahash_map::AHashMap;
use log::info;
use parking_lot::RwLock;
use std::collections::hash_map::Entry;
use std::collections::BTreeMap;
use std::sync::Arc;

impl TorrentTracker {
    /// Borrows the shard holding `user_id`, picked by the id's first byte.
    #[inline]
    pub fn user_shard(&self, user_id: &UserId) -> &RwLock<AHashMap<UserId, UserEntryItem>>
    {
        self.users.of(user_id)
    }

    /// Loads all users from the configured database into memory at startup.
    pub async fn load_users(&self, tracker: Arc<TorrentTracker>)
    {
        if let Ok(users) = self.sqlx.load_users(tracker).await {
            info!("Loaded {users} users");
        }
    }

    /// Drops `key` from the key index if it still points at `user_id`.
    fn unindex_user_key(&self, key: UserId, user_id: UserId)
    {
        let mut index = self.users_key_index.of(&key).write();
        if index.get(&key) == Some(&user_id) {
            index.remove(&key);
        }
    }

    /// Inserts or replaces a user entry and keeps the key -> user-id index in sync.
    ///
    /// The index is only changed under the user's shard lock, one index shard at a time: the old
    /// and new key can sit in different index shards, and holding two at once could deadlock.
    ///
    /// Returns `true` when the user was newly inserted, `false` when an existing entry was replaced.
    pub fn add_user(&self, user_id: UserId, user_entry_item: UserEntryItem) -> bool
    {
        let key = user_entry_item.key;
        let mut lock = self.user_shard(&user_id).write();
        let new = match lock.entry(user_id) {
            Entry::Vacant(v) => {
                self.update_stats(StatsEvent::Users, 1);
                v.insert(user_entry_item);
                true
            }
            Entry::Occupied(mut o) => {
                let old_key = o.insert(user_entry_item).key;
                if old_key != key {
                    self.unindex_user_key(old_key, user_id);
                }
                false
            }
        };
        self.users_key_index.of(&key).write().insert(key, user_id);
        new
    }

    /// Returns a clone of the user entry for the given [`UserId`], if present.
    pub fn get_user(&self, id: UserId) -> Option<UserEntryItem>
    {
        self.user_shard(&id).read().get(&id).cloned()
    }

    /// Returns a clone of the complete user table.
    ///
    /// This copies every entry; intended for the API and persistence tasks, not per-request use.
    pub fn get_users(&self) -> BTreeMap<UserId, UserEntryItem>
    {
        let mut all = BTreeMap::new();
        for shard in self.users.iter() {
            all.extend(shard.read().iter().map(|(id, user)| (*id, user.clone())));
        }
        all
    }

    /// Removes a user (and its key-index entry), returning the removed entry if it existed.
    pub fn remove_user(&self, user_id: UserId) -> Option<UserEntryItem>
    {
        let mut lock = self.user_shard(&user_id).write();
        if let Some(data) = lock.remove(&user_id) {
            self.unindex_user_key(data.key, user_id);
            self.update_stats(StatsEvent::Users, -1);
            Some(data)
        } else {
            None
        }
    }

    /// Removes all users and resets the user counter statistic.
    ///
    /// Every shard is locked before anything is cleared, so a concurrent `add_user` lands either
    /// wholly before the clear or wholly after it, and the counter stays right.
    pub fn clear_users(&self)
    {
        let mut shards: Vec<_> = self.users.iter().map(|shard| shard.write()).collect();
        shards.iter_mut().for_each(|shard| shard.clear());
        self.users_key_index.iter().for_each(|shard| shard.write().clear());
        self.set_stats(StatsEvent::Users, 0);
    }

    /// Resolves a user announce key to its [`UserId`] via the O(1) key index.
    ///
    /// Returns `None` when no user owns the given key, or when the owning user is not active.
    /// The `active` flag is the tracker's only way to turn a user off, so a deactivated user
    /// must stop resolving here rather than merely being reported as inactive by the API.
    pub fn check_user_key(&self, key: UserId) -> Option<UserId>
    {
        let user_id = self.users_key_index.of(&key).read().get(&key).copied()?;
        self.user_shard(&user_id).read().get(&user_id).filter(|user| user.active != 0).map(|_| user_id)
    }

    /// Mutates a user entry in place under a single write lock, avoiding the
    /// `get_user` (clone) -> mutate -> `add_user` (clone) round-trip on the announce path.
    ///
    /// The closure must not modify `UserEntryItem::key`, as the key index is not updated here.
    /// With `queue_update`, a copy of the updated entry, without its `torrents_active`, is queued
    /// for the next flush (see `add_user_update`) before the lock is released: two announces of
    /// one user then queue their copies in the order they changed it, so an older copy can never
    /// replace a newer one. Does nothing when the user does not exist.
    pub fn update_user_on_announce<F>(&self, user_id: UserId, queue_update: bool, mutate: F)
    where
        F: FnOnce(&mut UserEntryItem)
    {
        let mut lock = self.user_shard(&user_id).write();
        let Some(user) = lock.get_mut(&user_id) else { return };
        mutate(user);
        if queue_update {
            self.add_user_update(user_id, UserEntryItem { torrents_active: BTreeMap::new(), user_uuid: user.user_uuid.clone(), ..*user }, UpdatesAction::Add);
        }
    }

    /// Drops `torrents_active` entries not announced within `timeout`: a client that vanished
    /// without sending `event=stopped` otherwise left them there for good. Runs after each peer
    /// cleanup pass rather than per announce, where it would cost the user's whole map every time.
    pub fn clean_user_active_torrents(&self, timeout: std::time::Duration)
    {
        let cutoff = crate::common::common::current_time().saturating_sub(timeout.as_secs());
        for shard in self.users.iter() {
            for user in shard.write().values_mut() {
                user.torrents_active.retain(|_, announced| *announced >= cutoff);
            }
        }
    }
}
