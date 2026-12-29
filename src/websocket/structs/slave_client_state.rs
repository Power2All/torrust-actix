use crate::config::enums::cluster_encoding::ClusterEncoding;
use crate::websocket::types::PendingRequestSender;
use crossbeam_utils::CachePadded;
use std::collections::HashMap;
use std::sync::atomic::{
    AtomicU64,
    AtomicUsize
};

/// Locks the pending requests are spread over, by request id: every forwarded request takes one
/// to register and one to be answered, from every thread that forwards.
pub const PENDING_SHARDS: usize = 64;

/// Forwarded requests waiting for the master at most. Past it a request fails at once instead of
/// queueing: a stalled master otherwise piles up requests until `cluster_request_timeout`, at the
/// full rate of the slave's traffic.
pub const MAX_IN_FLIGHT: usize = 65_536;

/// One lock's share of the requests waiting for the master, by request id.
pub type PendingShard = CachePadded<parking_lot::Mutex<HashMap<u64, PendingRequestSender>>>;

/// The slave's link to the master, shared by every thread that forwards.
pub struct SlaveClientState {
    /// Set while connected: the encoding negotiated in the handshake, and the writer's queue.
    pub link: parking_lot::RwLock<Option<(ClusterEncoding, tokio::sync::mpsc::UnboundedSender<Vec<u8>>)>>,
    pub request_counter: AtomicU64,
    pub pending: Box<[PendingShard]>,
    /// Requests registered in `pending` and not yet answered, failed or timed out.
    pub in_flight: AtomicUsize,
}
