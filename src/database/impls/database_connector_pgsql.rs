use crate::common::common::hash_id;
use crate::config::structs::configuration::Configuration;
use crate::config::structs::database_structure_config_hash_list::DatabaseStructureConfigHashList;
use crate::database::database::{
    redact_dsn,
    build_delete_hash_query,
    build_insert_ignore_hash_query,
    build_select_hash_query,
    build_update_ignore_query,
    build_upsert_query,
    format_hash_value,
    limit_offset
};
use crate::database::enums::database_drivers::DatabaseDrivers;
use crate::database::structs::database_connector::DatabaseConnector;
use crate::database::structs::database_connector_pgsql::DatabaseConnectorPgSQL;
use crate::stats::enums::stats_event::StatsEvent;
use crate::tracker::enums::updates_action::UpdatesAction;
use crate::tracker::structs::info_hash::InfoHash;
use crate::tracker::structs::info_hash_list::InfoHashList;
use crate::tracker::structs::torrent_entry::TorrentEntry;
use crate::tracker::structs::torrent_counts::TorrentCounts;
use crate::tracker::structs::torrent_tracker::TorrentTracker;
use crate::tracker::structs::user_entry_item::UserEntryItem;
use crate::tracker::structs::user_id::UserId;
use futures_util::TryStreamExt;
use log::{
    error,
    info,
    warn
};
use sqlx::postgres::{
    PgConnectOptions,
    PgPoolOptions,
    PgRow
};
use sqlx::{
    ConnectOptions,
    Error,
    Pool,
    Postgres,
    Row,
    Transaction
};
use std::collections::BTreeMap;
use std::process::exit;
use std::str::FromStr;
use std::sync::Arc;
use std::time::Duration;

const ENGINE: DatabaseDrivers = DatabaseDrivers::pgsql;
const LOG_PREFIX: &str = "[PgSQL]";

/// Reads an integer column as `i64` whether it is `bigint` or `integer`: sqlx only decodes an exact
/// PostgreSQL type match, and the timestamp columns were `integer` until `--migrate-database`.
fn get_i64(row: &PgRow, column: &str) -> i64 {
    row.try_get(column).unwrap_or_else(|_| i64::from(row.get::<i32, _>(column)))
}

impl DatabaseConnectorPgSQL {
    /// Opens a PostgreSQL connection pool from the DSN with statement logging enabled
    /// (schema creation happens in [`Self::database_connector`] when requested).
    ///
    /// # Errors
    ///
    /// Returns the underlying `sqlx` error when the database operation fails.
    pub async fn create(dsl: &str) -> Result<Pool<Postgres>, Error> {
        let options = PgConnectOptions::from_str(dsl)?
            .log_statements(log::LevelFilter::Debug)
            .log_slow_statements(log::LevelFilter::Debug, Duration::from_secs(1));
        PgPoolOptions::new().connect_with(options).await
    }

