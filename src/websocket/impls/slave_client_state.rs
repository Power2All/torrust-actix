use crate::websocket::structs::slave_client_state::{
    SlaveClientState,
    MAX_IN_FLIGHT,
    PENDING_SHARDS
};
use crate::websocket::types::PendingRequestSender;
use std::sync::atomic::Ordering;

impl Default for SlaveClientState {
    fn default() -> Self {
        Self {
            link: parking_lot::RwLock::new(None),
            request_counter: Default::default(),
            pending: (0..PENDING_SHARDS).map(|_| Default::default()).collect(),
            in_flight: Default::default(),
        }
    }
}

impl SlaveClientState {
    /// Returns the next monotonically increasing request id for correlating responses.
    pub fn next_request_id(&self) -> u64 {
        self.request_counter.fetch_add(1, Ordering::Relaxed).wrapping_add(1)
    }

    fn shard(&self, request_id: u64) -> &parking_lot::Mutex<std::collections::HashMap<u64, PendingRequestSender>> {
        &self.pending[request_id as usize % PENDING_SHARDS]
    }

    /// Registers a request awaiting its answer; `false` when [`MAX_IN_FLIGHT`] are already
    /// waiting, and nothing was registered.
    pub fn register(&self, request_id: u64, sender: PendingRequestSender) -> bool {
        if self.in_flight.fetch_add(1, Ordering::Relaxed) >= MAX_IN_FLIGHT {
            self.in_flight.fetch_sub(1, Ordering::Relaxed);
            return false;
        }
        self.shard(request_id).lock().insert(request_id, sender);
        true
    }

    /// Takes a request's waiting sender: to answer it, or because it is given up on.
    pub fn take(&self, request_id: u64) -> Option<PendingRequestSender> {
        let sender = self.shard(request_id).lock().remove(&request_id);
        if sender.is_some() {
            self.in_flight.fetch_sub(1, Ordering::Relaxed);
        }
        sender
    }

    /// Fails every waiting request, for a lost connection: dropping a sender makes its
    /// `forward_request` return `ConnectionLost`.
    pub fn fail_all(&self) {
        for shard in self.pending.iter() {
            let drained = std::mem::take(&mut *shard.lock());
            self.in_flight.fetch_sub(drained.len(), Ordering::Relaxed);
        }
    }
}
