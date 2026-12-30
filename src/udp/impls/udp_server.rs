use crate::config::enums::cluster_mode::ClusterMode;
#[cfg(any(windows, target_os = "linux"))]
use crate::config::enums::udp_receive_method::UdpReceiveMethod;
use crate::config::structs::ip_range::IpRange;
use crate::config::structs::udp_trackers_config::UdpTrackersConfig;
use crate::stats::enums::stats_event::StatsEvent;
use crate::tracker::structs::announce_query_request::AnnounceQueryRequest;
use crate::tracker::structs::info_hash::InfoHash;
use crate::tracker::structs::peer_id::PeerId;
use crate::tracker::structs::torrent_tracker::TorrentTracker;
use crate::tracker::structs::user_id::UserId;
use crate::udp::enums::request::Request;
use crate::udp::enums::response::Response;
use crate::udp::enums::server_error::ServerError;
use crate::udp::enums::simple_proxy_protocol::SppParseResult;
use crate::udp::enums::udp_reply::UdpReply;
use crate::udp::structs::announce_interval::AnnounceInterval;
use crate::udp::structs::announce_request::AnnounceRequest;
use crate::udp::structs::announce_response::AnnounceResponse;
use crate::udp::structs::connect_request::ConnectRequest;
use crate::udp::structs::connect_response::ConnectResponse;
use crate::udp::structs::connection_id::ConnectionId;
use crate::udp::structs::error_response::ErrorResponse;
use crate::udp::structs::number_of_downloads::NumberOfDownloads;
use crate::udp::structs::number_of_peers::NumberOfPeers;
use crate::udp::structs::parse_pool::ParsePool;
use crate::udp::structs::port::Port;
use crate::udp::structs::response_peer::ResponsePeer;
use crate::udp::structs::scrape_request::ScrapeRequest;
use crate::udp::structs::scrape_response::ScrapeResponse;
use crate::udp::structs::torrent_scrape_statistics::TorrentScrapeStatistics;
use crate::udp::structs::transaction_id::TransactionId;
use crate::udp::structs::udp_packet::UdpPacket;
use crate::udp::structs::udp_server::UdpServer;
use crate::udp::udp::{
    has_spp_magic,
    parse_spp_header,
    MAX_SCRAPE_TORRENTS
};
use crate::websocket::enums::protocol_type::ProtocolType;
use crate::websocket::enums::request_type::RequestType;
use crate::websocket::websocket::forward_request;
use log::{
    debug,
    info,
    warn
};
use smallvec::SmallVec;
use socket2::{
    Domain,
    Protocol,
    Socket,
    Type
};
use std::net::{
    IpAddr,
    SocketAddr
};
use std::sync::{
    Arc,
    LazyLock
};
use std::time::Duration;
use tokio::net::UdpSocket;

/// Lifetime of a UDP connection id in seconds. BEP 15 suggests two minutes.
const CONNECTION_ID_WINDOW_SECS: u64 = 120;

/// Per-process HMAC-SHA256 key for connection ids. Regenerated on every start, so ids do not
/// survive a restart.
///
/// This must be a keyed MAC, not a fast hash: `ahash` and friends are built for hash-map
/// distribution and make no key-recovery guarantee, and recovering the key would let an
/// attacker mint ids for addresses they do not control, restoring the reflection attack the
/// connection id exists to prevent.
static CONNECTION_ID_KEY: LazyLock<ring::hmac::Key> = LazyLock::new(|| {
    ring::hmac::Key::generate(ring::hmac::HMAC_SHA256, &ring::rand::SystemRandom::new())
        .expect("failed to generate the UDP connection-id key from the system RNG")
});

/// Byte range of the 40-character hex announce key inside `/announce/<key>/<user key>`, and of
/// the user key inside `/announce/<user key>` when keys are off.
const KEY_PATH_RANGE: std::ops::Range<usize> = 10..50;
/// Byte range of the 40-character hex user key inside `/announce/<key>/<user key>`.
const USER_KEY_PATH_RANGE: std::ops::Range<usize> = 51..91;

impl UdpServer {
    /// Binds the UDP tracker sockets for `bind_address` and prepares the configured receive
    /// backend (blocking recv, `recvmmsg`, `io_uring` or Windows RIO).
    ///
    /// # Errors
    ///
    /// Returns the I/O error when the socket cannot be bound or configured.
    #[allow(clippy::too_many_arguments)]
    pub async fn new(tracker: Arc<TorrentTracker>, config: &UdpTrackersConfig) -> tokio::io::Result<UdpServer>
    {
        let bind_address: SocketAddr = config.bind_address.parse()
            .map_err(|e| tokio::io::Error::new(tokio::io::ErrorKind::InvalidInput, e))?;
        let receive_method = config.receive_method;
        #[cfg(windows)]
        let use_rio = receive_method == UdpReceiveMethod::rio && {
            let available = crate::udp::impls::rio_recv::is_available();
            if !available {
                log::warn!("[UDP] RIO requested but unavailable on this system; falling back to standard receive");
            }
            available
        };
        #[cfg(not(windows))]
        let use_rio = false;
        #[cfg(target_os = "linux")]
        let use_io_uring = receive_method == UdpReceiveMethod::io_uring && {
            let available = crate::udp::impls::io_uring_recv::is_available();
            if !available {
                log::warn!("[UDP] io_uring requested but unavailable (kernel/seccomp); falling back to recvmmsg");
            }
            available
        };
        #[cfg(not(target_os = "linux"))]
        let use_io_uring = { let _ = receive_method; false };
        let inline = !use_rio && !use_io_uring;

        // Answering in the receive loops makes them the workers: one socket (and loop) each.
        let socket_count = if inline { config.worker_threads } else { config.udp_threads };
        let sockets = if use_rio {
            Vec::new()
        } else {
            Self::build_sockets(bind_address, socket_count, config.receive_buffer_size, config.send_buffer_size, config.reuse_address)?
        };
        if let Some(socket) = sockets.first() {
            Self::warn_if_recv_buffer_capped(socket, config.receive_buffer_size);
        }
        Ok(UdpServer {
            sockets,
            bind_address,
            recv_buffer_size: config.receive_buffer_size,
            send_buffer_size: config.send_buffer_size,
            reuse_address: config.reuse_address,
            udp_threads: config.udp_threads,
            worker_threads: config.worker_threads,
            tracker,
            use_payload_ip: config.use_payload_ip,
            simple_proxy_protocol: config.simple_proxy_protocol,
            proxy_addrs: Arc::new(config.proxy_addresses.clone()),
            use_io_uring,
            inline,
            parse_queue_size: config.parse_queue_size,
        })
    }