    /// Opens the PostgreSQL connection pool from the configured path/DSN, optionally
    /// creating the schema first.
    ///
    /// # Panics / exit
    ///
    /// Exits the process when the connection cannot be established.
    pub async fn database_connector(
        config: Arc<Configuration>,
        create_database: bool,
    ) -> DatabaseConnector {
        let pgsql_connect =
            DatabaseConnectorPgSQL::create(config.database.clone().path.as_str()).await;
        if let Err(pgsql_connect) = pgsql_connect {
            error!(
                "{} Unable to connect to PgSQL on DSN {}",
                LOG_PREFIX,
                redact_dsn(&config.database.path)
            );
            error!("{LOG_PREFIX} Message: {pgsql_connect}");
            exit(1);
        }
        let backend = DatabaseConnectorPgSQL {
            pool: pgsql_connect.unwrap(),
        };
        if create_database {
            let pool = &backend.pool;
            info!("[BOOT] Database creation triggered for PgSQL.");
            let ts = &config.database_structure.torrents;
            let hash_type = if ts.bin_type_infohash { "bytea" } else { "character(40)" };
            info!("[BOOT PgSQL] Creating table {}", ts.table_name);
            let query = format!(
                "CREATE TABLE IF NOT EXISTS public.{} ({} {} NOT NULL, {} integer NOT NULL DEFAULT 0, {} integer NOT NULL DEFAULT 0, {} bigint NOT NULL DEFAULT 0, CONSTRAINT torrents_pkey PRIMARY KEY ({})) TABLESPACE pg_default",
                ts.table_name, ts.column_infohash, hash_type, ts.column_seeds, ts.column_peers, ts.column_completed, ts.column_infohash
            );
            if let Err(e) = sqlx::query(sqlx::AssertSqlSafe(query)).execute(pool).await {
                error!("{LOG_PREFIX} Failed to create table {}: {e}", ts.table_name);
                exit(1);
            }
            let ws = &config.database_structure.whitelist;
            let hash_type = if ws.bin_type_infohash { "bytea" } else { "character(40)" };
            info!("[BOOT PgSQL] Creating table {}", ws.table_name);
            let query = format!(
                "CREATE TABLE IF NOT EXISTS public.{} ({} {} NOT NULL, CONSTRAINT whitelist_pkey PRIMARY KEY ({})) TABLESPACE pg_default",
                ws.table_name, ws.column_infohash, hash_type, ws.column_infohash
            );
            if let Err(e) = sqlx::query(sqlx::AssertSqlSafe(query)).execute(pool).await {
                error!("{LOG_PREFIX} Failed to create table {}: {e}", ws.table_name);
                exit(1);
            }
            let bs = &config.database_structure.blacklist;
            let hash_type = if bs.bin_type_infohash { "bytea" } else { "character(40)" };
            info!("[BOOT PgSQL] Creating table {}", bs.table_name);
            let query = format!(
                "CREATE TABLE IF NOT EXISTS public.{} ({} {} NOT NULL, CONSTRAINT blacklist_pkey PRIMARY KEY ({})) TABLESPACE pg_default",
                bs.table_name, bs.column_infohash, hash_type, bs.column_infohash
            );
            if let Err(e) = sqlx::query(sqlx::AssertSqlSafe(query)).execute(pool).await {
                error!("{LOG_PREFIX} Failed to create table {}: {e}", bs.table_name);
                exit(1);
            }
            let ks = &config.database_structure.keys;
            let hash_type = if ks.bin_type_hash { "bytea" } else { "character(40)" };
            info!("[BOOT PgSQL] Creating table {}", ks.table_name);
            let query = format!(
                "CREATE TABLE IF NOT EXISTS public.{} ({} {} NOT NULL, {} bigint NOT NULL DEFAULT 0, CONSTRAINT keys_pkey PRIMARY KEY ({})) TABLESPACE pg_default",
                ks.table_name, ks.column_hash, hash_type, ks.column_timeout, ks.column_hash
            );
            if let Err(e) = sqlx::query(sqlx::AssertSqlSafe(query)).execute(pool).await {
                error!("{LOG_PREFIX} Failed to create table {}: {e}", ks.table_name);
                exit(1);
            }
            let us = &config.database_structure.users;
            let key_type = if us.bin_type_key { "bytea" } else { "character(40)" };
            info!("[BOOT PgSQL] Creating table {}", us.table_name);
            let (id_col, id_type, pk_col) = if us.id_uuid {
                (&us.column_uuid, "character(36)", "uuid_pkey")
            } else {
                (&us.column_id, "bigserial", "id_pkey")
            };
            let query = format!(
                "CREATE TABLE IF NOT EXISTS public.{} ({} {} NOT NULL, {} {} NOT NULL, {} bigint NOT NULL DEFAULT 0, {} bigint NOT NULL DEFAULT 0, {} bigint NOT NULL DEFAULT 0, {} smallint NOT NULL DEFAULT 0, {} bigint NOT NULL DEFAULT 0, CONSTRAINT {} PRIMARY KEY ({})) TABLESPACE pg_default",
                us.table_name, id_col, id_type, us.column_key, key_type, us.column_uploaded, us.column_downloaded, us.column_completed, us.column_active, us.column_updated, pk_col, id_col
            );
            if let Err(e) = sqlx::query(sqlx::AssertSqlSafe(query)).execute(pool).await {
                error!("{LOG_PREFIX} Failed to create table {}: {e}", us.table_name);
                exit(1);
            }
            info!("[BOOT] Created the database and tables, restart without the parameter to start the app.");
        }
        DatabaseConnector::PgSQL(backend)
    }

