use crate::websocket::enums::protocol_type::ProtocolType;
use crate::websocket::enums::request_type::RequestType;
use serde::{
    Deserialize,
    Serialize
};
use std::net::IpAddr;

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct ClusterRequest {
    pub request_id: u64,
    pub protocol: ProtocolType,
    pub request_type: RequestType,
    pub client_ip: IpAddr,
    pub client_port: u16,
    pub payload: Vec<u8>,
    pub timestamp: u64,
    /// The access key of an HTTP announce or scrape, from the URL path, which is not forwarded.
    /// The master checks it: the slave only checked that it is well formed.
    #[serde(default)]
    pub key: Option<[u8; 20]>,
    /// The user key of an HTTP announce, from the URL path; the master resolves it to the user.
    #[serde(default)]
    pub user: Option<[u8; 20]>,
}