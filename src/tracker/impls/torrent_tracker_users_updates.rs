use crate::cache::structs::cache_connector::CacheConnector;
use crate::cache::structs::user_stat_counts::UserStatCounts;
use crate::stats::enums::stats_event::StatsEvent;
use crate::tracker::enums::updates_action::UpdatesAction;
use crate::tracker::structs::torrent_tracker::TorrentTracker;
use crate::tracker::structs::user_entry_item::UserEntryItem;
use crate::tracker::structs::user_id::UserId;
use crate::tracker::types::torrents_updates::PendingUpdate;
use log::{
    debug,
    error,
    info,
    warn
};
use std::collections::BTreeMap;
use std::sync::Arc;

impl TorrentTracker {
    /// Queues a user change for the next database/cache flush, replacing any change still queued for
    /// that user.
    ///
    /// The queued copy has no `torrents_active`: neither the database nor the cache stores the map,
    /// and the cache's torrent count is read from the live user at flush time. An announce queues
    /// a user on every call, so copying a heavy seeder's map each time cost O(torrents) per announce.
    ///
    /// Returns `true` when the user had nothing queued yet.
    pub fn add_user_update(&self, user_id: UserId, mut user_entry_item: UserEntryItem, updates_action: UpdatesAction) -> bool
    {
        user_entry_item.torrents_active = BTreeMap::new();
        let new = self.users_updates.insert(user_id, user_entry_item, updates_action);
        if new {
            self.update_stats(StatsEvent::UsersUpdates, 1);
        }
        new
    }

    /// Returns a clone of the pending user-update queue.
    pub fn get_user_updates(&self) -> BTreeMap<UserId, PendingUpdate<UserEntryItem>>
    {
        self.users_updates.snapshot()
    }

    /// Drops all queued user updates and resets the queue statistic.
    pub fn clear_user_updates(&self)
    {
        self.users_updates.clear();
        self.set_stats(StatsEvent::UsersUpdates, 0);
    }

    /// Flushes a snapshot of the user-update queue to the database (when the users table is
    /// persistent) and to the cache, removing the flushed entries only after the database write
    /// succeeds.
    ///
    /// # Errors
    ///
    /// Returns `Err(())` when the database flush fails; the queued updates remain intact.
    pub async fn save_user_updates(&self, torrent_tracker: Arc<TorrentTracker>) -> Result<(), sqlx::Error>
    {
        let updates = self.users_updates.snapshot();
        if updates.is_empty() {
            return Ok(());
        }
        let mapping_len = updates.len();
        let users_to_save: BTreeMap<UserId, (UserEntryItem, UpdatesAction)> = updates
            .iter()
            .map(|(user_id, (_, user_entry_item, updates_action))| (*user_id, (user_entry_item.clone(), *updates_action)))
            .collect();
        // Cached first, from the same snapshot: `save_users` takes it by value. As with torrents
        // the cache does not wait on the database, and the totals are absolute, so a batch the
        // database rejects is simply written to the cache again on the next flush.
        if let Some(ref cache) = self.cache {
            self.cache_user_updates(cache, &users_to_save).await;
        }
        let is_persistent = torrent_tracker.config.database_structure.users.persistent.unwrap_or(torrent_tracker.config.database.persistent);
        let db_result = if is_persistent {
            self.sqlx.save_users(torrent_tracker, users_to_save).await
        } else {
            Ok(())
        };
        match db_result {
            Ok(()) => {
                if is_persistent {
                    info!("[SYNC USER UPDATES] Synced {mapping_len} users");
                }
                let removed = self.users_updates.retire(&updates);
                self.update_stats(StatsEvent::UsersUpdates, -removed);
                Ok(())
            }
            Err(e) => {
                error!("[SYNC USER UPDATES] Unable to sync {mapping_len} users: {e}");
                Err(e)
            }
        }
    }

    /// Writes the users' totals to the cache (`<prefix>u:<id>`) and deletes the removed ones.
    /// A failure is only logged, as for torrents: the cache is a copy and the next flush rewrites it.
    async fn cache_user_updates(&self, cache: &CacheConnector, users: &BTreeMap<UserId, (UserEntryItem, UpdatesAction)>)
    {
        let mut writes: Vec<(String, UserStatCounts)> = Vec::new();
        let mut removals: Vec<String> = Vec::new();
        {
            // Queued copies carry no `torrents_active` (see `add_user_update`): the count is the
            // live user's, which is also the more current one.
            for (user_id, (user, action)) in users {
                let Some(id) = user.cache_id() else {
                    warn!("[Cache] Skipping user update with no id or uuid set");
                    continue;
                };
                if *action == UpdatesAction::Remove {
                    removals.push(id);
                } else {
                    let mut counts = UserStatCounts::from(user);
                    if let Some(current) = self.user_shard(user_id).read().get(user_id) {
                        counts.torrents_active = current.torrents_active.len() as u64;
                    }
                    writes.push((id, counts));
                }
            }
        }
        match cache.set_users_batch(&writes).await {
            Ok(()) => debug!("[Cache] Updated {} users", writes.len()),
            Err(e) => warn!("[Cache] Failed to update {} users: {e}", writes.len()),
        }
        if let Err(e) = cache.delete_users(&removals).await {
            warn!("[Cache] Failed to delete {} users: {e}", removals.len());
        }
    }
}