    /// Loads all persisted torrents in pages into the tracker; returns `(torrents, completed)` counts.
    ///
    /// # Errors
    ///
    /// Returns the underlying `sqlx` error when the database operation fails.
    pub async fn load_torrents(&self, tracker: Arc<TorrentTracker>) -> Result<(u64, u64), Error> {
        let mut start = 0u64;
        let length = 100_000_u64;
        let mut torrents = 0u64;
        let mut completed = 0u64;
        let structure = &tracker.config.database_structure.torrents;
        let is_binary = structure.bin_type_infohash;
        loop {
            let query = build_select_hash_query(
                ENGINE,
                &structure.table_name,
                &structure.column_infohash,
                &[&structure.column_completed],
                is_binary,
                start,
                length,
            );
            let mut rows = sqlx::query(sqlx::AssertSqlSafe(query)).fetch(&self.pool);
            while let Some(result) = rows.try_next().await? {
                let info_hash: [u8; 20] = if is_binary {
                    let raw: &[u8] = result.get(structure.column_infohash.as_str());
                    <[u8; 20]>::try_from(&raw[0..20]).unwrap()
                } else {
                    let text: String = result.get(structure.column_infohash.as_str());
                    <[u8; 20]>::try_from(&hex::decode(text).unwrap()[0..20]).unwrap()
                };
                let completed_count: i64 = result.get::<Option<i64>, _>(structure.column_completed.as_str()).unwrap_or(0);
                tracker.add_torrent(
                    InfoHash(info_hash),
                    TorrentEntry { completed: completed_count as u64, ..TorrentEntry::new() },
                );
                torrents += 1;
                completed += completed_count as u64;
            }
            start += length;
            if torrents < start {
                break;
            }
            info!("{LOG_PREFIX} Loaded {torrents} torrents");
        }
        tracker.set_stats(StatsEvent::Completed, completed as i64);
        info!(
            "{LOG_PREFIX} Loaded {torrents} torrents with {completed} completed"
        );
        Ok((torrents, completed))
    }

    /// Persists a batch of torrent updates (insert/update or delete per `UpdatesAction`),
    /// committing every `chunk_size` rows so locks on the torrents table stay short.
    ///
    /// # Errors
    ///
    /// Returns the underlying `sqlx` error when the database operation fails.
    pub async fn save_torrents(
        &self,
        tracker: Arc<TorrentTracker>,
        torrents: &BTreeMap<InfoHash, (TorrentCounts, UpdatesAction)>,
    ) -> Result<(), Error> {
        let mut transaction = self.pool.begin().await?;
        let mut handled = 0u64;
        let structure = &tracker.config.database_structure.torrents;
        let db_config = &tracker.config.database;
        let is_binary = structure.bin_type_infohash;
        let chunk_size = db_config.chunk_size;
        let mut in_chunk = 0u64;
        for (info_hash, (counts, updates_action)) in torrents {
            handled += 1;
            let hash_str = info_hash.to_string();
            match updates_action {
                UpdatesAction::Remove => {
                    if db_config.remove_action {
                        let query = build_delete_hash_query(
                            ENGINE,
                            &structure.table_name,
                            &structure.column_infohash,
                            &hash_str,
                            is_binary,
                        );
                        sqlx::query(sqlx::AssertSqlSafe(query)).execute(&mut *transaction).await?;
                    }
                }
                UpdatesAction::Add => {
                    if db_config.insert_vacant {
                        if db_config.update_peers {
                            let query = build_upsert_query(
                                ENGINE,
                                &structure.table_name,
                                &structure.column_infohash,
                                &[
                                    (&structure.column_seeds, &counts.seeds_ipv4.to_string()),
                                    (&structure.column_peers, &counts.peers_ipv4.to_string()),
                                ],
                                &[&structure.column_seeds, &structure.column_peers],
                                &format_hash_value(ENGINE, &hash_str, is_binary),
                            );
                            sqlx::query(sqlx::AssertSqlSafe(query)).execute(&mut *transaction).await?;
                        }
                        if db_config.update_completed {
                            let query = build_upsert_query(
                                ENGINE,
                                &structure.table_name,
                                &structure.column_infohash,
                                &[(&structure.column_completed, &counts.completed.to_string())],
                                &[&structure.column_completed],
                                &format_hash_value(ENGINE, &hash_str, is_binary),
                            );
                            sqlx::query(sqlx::AssertSqlSafe(query)).execute(&mut *transaction).await?;
                        }
                    } else {
                        if db_config.update_peers {
                            let query = build_update_ignore_query(
                                ENGINE,
                                &structure.table_name,
                                &structure.column_infohash,
                                &[
                                    (&structure.column_seeds, &counts.seeds_ipv4.to_string()),
                                    (&structure.column_peers, &counts.peers_ipv4.to_string()),
                                ],
                                &format_hash_value(ENGINE, &hash_str, is_binary),
                            );
                            sqlx::query(sqlx::AssertSqlSafe(query)).execute(&mut *transaction).await?;
                        }
                        if db_config.update_completed {
                            let query = build_update_ignore_query(
                                ENGINE,
                                &structure.table_name,
                                &structure.column_infohash,
                                &[(&structure.column_completed, &counts.completed.to_string())],
                                &format_hash_value(ENGINE, &hash_str, is_binary),
                            );
                            sqlx::query(sqlx::AssertSqlSafe(query)).execute(&mut *transaction).await?;
                        }
                    }
                }
            }
            if (handled as f64 / 1000f64).fract() == 0.0 || torrents.len() as u64 == handled {
                info!("{LOG_PREFIX} Handled {handled} torrents");
            }
            transaction = self.commit_chunk(transaction, &mut in_chunk, chunk_size).await?;
        }
        info!("{LOG_PREFIX} Handled {handled} torrents");
        transaction.commit().await
    }

