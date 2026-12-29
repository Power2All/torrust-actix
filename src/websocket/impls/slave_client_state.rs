use crate::websocket::structs::slave_client_state::SlaveClientState;

impl SlaveClientState {
    /// Returns the next monotonically increasing request id for correlating responses.
    pub fn next_request_id(&mut self) -> u64 {
        self.request_counter = self.request_counter.wrapping_add(1);
        self.request_counter
    }
}