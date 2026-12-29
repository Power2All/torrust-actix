/// Which peer maps an [`AnnounceEntry`] snapshot needs to carry.
///
/// A snapshot is built under the shard write lock on every announce, so copying maps the caller
/// will not read is the most expensive thing the announce path does. The callers each want a
/// different part:
///
/// - `add_torrent_peer` serves a BitTorrent response, which lists peers of the client's address
///   family only, and no seeds to a client that is a seed itself. For an RtcTorrent announce
///   `handle_announce` rebuilds the snapshot via `get_rtctorrent_peers`, so only the counts of
///   this one are read.
/// - `get_rtctorrent_peers` reads only the RTC maps.
/// - `remove_torrent_peer` backs the `stopped` event, which has no RTC rebuild, so it needs all.
///
/// [`AnnounceEntry`]: crate::tracker::structs::announce_entry::AnnounceEntry
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SnapshotMaps {
    /// The BitTorrent peers a response to a client of one address family can use: its seeds
    /// unless `seeds` is false, then its leechers, `SNAPSHOT_PEER_CAP` in all. Everything else
    /// is left empty.
    Bt {
        /// The client's address family is IPv6.
        ipv6: bool,
        /// The client is leeching, so it is sent seeds.
        seeds: bool,
    },
    /// No peers at all, only the counts.
    Counts,
    /// The two RtcTorrent peer maps; BitTorrent maps left empty.
    Rtc,
    /// Every peer map.
    Both,
}
