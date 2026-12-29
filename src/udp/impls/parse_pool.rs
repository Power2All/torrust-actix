use crate::config::enums::cluster_mode::ClusterMode;
use crate::stats::enums::stats_event::StatsEvent;
use crate::stats::structs::stats_atomics::StatsAtomics;
use crate::tracker::structs::torrent_tracker::TorrentTracker;
use crate::udp::enums::response::Response;
use crate::udp::enums::simple_proxy_protocol::SppParseResult;
use crate::udp::enums::udp_reply::UdpReply;
use crate::udp::structs::parse_pool::ParsePool;
use crate::udp::structs::udp_packet::UdpPacket;
use crate::udp::structs::udp_server::UdpServer;
use crate::udp::udp::{
    has_spp_magic,
    parse_spp_header
};
use crate::websocket::enums::protocol_type::ProtocolType;
use crate::websocket::enums::request_type::RequestType;
use crate::websocket::websocket::forward_request;
use crossbeam_queue::ArrayQueue;
use log::{
    debug,
    info,
    warn
};
use std::net::SocketAddr;
use std::sync::Arc;

const BATCH_SIZE: usize = 64;

/// Replies waiting to be sent, one batch per receive socket: a worker's packets can come from
/// any of the server's sockets, and one `sendmmsg` goes through one socket.
#[cfg(target_os = "linux")]
type PendingSends = Vec<(Arc<tokio::net::UdpSocket>, crate::udp::impls::batch_send::SendBatch)>;
/// Elsewhere every reply is sent as it is made.
#[cfg(not(target_os = "linux"))]
type PendingSends = ();

impl ParsePool {
    /// Creates the bounded packet queue shared between receive backends and parse workers.
    pub fn new(capacity: usize, stats: Arc<StatsAtomics>) -> ParsePool {
        ParsePool {
            payload: Arc::new(ArrayQueue::new(capacity)),
            notify: Arc::new(tokio::sync::Notify::new()),
            stats,
        }
    }

    /// Queues a received packet for the workers. A full queue drops it and counts the drop
    /// (`udp_queue_dropped`), so a queue too small for the traffic shows in the statistics.
    #[inline]
    pub fn push(&self, packet: UdpPacket) {
        if self.payload.push(packet).is_err() {
            self.stats.update_stats(StatsEvent::UdpQueueDropped, 1);
        }
    }

    /// Spawns `threads` async workers on the current runtime that drain the packet queue, run the
    /// UDP request pipeline and send replies, until the shutdown watch channel fires.
    pub async fn start_thread(&self, threads: usize, tracker: Arc<TorrentTracker>, shutdown_handler: tokio::sync::watch::Receiver<bool>, use_payload_ip: bool, simple_proxy_protocol: bool, proxy_addrs: Arc<Vec<std::net::IpAddr>>) {
        let is_slave_mode = tracker.config.tracker_config.cluster == ClusterMode::slave;
        for i in 0..threads {
            let payload = self.payload.clone();
            let notify = self.notify.clone();
            let tracker_cloned = tracker.clone();
            let mut shutdown_handler = shutdown_handler.clone();
            let proxy_addrs = proxy_addrs.clone();
            tokio::spawn(async move {
                info!("[UDP] Start Parse Pool thread {i}...");
                let mut batch: Vec<UdpPacket> = Vec::with_capacity(BATCH_SIZE);
                #[allow(clippy::let_unit_value)]
                let mut sends: PendingSends = Default::default();
                loop {
                    loop {
                        while batch.len() < BATCH_SIZE {
                            if let Some(packet) = payload.pop() {
                                batch.push(packet);
                            } else {
                                break;
                            }
                        }
                        if batch.is_empty() {
                            break;
                        }
                        // A receiver wakes one worker per batch it queues; one that finds more
                        // than a batch waiting passes the wakeup on, so a burst spreads across
                        // the workers instead of being drained by a single one.
                        if batch.len() == BATCH_SIZE && !payload.is_empty() {
                            notify.notify_one();
                        }
                        for packet in batch.drain(..) {
                            if is_slave_mode {
                                Self::handle_slave_forward(
                                    &tracker_cloned,
                                    packet,
                                    simple_proxy_protocol,
                                    &proxy_addrs,
                                ).await;
                            } else if let Some(response) = UdpServer::answer(
                                &tracker_cloned,
                                packet.remote_addr,
                                &packet.data,
                                use_payload_ip,
                                simple_proxy_protocol,
                                &proxy_addrs
                            ).await {
                                Self::queue_reply(&tracker_cloned, &mut sends, packet.reply, packet.remote_addr, response).await;
                            }
                        }
                        Self::flush_replies(&mut sends).await;
                        if shutdown_handler.has_changed().unwrap_or(true) {
                            info!("[UDP] Shutting down the Parse Pool thread {i}...");
                            return;
                        }
                    }
                    tokio::select! {
                        biased;
                        _ = shutdown_handler.changed() => {
                            info!("[UDP] Shutting down the Parse Pool thread {i}...");
                            return;
                        }
                        () = notify.notified() => {}
                    }
                }
            });
        }
    }