    /// Loads a persisted whitelist or blacklist table in pages into `list`; returns the number of entries.
    ///
    /// # Errors
    ///
    /// Returns the underlying `sqlx` error when the database operation fails.
    pub async fn load_hash_list(&self, structure: &DatabaseStructureConfigHashList, list: &InfoHashList, label: &str) -> Result<u64, Error> {
        let mut start = 0u64;
        let length = 100_000_u64;
        let mut hashes = 0u64;
        let is_binary = structure.bin_type_infohash;
        loop {
            let query = build_select_hash_query(
                ENGINE,
                &structure.table_name,
                &structure.column_infohash,
                &[],
                is_binary,
                start,
                length,
            );
            let mut rows = sqlx::query(sqlx::AssertSqlSafe(query)).fetch(&self.pool);
            while let Some(result) = rows.try_next().await? {
                let info_hash: [u8; 20] = if is_binary {
                    let raw: &[u8] = result.get(structure.column_infohash.as_str());
                    <[u8; 20]>::try_from(&raw[0..20]).unwrap()
                } else {
                    let text: String = result.get(structure.column_infohash.as_str());
                    <[u8; 20]>::try_from(&hex::decode(text).unwrap()[0..20]).unwrap()
                };
                list.add(InfoHash(info_hash));
                hashes += 1;
            }
            start += length;
            if hashes < start {
                break;
            }
            info!("{LOG_PREFIX} Handled {hashes} {label} torrents");
        }
        info!("{LOG_PREFIX} Handled {hashes} {label} torrents");
        Ok(hashes)
    }

    /// Persists whitelist or blacklist additions/removals in a single transaction; returns the rows written.
    ///
    /// # Errors
    ///
    /// Returns the underlying `sqlx` error when the database operation fails.
    pub async fn save_hash_list(
        &self,
        structure: &DatabaseStructureConfigHashList,
        remove_action: bool,
        updates: &[(InfoHash, UpdatesAction)],
        label: &str,
    ) -> Result<u64, Error> {
        let mut transaction = self.pool.begin().await?;
        let mut handled = 0u64;
        let is_binary = structure.bin_type_infohash;
        for (info_hash, updates_action) in updates {
            handled += 1;
            let hash_str = info_hash.to_string();
            match updates_action {
                UpdatesAction::Remove => {
                    if remove_action {
                        let query = build_delete_hash_query(
                            ENGINE,
                            &structure.table_name,
                            &structure.column_infohash,
                            &hash_str,
                            is_binary,
                        );
                        sqlx::query(sqlx::AssertSqlSafe(query)).execute(&mut *transaction).await?;
                    }
                }
                UpdatesAction::Add => {
                    let query = build_insert_ignore_hash_query(
                        ENGINE,
                        &structure.table_name,
                        &structure.column_infohash,
                        &hash_str,
                        is_binary,
                    );
                    sqlx::query(sqlx::AssertSqlSafe(query)).execute(&mut *transaction).await?;
                }
            }
            if (handled as f64 / 1000f64).fract() == 0.0 {
                info!("{LOG_PREFIX} Handled {handled} {label} torrents");
            }
        }
        info!("{LOG_PREFIX} Handled {handled} {label} torrents");
        transaction.commit().await?;
        Ok(handled)
    }

