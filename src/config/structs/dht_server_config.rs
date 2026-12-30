use serde::{
    Deserialize,
    Serialize
};

/// One `[[dht_server]]` block: a BitTorrent DHT bootstrap node ([BEP 5]) on one address, off by
/// default. Each block is its own node, with its own id and routing table.
///
/// Every field is optional; a missing one takes the value from [`Default`].
///
/// [BEP 5]: https://www.bittorrent.org/beps/bep_0005.html
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(default)]
pub struct DhtServerConfig {
    /// Run the DHT bootstrap node.
    pub enabled: bool,
    /// UDP address to listen on. `[::]:port` also serves IPv4.
    pub bind_address: String,
    /// `host:port` of DHT nodes to fill the routing table from at startup, and whenever it
    /// empties.
    pub bootstrap_nodes: Vec<String>,
    /// The most nodes kept in the routing table, one per IP address.
    pub max_nodes: usize,
    /// Packets accepted from one network (an IPv4 /24 or an IPv6 /64) per second; the rest are
    /// dropped.
    pub max_queries_per_network: u32,
    /// This node's public `ip:port`, which the tracker hands out as a peer in some announce
    /// replies so clients learn of the node. Empty: off. The node then also listens for TCP on
    /// `bind_address`: a client connecting there gets a BitTorrent handshake and a `PORT` message
    /// naming this node (BEP 5), which makes a DHT client ping the node and add it.
    pub peer_hint_address: String,
    /// The hint goes into 1 in this many announce replies.
    pub peer_hint_one_in: u32,
}
