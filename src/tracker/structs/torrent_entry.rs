use crate::tracker::structs::torrent_entry_extra::TorrentEntryExtra;
use crate::tracker::types::peer_map::PeerMap;
use serde::Serialize;
use std::time::Instant;

/// In-memory state for a single torrent.
///
/// Peers are split into six maps to allow O(1) lookup without filtering:
///
/// | Map | Contents |
/// |-----|----------|
/// | `seeds` / `seeds_ipv6` | IPv4/IPv6 seeders (left == 0) |
/// | `peers` / `peers_ipv6` | IPv4/IPv6 leechers |
/// | `rtc_seeds` / `rtc_peers` | WebRTC seeders and leechers |
///
/// The peer maps are excluded from serialisation (`skip_serializing`) to keep
/// API responses compact — only `completed` and `updated` are serialised.
#[derive(Serialize, Clone, Debug)]
pub struct TorrentEntry {
    /// IPv4 seeders (peers with `left == 0`).
    #[serde(skip_serializing)]
    pub seeds: PeerMap,
    /// IPv4 leechers (peers still downloading).
    #[serde(skip_serializing)]
    pub peers: PeerMap,
    /// The IPv6 and WebRTC maps, `None` until the first such peer; read them through
    /// [`seeds_ipv6`](Self::seeds_ipv6) and the like, which stand in an empty map for a missing one.
    #[serde(skip_serializing)]
    pub extra: Option<Box<TorrentEntryExtra>>,
    /// Total number of times this torrent has been fully downloaded.
    pub completed: u64,
    /// Monotonic timestamp of the last announce that modified this entry. Not exported: an
    /// `Instant` means nothing outside this process.
    #[serde(skip_serializing)]
    pub updated: Instant
}