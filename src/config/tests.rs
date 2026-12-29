#[cfg(test)]
mod config_tests {
    mod cluster_encoding_tests {
        use crate::config::enums::cluster_encoding::ClusterEncoding;

        #[test]
        fn test_cluster_encoding_default() {
            let encoding = ClusterEncoding::default();
            assert_eq!(encoding, ClusterEncoding::binary);
        }

        #[test]
        fn test_cluster_encoding_serialization() {
            let binary_enc = ClusterEncoding::binary;
            let serialized = serde_json::to_string(&binary_enc).unwrap();
            assert_eq!(serialized, "\"binary\"");
            let json_enc = ClusterEncoding::json;
            let serialized = serde_json::to_string(&json_enc).unwrap();
            assert_eq!(serialized, "\"json\"");
            let msgpack_enc = ClusterEncoding::msgpack;
            let serialized = serde_json::to_string(&msgpack_enc).unwrap();
            assert_eq!(serialized, "\"msgpack\"");
        }

        #[test]
        fn test_cluster_encoding_deserialization() {
            let binary_enc: ClusterEncoding = serde_json::from_str("\"binary\"").unwrap();
            assert_eq!(binary_enc, ClusterEncoding::binary);
            let json_enc: ClusterEncoding = serde_json::from_str("\"json\"").unwrap();
            assert_eq!(json_enc, ClusterEncoding::json);
            let msgpack_enc: ClusterEncoding = serde_json::from_str("\"msgpack\"").unwrap();
            assert_eq!(msgpack_enc, ClusterEncoding::msgpack);
        }

        #[test]
        fn test_cluster_encoding_ordering() {
            assert!(ClusterEncoding::binary < ClusterEncoding::json);
            assert!(ClusterEncoding::json < ClusterEncoding::msgpack);
        }

        #[test]
        fn test_cluster_encoding_equality() {
            assert_eq!(ClusterEncoding::binary, ClusterEncoding::binary);
            assert_ne!(ClusterEncoding::binary, ClusterEncoding::json);
            assert_ne!(ClusterEncoding::json, ClusterEncoding::msgpack);
        }

        #[test]
        fn test_cluster_encoding_clone() {
            let encoding = ClusterEncoding::json;
            let cloned = encoding.clone();
            assert_eq!(encoding, cloned);
        }

        #[test]
        fn test_cluster_encoding_debug() {
            let encoding = ClusterEncoding::binary;
            let debug_str = format!("{:?}", encoding);
            assert_eq!(debug_str, "binary");
        }
    }

    mod cluster_mode_tests {
        use crate::config::enums::cluster_mode::ClusterMode;

        #[test]
        fn test_cluster_mode_default() {
            let mode = ClusterMode::default();
            assert_eq!(mode, ClusterMode::standalone);
        }

        #[test]
        fn test_cluster_mode_serialization() {
            let standalone_mode = ClusterMode::standalone;
            let serialized = serde_json::to_string(&standalone_mode).unwrap();
            assert_eq!(serialized, "\"standalone\"");
            let master_mode = ClusterMode::master;
            let serialized = serde_json::to_string(&master_mode).unwrap();
            assert_eq!(serialized, "\"master\"");
            let slave_mode = ClusterMode::slave;
            let serialized = serde_json::to_string(&slave_mode).unwrap();
            assert_eq!(serialized, "\"slave\"");
        }

        #[test]
        fn test_cluster_mode_deserialization() {
            let standalone_mode: ClusterMode = serde_json::from_str("\"standalone\"").unwrap();
            assert_eq!(standalone_mode, ClusterMode::standalone);
            let master_mode: ClusterMode = serde_json::from_str("\"master\"").unwrap();
            assert_eq!(master_mode, ClusterMode::master);
            let slave_mode: ClusterMode = serde_json::from_str("\"slave\"").unwrap();
            assert_eq!(slave_mode, ClusterMode::slave);
        }

        #[test]
        fn test_cluster_mode_ordering() {
            assert!(ClusterMode::standalone < ClusterMode::master);
            assert!(ClusterMode::master < ClusterMode::slave);
        }

        #[test]
        fn test_cluster_mode_equality() {
            assert_eq!(ClusterMode::standalone, ClusterMode::standalone);
            assert_ne!(ClusterMode::standalone, ClusterMode::master);
            assert_ne!(ClusterMode::master, ClusterMode::slave);
        }

