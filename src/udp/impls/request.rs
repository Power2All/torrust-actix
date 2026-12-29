use crate::common::structs::number_of_bytes::NumberOfBytes;
use crate::tracker::enums::announce_event::AnnounceEvent;
use crate::tracker::structs::info_hash::InfoHash;
use crate::tracker::structs::peer_id::PeerId;
use crate::udp::enums::request::Request;
use crate::udp::structs::announce_request::AnnounceRequest;
use crate::udp::structs::connect_request::ConnectRequest;
use crate::udp::structs::connection_id::ConnectionId;
use crate::udp::structs::number_of_peers::NumberOfPeers;
use crate::udp::structs::peer_key::PeerKey;
use crate::udp::structs::port::Port;
use crate::udp::structs::scrape_request::ScrapeRequest;
use crate::udp::structs::transaction_id::TransactionId;
use crate::udp::udp::{
    read_be,
    PROTOCOL_IDENTIFIER
};
use std::io::{
    Cursor,
    Read
};
use std::net::Ipv4Addr;

impl Request {

    /// Parses a BEP 15 datagram into a connect, announce or scrape request.
    ///
    /// Scrape requests are capped at `max_scrape_torrents` info-hashes. `None` for anything else:
    /// a datagram that is no valid request is not answered (see `UdpServer::handle_packet`).
    pub fn from_bytes(bytes: &[u8], max_scrape_torrents: u8) -> Option<Self> {
        if bytes.len() < 16 {
            return None;
        }
        // Infallible after the length check.
        let connection_id = i64::from_be_bytes(bytes[0..8].try_into().expect("8 bytes"));
        let action = i32::from_be_bytes(bytes[8..12].try_into().expect("4 bytes"));
        let transaction_id = i32::from_be_bytes(bytes[12..16].try_into().expect("4 bytes"));
        if action == 0 {
            if connection_id == PROTOCOL_IDENTIFIER {
                return Some(Request::Connect(ConnectRequest {
                    transaction_id: TransactionId(transaction_id),
                }));
            }
            return None;
        }
        let mut cursor = Cursor::new(bytes);
        cursor.set_position(16);
        match action {
            1 => {
                let mut info_hash = [0; 20];
                let mut peer_id = [0; 20];
                let mut ip = [0; 4];
                cursor.read_exact(&mut info_hash).ok()?;
                cursor.read_exact(&mut peer_id).ok()?;
                let bytes_downloaded = i64::from_be_bytes(read_be(&mut cursor).ok()?);
                let bytes_left = i64::from_be_bytes(read_be(&mut cursor).ok()?);
                let bytes_uploaded = i64::from_be_bytes(read_be(&mut cursor).ok()?);
                let event = i32::from_be_bytes(read_be(&mut cursor).ok()?);
                cursor.read_exact(&mut ip).ok()?;
                let key = u32::from_be_bytes(read_be(&mut cursor).ok()?);
                let peers_wanted = i32::from_be_bytes(read_be(&mut cursor).ok()?);
                let port = u16::from_be_bytes(read_be(&mut cursor).ok()?);
                let opt_ip = if ip == [0; 4] {
                    None
                } else {
                    Some(Ipv4Addr::from(ip))
                };
                // BEP 41: only a URLData option (type 2) in first place is read; its path must
                // fit the datagram and be UTF-8, else it is empty.
                let path = match &bytes[cursor.position() as usize..] {
                    [2, size, rest @ ..] => rest.get(..usize::from(*size))
                        .and_then(|path| std::str::from_utf8(path).ok())
                        .unwrap_or_default()
                        .to_string(),
                    _ => String::new(),
                };
                Some(Request::Announce(AnnounceRequest {
                    connection_id: ConnectionId(connection_id),
                    transaction_id: TransactionId(transaction_id),
                    info_hash: InfoHash(info_hash),
                    peer_id: PeerId(peer_id),
                    bytes_downloaded: NumberOfBytes(bytes_downloaded),
                    bytes_uploaded: NumberOfBytes(bytes_uploaded),
                    bytes_left: NumberOfBytes(bytes_left),
                    event: AnnounceEvent::from_i32(event),
                    ip_address: opt_ip,
                    key: PeerKey(key),
                    peers_wanted: NumberOfPeers(peers_wanted),
                    port: Port(port),
                    path,
                }))
            }
            2 => {
                let position = cursor.position() as usize;
                let remaining_bytes = &bytes[position..];
                let max_hashes = max_scrape_torrents as usize;
                let available_hashes = remaining_bytes.len() / 20;
                let actual_hashes = available_hashes.min(max_hashes);
                if actual_hashes == 0 {
                    // Full scrapes are not allowed.
                    return None;
                }
                // Whole 20-byte chunks only, so there is no short hash left to reject.
                let info_hashes: Vec<InfoHash> = remaining_bytes.as_chunks::<20>().0.iter()
                    .take(actual_hashes)
                    .map(|hash| InfoHash(*hash))
                    .collect();
                Some(Request::Scrape(ScrapeRequest {
                    connection_id: ConnectionId(connection_id),
                    transaction_id: TransactionId(transaction_id),
                    info_hashes,
                }))
            }
            _ => None,
        }
    }
}