use crate::common::structs::compressed_bytes::CompressedBytes;
use std::net::IpAddr;
use crate::tracker::enums::snapshot_maps::SnapshotMaps;
use crate::tracker::structs::announce_entry::AnnounceEntry;
use crate::tracker::structs::info_hash::InfoHash;
use crate::tracker::structs::peer_id::PeerId;
use crate::tracker::structs::rtc_data::RtcData;
use crate::tracker::structs::torrent_tracker::TorrentTracker;

impl TorrentTracker {
    /// Returns the announce snapshot an RtcTorrent requester should see.
    ///
    /// The requester itself is filtered out; leechers additionally never see other leechers
    /// (only seeders, whose SDP offers they need for signalling).
    pub fn get_rtctorrent_peers(&self, info_hash: InfoHash, requester_is_seed: bool, requester_peer_id: PeerId) -> AnnounceEntry {
        let snapshot = {
            let shard = self.torrents_sharding.shard_for(info_hash);
            let lock = shard.read();
            lock.get(&info_hash).map(|entry| AnnounceEntry::from_entry(&entry.read(), SnapshotMaps::Rtc))
        };
        if let Some(mut filtered_entry) = snapshot {
            if requester_is_seed {
                filtered_entry.rtc_seeds.retain(|&peer_id, _| peer_id != requester_peer_id);
                filtered_entry.rtc_peers.retain(|&peer_id, _| peer_id != requester_peer_id);
            } else {
                filtered_entry.rtc_seeds.retain(|&peer_id, _| peer_id != requester_peer_id);
                filtered_entry.rtc_peers.clear();
            }
            filtered_entry
        } else {
            AnnounceEntry::default()
        }
    }

    /// Runs `f` on the RTC state of `peer_id`, under the torrent's write lock. `None` when the
    /// torrent or the peer is not present, the peer has no RTC state, or `client` (an address
    /// and `key`) is given and is not the peer's.
    fn with_rtc_mut<R>(&self, info_hash: InfoHash, peer_id: PeerId, client: Option<(IpAddr, Option<u32>)>, f: impl FnOnce(&mut RtcData) -> R) -> Option<R> {
        let shard = self.torrents_sharding.shard_for(info_hash).read();
        let mut torrent_entry = shard.get(&info_hash)?.write();
        let extra = torrent_entry.extra.as_deref_mut()?;
        let peer = extra.rtc_seeds.get_mut(&peer_id)
            .or_else(|| extra.rtc_peers.get_mut(&peer_id))
            .filter(|peer| client.is_none_or(|(ip, key)| peer.is_same_client(ip, key)))?;
        peer.rtc_data.as_deref_mut().map(f)
    }

    /// Queues a leecher's SDP answer on the target seeder's pending-answers list.
    ///
    /// The answer is compressed in memory and delivered on the seeder's next announce poll.
    /// Returns `false` when the seeder is not present or has no RTC state.
    ///
    /// The queue is filled by *other* peers naming this one as the target and survives the
    /// target's re-announces, so it is capped at `max_rtc_pending_answers`, dropping the oldest
    /// entry to make room.
    pub fn store_rtc_answer(&self, info_hash: InfoHash, seeder_peer_id: PeerId, answerer_peer_id: PeerId, sdp_answer: &str) -> bool {
        let max_pending = self.config.tracker_config.max_rtc_pending_answers as usize;
        self.with_rtc_mut(info_hash, seeder_peer_id, None, |rtc| {
            if let Some(slot) = rtc.pending_answers.iter_mut().find(|(id, _)| *id == answerer_peer_id) {
                slot.1 = CompressedBytes::compress(sdp_answer);
                return;
            }
            while rtc.pending_answers.len() >= max_pending {
                rtc.pending_answers.remove(0);
            }
            rtc.pending_answers.push((answerer_peer_id, CompressedBytes::compress(sdp_answer)));
        }).is_some()
    }

    /// Drains and returns all pending SDP answers queued for the given peer, decompressed, when
    /// `ip` and `key` are that peer's client (see `TorrentPeer::is_same_client`): the answers
    /// carry the answerers' addresses, and every leecher knows the seeders' peer ids.
    ///
    /// Subsequent calls return an empty vector until new answers arrive.
    pub fn take_rtc_pending_answers(&self, info_hash: InfoHash, peer_id: PeerId, ip: IpAddr, key: Option<u32>) -> Vec<(PeerId, String)> {
        self.with_rtc_mut(info_hash, peer_id, Some((ip, key)), |rtc| {
            std::mem::take(&mut rtc.pending_answers)
                .into_iter()
                .map(|(id, cb)| (id, cb.decompress()))
                .collect()
        }).unwrap_or_default()
    }

    /// Replaces the peer's SDP offer, compressed in memory.
    ///
    /// Returns `false` when the peer is not present or has no RTC state.
    pub fn update_rtc_sdp_offer(&self, info_hash: InfoHash, peer_id: PeerId, sdp_offer: &str) -> bool {
        self.with_rtc_mut(info_hash, peer_id, None, |rtc| rtc.sdp_offer = Some(CompressedBytes::compress(sdp_offer))).is_some()
    }
}