        #[test]
        fn test_cluster_mode_clone() {
            let mode = ClusterMode::master;
            let cloned = mode.clone();
            assert_eq!(mode, cloned);
        }

        #[test]
        fn test_cluster_mode_debug() {
            let mode = ClusterMode::standalone;
            let debug_str = format!("{:?}", mode);
            assert_eq!(debug_str, "standalone");
        }
    }

    /// The `TRACKER__CLUSTER`, `TRACKER__CLUSTER_ENCODING`, `DATABASE__ENGINE` and `CACHE__ENGINE`
    /// overrides parse through `ValueEnum`; they must accept exactly the lowercase variant names
    /// the hand-written matches did, case-sensitively.
    mod env_value_enum_tests {
        use crate::cache::enums::cache_engine::CacheEngine;
        use crate::config::enums::cluster_encoding::ClusterEncoding;
        use crate::config::enums::cluster_mode::ClusterMode;
        use crate::database::enums::database_drivers::DatabaseDrivers;
        use clap::ValueEnum;

        #[test]
        fn test_env_enum_names() {
            assert_eq!(ClusterMode::from_str("standalone", false), Ok(ClusterMode::standalone));
            assert_eq!(ClusterMode::from_str("master", false), Ok(ClusterMode::master));
            assert_eq!(ClusterMode::from_str("slave", false), Ok(ClusterMode::slave));
            assert!(ClusterMode::from_str("Master", false).is_err());
            assert_eq!(ClusterEncoding::from_str("binary", false), Ok(ClusterEncoding::binary));
            assert_eq!(ClusterEncoding::from_str("json", false), Ok(ClusterEncoding::json));
            assert_eq!(ClusterEncoding::from_str("msgpack", false), Ok(ClusterEncoding::msgpack));
            assert_eq!(DatabaseDrivers::from_str("sqlite3", false), Ok(DatabaseDrivers::sqlite3));
            assert_eq!(DatabaseDrivers::from_str("mysql", false), Ok(DatabaseDrivers::mysql));
            assert_eq!(DatabaseDrivers::from_str("pgsql", false), Ok(DatabaseDrivers::pgsql));
            assert!(DatabaseDrivers::from_str("MySQL", false).is_err());
            assert_eq!(CacheEngine::from_str("redis", false), Ok(CacheEngine::redis));
            assert_eq!(CacheEngine::from_str("memcache", false), Ok(CacheEngine::memcache));
        }
    }

    mod ip_range_tests {
        use crate::config::structs::ip_range::IpRange;
        use std::net::IpAddr;

        fn ip(text: &str) -> IpAddr {
            text.parse().unwrap()
        }

        #[test]
        fn test_ip_range_contains() {
            let v4: IpRange = "173.245.48.0/20".parse().unwrap();
            assert!(v4.contains(ip("173.245.48.0")));
            assert!(v4.contains(ip("173.245.63.255")));
            assert!(v4.contains(ip("::ffff:173.245.50.1")), "a dual-stack socket reports IPv4 senders mapped");
            assert!(!v4.contains(ip("173.245.64.0")));
            assert!(!v4.contains(ip("2400:cb00::1")));
            let v6: IpRange = "2400:cb00::/32".parse().unwrap();
            assert!(v6.contains(ip("2400:cb00:ffff::1")));
            assert!(!v6.contains(ip("2400:cb01::1")));
            let single: IpRange = "127.0.0.1".parse().unwrap();
            assert!(single.contains(ip("127.0.0.1")) && !single.contains(ip("127.0.0.2")));
            let everything: IpRange = "0.0.0.0/0".parse().unwrap();
            assert!(everything.contains(ip("198.51.100.1")));
        }

        #[test]
        fn test_ip_range_text() {
            for text in ["127.0.0.1", "10.0.0.0/8", "::1", "2400:cb00::/32", "0.0.0.0/0"] {
                assert_eq!(text.parse::<IpRange>().unwrap().to_string(), text);
            }
            for bad in ["", "10.0.0.0/33", "::/129", "10.0.0.0/", "10.0.0/8", "example.com"] {
                assert!(bad.parse::<IpRange>().is_err(), "{bad:?} must be refused");
            }
        }
    }
}