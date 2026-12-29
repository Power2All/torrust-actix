/// A torrent's seed, peer and completed counters: what scrapes report, what a flush writes to
/// the database and the cache, and the exact swarm totals of an announce snapshot.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TorrentCounts {
    pub seeds_ipv4: u64,
    pub seeds_ipv6: u64,
    pub peers_ipv4: u64,
    pub peers_ipv6: u64,
    /// RtcTorrent seeders, counted separately because RtcTorrent responses report only the
    /// WebRTC side of the swarm.
    pub rtc_seeds: u64,
    /// RtcTorrent leechers.
    pub rtc_peers: u64,
    pub completed: u64,
}
