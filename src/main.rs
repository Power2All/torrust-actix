use clap::Parser;
use futures_util::future::{
    join_all,
    try_join_all,
    BoxFuture
};
use futures_util::FutureExt;
use log::{
    error,
    info
};
#[cfg(feature = "deadlock-detection")]
use parking_lot::deadlock;
use sentry::ClientInitGuard;
use std::mem;
use std::net::SocketAddr;
use std::process::exit;
use std::sync::Arc;
use std::time::Duration;
use tokio::runtime::Builder;
use torrust_actix::common::structs::shutdown::Shutdown;
use torrust_actix::api::api::api_service;
use torrust_actix::common::common::{
    current_time,
    init_compression,
    setup_logging,
    udp_check_host_and_port_used
};
use torrust_actix::config::enums::cluster_mode::ClusterMode;
use torrust_actix::config::structs::configuration::Configuration;
use torrust_actix::http::http::{
    http_check_host_and_port_used,
    http_service
};
use torrust_actix::stats::enums::stats_event::StatsEvent;
use torrust_actix::structs::Cli;
use torrust_actix::tracker::structs::torrent_tracker::TorrentTracker;
use torrust_actix::udp::udp::udp_service;
use torrust_actix::websocket::websocket::{
    start_slave_client,
    websocket_master_service
};

