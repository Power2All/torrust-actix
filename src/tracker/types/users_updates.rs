use crate::tracker::structs::user_entry_item::UserEntryItem;
use crate::tracker::structs::user_id::UserId;
use crate::tracker::types::torrents_updates::UpdateQueue;

/// Pending user writes, one per user: a newer update replaces the queued one, so the queue holds
/// at most one entry per active user instead of one per announce. The sequence number tells a
/// flush whether the entry was replaced while it was being saved.
pub type UsersUpdates = UpdateQueue<UserId, UserEntryItem>;
