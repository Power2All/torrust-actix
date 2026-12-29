use crate::tracker::structs::peer_id::PeerId;
use crate::tracker::structs::torrent_entry::TorrentEntry;
use crate::tracker::structs::torrent_entry_extra::TorrentEntryExtra;
use crate::tracker::types::peer_map::PeerMap;
use std::hash::BuildHasherDefault;

/// What a missing [`TorrentEntryExtra`] map reads as.
static EMPTY_PEER_MAP: PeerMap = PeerMap::with_hasher(BuildHasherDefault::new());

impl TorrentEntry {
    /// Creates an empty torrent entry with the update timestamp set to now.
    pub fn new() -> Self {
        TorrentEntry {
            seeds: PeerMap::default(),
            peers: PeerMap::default(),
            extra: None,
            completed: 0,
            updated: std::time::Instant::now(),
        }
    }

    /// IPv6 seeders.
    pub fn seeds_ipv6(&self) -> &PeerMap {
        self.extra.as_ref().map_or(&EMPTY_PEER_MAP, |extra| &extra.seeds_ipv6)
    }

    /// IPv6 leechers.
    pub fn peers_ipv6(&self) -> &PeerMap {
        self.extra.as_ref().map_or(&EMPTY_PEER_MAP, |extra| &extra.peers_ipv6)
    }

    /// WebRTC seeders.
    pub fn rtc_seeds(&self) -> &PeerMap {
        self.extra.as_ref().map_or(&EMPTY_PEER_MAP, |extra| &extra.rtc_seeds)
    }

    /// WebRTC leechers.
    pub fn rtc_peers(&self) -> &PeerMap {
        self.extra.as_ref().map_or(&EMPTY_PEER_MAP, |extra| &extra.rtc_peers)
    }

    /// The IPv6 and WebRTC maps, created if this torrent has none yet. Only for inserting: a
    /// read or a removal goes through the accessors or [`Self::maps_mut`], which allocate nothing.
    pub fn extra_mut(&mut self) -> &mut TorrentEntryExtra {
        self.extra.get_or_insert_with(Box::default)
    }

    /// Drops the IPv6 and WebRTC maps once they are all empty. Called by the cleanup pass rather
    /// than on every removal, which would free and reallocate them on each re-announce of a
    /// torrent's only IPv6 peer.
    pub fn shrink_extra(&mut self) {
        if self.extra.as_ref().is_some_and(|extra| {
            extra.seeds_ipv6.is_empty() && extra.peers_ipv6.is_empty() && extra.rtc_seeds.is_empty() && extra.rtc_peers.is_empty()
        }) {
            self.extra = None;
        }
    }

    /// The six peer maps, each with whether it holds seeds and whether it holds RtcTorrent peers.
    pub fn maps(&self) -> [(&PeerMap, bool, bool); 6] {
        [
            (&self.seeds, true, false),
            (self.seeds_ipv6(), true, false),
            (&self.peers, false, false),
            (self.peers_ipv6(), false, false),
            (self.rtc_seeds(), true, true),
            (self.rtc_peers(), false, true),
        ]
    }

    /// [`Self::maps`], mutably, in the same order; `None` for a map that does not exist (see
    /// [`TorrentEntryExtra`]), so removing from one never creates it.
    pub fn maps_mut(&mut self) -> [Option<(&mut PeerMap, bool, bool)>; 6] {
        let (seeds_ipv6, peers_ipv6, rtc_seeds, rtc_peers) = match self.extra.as_deref_mut() {
            Some(extra) => (
                Some((&mut extra.seeds_ipv6, true, false)),
                Some((&mut extra.peers_ipv6, false, false)),
                Some((&mut extra.rtc_seeds, true, true)),
                Some((&mut extra.rtc_peers, false, true)),
            ),
            None => (None, None, None, None),
        };
        [
            Some((&mut self.seeds, true, false)),
            seeds_ipv6,
            Some((&mut self.peers, false, false)),
            peers_ipv6,
            rtc_seeds,
            rtc_peers,
        ]
    }

    /// Removes `peer_id` from every map; returns how many seeds and how many leechers that removed.
    pub fn remove_peer(&mut self, peer_id: &PeerId) -> (i64, i64) {
        let (mut seeds, mut peers) = (0, 0);
        for (map, is_seed, _) in self.maps_mut().into_iter().flatten() {
            if map.swap_remove(peer_id).is_some() {
                if is_seed { seeds += 1 } else { peers += 1 }
            }
        }
        (seeds, peers)
    }

    /// Returns `true` when no map holds a peer.
    pub fn is_empty(&self) -> bool {
        self.maps().iter().all(|(map, ..)| map.is_empty())
    }
}

impl Default for TorrentEntry {
    fn default() -> Self {
        Self::new()
    }
}
