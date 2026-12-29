use crate::stats::enums::stats_event::StatsEvent;
use crate::stats::structs::stats_atomics::StatsAtomics;
use crate::tracker::enums::updates_action::UpdatesAction;
use crate::tracker::structs::info_hash::InfoHash;
use parking_lot::RwLock;
use crate::tracker::types::ahash_map::AHashSet;
use crate::tracker::types::shards::Shards;
use std::collections::HashMap;
use std::sync::Arc;

/// A set of info-hashes with its queue of pending database writes: the whitelist or the blacklist.
#[derive(Debug)]
pub struct InfoHashList {
    /// `"whitelist"` or `"blacklist"`, for log messages.
    pub name: &'static str,
    /// The info-hashes on the list, sharded by their first byte.
    /// Checked on every announce while the list's mode is on: aHash rather than std's SipHash,
    /// which buys nothing against info-hashes the operator chose.
    pub list: Shards<AHashSet<InfoHash>>,
    /// Pending additions/removals awaiting the next database flush, with their sequence number.
    pub updates: RwLock<HashMap<InfoHash, (u128, UpdatesAction)>>,
    /// The tracker's statistics, kept equal to the sizes of `list` and `updates`.
    pub stats: Arc<StatsAtomics>,
    /// Counter for the size of `list`.
    pub list_event: StatsEvent,
    /// Counter for the size of `updates`.
    pub updates_event: StatsEvent,
}
