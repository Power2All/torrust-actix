use crate::structs::Cli;
use crate::tracker::structs::torrent_tracker::TorrentTracker;
use log::{
    error,
    info
};
use serde::Serialize;
use std::process::exit;
use std::sync::Arc;

/// Serialises `value` as JSON into `path`, owner-only (keys and users hold passkeys), panicking
/// when that fails.
fn write_json(path: &str, value: &impl Serialize, what: &str)
{
    info!("[EXPORT] Exporting {what} to file {path}");
    let data = serde_json::to_vec(value)
        .unwrap_or_else(|_| panic!("[EXPORT] Failed to serialize {what}"));
    if let Err(error) = crate::common::common::write_private(path, &data) {
        error!("[EXPORT] The {what} file {path} could not be generated!");
        panic!("[EXPORT] {error}")
    }
    info!("[EXPORT] The {what} have been exported");
}

impl TorrentTracker {
    /// Handles the `--export` CLI command: dumps the tracker's current in-memory torrents,
    /// whitelist, blacklist, keys and users to JSON files.
    pub async fn export(&self, args: &Cli, tracker: Arc<TorrentTracker>)
    {
        info!("[EXPORT] Requesting to export data");
        let config = &tracker.config.tracker_config;
        write_json(&args.export_file_torrents, &tracker.torrents_sharding.get_all_content(), "torrents");
        if config.whitelist_enabled {
            write_json(&args.export_file_whitelists, &tracker.whitelist.get(), "whitelists");
        }
        if config.blacklist_enabled {
            write_json(&args.export_file_blacklists, &tracker.blacklist.get(), "blacklists");
        }
        if config.keys_enabled {
            write_json(&args.export_file_keys, &tracker.get_keys(), "keys");
        }
        if config.users_enabled {
            write_json(&args.export_file_users, &tracker.get_users(), "users");
        }
        info!("[EXPORT] Exporting of data completed");
        exit(0)
    }
}
