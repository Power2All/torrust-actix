use serde::{
    Deserialize,
    Serialize
};
use std::net::IpAddr;

/// An address or a CIDR range, written as text in the config: `192.0.2.1`, `173.245.48.0/20`,
/// `2400:cb00::/32`. A bare address is the range holding only that address.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(try_from = "String", into = "String")]
pub struct IpRange {
    pub addr: IpAddr,
    pub prefix: u8,
}