    /// Encodes a reply into the batch of its socket, sending that batch first when it is full.
    #[cfg(target_os = "linux")]
    async fn queue_reply(tracker: &TorrentTracker, sends: &mut PendingSends, reply: UdpReply, remote_addr: SocketAddr, response: Response) {
        let socket = match reply {
            UdpReply::Socket(socket) => socket,
            #[allow(unreachable_patterns)]
            other => return UdpServer::send_response(tracker, other, remote_addr, response).await,
        };
        let index = match sends.iter().position(|(s, _)| Arc::ptr_eq(s, &socket)) {
            Some(index) => index,
            None => {
                sends.push((socket, crate::udp::impls::batch_send::SendBatch::new()));
                sends.len() - 1
            }
        };
        let (socket, batch) = &mut sends[index];
        UdpServer::batch_reply(tracker, socket, batch, remote_addr, response).await;
    }

    #[cfg(not(target_os = "linux"))]
    async fn queue_reply(tracker: &TorrentTracker, _sends: &mut PendingSends, reply: UdpReply, remote_addr: SocketAddr, response: Response) {
        UdpServer::send_response(tracker, reply, remote_addr, response).await;
    }

    /// Sends every queued reply.
    #[cfg(target_os = "linux")]
    async fn flush_replies(sends: &mut PendingSends) {
        for (socket, batch) in sends.iter_mut() {
            UdpServer::send_batch(socket, batch).await;
        }
    }

    #[cfg(not(target_os = "linux"))]
    async fn flush_replies(_sends: &mut PendingSends) {}

    /// Resolves the effective client address for a datagram carrying a Simple Proxy Protocol
    /// header.
    ///
    /// `proxy_addrs` lists the sources permitted to speak SPP; the header is unauthenticated, so
    /// honouring it from an arbitrary sender lets anyone choose their recorded address. An empty
    /// list trusts any sender, which configuration validation warns about at startup.
    pub(crate) fn extract_spp_info<'a>(remote_addr: SocketAddr, data: &'a [u8], proxy_addrs: &[std::net::IpAddr]) -> (SocketAddr, &'a [u8]) {
        if !proxy_addrs.is_empty() && !proxy_addrs.contains(&remote_addr.ip()) {
            if has_spp_magic(data) {
                debug!(
                    "[UDP SPP] Ignoring proxy header from untrusted source {remote_addr}"
                );
            }
            return (remote_addr, data);
        }
        match parse_spp_header(data) {
            SppParseResult::Found { header, payload_offset } => {
                debug!(
                    "[UDP SPP] Extracted real client address: {} (proxy: {})",
                    header.client_socket_addr(),
                    header.proxy_socket_addr()
                );
                (header.client_socket_addr(), &data[payload_offset..])
            }
            SppParseResult::NotPresent => {
                (remote_addr, data)
            }
            SppParseResult::Malformed(msg) => {
                warn!("[UDP SPP] Malformed SPP header: {msg}");
                (remote_addr, data)
            }
        }
    }

    async fn handle_slave_forward(tracker: &Arc<TorrentTracker>, packet: UdpPacket, simple_proxy_protocol: bool, proxy_addrs: &[std::net::IpAddr]) {
        let (effective_addr, payload_data) = if simple_proxy_protocol {
            let (addr, slice) = Self::extract_spp_info(packet.remote_addr, &packet.data, proxy_addrs);
            (addr, slice.to_vec())
        } else {
            (packet.remote_addr, packet.data.to_vec())
        };
        match forward_request(
            tracker,
            ProtocolType::Udp,
            RequestType::UdpPacket,
            effective_addr.ip(),
            effective_addr.port(),
            payload_data,
        ).await {
            Ok(response) => {
                UdpServer::send_packet(packet.reply, &packet.remote_addr, &response.payload).await;
            }
            Err(e) => {
                debug!("[UDP SLAVE] Failed to forward packet to master: {e}");
            }
        }
    }
}