use crate::config::structs::dht_server_config::DhtServerConfig;

impl Default for DhtServerConfig {
    fn default() -> Self {
        DhtServerConfig {
            enabled: false,
            bind_address: String::from("0.0.0.0:6881"),
            bootstrap_nodes: [
                "router.bittorrent.com:6881",
                "dht.transmissionbt.com:6881",
                "router.utorrent.com:6881",
                "dht.libtorrent.org:25401",
            ].map(String::from).to_vec(),
            max_nodes: 2_000,
            max_queries_per_network: 20,
            peer_hint_address: String::new(),
            peer_hint_one_in: 100,
        }
    }
}
