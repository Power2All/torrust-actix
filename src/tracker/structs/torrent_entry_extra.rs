use crate::tracker::types::peer_map::PeerMap;

/// The peer maps most torrents never use: IPv6 and RtcTorrent peers.
///
/// A [`TorrentEntry`](crate::tracker::structs::torrent_entry::TorrentEntry) holds them behind an
/// `Option<Box<_>>` created by the first such peer, so a torrent without any costs 8 bytes for
/// them instead of four empty maps of 56 bytes each. With persistent torrents every one in the
/// database is held in memory, peers or not, which made those maps most of the per-torrent cost.
#[derive(Clone, Debug, Default)]
pub struct TorrentEntryExtra {
    /// IPv6 seeders.
    pub seeds_ipv6: PeerMap,
    /// IPv6 leechers.
    pub peers_ipv6: PeerMap,
    /// WebRTC seeders.
    pub rtc_seeds: PeerMap,
    /// WebRTC leechers.
    pub rtc_peers: PeerMap,
}
