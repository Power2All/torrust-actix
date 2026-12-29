use crate::cache::structs::cache_connector::CacheConnector;
use crate::config::structs::configuration::Configuration;
use crate::database::structs::database_connector::DatabaseConnector;
use crate::ssl::structs::certificate_store::CertificateStore;
use crate::stats::structs::stats_atomics::StatsAtomics;
use crate::stats::enums::stats_event::StatsEvent;
use crate::tracker::structs::info_hash_list::InfoHashList;
use crate::tracker::structs::torrent_tracker::TorrentTracker;
use log::{
    info,
    warn
};
use parking_lot::RwLock;
use std::collections::HashMap;
use std::sync::atomic::AtomicI64;
use std::sync::Arc;

impl TorrentTracker {
    /// Creates the central tracker state: connects to the configured database (optionally
    /// creating its schema) and cache backend, and initialises empty swarm/user/key tables
    /// and statistics.
    pub async fn new(config: Arc<Configuration>, create_database: bool) -> TorrentTracker
    {
        let cache = if let Some(ref cache_config) = config.cache {
            if cache_config.enabled {
                match CacheConnector::new(cache_config).await {
                    Ok(connector) => {
                        info!("[Cache] Successfully connected to {} cache", match cache_config.engine {
                            crate::cache::enums::cache_engine::CacheEngine::redis => "Redis",
                            crate::cache::enums::cache_engine::CacheEngine::memcache => "Memcache",
                        });
                        Some(connector)
                    }
                    Err(e) => {
                        warn!("[Cache] Failed to connect to cache: {e}. Continuing without cache.");
                        None
                    }
                }
            } else {
                info!("[Cache] Cache is disabled in configuration");
                None
            }
        } else {
            None
        };
        let stats = Arc::new(StatsAtomics {
            started: AtomicI64::new(crate::common::common::current_time().cast_signed()),
            ..Default::default()
        });
        TorrentTracker {
            config: config.clone(),
            cache,
            certificate_store: Arc::new(CertificateStore::new()),
            torrents_sharding: Arc::new(Default::default()),
            torrents_updates: Arc::new(Default::default()),
            whitelist: InfoHashList::new("whitelist", Arc::clone(&stats), StatsEvent::Whitelist, StatsEvent::WhitelistUpdates),
            blacklist: InfoHashList::new("blacklist", Arc::clone(&stats), StatsEvent::Blacklist, StatsEvent::BlacklistUpdates),
            keys: Default::default(),
            keys_updates: Arc::new(RwLock::new(HashMap::new())),
            stats,
            users: Default::default(),
            users_key_index: Default::default(),
            users_updates: Default::default(),
            sqlx: DatabaseConnector::new(config.clone(), create_database).await,
        }
    }
}