fn main() -> std::io::Result<()>
{
    #[allow(deprecated)] // ponytail: rustls 0.23.48 deprecated ring (no post-quantum key exchange); moving to aws-lc-rs drops this
    rustls::crypto::ring::default_provider()
        .install_default()
        .expect("Failed to install ring CryptoProvider");
    let args = Cli::parse();
    let config = match Configuration::load_from_file(args.create_config) {
        Ok(config) => Arc::new(config),
        Err(_) => exit(101)
    };
    setup_logging(&config);
    info!("{} - Version: {}", env!("CARGO_PKG_NAME"), env!("CARGO_PKG_VERSION"));
    init_compression(
        config.tracker_config.rtc_compression_enabled,
        config.tracker_config.rtc_compression_algorithm.clone(),
        config.tracker_config.rtc_compression_level,
    );

    let _sentry_guard: ClientInitGuard;
    if config.sentry_config.enabled {
        // sentry 0.49 made ClientOptions #[non_exhaustive] (no struct literal) and replaced the
        // sample_rate/traces_sample_rate fields with sampling strategies set via these builders.
        // validate_sentry has already range-checked both rates -- the builders panic otherwise.
        let mut sentry_options = sentry::ClientOptions::default()
            .sample_rate(config.sentry_config.sample_rate)
            .traces_sample_rate(config.sentry_config.traces_sample_rate);
        sentry_options.release = sentry::release_name!();
        sentry_options.debug = config.sentry_config.debug;
        sentry_options.max_breadcrumbs = config.sentry_config.max_breadcrumbs;
        sentry_options.attach_stacktrace = config.sentry_config.attach_stacktrace;
        sentry_options.send_default_pii = config.sentry_config.send_default_pii;
        sentry_options.session_mode = sentry::SessionMode::Request;
        sentry_options.auto_session_tracking = true;
        sentry_options.before_send = Some(Arc::new(torrust_actix::utils::sentry_tracing::without_query));
        _sentry_guard = sentry::init((config.sentry_config.dsn.clone(), sentry_options));
    }

    Builder::new_multi_thread()
        .enable_all()
        .build()?
        .block_on(async {
            let tracker = Arc::new(TorrentTracker::new(config.clone(), args.create_database).await);

            if args.create_database {
                tokio::time::sleep(Duration::from_secs(1)).await;
                exit(0);
            }

            if args.migrate_database {
                exit(i32::from(tracker.sqlx.migrate(&config).await.is_err()));
            }

            let tracker_config = tracker.config.tracker_config.clone();
            let db_config = tracker.config.database.clone();
            let db_structure = tracker.config.database_structure.clone();
            let torrents_persistent = db_structure.torrents.persistent.unwrap_or(db_config.persistent);
            let whitelist_persistent = db_structure.whitelist.persistent.unwrap_or(db_config.persistent);
            let blacklist_persistent = db_structure.blacklist.persistent.unwrap_or(db_config.persistent);
            let keys_persistent = db_structure.keys.persistent.unwrap_or(db_config.persistent);
            let users_persistent = db_structure.users.persistent.unwrap_or(db_config.persistent);
            let any_persistent = torrents_persistent || whitelist_persistent || blacklist_persistent || keys_persistent || users_persistent;

            TorrentTracker::load_lists(&tracker).await;
            if db_config.persistent {
                tracker.load_torrents(tracker.clone()).await;
                if db_config.update_peers && !tracker.reset_seeds_peers(tracker.clone()).await {
                    panic!("[RESET SEEDS PEERS] Unable to continue loading");
                }
            } else {
                tracker.set_stats(StatsEvent::Completed, config.tracker_config.total_downloads.cast_signed());
            }

            if args.create_selfsigned { tracker.cert_gen(&args).await; }
            if args.export { tracker.export(&args, tracker.clone()).await; }
            if args.import { tracker.import(&args, tracker.clone()).await; }

            let tokio_core = Builder::new_multi_thread().thread_name("core").worker_threads(9).enable_all().build()?;
            let tokio_shutdown = Shutdown::listen();

            // Only with `--features deadlock-detection`: the detector adds bookkeeping to every
            // lock and unlock, which a production build should not pay for.
            #[cfg(feature = "deadlock-detection")]
            let deadlocks_handler = tokio_shutdown.clone();
            #[cfg(feature = "deadlock-detection")]
            tokio_core.spawn(async move {
                info!("[BOOT] Starting thread for deadlocks...");
                let mut interval = tokio::time::interval(Duration::from_secs(30));
                loop {
                    tokio::select! {
                        _ = interval.tick() => {
                            let deadlocks = deadlock::check_deadlock();
                            if !deadlocks.is_empty() {
                                info!("[DEADLOCK] Found {} deadlocks", deadlocks.len());
                                for (i, threads) in deadlocks.iter().enumerate() {
                                    info!("[DEADLOCK] #{i}");
                                    for t in threads {
                                        info!("[DEADLOCK] Thread ID: {:#?}", t.thread_id());
                                        info!("[DEADLOCK] {:#?}", t.backtrace());
                                        sentry::capture_message(&format!("{:#?}", t.backtrace()), sentry::Level::Error);
                                    }
                                }
                            }
                        }
                        _ = deadlocks_handler.handle() => {
                            info!("[BOOT] Shutting down thread for deadlocks...");
                            return;
                        }
                    }
                }
            });

            // Every API, HTTP(S) tracker and cluster WebSocket server, driven by one task. `join_all`,
            // not `try_join_all`: one server stopping with an error must not cancel the others.
            let mut server_handles = Vec::new();
            let mut server_futures: Vec<BoxFuture<'static, std::io::Result<()>>> = Vec::new();

            for api_server_object in &config.api_server {
                if api_server_object.enabled {
                    http_check_host_and_port_used(&api_server_object.bind_address)?;
                    let address: SocketAddr = api_server_object.bind_address.parse().unwrap();
                    let (handle, future) = api_service(address, tracker.clone(), api_server_object.clone()).await;
                    server_handles.push(handle);
                    server_futures.push(future.boxed());
                }
            }

            for http_server_object in &config.http_server {
                if http_server_object.enabled {
                    http_check_host_and_port_used(&http_server_object.bind_address)?;
                    let address: SocketAddr = http_server_object.bind_address.parse().unwrap();
                    let (handle, future) = http_service(address, tracker.clone(), http_server_object.clone()).await;
                    server_handles.push(handle);
                    server_futures.push(future.boxed());
                }
            }

            let (udp_tx, udp_rx) = tokio::sync::watch::channel(false);
            let mut udp_tokio_threads = Vec::new();
            let mut udp_futures = Vec::new();

            for udp_server_object in &config.udp_server {
                if udp_server_object.enabled {
                    udp_check_host_and_port_used(&udp_server_object.bind_address)?;
                    // The threads that answer requests: `worker_threads` receive and answer on
                    // their own sockets, or work the queue io_uring, RIO or a slave fills.
                    let tokio_udp = Arc::new(Builder::new_multi_thread()
                        .thread_name("udp")
                        .worker_threads(udp_server_object.worker_threads)
                        .enable_all()
                        .build()?);

                    let udp_future = udp_service(udp_server_object, tracker.clone(), udp_rx.clone(), tokio_udp.clone()).await;

                    udp_futures.push(udp_future);
                    udp_tokio_threads.push(tokio_udp);
                }
            }

            for dht_config in config.dht_server.iter().filter(|dht| dht.enabled) {
                // Bound here, so a taken port stops the startup like the other servers' ports.
                let dht_socket = torrust_actix::dht::dht::bind(&dht_config.bind_address)?;
                let hint_listener = if dht_config.peer_hint_address.is_empty() {
                    None
                } else {
                    let port = dht_config.peer_hint_address.parse::<SocketAddr>().expect("validated").port();
                    Some((torrust_actix::dht::dht::bind_tcp(&dht_config.bind_address)?, port))
                };
                let dht_config = dht_config.clone();
                let dht_stats = tracker.stats.clone();
                let dht_handler = tokio_shutdown.clone();
                tokio_core.spawn(async move {
                    tokio::select! {
                        result = torrust_actix::dht::dht::run(dht_socket, dht_config, dht_stats) => {
                            if let Err(e) = result { error!("[DHT] Bootstrap node stopped: {e}"); }
                        }
                        () = dht_handler.handle() => {
                            info!("[DHT] Shutting down bootstrap node...");
                        }
                    }
                });
                // Apart from the node: either one failing leaves the other running.
                if let Some((listener, port)) = hint_listener {
                    let hint_handler = tokio_shutdown.clone();
                    tokio_core.spawn(async move {
                        tokio::select! {
                            result = torrust_actix::dht::dht::run_peer_hint(listener, port) => {
                                if let Err(e) = result { error!("[DHT] Hint peer stopped: {e}"); }
                            }
                            () = hint_handler.handle() => {}
                        }
                    });
                }
            }

            // validate_cluster has already rejected an empty cluster_bind_address (master) or
            // cluster_master_address (slave).
            match tracker_config.cluster {
                ClusterMode::master => {
                    let bind_address = &tracker_config.cluster_bind_address;
                    http_check_host_and_port_used(bind_address)?;
                    let address: SocketAddr = bind_address.parse().expect("Invalid cluster_bind_address");
                    info!("[CLUSTER] Starting WebSocket master server on {}", address);
                    let (handle, future) = websocket_master_service(address, tracker.clone()).await;
                    server_handles.push(handle);
                    server_futures.push(future.boxed());
                }
                ClusterMode::slave => {
                    info!("[CLUSTER] Starting WebSocket slave client connecting to {}", tracker_config.cluster_master_address);
                    let tracker_slave = tracker.clone();
                    let shutdown_handler = tokio_shutdown.clone();
                    tokio_core.spawn(async move {
                        tokio::select! {
                            () = start_slave_client(tracker_slave) => {
                                info!("[CLUSTER] Slave client stopped");
                            }
                            () = shutdown_handler.handle() => {
                                info!("[CLUSTER] Shutting down slave client...");
                            }
                        }
                    });
                }
                ClusterMode::standalone => {
                    info!("[CLUSTER] Running in standalone mode");
                }
            }

            if !server_futures.is_empty() {
                tokio_core.spawn(async move {
                    join_all(server_futures).await;
                    drop(server_handles);
                });
            }

            let stats_handler = tokio_shutdown.clone();
            let tracker_spawn_stats = tracker.clone();
            let console_interval = tracker_spawn_stats.config.log_console_interval;
            info!("[BOOT] Starting thread for console updates with {console_interval} seconds delay...");

            tokio_core.spawn(async move {
                let mut interval = tokio::time::interval(Duration::from_secs(console_interval));

                let mut last_udp: Option<(i64,i64,i64,i64,i64,i64,i64)> = None;
                loop {
                    tokio::select! {
                        _ = interval.tick() => {
                            tracker_spawn_stats.set_stats(StatsEvent::TimestampSave, current_time().cast_signed() + 60);
                            let stats = tracker_spawn_stats.get_stats();

                            info!(
                                "[STATS] Torrents: {} - Updates: {} - Seeds: {} - Peers: {} - Completed: {} | \
                                WList: {} - WList Updates: {} - BLists: {} - BLists Updates: {} - Keys: {} - Keys Updates {}",
                                stats.torrents, stats.torrents_updates, stats.seeds, stats.peers, stats.completed,
                                stats.whitelist, stats.whitelist_updates, stats.blacklist, stats.blacklist_updates,
                                stats.keys, stats.keys_updates
                            );

                            info!(
                                "[STATS TCP] IPv4: Conn:{} API:{} A:{} S:{} F:{} 404:{} | IPv6: Conn:{} API:{} A:{} S:{} F:{} 404:{}",
                                stats.tcp4_connections_handled, stats.tcp4_api_handled, stats.tcp4_announces_handled,
                                stats.tcp4_scrapes_handled, stats.tcp4_failure, stats.tcp4_not_found,
                                stats.tcp6_connections_handled, stats.tcp6_api_handled, stats.tcp6_announces_handled,
                                stats.tcp6_scrapes_handled, stats.tcp6_failure, stats.tcp6_not_found
                            );


                            let now = current_time().cast_signed();
                            let (udp_c4_ps, udp_a4_ps, udp_s4_ps, udp_c6_ps, udp_a6_ps, udp_s6_ps) = if let Some((t,c4,a4,s4,c6,a6,s6)) = last_udp {
                                let dt = (now - t).max(1);
                                (
                                    (stats.udp4_connections_handled - c4)/dt,
                                    (stats.udp4_announces_handled - a4)/dt,
                                    (stats.udp4_scrapes_handled - s4)/dt,
                                    (stats.udp6_connections_handled - c6)/dt,
                                    (stats.udp6_announces_handled - a6)/dt,
                                    (stats.udp6_scrapes_handled - s6)/dt,
                                )
                            } else { (0,0,0,0,0,0) };
                            last_udp = Some((now, stats.udp4_connections_handled, stats.udp4_announces_handled, stats.udp4_scrapes_handled,
                                             stats.udp6_connections_handled, stats.udp6_announces_handled, stats.udp6_scrapes_handled));

                            info!(
                                "[STATS UDP] IPv4: Conn:{} ({}s) A:{} ({}s) S:{} ({}s) IR:{} BR:{} | IPv6: Conn:{} ({}s) A:{} ({}s) S:{} ({}s) IR:{} BR:{} | Q:{} QD:{}",
                                stats.udp4_connections_handled, udp_c4_ps, stats.udp4_announces_handled, udp_a4_ps, stats.udp4_scrapes_handled, udp_s4_ps,
                                stats.udp4_invalid_request, stats.udp4_bad_request,
                                stats.udp6_connections_handled, udp_c6_ps, stats.udp6_announces_handled, udp_a6_ps, stats.udp6_scrapes_handled, udp_s6_ps,
                                stats.udp6_invalid_request, stats.udp6_bad_request,
                                stats.udp_queue_len, stats.udp_queue_dropped
                            );

                            if tracker_spawn_stats.config.dht_server.iter().any(|dht| dht.enabled) {
                                info!(
                                    "[STATS DHT] Nodes:{} Q:{} BR:{} RL:{}",
                                    stats.dht_nodes, stats.dht_queries_handled, stats.dht_bad_request, stats.dht_rate_limited
                                );
                            }

                            if tracker_spawn_stats.config.tracker_config.cluster != ClusterMode::standalone {
                                info!(
                                    "[STATS WS] Conn:{} | Req: Sent:{} Recv:{} | Resp: Sent:{} Recv:{} | TO:{} Recon:{} | Auth: OK:{} Fail:{}",
                                    stats.ws_connections_active,
                                    stats.ws_requests_sent, stats.ws_requests_received,
                                    stats.ws_responses_sent, stats.ws_responses_received,
                                    stats.ws_timeouts, stats.ws_reconnects,
                                    stats.ws_auth_success, stats.ws_auth_failed
                                );
                            }
                        }
                        () = stats_handler.handle() => {
                            info!("[BOOT] Shutting down thread for console updates...");
                            return;
                        }
                    }
                }
            });

            let tracker_cleanup_clone = tracker.clone();
            let cleanup_handler = tokio_shutdown.clone();
            let cleanup_interval = tracker_cleanup_clone.config.tracker_config.peers_cleanup_interval;
            info!("[BOOT] Starting thread for peers cleanup with {cleanup_interval} seconds delay...");

            let peers_timeout = tracker_cleanup_clone.config.tracker_config.peers_timeout;
            let rtc_peers_timeout = tracker_cleanup_clone.config.tracker_config.rtc_peers_timeout;
            let persistent = torrents_persistent;
            let torrents_sharding = tracker_cleanup_clone.torrents_sharding.clone();

            tokio_core.spawn(async move {
                torrents_sharding.cleanup_threads(
                    tracker_cleanup_clone,
                    cleanup_handler,
                    Duration::from_secs(peers_timeout),
                    Duration::from_secs(rtc_peers_timeout),
                    persistent
                ).await;
            });

            if tracker_config.keys_enabled {
                let cleanup_keys_handler = tokio_shutdown.clone();
                let tracker_spawn_cleanup_keys = tracker.clone();
                let keys_interval = tracker_spawn_cleanup_keys.config.tracker_config.keys_cleanup_interval;
                info!("[BOOT] Starting thread for keys cleanup with {keys_interval} seconds delay...");

                tokio_core.spawn(async move {
                    let mut interval = tokio::time::interval(Duration::from_secs(keys_interval));
                    loop {
                        tokio::select! {
                            _ = interval.tick() => {
                                tracker_spawn_cleanup_keys.set_stats(StatsEvent::TimestampKeysTimeout,
                                    current_time().cast_signed() + keys_interval.cast_signed());
                                info!("[KEYS] Checking now for outdated keys.");
                                tracker_spawn_cleanup_keys.clean_keys();
                                info!("[KEYS] Keys cleaned up.");
                            }
                            () = cleanup_keys_handler.handle() => {
                                info!("[BOOT] Shutting down thread for keys cleanup...");
                                return;
                            }
                        }
                    }
                });
            }

            let cache_enabled = config.cache.as_ref().is_some_and(|c| c.enabled);
            if any_persistent || cache_enabled {
                let updates_handler = tokio_shutdown.clone();
                let tracker_spawn_updates = tracker.clone();
                let update_interval = tracker_spawn_updates.config.database.persistent_interval;
                info!("[BOOT] Starting thread for database/cache updates with {update_interval} seconds delay...");

                tokio_core.spawn(async move {
                    let mut interval = tokio::time::interval(Duration::from_secs(update_interval));
                    loop {
                        tokio::select! {
                            _ = interval.tick() => {
                                tracker_spawn_updates.set_stats(StatsEvent::TimestampSave,
                                    current_time().cast_signed() + update_interval.cast_signed());

                                info!("[DATABASE UPDATES] Starting batch updates...");
                                TorrentTracker::save_all_updates(&tracker_spawn_updates).await;

                                info!("[DATABASE UPDATES] Batch updates completed");
                            }
                            () = updates_handler.handle() => {
                                info!("[BOOT] Shutting down thread for updates...");
                                return;
                            }
                        }
                    }
                });
            }

            // Ctrl-C or SIGTERM: the handle is the one every background task already stops on,
            // registered at startup, so a `docker stop` / `systemctl stop` also gets the final save.
            tokio_shutdown.handle().await;
            info!("Shutdown request received, shutting down...");

            let _ = udp_tx.send(true);

            match try_join_all(udp_futures).await {
                Ok(_) => {}
                Err(error) => {
                    sentry::capture_error(&error);
                    error!("Errors happened on shutting down UDP sockets: {error}");
                }
            }

            tokio::time::sleep(Duration::from_secs(1)).await;

            if any_persistent {
                info!("Saving final data to database...");

                TorrentTracker::save_all_updates(&tracker).await;
            }

            tokio::time::sleep(Duration::from_secs(1)).await;
            info!("Server shutting down completed");

            mem::forget(tokio_core);
            mem::forget(udp_tokio_threads);
            Ok(())
        })
}