    /// Loads the persisted announce keys in pages into the tracker; returns the number of entries.
    ///
    /// # Errors
    ///
    /// Returns the underlying `sqlx` error when the database operation fails.
    pub async fn load_keys(&self, tracker: Arc<TorrentTracker>) -> Result<u64, Error> {
        let mut start = 0u64;
        let length = 100_000_u64;
        let mut hashes = 0u64;
        let structure = &tracker.config.database_structure.keys;
        let is_binary = structure.bin_type_hash;
        loop {
            let query = build_select_hash_query(
                ENGINE,
                &structure.table_name,
                &structure.column_hash,
                &[&structure.column_timeout],
                is_binary,
                start,
                length,
            );
            let mut rows = sqlx::query(sqlx::AssertSqlSafe(query)).fetch(&self.pool);
            while let Some(result) = rows.try_next().await? {
                let hash: [u8; 20] = if is_binary {
                    let raw: &[u8] = result.get(structure.column_hash.as_str());
                    <[u8; 20]>::try_from(&raw[0..20]).unwrap()
                } else {
                    let text: String = result.get(structure.column_hash.as_str());
                    <[u8; 20]>::try_from(&hex::decode(text).unwrap()[0..20]).unwrap()
                };
                let timeout = get_i64(&result, structure.column_timeout.as_str());
                tracker.add_key_absolute(InfoHash(hash), timeout);
                hashes += 1;
            }
            start += length;
            if hashes < start {
                break;
            }
            info!("{LOG_PREFIX} Handled {hashes} keys");
        }
        info!("{LOG_PREFIX} Handled {hashes} keys");
        Ok(hashes)
    }

    /// Persists announce-key additions/removals with expiry timestamps in a single transaction.
    ///
    /// # Errors
    ///
    /// Returns the underlying `sqlx` error when the database operation fails.
    pub async fn save_keys(
        &self,
        tracker: Arc<TorrentTracker>,
        keys: BTreeMap<InfoHash, (i64, UpdatesAction)>,
    ) -> Result<u64, Error> {
        let mut transaction = self.pool.begin().await?;
        let mut handled = 0u64;
        let structure = &tracker.config.database_structure.keys;
        let is_binary = structure.bin_type_hash;
        for (hash, (timeout, update_action)) in &keys {
            handled += 1;
            let hash_str = hash.to_string();
            match update_action {
                UpdatesAction::Remove => {
                    if tracker.config.database.remove_action {
                        let query = build_delete_hash_query(
                            ENGINE,
                            &structure.table_name,
                            &structure.column_hash,
                            &hash_str,
                            is_binary,
                        );
                        sqlx::query(sqlx::AssertSqlSafe(query)).execute(&mut *transaction).await?;
                    }
                }
                UpdatesAction::Add => {
                    let query = build_upsert_query(
                        ENGINE,
                        &structure.table_name,
                        &structure.column_hash,
                        &[(&structure.column_timeout, &timeout.to_string())],
                        &[&structure.column_timeout],
                        &format_hash_value(ENGINE, &hash_str, is_binary),
                    );
                    sqlx::query(sqlx::AssertSqlSafe(query)).execute(&mut *transaction).await?;
                }
            }
            if (handled as f64 / 1000f64).fract() == 0.0 {
                info!("{LOG_PREFIX} Handled {handled} keys");
            }
        }
        info!("{LOG_PREFIX} Handled {handled} keys");
        transaction.commit().await?;
        Ok(handled)
    }

