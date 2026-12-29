/// The impls shared by the 20-byte ids (`InfoHash`, `UserId`, `PeerId`): lowercase hex `Display`,
/// `FromStr` and `Deserialize` from 40 hex characters, and `From` a 20-byte array or slice (which
/// panics on any other length). `, Serialize` also adds `Serialize` as the hex string.
macro_rules! id20_impls {
    ($t:ident) => {
        impl crate::tracker::types::shards::ShardKey for $t {
            #[inline]
            fn shard_byte(&self) -> u8 {
                self.0[0]
            }
        }

        impl std::fmt::Display for $t {
            fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str(crate::common::common::bin20_to_hex(&self.0).as_str())
            }
        }

        impl std::str::FromStr for $t {
            type Err = crate::common::common::HexParseError;

            fn from_str(s: &str) -> Result<Self, Self::Err> {
                Ok($t(crate::common::common::hex_to_id(s)?))
            }
        }

        impl From<&[u8]> for $t {
            fn from(data: &[u8]) -> $t {
                $t(data.try_into().expect(concat!(stringify!($t), " needs exactly 20 bytes")))
            }
        }

        impl From<[u8; 20]> for $t {
            fn from(data: [u8; 20]) -> Self {
                $t(data)
            }
        }

        impl<'de> serde::de::Deserialize<'de> for $t {
            /// Parses the 40-character hex form, through `FromStr`.
            fn deserialize<D: serde::de::Deserializer<'de>>(des: D) -> Result<Self, D::Error> {
                <std::borrow::Cow<'de, str>>::deserialize(des)?.parse().map_err(serde::de::Error::custom)
            }
        }
    };
    ($t:ident, Serialize) => {
        id20_impls!($t);

        impl serde::ser::Serialize for $t {
            fn serialize<S: serde::ser::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.serialize_str(crate::common::common::bin20_to_hex(&self.0).as_str())
            }
        }
    };
}

pub mod enums;
pub mod impls;
pub mod structs;
pub mod types;
#[cfg(test)]
mod tests;
