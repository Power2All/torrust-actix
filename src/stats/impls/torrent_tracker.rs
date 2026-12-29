use crate::stats::enums::stats_event::StatsEvent;
use crate::stats::structs::stats::Stats;
use crate::tracker::structs::torrent_tracker::TorrentTracker;
use std::sync::atomic::Ordering;

macro_rules! get_stats {
    ($($(#[$doc:meta])* $field:ident: $event:ident,)*) => {
        impl TorrentTracker {
            /// Returns a point-in-time copy of all statistics counters.
            pub fn get_stats(&self) -> Stats
            {
                let modes = &self.config.tracker_config;
                Stats {
                    started: self.stats.started.load(Ordering::Relaxed),
                    whitelist_enabled: modes.whitelist_enabled,
                    blacklist_enabled: modes.blacklist_enabled,
                    keys_enabled: modes.keys_enabled,
                    $($field: self.stats.get(StatsEvent::$event),)*
                }
            }
        }
    };
}
stats_counters!(get_stats);

impl TorrentTracker {
    /// Adjusts the IPv4 or the IPv6 variant of a counter, by the family of `ip`.
    #[inline]
    pub fn update_stats_by_family(&self, ip: std::net::IpAddr, ipv4: StatsEvent, ipv6: StatsEvent, value: i64)
    {
        self.update_stats(if ip.is_ipv4() { ipv4 } else { ipv6 }, value);
    }

    /// Adjusts a statistics counter by `value`; see [`StatsAtomics::update_stats`](crate::stats::structs::stats_atomics::StatsAtomics).
    #[inline]
    pub fn update_stats(&self, event: StatsEvent, value: i64)
    {
        self.stats.update_stats(event, value);
    }

    /// Overwrites a statistics counter with an absolute value.
    pub fn set_stats(&self, event: StatsEvent, value: i64)
    {
        self.stats.set_stats(event, value);
    }
}
