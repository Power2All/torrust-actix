use crate::config::enums::udp_receive_method::UdpReceiveMethod;
use serde::{
    Deserialize,
    Serialize
};
use crate::config::structs::ip_range::IpRange;

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct UdpTrackersConfig {
    pub enabled: bool,
    pub bind_address: String,
    pub udp_threads: usize,
    pub worker_threads: usize,
    pub receive_buffer_size: usize,
    pub send_buffer_size: usize,
    pub reuse_address: bool,
    #[serde(default)]
    pub use_payload_ip: bool,
    #[serde(default)]
    pub simple_proxy_protocol: bool,
    /// Source addresses or CIDR ranges allowed to prepend a Simple Proxy Protocol header. The
    /// header is unauthenticated, so it is honoured from nowhere else; with
    /// `simple_proxy_protocol` on, the list must not be empty. It also limits `use_payload_ip`,
    /// where an empty list still trusts any sender.
    #[serde(default)]
    pub proxy_addresses: Vec<IpRange>,
    #[serde(default)]
    pub receive_method: UdpReceiveMethod,
    /// Slots in the queue between the receive backend and the parse workers.
    ///
    /// Preallocated in full, at 312 bytes per slot. Raise it only if the receive backend is
    /// actually outrunning the workers in bursts; a deeper queue buys latency, not throughput.
    #[serde(default = "crate::config::config::default_parse_queue_size")]
    pub parse_queue_size: usize,
}