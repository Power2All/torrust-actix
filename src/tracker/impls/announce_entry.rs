use crate::tracker::enums::snapshot_maps::SnapshotMaps;
use crate::tracker::structs::announce_entry::{
    AnnounceEntry,
    SNAPSHOT_PEER_CAP,
    SNAPSHOT_RTC_PEER_CAP
};
use crate::tracker::structs::peer_id::PeerId;
use crate::tracker::structs::response_peer::ResponsePeer;
use crate::tracker::structs::torrent_counts::TorrentCounts;
use crate::tracker::structs::torrent_entry::TorrentEntry;
use crate::tracker::structs::torrent_peer::TorrentPeer;
use crate::tracker::types::peer_map::PeerMap;

impl AnnounceEntry {
    /// Builds an announce snapshot from a live [`TorrentEntry`], copying only the maps `include`
    /// asks for.
    ///
    /// This runs inside the shard write lock on every announce, so it copies as little as it can:
    /// each map is capped (`SNAPSHOT_PEER_CAP` / `SNAPSHOT_RTC_PEER_CAP`), the BitTorrent maps keep only the fields a
    /// response reads, and the half the caller will not look at is skipped entirely. `counts`
    /// always carries the exact full-swarm totals.
    pub fn from_entry(entry: &TorrentEntry, include: SnapshotMaps) -> Self {
        let mut snapshot = AnnounceEntry { counts: TorrentCounts::from(entry), ..AnnounceEntry::default() };
        match include {
            SnapshotMaps::Bt { ipv6, seeds } => {
                let (seed_map, peer_map, seed_out, peer_out) = if ipv6 {
                    (entry.seeds_ipv6(), entry.peers_ipv6(), &mut snapshot.seeds_ipv6, &mut snapshot.peers_ipv6)
                } else {
                    (&entry.seeds, &entry.peers, &mut snapshot.seeds, &mut snapshot.peers)
                };
                // A response takes seeds first, so leechers only fill what the seeds left. The
                // client itself, which the response skips, is a leecher whenever seeds are sent,
                // so one spare slot still covers it.
                if seeds {
                    *seed_out = bounded_response_peers(seed_map, SNAPSHOT_PEER_CAP);
                }
                *peer_out = bounded_response_peers(peer_map, SNAPSHOT_PEER_CAP - seed_out.len());
            }
            SnapshotMaps::Counts => {}
            SnapshotMaps::Rtc => {
                snapshot.rtc_seeds = bounded_clone(entry.rtc_seeds());
                snapshot.rtc_peers = bounded_clone(entry.rtc_peers());
            }
            SnapshotMaps::Both => {
                snapshot.seeds = bounded_response_peers(&entry.seeds, SNAPSHOT_PEER_CAP);
                snapshot.seeds_ipv6 = bounded_response_peers(entry.seeds_ipv6(), SNAPSHOT_PEER_CAP);
                snapshot.peers = bounded_response_peers(&entry.peers, SNAPSHOT_PEER_CAP);
                snapshot.peers_ipv6 = bounded_response_peers(entry.peers_ipv6(), SNAPSHOT_PEER_CAP);
                snapshot.rtc_seeds = bounded_clone(entry.rtc_seeds());
                snapshot.rtc_peers = bounded_clone(entry.rtc_peers());
            }
        }
        snapshot
    }
}

/// Copies at most `cap` peers out of a BitTorrent peer map, keeping only the id and address a
/// response reads. One exact-size allocation and no hashing, unlike cloning the map.
#[inline]
fn bounded_response_peers(map: &PeerMap, cap: usize) -> Vec<ResponsePeer> {
    wrapped(map, cap)
        .map(|(peer_id, peer)| ResponsePeer { peer_id: *peer_id, peer_addr: peer.peer_addr })
        .collect()
}

/// Copies at most `SNAPSHOT_RTC_PEER_CAP` whole peers, for the RTC maps whose consumers need the
/// signalling state. `CompressedBytes` is `Arc`-backed, so the SDP payloads are refcount bumps.
#[inline]
fn bounded_clone(map: &PeerMap) -> PeerMap {
    if map.len() <= SNAPSHOT_RTC_PEER_CAP {
        return map.clone();
    }
    wrapped(map, SNAPSHOT_RTC_PEER_CAP)
        .map(|(peer_id, peer)| (*peer_id, peer.clone()))
        .collect()
}

/// Up to `cap` entries of `map`, starting at a uniformly random one and wrapping around past the
/// end. Always starting at the front handed every client of a big swarm the same `cap` peers (a
/// map's order only changes as it changes), overloading those and leaving the rest unadvertised.
/// `PeerMap`'s iterator is a slice iterator, so the skip is O(1), not a walk.
#[inline]
fn wrapped(map: &PeerMap, cap: usize) -> impl Iterator<Item = (&PeerId, &TorrentPeer)> {
    let start = if map.len() > cap { rand::RngExt::random_range(&mut rand::rng(), 0..map.len()) } else { 0 };
    map.iter().skip(start).chain(map.iter()).take(map.len().min(cap))
}
