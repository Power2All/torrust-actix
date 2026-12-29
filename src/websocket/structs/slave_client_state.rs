use crate::config::enums::cluster_encoding::ClusterEncoding;
use crate::websocket::types::PendingRequestSender;
use std::collections::HashMap;

/// The slave's link to the master; `encoding` is set while connected (negotiated in the handshake).
#[derive(Default)]
pub struct SlaveClientState {
    pub encoding: Option<ClusterEncoding>,
    pub pending_requests: HashMap<u64, PendingRequestSender>,
    pub request_counter: u64,
}