    /// Loads the persisted users in pages into the tracker; returns the number of entries.
    ///
    /// # Errors
    ///
    /// Returns the underlying `sqlx` error when the database operation fails.
    pub async fn load_users(&self, tracker: Arc<TorrentTracker>) -> Result<u64, Error> {
        let mut start = 0u64;
        let length = 100_000_u64;
        let mut hashes = 0u64;
        let structure = &tracker.config.database_structure.users;
        let is_uuid = structure.id_uuid;
        let is_binary_key = structure.bin_type_key;
        loop {
            let id_col = if is_uuid { &structure.column_uuid } else { &structure.column_id };
            let key_select = if is_binary_key {
                format!("encode({}, 'hex') AS {}", structure.column_key, structure.column_key)
            } else {
                structure.column_key.clone()
            };
            let query = format!(
                "SELECT {}, {}, {}, {}, {}, {}, {} FROM {} {}",
                id_col,
                key_select,
                structure.column_uploaded,
                structure.column_downloaded,
                structure.column_completed,
                structure.column_updated,
                structure.column_active,
                structure.table_name,
                limit_offset(ENGINE, start, length)
            );
            // Counts rows returned, not users built: a skipped malformed row must still advance
            // the cursor or the loop stops early and silently drops every later page.
            let mut fetched = 0u64;
            let mut rows = sqlx::query(sqlx::AssertSqlSafe(query)).fetch(&self.pool);
            while let Some(result) = rows.try_next().await? {
                fetched += 1;
                // The API's derivation, so a user loaded from the database and the same user
                // posted over the API land on the same key.
                let hash = if is_uuid {
                    hash_id(&result.get::<String, _>(structure.column_uuid.as_str()))
                } else {
                    hash_id(&result.get::<i64, _>(structure.column_id.as_str()).to_string())
                };
                // A malformed key column would otherwise abort the process at boot; skip the row
                // and let the operator see which user is broken.
                let Ok(user_key) = UserId::from_str(result.get(structure.column_key.as_str())) else {
                    warn!("{LOG_PREFIX} Skipping user with an unparsable key column");
                    continue;
                };
                tracker.add_user(
                    UserId(hash),
                    UserEntryItem {
                        key: user_key,
                        user_id: if is_uuid {
                            None
                        } else {
                            Some(result.get::<i64, &str>(structure.column_id.as_str()) as u64)
                        },
                        user_uuid: if is_uuid {
                            Some(result.get(structure.column_uuid.as_str()))
                        } else {
                            None
                        },
                        uploaded: result.get::<i64, &str>(structure.column_uploaded.as_str()) as u64,
                        downloaded: result.get::<i64, &str>(structure.column_downloaded.as_str())
                            as u64,
                        completed: result.get::<i64, &str>(structure.column_completed.as_str())
                            as u64,
                        updated: u64::try_from(get_i64(&result, structure.column_updated.as_str())).unwrap_or(0),
                        active: result.get::<i16, &str>(structure.column_active.as_str()) as u8,
                        torrents_active: Default::default(),
                    },
                );
                hashes += 1;
            }
            if fetched < length {
                break;
            }
            start += length;
            info!("{LOG_PREFIX} Loaded {hashes} users");
        }
        info!("{LOG_PREFIX} Loaded {hashes} users");
        Ok(hashes)
    }

