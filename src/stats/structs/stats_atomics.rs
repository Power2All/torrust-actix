use crossbeam_utils::CachePadded;
use std::sync::atomic::AtomicI64;

macro_rules! stats_atomics {
    ($($(#[$doc:meta])* $field:ident: $event:ident,)*) => {
        /// One set of atomic counters for all tracker metrics; see [`StatsAtomics`].
        ///
        /// # Counter groups
        ///
        /// | Prefix | Meaning |
        /// |--------|---------|
        /// | *(none)* | Global torrent / user / peer totals |
        /// | `tcp4_` / `tcp6_` | IPv4 / IPv6 HTTP tracker requests |
        /// | `udp4_` / `udp6_` | IPv4 / IPv6 UDP tracker requests |
        /// | `ws_` | WebSocket cluster communication |
        #[derive(Debug, Default)]
        pub struct StatsCounters {
            $($(#[$doc])* pub $field: AtomicI64,)*
        }
    };
}
stats_counters!(stats_atomics);

/// The tracker's statistics, shared by every request-handling thread.
///
/// A counter's value is `base` plus its delta in every stripe. Each thread adds its small deltas
/// (the per-request `+1`s) to its own stripe, on its own cache lines, so cores counting requests
/// do not fight over one line; `base` holds what must be exact or set outright (gauges, the
/// `torrents` cap counter, `set_stats` values, large deltas). Reading sums the stripes, which only
/// `/api/stats` and the periodic stats log do. `TorrentTracker::get_stats` copies the totals into
/// a [`Stats`].
///
/// [`Stats`]: crate::stats::structs::stats::Stats
#[derive(Debug)]
pub struct StatsAtomics {
    /// Unix timestamp (seconds) when the tracker process started.
    pub started: AtomicI64,
    /// Exact values and the large deltas.
    pub base: StatsCounters,
    /// Per-thread deltas.
    pub stripes: Box<[CachePadded<StatsCounters>]>,
}
