use std::sync::Arc;
use crate::stats::structs::stats_atomics::StatsAtomics;
use crate::udp::structs::udp_packet::UdpPacket;
use crossbeam_queue::ArrayQueue;

pub struct ParsePool {
    pub payload: Arc<ArrayQueue<UdpPacket>>,
    /// Wakes an idle worker. Receivers call `notify_one` once per batch they queue; a permit is
    /// stored when no worker is waiting, so a push between a worker's last pop and its wait is
    /// not lost.
    pub notify: Arc<tokio::sync::Notify>,
    /// The tracker's statistics, for counting packets dropped on a full queue.
    pub stats: Arc<StatsAtomics>,
}