    #[cfg(target_os = "linux")]
    fn build_sockets(bind_address: SocketAddr, count: usize, recv_buffer_size: usize, send_buffer_size: usize, reuse_address: bool) -> tokio::io::Result<Vec<Arc<UdpSocket>>> {
        let count = count.max(1);
        let mut sockets = Vec::with_capacity(count);
        for _ in 0..count {
            let socket = Self::configure_socket(bind_address, recv_buffer_size, send_buffer_size, reuse_address, true)?;
            sockets.push(Arc::new(socket));
        }
        Ok(sockets)
    }

    #[cfg(not(target_os = "linux"))]
    fn build_sockets(bind_address: SocketAddr, _count: usize, recv_buffer_size: usize, send_buffer_size: usize, reuse_address: bool) -> tokio::io::Result<Vec<Arc<UdpSocket>>> {
        let socket = Self::configure_socket(bind_address, recv_buffer_size, send_buffer_size, reuse_address, false)?;
        Ok(vec![Arc::new(socket)])
    }

    /// Sets the socket's receive buffer, the only buffer a burst has on the way to the threads
    /// that answer it. On Linux `SO_RCVBUF` is silently capped at `net.core.rmem_max` (208 KB on
    /// many systems); `SO_RCVBUFFORCE` is not, and is tried first: it works with
    /// `CAP_NET_ADMIN`, which a tracker run as root has.
    fn set_recv_buffer(socket: &Socket, size: usize) -> tokio::io::Result<()> {
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::io::AsRawFd;
            let value = libc::c_int::try_from(size).unwrap_or(libc::c_int::MAX);
            // SAFETY: a valid socket descriptor and a pointer to a live `c_int` of the size passed.
            let forced = unsafe {
                libc::setsockopt(
                    socket.as_raw_fd(),
                    libc::SOL_SOCKET,
                    libc::SO_RCVBUFFORCE,
                    (&value as *const libc::c_int).cast(),
                    std::mem::size_of::<libc::c_int>() as libc::socklen_t,
                )
            } == 0;
            if forced {
                return Ok(());
            }
        }
        socket.set_recv_buffer_size(size)
    }

    /// Warns when the kernel gave a socket less receive buffer than configured: bursts beyond it
    /// are dropped before the tracker sees them, counted only as `RcvbufErrors` in
    /// `/proc/net/snmp`.
    fn warn_if_recv_buffer_capped(socket: &UdpSocket, requested: usize) {
        // Linux reports twice the size set (the other half is its bookkeeping), so a buffer that
        // got what was asked reads at least `requested`.
        if let Ok(actual) = socket2::SockRef::from(socket).recv_buffer_size()
            && actual < requested
        {
            log::warn!(
                "[UDP] receive buffer is {actual} bytes, not the {requested} configured: the kernel caps it (on Linux at net.core.rmem_max). Raise the cap (sysctl -w net.core.rmem_max={requested}) or give the tracker CAP_NET_ADMIN, or bursts beyond the buffer are dropped"
            );
        }
    }

    fn configure_socket(bind_address: SocketAddr, recv_buffer_size: usize, send_buffer_size: usize, reuse_address: bool, reuse_port: bool) -> tokio::io::Result<UdpSocket> {
        let domain = if bind_address.is_ipv4() { Domain::IPV4 } else { Domain::IPV6 };
        let socket = Socket::new(domain, Type::DGRAM, Some(Protocol::UDP))?;
        Self::set_recv_buffer(&socket, recv_buffer_size)?;
        socket.set_send_buffer_size(send_buffer_size).map_err(tokio::io::Error::other)?;
        socket.set_reuse_address(reuse_address).map_err(tokio::io::Error::other)?;
        #[cfg(target_os = "linux")]
        if reuse_port {
            socket.set_reuse_port(true).map_err(tokio::io::Error::other)?;
        }
        #[cfg(not(target_os = "linux"))]
        let _ = reuse_port;
        socket.bind(&bind_address.into()).map_err(tokio::io::Error::other)?;
        socket.set_nonblocking(true).map_err(tokio::io::Error::other)?;
        let std_socket: std::net::UdpSocket = socket.into();
        UdpSocket::from_std(std_socket)
    }

    /// Runs the UDP receive/parse/respond loops until the shutdown watch channel fires.
    ///
    /// Runs on the runtime `udp_service` spawned it on, which `main` builds with
    /// `worker_threads` threads for this server; the sockets are registered with it too.
    pub async fn start(&self, mut rx: tokio::sync::watch::Receiver<bool>) {
        if self.inline {
            info!("[UDP] receive backend: {}, {} threads receiving and answering", if cfg!(target_os = "linux") { "recvmmsg" } else { "recv_from" }, self.worker_threads);
            for index in 0..self.worker_threads {
                let socket = self.sockets[index % self.sockets.len()].clone();
                tokio::spawn(Self::answer_loop(socket, self.tracker.clone(), rx.clone(), self.use_payload_ip, self.simple_proxy_protocol, self.proxy_addrs.clone()));
            }
            rx.changed().await.ok();
            return;
        }
        let parse_pool = Arc::new(ParsePool::new(self.parse_queue_size, self.tracker.stats.clone()));
        parse_pool.start_thread(self.worker_threads, self.tracker.clone(), rx.clone(), self.use_payload_ip, self.simple_proxy_protocol, self.proxy_addrs.clone()).await;
        let payload = parse_pool.payload.clone();
        let tracker_queue = self.tracker.clone();
        let mut rx_queue = rx.clone();
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_secs(1));
            loop {
                tokio::select! {
                    _ = rx_queue.changed() => {
                        break;
                    }
                    _ = interval.tick() => {
                        let len = payload.len() as i64;
                        tracker_queue.set_stats(StatsEvent::UdpQueueLen, len);
                    }
                }
            }
        });
        let udp_threads = self.udp_threads;
        let sockets = self.sockets.clone();
        let parse_pool_clone = parse_pool.clone();
        let bind_address = self.bind_address;
        let recv_buffer_size = self.recv_buffer_size;
        let send_buffer_size = self.send_buffer_size;
        let reuse_address = self.reuse_address;
        #[cfg(windows)]
        if sockets.is_empty() {
            info!("[UDP] receive backend: rio");
            let parse_pool_rio = parse_pool_clone.clone();
            let rx_rio = rx.clone();
            match std::thread::Builder::new()
                .name("udp-rio".to_string())
                .spawn(move || {
                    crate::udp::impls::rio_recv::run(bind_address, recv_buffer_size, send_buffer_size, reuse_address, parse_pool_rio, rx_rio);
                }) {
                    Ok(_handle) => {
                        rx.changed().await.ok();
                    }
                    Err(e) => {
                        log::error!("[UDP] failed to spawn RIO receive thread: {e}");
                        return;
                    }
                }
            return;
        }
        let _ = (bind_address, recv_buffer_size, send_buffer_size, reuse_address);

        let use_io_uring = self.use_io_uring;
        info!("[UDP] receive backend: {}, {udp_threads} receive threads feeding {} workers", if use_io_uring { "io_uring" } else if cfg!(target_os = "linux") { "recvmmsg" } else { "recv_from" }, self.worker_threads);

        for index in 0..udp_threads {
            let parse_pool_clone = parse_pool_clone.clone();
            let socket = sockets[index % sockets.len()].clone();
            let rx = rx.clone();

            #[cfg(not(target_os = "linux"))]
            let _ = use_io_uring;
            #[cfg(target_os = "linux")]
            if use_io_uring {
                std::thread::Builder::new()
                    .name(format!("udp-uring-{index}"))
                    .spawn(move || {
                        crate::udp::impls::io_uring_recv::run(socket, parse_pool_clone, rx);
                    })
                    .expect("failed to spawn io_uring receive thread");
            } else {
                tokio::spawn(async move {
                    Self::recv_loop_recvmmsg(socket, parse_pool_clone, rx).await;
                });
            }

            #[cfg(not(target_os = "linux"))]
            tokio::spawn(async move {
                Self::recv_loop(socket, parse_pool_clone, rx).await;
            });
        }
        rx.changed().await.ok();
    }

    #[cfg(not(target_os = "linux"))]
    async fn recv_loop(socket: Arc<UdpSocket>, parse_pool: Arc<ParsePool>, mut rx: tokio::sync::watch::Receiver<bool>) {
        let udp_sock = socket.local_addr().unwrap();
        let mut data = [0u8; crate::udp::udp::MAX_PACKET_SIZE];
        loop {
            tokio::select! {
                _ = rx.changed() => {
                    info!("Stopping UDP server: {udp_sock}...");
                    break;
                }
                Ok((valid_bytes, remote_addr)) = socket.recv_from(&mut data) => {
                    if valid_bytes > 0 {
                        let packet = UdpPacket {
                            remote_addr,
                            data: SmallVec::from_slice(&data[..valid_bytes]),
                            reply: UdpReply::Socket(socket.clone()),
                        };
                        parse_pool.push(packet);
                        parse_pool.notify.notify_one();
                    }
                }
            }
        }
    }

    #[cfg(target_os = "linux")]
    async fn recv_loop_recvmmsg(socket: Arc<UdpSocket>, parse_pool: Arc<ParsePool>, mut rx: tokio::sync::watch::Receiver<bool>) {
        use crate::udp::impls::batch_recv::{RecvBatch, BATCH};
        use std::os::unix::io::AsRawFd;
        use tokio::io::Interest;

        const MAX_DRAIN_ROUNDS: usize = 16;

        let udp_sock = socket.local_addr().unwrap();
        let fd = socket.as_raw_fd();
        let mut batch = RecvBatch::new();
        loop {
            tokio::select! {
                biased;
                _ = rx.changed() => {
                    info!("Stopping UDP server: {udp_sock}...");
                    break;
                }
                readable = socket.readable() => {
                    if readable.is_err() {
                        break;
                    }
                    let mut rounds = 0;
                    loop {
                        match socket.try_io(Interest::READABLE, || batch.recv(fd)) {
                            Ok(count) => {
                                for i in 0..count {
                                    if let Some((buf, remote_addr)) = batch.datagram(i) {
                                        if buf.is_empty() {
                                            continue;
                                        }
                                        let packet = UdpPacket {
                                            remote_addr,
                                            data: SmallVec::from_slice(buf),
                                            reply: UdpReply::Socket(socket.clone()),
                                        };
                                        parse_pool.push(packet);
                                    }
                                }
                                if count > 0 {
                                    parse_pool.notify.notify_one();
                                }
                                rounds += 1;
                                if count < BATCH || rounds >= MAX_DRAIN_ROUNDS {
                                    break;
                                }
                            }
                            Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                            Err(_) => break,
                        }
                    }
                }
            }
        }
    }

    /// Receives on `socket` and answers every request itself, until the shutdown watch channel
    /// fires: no queue and no worker to wake, so a packet costs one thread no wakeups beyond its
    /// socket's. Replies go out in one `sendmmsg` per `recvmmsg` batch.
    ///
    /// Only for requests answered from memory: `answer` never waits on I/O, so a loop is never
    /// held up for longer than it takes to compute.
    #[cfg(target_os = "linux")]
    async fn answer_loop(socket: Arc<UdpSocket>, tracker: Arc<TorrentTracker>, mut rx: tokio::sync::watch::Receiver<bool>, use_payload_ip: bool, simple_proxy_protocol: bool, proxy_addrs: Arc<Vec<IpRange>>) {
        use crate::udp::impls::batch_recv::{RecvBatch, BATCH};
        use crate::udp::impls::batch_send::SendBatch;
        use std::os::unix::io::AsRawFd;
        use tokio::io::Interest;

        /// Batches answered before going back to check for shutdown.
        const MAX_DRAIN_ROUNDS: usize = 16;

        let udp_sock = socket.local_addr().unwrap();
        let fd = socket.as_raw_fd();
        let slave = tracker.config.tracker_config.cluster == ClusterMode::slave;
        let mut batch = RecvBatch::new();
        let mut replies = SendBatch::new();
        loop {
            tokio::select! {
                biased;
                _ = rx.changed() => {
                    info!("Stopping UDP server: {udp_sock}...");
                    break;
                }
                readable = socket.readable() => {
                    if readable.is_err() {
                        break;
                    }
                    for _ in 0..MAX_DRAIN_ROUNDS {
                        let Ok(count) = socket.try_io(Interest::READABLE, || batch.recv(fd)) else {
                            break;
                        };
                        for i in 0..count {
                            let Some((data, remote_addr)) = batch.datagram(i) else {
                                continue;
                            };
                            if data.is_empty() {
                                continue;
                            }
                            if slave {
                                Self::forward_to_master(&tracker, UdpReply::Socket(socket.clone()), remote_addr, data, simple_proxy_protocol, &proxy_addrs);
                            } else if let Some((response, prefix)) = Self::answer(&tracker, remote_addr, data, use_payload_ip, simple_proxy_protocol, &proxy_addrs).await {
                                Self::batch_reply(&tracker, &socket, &mut replies, remote_addr, prefix, response).await;
                            }
                        }
                        Self::send_batch(&socket, &mut replies).await;
                        if count < BATCH {
                            break;
                        }
                    }
                }
            }
        }
    }

    /// Receives on `socket` and answers every request itself, until the shutdown watch channel
    /// fires. One datagram a call: no `recvmmsg` outside Linux.
    #[cfg(not(target_os = "linux"))]
    async fn answer_loop(socket: Arc<UdpSocket>, tracker: Arc<TorrentTracker>, mut rx: tokio::sync::watch::Receiver<bool>, use_payload_ip: bool, simple_proxy_protocol: bool, proxy_addrs: Arc<Vec<IpRange>>) {
        let udp_sock = socket.local_addr().unwrap();
        let slave = tracker.config.tracker_config.cluster == ClusterMode::slave;
        let mut data = [0u8; crate::udp::udp::MAX_PACKET_SIZE];
        loop {
            tokio::select! {
                _ = rx.changed() => {
                    info!("Stopping UDP server: {udp_sock}...");
                    break;
                }
                Ok((valid_bytes, remote_addr)) = socket.recv_from(&mut data) => {
                    if valid_bytes == 0 {
                        continue;
                    }
                    if slave {
                        Self::forward_to_master(&tracker, UdpReply::Socket(socket.clone()), remote_addr, &data[..valid_bytes], simple_proxy_protocol, &proxy_addrs);
                    } else if let Some((response, prefix)) = Self::answer(&tracker, remote_addr, &data[..valid_bytes], use_payload_ip, simple_proxy_protocol, &proxy_addrs).await {
                        Self::send_response(&tracker, UdpReply::Socket(socket.clone()), remote_addr, prefix, response).await;
                    }
                }
            }
        }
    }

    /// Answers one datagram received from `remote_addr`; `None` means send nothing. With the
    /// response comes what the reply must start with: the Simple Proxy Protocol header the
    /// datagram arrived with, or nothing.
    pub(crate) async fn answer<'a>(tracker: &TorrentTracker, remote_addr: SocketAddr, data: &'a [u8], use_payload_ip: bool, simple_proxy_protocol: bool, proxy_addrs: &[IpRange]) -> Option<(Response, &'a [u8])> {
        let (effective_addr, payload, prefix) = Self::split_spp(remote_addr, data, simple_proxy_protocol, proxy_addrs);
        // The announce packet's IP field is unauthenticated, exactly like the SPP header, so it
        // gets the same allowlist: honouring it from an arbitrary sender lets any client register
        // a third party's address as a peer and point the swarm at it. An empty list keeps the
        // legacy trust-anyone behaviour that config validation warns about at startup.
        let payload_ip_allowed = use_payload_ip
            && (proxy_addrs.is_empty() || proxy_addrs.iter().any(|range| range.contains(remote_addr.ip())));
        Self::handle_packet(effective_addr, payload, tracker, payload_ip_allowed).await.map(|response| (response, prefix))
    }

    /// Splits a datagram into the client it is from, its request and its Simple Proxy Protocol
    /// header (empty without one).
    ///
    /// The header is honoured only with `simple_proxy_protocol` on and from a source in
    /// `proxy_addrs`: it is unauthenticated, so honouring it from an arbitrary sender lets anyone
    /// choose their recorded address, and get past the connection-ID check that keeps the tracker
    /// from reflecting replies at a forged source. An empty list trusts nobody (configuration
    /// validation refuses it with `simple_proxy_protocol` on). Cloudflare requires the header back on the reply ("your
    /// origin must also prepend packets meant for the client with the same header"), which is why
    /// it is returned.
    pub(crate) fn split_spp<'a>(remote_addr: SocketAddr, data: &'a [u8], simple_proxy_protocol: bool, proxy_addrs: &[IpRange]) -> (SocketAddr, &'a [u8], &'a [u8]) {
        if !simple_proxy_protocol {
            return (remote_addr, data, &[]);
        }
        if !proxy_addrs.iter().any(|range| range.contains(remote_addr.ip())) {
            if has_spp_magic(data) {
                debug!("[UDP SPP] Ignoring proxy header from untrusted source {remote_addr}");
            }
            return (remote_addr, data, &[]);
        }
        match parse_spp_header(data) {
            SppParseResult::Found { header, payload_offset } => {
                debug!(
                    "[UDP SPP] Extracted real client address: {} (proxy: {})",
                    header.client_socket_addr(),
                    header.proxy_socket_addr()
                );
                (header.client_socket_addr(), &data[payload_offset..], &data[..payload_offset])
            }
            SppParseResult::NotPresent => (remote_addr, data, &[]),
            SppParseResult::Malformed(msg) => {
                warn!("[UDP SPP] Malformed SPP header: {msg}");
                (remote_addr, data, &[])
            }
        }
    }

    /// Cluster slave: hands one datagram to the master and sends the master's answer back to
    /// `remote_addr` when it comes, without waiting for it here, so a receive loop or worker
    /// keeps as many requests in flight as the traffic brings instead of one round trip at a
    /// time. `forward_request` caps how many wait at once.
    pub(crate) fn forward_to_master(tracker: &Arc<TorrentTracker>, reply: UdpReply, remote_addr: SocketAddr, data: &[u8], simple_proxy_protocol: bool, proxy_addrs: &[IpRange]) {
        let (effective_addr, payload, prefix) = Self::split_spp(remote_addr, data, simple_proxy_protocol, proxy_addrs);
        let payload = payload.to_vec();
        let prefix = SmallVec::<[u8; crate::udp::udp::SPP_HEADER_SIZE]>::from_slice(prefix);
        let tracker = tracker.clone();
        tokio::spawn(async move {
            match forward_request(&tracker, ProtocolType::Udp, RequestType::UdpPacket, effective_addr.ip(), effective_addr.port(), payload, (None, None)).await {
                Ok(response) if prefix.is_empty() => {
                    Self::send_packet(reply, &remote_addr, &response.payload).await;
                }
                Ok(response) => {
                    let mut datagram = Vec::with_capacity(prefix.len() + response.payload.len());
                    datagram.extend_from_slice(&prefix);
                    datagram.extend_from_slice(&response.payload);
                    Self::send_packet(reply, &remote_addr, &datagram).await;
                }
                Err(e) => {
                    debug!("[UDP SLAVE] Failed to forward packet to master: {e}");
                }
            }
        });
    }

    /// Encodes `response` into `batch` after `prefix`, sending the batch through `socket` first
    /// when it is full.
    #[cfg(target_os = "linux")]
    pub(crate) async fn batch_reply(tracker: &TorrentTracker, socket: &UdpSocket, batch: &mut crate::udp::impls::batch_send::SendBatch, remote_addr: SocketAddr, prefix: &[u8], response: Response) {
        if batch.is_full() {
            Self::send_batch(socket, batch).await;
        }
        let buffer = batch.push(remote_addr);
        buffer.extend_from_slice(prefix);
        if let Err(error) = response.write(buffer) {
            batch.pop();
            tracker.update_stats_by_family(remote_addr.ip(), StatsEvent::Udp4InvalidRequest, StatsEvent::Udp6InvalidRequest, 1);
            debug!("could not write response to bytes: {error}");
        }
    }

    /// Encodes a tracker [`Response`] after `prefix` (a Simple Proxy Protocol header, or empty)
    /// and sends it to the client, logging failures.
    pub async fn send_response(tracker: &TorrentTracker, reply: UdpReply, remote_addr: SocketAddr, prefix: &[u8], response: Response) {
        debug!("sending response to: {remote_addr:?}");
        let mut buffer = Vec::with_capacity(prefix.len() + 128);
        buffer.extend_from_slice(prefix);
        match response.write(&mut buffer) {
            Ok(()) => {
                UdpServer::send_packet(reply, &remote_addr, &buffer).await;
            }
            Err(error) => {
                tracker.update_stats_by_family(remote_addr.ip(), StatsEvent::Udp4InvalidRequest, StatsEvent::Udp6InvalidRequest, 1);
                debug!("could not write response to bytes: {error}");
            }
        }
    }

    /// Sends a raw datagram to the client via the backend-specific reply channel.
    /// Sends a batch of replies through `socket` in as few `sendmmsg` calls as it takes, then
    /// empties it. A reply the kernel refuses (an unreachable destination, say) is dropped, as a
    /// failed `send_to` was, and the rest still go out.
    #[cfg(target_os = "linux")]
    pub async fn send_batch(socket: &UdpSocket, batch: &mut crate::udp::impls::batch_send::SendBatch) {
        use std::os::unix::io::AsRawFd;
        let fd = socket.as_raw_fd();
        let mut start = 0;
        while start < batch.len() {
            match socket.async_io(tokio::io::Interest::WRITABLE, || batch.send(fd, start)).await {
                Ok(0) => break,
                Ok(sent) => start += sent,
                Err(_) => start += 1,
            }
        }
        batch.clear();
    }

    pub async fn send_packet(reply: UdpReply, remote_addr: &SocketAddr, payload: &[u8]) {
        match reply {
            UdpReply::Socket(socket) => {
                let _ = socket.send_to(payload, remote_addr).await;
            }
            #[cfg(windows)]
            UdpReply::Rio(sender) => {
                sender.send(*remote_addr, payload);
            }
        }
    }

    /// Derives the BEP 15 connection id for a client address in a given time window.
    ///
    /// A keyed hash of `(window, port, ip)`, so a client cannot forge one and ids expire with
    /// the window without the tracker keeping per-client state.
    fn derive_connection_id(remote_address: &SocketAddr, window: u64) -> ConnectionId {
        let mut context = ring::hmac::Context::with_key(&CONNECTION_ID_KEY);
        context.update(&window.to_be_bytes());
        context.update(&remote_address.port().to_be_bytes());
        match remote_address.ip() {
            IpAddr::V4(ipv4) => context.update(&ipv4.octets()),
            IpAddr::V6(ipv6) => context.update(&ipv6.octets()),
        }
        let tag = context.sign();
        let mut truncated: [u8; 8] = tag.as_ref()[..8].try_into().expect("HMAC-SHA256 tag is 32 bytes");
        // Announces and scrapes start with their connection id, and with simple_proxy_protocol
        // on, a datagram starting with the SPP magic is taken to carry a proxy header. An id
        // that started with it (1 in 65,536) made a client that connects directly look proxied:
        // its request was misread and answered with garbage. Connects start with the protocol
        // id, 0x0000. Validation derives the id the same way, so the change is consistent.
        if has_spp_magic(&truncated) {
            truncated[1] ^= 1;
        }
        ConnectionId(i64::from_be_bytes(truncated))
    }

    /// Returns the current time window index used to derive connection ids.
    #[inline]
    fn connection_id_window() -> u64 {
        crate::common::common::current_time() / CONNECTION_ID_WINDOW_SECS
    }

    /// Derives the BEP 15 connection id to hand a client in response to a connect request.
    pub async fn get_connection_id(remote_address: &SocketAddr) -> ConnectionId {
        Self::derive_connection_id(remote_address, Self::connection_id_window())
    }

    /// Checks a connection id supplied in an announce or scrape request against the ids this
    /// tracker would have issued to `remote_address`.
    ///
    /// Required by BEP 15: without it the tracker answers announces from forged source
    /// addresses, acting as a UDP reflector.
    #[inline]
    pub fn connection_id_valid(remote_address: &SocketAddr, connection_id: ConnectionId) -> bool {
        let window = Self::connection_id_window();
        // The previous window is accepted so an id stays usable across a window boundary.
        connection_id == Self::derive_connection_id(remote_address, window)
            || connection_id == Self::derive_connection_id(remote_address, window.wrapping_sub(1))
    }

    /// Parses one datagram and produces the tracker response, mapping handler failures to BEP 15
    /// error responses.
    ///
    /// `None` means send nothing, for every datagram that is no valid request. Answering one from
    /// an unverified source address made the tracker a (small) reflector, and its "bad request"
    /// reply is itself no valid request: two trackers, or a tracker and a UDP proxy in front of
    /// one, sent with a forged source address to each other would answer each other for ever.
    pub async fn handle_packet(remote_addr: SocketAddr, payload: &[u8], tracker: &TorrentTracker, use_payload_ip: bool) -> Option<Response> {
        // An IPv4 client of a `[::]` socket arrives IPv4-mapped: it is an IPv4 peer, and is sent
        // IPv4 peers (6 bytes each, as BEP 15 has them on an IPv4 connection). The reply still
        // goes to the address it came from.
        let remote_addr = SocketAddr::new(remote_addr.ip().to_canonical(), remote_addr.port());
        // A refused request keeps its reason ("unknown key", "torrent not on whitelist", ...), which
        // all used to go back as "bad request"; only an unparseable one is a bad request.
        let (transaction_id, error) = match Request::from_bytes(payload, MAX_SCRAPE_TORRENTS) {
            Some(request) => {
                let tid = match &request {
                    Request::Connect(connect_request) => connect_request.transaction_id,
                    Request::Announce(announce_request) => announce_request.transaction_id,
                    Request::Scrape(scrape_request) => scrape_request.transaction_id,
                };
                match UdpServer::handle_request(request, remote_addr, tracker, use_payload_ip).await {
                    Ok(response) => return Some(response),
                    // No answer, as to a datagram that does not parse: the source address of a
                    // request without a valid connection id is unverified, and the error is
                    // larger than the scrape that draws it. A client reconnects on its timeout.
                    Err(ServerError::InvalidConnectionId) => {
                        tracker.update_stats_by_family(remote_addr.ip(), StatsEvent::Udp4InvalidRequest, StatsEvent::Udp6InvalidRequest, 1);
                        return None;
                    }
                    Err(e) => {
                        tracker.update_stats_by_family(remote_addr.ip(), StatsEvent::Udp4InvalidRequest, StatsEvent::Udp6InvalidRequest, 1);
                        (tid, e)
                    }
                }
            }
            None => {
                tracker.update_stats_by_family(remote_addr.ip(), StatsEvent::Udp4BadRequest, StatsEvent::Udp6BadRequest, 1);
                return None;
            }
        };
        Some(UdpServer::handle_udp_error(error, transaction_id).await)
    }

    /// Dispatches a parsed request to the connect, announce or scrape handler after updating
    /// the request statistics.
    ///
    /// # Errors
    ///
    /// Returns a [`ServerError`] describing why the request was refused.
    pub async fn handle_request(request: Request, remote_addr: SocketAddr, tracker: &TorrentTracker, use_payload_ip: bool) -> Result<Response, ServerError> {
        // Gated like every other instrumented site: the tag values below allocate five Strings
        // per datagram (one of them a hex encode of the info-hash), which is not something the
        // UDP hot path should pay for when nothing is collecting traces.
        let transaction_guard = crate::utils::sentry_tracing::start_trace_transaction("udp server", "handle packet");
        let result = match &request {
            Request::Connect(connect_request) => {
                UdpServer::handle_udp_connect(remote_addr, connect_request, tracker).await
            }
            Request::Announce(announce_request) => {
                UdpServer::handle_udp_announce(remote_addr, announce_request, tracker, use_payload_ip).await
            }
            Request::Scrape(scrape_request) => {
                UdpServer::handle_udp_scrape(remote_addr, scrape_request, tracker).await
            }
        };
        if let Some(transaction_guard) = transaction_guard {
            match &request {
                Request::Connect(_) => {
                    transaction_guard.set_tag("request_type", "connect");
                }
                Request::Announce(announce_request) => {
                    transaction_guard.set_tag("request_type", "announce");
                    transaction_guard.set_tag("info_hash", hex::encode(announce_request.info_hash.0));
                }
                Request::Scrape(scrape_request) => {
                    transaction_guard.set_tag("request_type", "scrape");
                    transaction_guard.set_tag("num_info_hashes", scrape_request.info_hashes.len().to_string());
                }
            }
            transaction_guard.set_tag("remote_addr", remote_addr.to_string());
            transaction_guard.set_tag("use_payload_ip", use_payload_ip.to_string());
            match &result {
                Ok(_) => transaction_guard.set_tag("result", "success"),
                Err(e) => transaction_guard.set_tag("result", format!("error: {e:?}")),
            }
            transaction_guard.finish();
        }
        result
    }

    /// Handles a BEP 15 connect request: returns the derived connection id.
    ///
    /// # Errors
    ///
    /// Currently infallible; kept as `Result` for interface symmetry.
    pub async fn handle_udp_connect(remote_addr: SocketAddr, request: &ConnectRequest, tracker: &TorrentTracker) -> Result<Response, ServerError> {
        let connection_id = UdpServer::get_connection_id(&remote_addr).await;
        let response = Response::from(ConnectResponse {
            transaction_id: request.transaction_id,
            connection_id
        });
        tracker.update_stats_by_family(remote_addr.ip(), StatsEvent::Udp4ConnectionsHandled, StatsEvent::Udp6ConnectionsHandled, 1);
        Ok(response)
    }

    /// Handles a BEP 15 announce: enforces whitelist/blacklist/keys/users (keys travel in the
    /// request path), updates the swarm and returns up to 72 packed peers of the client's IP family.
    ///
    /// # Errors
    ///
    /// Returns a [`ServerError`] when access rules reject the request or the swarm update fails.
    pub async fn handle_udp_announce(remote_addr: SocketAddr, request: &AnnounceRequest, tracker: &TorrentTracker, use_payload_ip: bool) -> Result<Response, ServerError> {
        if !Self::connection_id_valid(&remote_addr, request.connection_id) {
            debug!("[UDP ERROR] Invalid connection id from {remote_addr}");
            return Err(ServerError::InvalidConnectionId);
        }
        let config = &tracker.config.tracker_config;
        let effective_remote_addr = if use_payload_ip {
            if let Some(payload_ip) = request.ip_address {
                SocketAddr::new(IpAddr::V4(payload_ip), remote_addr.port())
            } else {
                remote_addr
            }
        } else {
            remote_addr
        };
        // Slice the bytes, not the String: `path` is arbitrary client-supplied UTF-8, and a
        // String slice at a byte offset inside a multi-byte character panics.
        if config.keys_enabled {
            let Some(key_hex) = request.path.as_bytes().get(KEY_PATH_RANGE) else {
                debug!("[UDP ERROR] Unknown Key - path too short");
                return Err(ServerError::UnknownKey);
            };
            // 40 hex characters decode to exactly 20 bytes.
            let Some(key) = hex::decode(key_hex).ok().and_then(|bytes| <[u8; 20]>::try_from(bytes).ok()) else {
                debug!("[UDP ERROR] Unknown Key - not valid hex");
                return Err(ServerError::UnknownKey);
            };
            if !tracker.check_key(InfoHash::from(key)) {
                debug!("[UDP ERROR] Unknown Key");
                return Err(ServerError::UnknownKey);
            }
        }
        // After the key, as over HTTP: a client without one does not learn what is listed.
        if config.whitelist_enabled && !tracker.whitelist.check(InfoHash(request.info_hash.0)) {
            debug!("[UDP ERROR] Torrent Not Whitelisted");
            return Err(ServerError::TorrentNotWhitelisted);
        }
        if config.blacklist_enabled && tracker.blacklist.check(InfoHash(request.info_hash.0)) {
            debug!("[UDP ERROR] Torrent Blacklisted");
            return Err(ServerError::TorrentBlacklisted);
        }
        let user_key = if config.users_enabled {
            let path = request.path.as_bytes();
            let user_at = |range: std::ops::Range<usize>| path.get(range)
                .and_then(|hex| hex::decode(hex).ok())
                .and_then(|bytes| <[u8; 20]>::try_from(bytes).ok())
                .and_then(|key| tracker.check_user_key(UserId::from(key)));
            // With keys off, `/announce/<user key>` like HTTP's `/<user key>/announce`, or the long
            // form with a placeholder in the key field, the only one accepted before. A second
            // segment decides which: falling back from the first would credit whichever user's key
            // was put in the placeholder.
            let has_second_segment = path.get(KEY_PATH_RANGE.end) == Some(&b'/') && path.len() >= USER_KEY_PATH_RANGE.end;
            if config.keys_enabled || has_second_segment {
                user_at(USER_KEY_PATH_RANGE)
            } else {
                user_at(KEY_PATH_RANGE)
            }
        } else {
            None
        };
        if config.users_enabled && user_key.is_none() {
            debug!("[UDP ERROR] Peer Key Not Valid");
            return Err(ServerError::PeerKeyNotValid);
        }
        // BEP 15 lets a client send -1 for "tracker's choice"; casting that straight to u64 would
        // land at u64::MAX, so it goes through the same 1..=72 clamp as the HTTP path. Held in a
        // local because the response below is sized and truncated by it.
        let want = match request.peers_wanted.0 {
            wanted @ 1..=72 => wanted as usize,
            _ => 72,
        };
        let announce_request = AnnounceQueryRequest {
            info_hash: InfoHash(request.info_hash.0),
            peer_id: PeerId(request.peer_id.0),
            port: request.port.0,
            // A negative amount (a buggy client's -1) would cast to u64::MAX and be credited.
            uploaded: request.bytes_uploaded.0.max(0) as u64,
            downloaded: request.bytes_downloaded.0.max(0) as u64,
            left: request.bytes_left.0 as u64,
            compact: false,
            no_peer_id: false,
            event: request.event,
            remote_addr: effective_remote_addr.ip(),
            // 0 is what a client without a key sends; matching on it would let anyone else
            // sending 0 pass as that client.
            key: (request.key.0 != 0).then_some(request.key.0),
            numwant: want as u64,
            rtctorrent: None,
            rtcoffer: None,
            rtcanswer: None,
            rtcanswerfor: None,
        };
        let torrent = match tracker.handle_announce(&announce_request, user_key).await {
            Ok(result) => result,
            Err(error) => {
                debug!("[UDP ERROR] Handle Announce - Internal Server Error: {error:#?}");
                return Err(ServerError::InternalServerError);
            }
        };
        let self_peer_id = PeerId(request.peer_id.0);
        // The client's address family only, seeds first unless the client is a seed itself,
        // never the client, at most `want`.
        let (seeds, peers) = if effective_remote_addr.is_ipv4() {
            (&torrent.seeds, &torrent.peers)
        } else {
            (&torrent.seeds_ipv6, &torrent.peers_ipv6)
        };
        let seeds: &[_] = if request.bytes_left.0 != 0 { seeds } else { &[] };
        let chosen = seeds.iter().chain(peers).filter(|peer| peer.peer_id != self_peer_id).map(|peer| peer.peer_addr);
        let announce_interval = AnnounceInterval(config.request_interval as i32);
        let leechers = NumberOfPeers(torrent.counts.total_peers() as i32);
        let seeders = NumberOfPeers(torrent.counts.total_seeds() as i32);
        let transaction_id = request.transaction_id;
        let response = if effective_remote_addr.is_ipv6() {
            let peers = chosen.filter_map(|addr| match addr.ip() {
                IpAddr::V6(ip_address) => Some(ResponsePeer { ip_address, port: Port(addr.port()) }),
                IpAddr::V4(_) => None,
            }).take(want).collect();
            Response::from(AnnounceResponse { transaction_id, announce_interval, leechers, seeders, peers })
        } else {
            let peers = chosen.filter_map(|addr| match addr.ip() {
                IpAddr::V4(ip_address) => Some(ResponsePeer { ip_address, port: Port(addr.port()) }),
                IpAddr::V6(_) => None,
            }).take(want).collect();
            Response::from(AnnounceResponse { transaction_id, announce_interval, leechers, seeders, peers })
        };
        tracker.update_stats_by_family(remote_addr.ip(), StatsEvent::Udp4AnnouncesHandled, StatsEvent::Udp6AnnouncesHandled, 1);
        Ok(response)
    }

    /// Handles a BEP 15 scrape: returns seeders/completed/leechers for each requested info-hash
    /// (zeroes for unknown torrents).
    ///
    /// # Errors
    ///
    /// Currently infallible; kept as `Result` for interface symmetry.
    pub async fn handle_udp_scrape(remote_addr: SocketAddr, request: &ScrapeRequest, tracker: &TorrentTracker) -> Result<Response, ServerError> {
        if !Self::connection_id_valid(&remote_addr, request.connection_id) {
            debug!("[UDP ERROR] Invalid connection id from {remote_addr}");
            return Err(ServerError::InvalidConnectionId);
        }
        // A UDP scrape has no room for a key, so with keys on it is refused, as an unkeyed HTTP
        // `/scrape` is: otherwise it reported swarm sizes for any info-hash to anyone.
        if tracker.config.tracker_config.keys_enabled {
            return Err(ServerError::UnknownKey);
        }
        let mut torrent_stats = Vec::with_capacity(request.info_hashes.len());
        for info_hash in &request.info_hashes {
            let scrape_entry = match tracker.get_torrent_counts(InfoHash(info_hash.0)) {
                Some(counts) => TorrentScrapeStatistics {
                    seeders: NumberOfPeers(counts.total_seeds() as i32),
                    completed: NumberOfDownloads(counts.completed as i32),
                    leechers: NumberOfPeers(counts.total_peers() as i32),
                },
                None => TorrentScrapeStatistics {
                    seeders: NumberOfPeers(0),
                    completed: NumberOfDownloads(0),
                    leechers: NumberOfPeers(0),
                },
            };
            torrent_stats.push(scrape_entry);
        }
        tracker.update_stats_by_family(remote_addr.ip(), StatsEvent::Udp4ScrapesHandled, StatsEvent::Udp6ScrapesHandled, 1);
        Ok(Response::from(ScrapeResponse {
            transaction_id: request.transaction_id,
            torrent_stats,
        }))
    }

    /// Builds the BEP 15 error response for a failed request.
    pub async fn handle_udp_error(e: ServerError, transaction_id: TransactionId) -> Response {
        Response::from(ErrorResponse {
            transaction_id,
            message: e.to_string().into()
        })
    }
}