    /// Persists a batch of user updates (upsert or delete per `UpdatesAction`),
    /// committing every `chunk_size` rows so transactions stay short.
    ///
    /// # Errors
    ///
    /// Returns the underlying `sqlx` error when the database operation fails.
    pub async fn save_users(
        &self,
        tracker: Arc<TorrentTracker>,
        users: BTreeMap<UserId, (UserEntryItem, UpdatesAction)>,
    ) -> Result<(), Error> {
        let mut transaction = self.pool.begin().await?;
        let mut handled = 0u64;
        let structure = &tracker.config.database_structure.users;
        let db_config = &tracker.config.database;
        let is_uuid = structure.id_uuid;
        let is_binary_key = structure.bin_type_key;
        let chunk_size = db_config.chunk_size;
        let mut in_chunk = 0u64;
        for (user_entry_item, updates_action) in users.values() {
            handled += 1;
            // Resolve the row identifier once. Rows are addressed by UUID or by numeric id
            // depending on `id_uuid`, and an entry carrying neither (or the other one, after
            // an `id_uuid` flip) gives every branch below nothing to target. Unwrapping it
            // would take the whole process down, since the release profile sets
            // `panic = 'abort'`.
            let (id_col, id_val, id_uuid_raw) = if is_uuid {
                match user_entry_item.user_uuid.as_ref() {
                    Some(uuid) => (&structure.column_uuid, format!("'{uuid}'"), Some(uuid.clone())),
                    None => {
                        warn!("{LOG_PREFIX} Skipping user update with no uuid set");
                        continue;
                    }
                }
            } else {
                match user_entry_item.user_id {
                    Some(user_id) => (&structure.column_id, user_id.to_string(), None),
                    None => {
                        warn!("{LOG_PREFIX} Skipping user update with no id set");
                        continue;
                    }
                }
            };
            match updates_action {
                UpdatesAction::Remove => {
                    if db_config.remove_action {
                        // The UUID is the only identifier that is a string, so it is bound
                        // rather than interpolated: a `DELETE` is the statement least worth
                        // trusting to upstream validation. The numeric id is a `u64` and
                        // cannot render as anything but digits. PostgreSQL will not compare a
                        // text parameter against a bigint column, which is the other reason
                        // only the UUID branch is parameterised.
                        let query = format!(
                            "DELETE FROM {} WHERE {}={}",
                            structure.table_name,
                            id_col,
                            if id_uuid_raw.is_some() { "$1" } else { id_val.as_str() }
                        );
                        let mut statement = sqlx::query(sqlx::AssertSqlSafe(query));
                        if let Some(uuid) = id_uuid_raw {
                            statement = statement.bind(uuid);
                        }
                        statement.execute(&mut *transaction).await?;
                    }
                }
                UpdatesAction::Add => {
                    // Bound on the same terms as the removal path above, so every statement that
                    // carries a user identifier treats the UUID as data rather than as SQL.
                    let id_placeholder = if id_uuid_raw.is_some() { "$1" } else { id_val.as_str() };
                    let key_value = format_hash_value(ENGINE, &user_entry_item.key.to_string(), is_binary_key);
                    let uploaded = user_entry_item.uploaded.to_string();
                    let downloaded = user_entry_item.downloaded.to_string();
                    let completed = user_entry_item.completed.to_string();
                    let active = user_entry_item.active.to_string();
                    let updated = user_entry_item.updated.to_string();
                    let values = [
                        (structure.column_key.as_str(), key_value.as_str()),
                        (structure.column_uploaded.as_str(), uploaded.as_str()),
                        (structure.column_downloaded.as_str(), downloaded.as_str()),
                        (structure.column_completed.as_str(), completed.as_str()),
                        (structure.column_active.as_str(), active.as_str()),
                        (structure.column_updated.as_str(), updated.as_str()),
                    ];
                    let query = if db_config.insert_vacant {
                        build_upsert_query(ENGINE, &structure.table_name, id_col, &values, &values.map(|(column, _)| column), id_placeholder)
                    } else {
                        build_update_ignore_query(ENGINE, &structure.table_name, id_col, &values, id_placeholder)
                    };
                    let mut statement = sqlx::query(sqlx::AssertSqlSafe(query));
                    if let Some(uuid) = id_uuid_raw {
                        statement = statement.bind(uuid);
                    }
                    statement.execute(&mut *transaction).await?;
                }
            }
            if (handled as f64 / 1000f64).fract() == 0.0 || users.len() as u64 == handled {
                info!("{LOG_PREFIX} Handled {handled} users");
            }
            transaction = self.commit_chunk(transaction, &mut in_chunk, chunk_size).await?;
        }
        info!("{LOG_PREFIX} Handled {handled} users");
        transaction.commit().await
    }

    /// Zeroes the seeds and peers columns of every torrent row.
    ///
    /// # Errors
    ///
    /// Returns the underlying `sqlx` error when the database operation fails.
    pub async fn reset_seeds_peers(&self, tracker: Arc<TorrentTracker>) -> Result<(), Error> {
        let mut transaction = self.pool.begin().await?;
        let structure = &tracker.config.database_structure.torrents;
        let query = format!(
            "UPDATE {} SET {}=0, {}=0",
            structure.table_name, structure.column_seeds, structure.column_peers
        );
        // Not behind the dispatcher's `with_retry!`, which logs every other failure, so log here.
        sqlx::query(sqlx::AssertSqlSafe(query)).execute(&mut *transaction).await.inspect_err(|e| error!("{LOG_PREFIX} Error: {e}"))?;
        transaction.commit().await.inspect_err(|e| error!("{LOG_PREFIX} Error: {e}"))
    }

    /// Commits and reopens the transaction every `chunk_size` rows.
    ///
    /// Commits the old transaction *before* opening the new one. The reverse
    /// order held two pool connections at once, so a handful of concurrent sync
    /// tasks could exhaust the pool and fail with an acquire timeout instead of
    /// the real error.
    async fn commit_chunk<'a>(&self, transaction: Transaction<'a, Postgres>, in_chunk: &mut u64, chunk_size: u64) -> Result<Transaction<'a, Postgres>, Error> {
        *in_chunk += 1;
        if chunk_size == 0 || *in_chunk < chunk_size {
            return Ok(transaction);
        }
        transaction.commit().await?;
        *in_chunk = 0;
        self.pool.begin().await
    }
}
