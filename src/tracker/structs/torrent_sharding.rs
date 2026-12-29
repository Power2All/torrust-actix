use crate::tracker::structs::info_hash::InfoHash;
use crate::tracker::structs::torrent_entry::TorrentEntry;
use crate::tracker::types::ahash_map::AHashMap;
use crossbeam_utils::CachePadded;
use parking_lot::RwLock;
use std::sync::Arc;

/// One shard of the torrent store. Each torrent has its own lock: an announce holds the shard's
/// lock only for reading, so announces to different torrents of one shard run side by side. The
/// shard's write lock is taken only to add or remove a torrent, and as it waits for every reader,
/// no torrent can be removed while anyone works on it. Locks are always taken shard first.
pub type TorrentShard = RwLock<AHashMap<InfoHash, RwLock<TorrentEntry>>>;

#[derive(Debug)]
pub struct TorrentSharding {
    /// Each shard padded to its own cache line(s): unpadded, neighbouring shards' locks shared
    /// a line, and threads on different shards still bounced it between cores.
    pub shards: [Arc<CachePadded<TorrentShard>>; 256],
}