use crate::structs::Cli;
use crate::tracker::enums::updates_action::UpdatesAction;
use crate::tracker::structs::info_hash::InfoHash;
use crate::tracker::structs::torrent_counts::TorrentCounts;
use crate::tracker::structs::torrent_tracker::TorrentTracker;
use crate::tracker::structs::user_entry_item::UserEntryItem;
use crate::tracker::structs::user_id::UserId;
use log::{
    error,
    info,
    warn
};
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;
use std::process::exit;
use std::sync::Arc;

/// Reads and parses one import file, panicking when it is missing or malformed.
fn read_json<T: DeserializeOwned>(path: &str, what: &str) -> T
{
    info!("[IMPORT] Importing {what} to memory {path}");
    let data = fs::read(path)
        .unwrap_or_else(|error| {
            error!("[IMPORT] The {what} file {path} could not be imported!");
            panic!("[IMPORT] {error}")
        });
    serde_json::from_slice(&data)
        .unwrap_or_else(|error| panic!("[IMPORT] Failed to parse {what} JSON: {error}"))
}

impl TorrentTracker {
    /// Handles the `--import` CLI command: loads torrents, whitelist, blacklist, keys and users
    /// from the JSON files `--export` writes into the tracker and persists them.
    pub async fn import(&self, args: &Cli, tracker: Arc<TorrentTracker>)
    {
        info!("[IMPORT] Requesting to import data");
        let config = &tracker.config.tracker_config;
        let torrents: BTreeMap<InfoHash, Value> = read_json(&args.import_file_torrents, "torrents");
        for (info_hash, value) in torrents {
            let completed = value["completed"].as_u64()
                .expect("[IMPORT] 'completed' field doesn't exist or is missing!")
                .min(i64::MAX as u64);
            tracker.add_torrent_update(info_hash, TorrentCounts {
                completed,
                ..Default::default()
            }, UpdatesAction::Add);
        }
        tracker.save_torrent_updates(Arc::clone(&tracker)).await
            .expect("[IMPORT] Unable to save torrents to the database!");
        if config.whitelist_enabled {
            let whitelist: Vec<InfoHash> = read_json(&args.import_file_whitelists, "whitelists");
            for info_hash in whitelist {
                tracker.whitelist.add_update(info_hash, UpdatesAction::Add);
            }
            tracker.whitelist.save_updates(&tracker, async |updates| tracker.sqlx.save_whitelist(Arc::clone(&tracker), updates).await).await
                .expect("[IMPORT] Unable to save whitelist to the database!");
        }
        if config.blacklist_enabled {
            let blacklist: Vec<InfoHash> = read_json(&args.import_file_blacklists, "blacklists");
            for info_hash in blacklist {
                tracker.blacklist.add_update(info_hash, UpdatesAction::Add);
            }
            tracker.blacklist.save_updates(&tracker, async |updates| tracker.sqlx.save_blacklist(Arc::clone(&tracker), updates).await).await
                .expect("[IMPORT] Unable to save blacklist to the database!");
        }
        if config.keys_enabled {
            let keys: BTreeMap<InfoHash, i64> = read_json(&args.import_file_keys, "keys");
            for (hash, timeout) in keys {
                tracker.add_key_update(hash, timeout, UpdatesAction::Add);
            }
            tracker.save_key_updates(Arc::clone(&tracker)).await
                .expect("[IMPORT] Unable to save keys to the database!");
        }
        if config.users_enabled {
            let users: BTreeMap<UserId, UserEntryItem> = read_json(&args.import_file_users, "users");
            for (user_hash, user_entry) in users {
                if user_entry.user_id.is_some_and(|id| id > i64::MAX as u64) {
                    warn!("[IMPORT] Skipping user {user_hash}: its id does not fit the database");
                    continue;
                }
                tracker.add_user_update(user_hash, user_entry.bounded(), UpdatesAction::Add);
            }
            tracker.save_user_updates(Arc::clone(&tracker)).await
                .expect("[IMPORT] Unable to save users to the database!");
        }
        info!("[IMPORT] Importing of data completed");
        exit(0)
    }
}
