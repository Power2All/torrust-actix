use crate::common::structs::number_of_bytes::NumberOfBytes;
use crate::tracker::structs::peer_timestamp::PeerTimestamp;
use crate::tracker::structs::rtc_data::RtcData;
use std::net::SocketAddr;

/// A single peer participating in a torrent swarm.
///
/// Peers are stored in [`TorrentEntry`] keyed by their [`PeerId`], which is therefore not repeated
/// here: a field kept per peer costs its size once per peer in the swarm. For regular
/// UDP/HTTP peers `rtc_data` is `None`, which keeps the struct small via the
/// null-pointer niche optimisation on `Box`.  RtcTorrent (WebRTC) peers carry
/// an additional heap-allocated [`RtcData`] block containing their SDP
/// signalling state.
///
/// [`TorrentEntry`]: crate::tracker::structs::torrent_entry::TorrentEntry
/// [`PeerId`]: crate::tracker::structs::peer_id::PeerId
/// [`RtcData`]: crate::tracker::structs::rtc_data::RtcData
#[derive(PartialEq, Eq, Debug, Clone)]
pub struct TorrentPeer {
    /// IP address and port the peer is reachable at.
    pub peer_addr: SocketAddr,
    /// When this peer last announced.
    pub updated: PeerTimestamp,
    /// Total bytes uploaded by the peer for this torrent.
    pub uploaded: NumberOfBytes,
    /// Total bytes downloaded by the peer for this torrent.
    pub downloaded: NumberOfBytes,
    /// Bytes remaining until the download is complete (`0` for seeders).
    pub left: NumberOfBytes,
    /// The announce `key`, which a client never shares with other peers: it lets a client whose IP
    /// changed prove it is the same client. `None` when the client sent none.
    pub key: Option<u32>,
    /// WebRTC signalling state.  `None` for regular UDP/HTTP peers.
    pub rtc_data: Option<Box<RtcData>>,
}