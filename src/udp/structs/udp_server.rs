use std::net::SocketAddr;
use std::sync::Arc;
use tokio::net::UdpSocket;
use crate::config::structs::ip_range::IpRange;
use crate::tracker::structs::torrent_tracker::TorrentTracker;

#[derive(Debug)]
pub struct UdpServer {
    pub(crate) sockets: Vec<Arc<UdpSocket>>,
    pub(crate) bind_address: SocketAddr,
    pub(crate) recv_buffer_size: usize,
    pub(crate) send_buffer_size: usize,
    pub(crate) reuse_address: bool,
    pub(crate) udp_threads: usize,
    pub(crate) worker_threads: usize,
    pub(crate) tracker: Arc<TorrentTracker>,
    pub(crate) use_payload_ip: bool,
    pub(crate) simple_proxy_protocol: bool,
    /// Sources permitted to prepend a Simple Proxy Protocol header. Empty means "any",
    /// which is the legacy behaviour.
    pub(crate) proxy_addrs: Arc<Vec<IpRange>>,
    /// Receive with io_uring threads (Linux, when requested and available).
    pub(crate) use_io_uring: bool,
    /// Each receive loop answers its own packets, with no queue or worker in between. Off for
    /// io_uring and RIO, whose receivers are dedicated threads, and in cluster slave mode, where
    /// answering waits on the master.
    pub(crate) inline: bool,
    /// Slots in the receive-to-parse queue; preallocated in full at 312 bytes each.
    pub(crate) parse_queue_size: usize,
}