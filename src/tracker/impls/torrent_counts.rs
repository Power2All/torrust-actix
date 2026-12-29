use crate::tracker::structs::torrent_counts::TorrentCounts;
use crate::tracker::structs::torrent_entry::TorrentEntry;

impl From<&TorrentEntry> for TorrentCounts {
    /// Captures the exact seed/peer/completed counters of a live [`TorrentEntry`].
    fn from(entry: &TorrentEntry) -> Self {
        Self {
            seeds_ipv4: entry.seeds.len() as u64,
            seeds_ipv6: entry.seeds_ipv6().len() as u64,
            peers_ipv4: entry.peers.len() as u64,
            peers_ipv6: entry.peers_ipv6().len() as u64,
            rtc_seeds: entry.rtc_seeds().len() as u64,
            rtc_peers: entry.rtc_peers().len() as u64,
            completed: entry.completed,
        }
    }
}

impl TorrentCounts {
    /// Returns the total BitTorrent seeds across IPv4 and IPv6 (RtcTorrent seeds excluded).
    #[inline]
    pub fn total_seeds(&self) -> u64 {
        self.seeds_ipv4 + self.seeds_ipv6
    }

    /// Returns the total BitTorrent leechers across IPv4 and IPv6 (RtcTorrent leechers excluded).
    #[inline]
    pub fn total_peers(&self) -> u64 {
        self.peers_ipv4 + self.peers_ipv6
    }
}
