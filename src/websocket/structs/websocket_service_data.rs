use crate::config::structs::configuration::Configuration;
use crate::tracker::structs::torrent_tracker::TorrentTracker;
use std::sync::Arc;

pub struct WebSocketServiceData {
    pub tracker: Arc<TorrentTracker>,
    pub config: Arc<Configuration>,
    pub master_id: String,
    /// Runs the slaves' requests: a slave's whole socket is served by one actix worker, a single
    /// thread, which capped a slave at what one core could answer.
    pub runtime: tokio::runtime::Handle,
}