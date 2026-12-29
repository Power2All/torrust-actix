use crossbeam_utils::CachePadded;
use parking_lot::RwLock;

/// Number of shards, matching the torrent store: one per value of a key's first byte.
pub const SHARDS: usize = 256;

/// A key whose first byte picks its shard. Info-hashes and ids are hashes, so it spreads evenly.
pub trait ShardKey {
    fn shard_byte(&self) -> u8;
}

/// 256 independently locked `T`s, each on its own cache line, so threads working on different
/// shards neither wait on one lock nor bounce one cache line between cores.
#[derive(Debug)]
pub struct Shards<T>(Box<[CachePadded<RwLock<T>>; SHARDS]>);

impl<T: Default> Default for Shards<T> {
    fn default() -> Self {
        Shards(Box::new(std::array::from_fn(|_| CachePadded::new(RwLock::default()))))
    }
}

impl<T> Shards<T> {
    /// The shard holding `key`.
    #[inline]
    pub fn of(&self, key: &impl ShardKey) -> &RwLock<T> {
        &self.0[key.shard_byte() as usize]
    }

    /// Every shard, in order.
    pub fn iter(&self) -> impl Iterator<Item = &RwLock<T>> {
        self.0.iter().map(|shard| &**shard)
    }
}
