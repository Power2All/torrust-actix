use crate::api::api::api_guard;
use crate::api::structs::api_service_data::ApiServiceData;
use crate::stats::structs::stats::Stats;
use actix_web::http::header::ContentType;
use actix_web::web::Data;
use actix_web::{
    HttpRequest,
    HttpResponse
};
use std::sync::Arc;

/// `GET /stats` — returns all tracker statistics as JSON.
pub async fn api_service_stats_get(request: HttpRequest, data: Data<Arc<ApiServiceData>>) -> HttpResponse
{
    if let Some(response) = api_guard(&request, &data).await { return response; }
    HttpResponse::Ok().content_type(ContentType::json()).json(data.torrent_tracker.get_stats())
}

/// `GET /metrics` — returns tracker statistics in Prometheus text exposition format.
pub async fn api_service_prom_get(request: HttpRequest, data: Data<Arc<ApiServiceData>>) -> HttpResponse
{
    if let Some(response) = api_guard(&request, &data).await { return response; }
    let stats = data.torrent_tracker.get_stats();
    let prometheus_id = &data.torrent_tracker.config.tracker_config.prometheus_id;
    HttpResponse::Ok().content_type(ContentType::plaintext()).body(api_service_prom_text(prometheus_id, &stats))
}

/// The `/metrics` body.
pub fn api_service_prom_text(prometheus_id: &str, stats: &Stats) -> String
{
    let mut string_output = String::with_capacity(4096);
    // The first metric of each group carries the group's `# HELP` / `# TYPE` header.
    let mut group = |type_metric: &str, description: &str, metrics: &[(&str, i64)]| {
        for (index, (metric, value)) in metrics.iter().enumerate() {
            let description = (index == 0).then(|| format!("{prometheus_id} {description}"));
            string_output.push_str(&api_service_prom_generate_line(prometheus_id, type_metric, metric, *value, description.as_deref()));
        }
    };
    group("gauge", "gauge metrics", &[
        ("torrents", stats.torrents),
        ("torrents_updates", stats.torrents_updates),
        ("users", stats.users),
        ("users_updates", stats.users_updates),
        ("seeds", stats.seeds),
        ("peers", stats.peers),
        ("completed", stats.completed),
        ("whitelist", stats.whitelist),
        ("whitelist_updates", stats.whitelist_updates),
        ("blacklist", stats.blacklist),
        ("blacklist_updates", stats.blacklist_updates),
        ("keys", stats.keys),
        ("keys_updates", stats.keys_updates),
        ("udp_queue_len", stats.udp_queue_len),
        ("dht_nodes", stats.dht_nodes),
    ]);
    group("counter", "counter metrics", &[
        ("tcp4_not_found", stats.tcp4_not_found),
        ("tcp4_failure", stats.tcp4_failure),
        ("tcp4_connections_handled", stats.tcp4_connections_handled),
        ("tcp4_api_handled", stats.tcp4_api_handled),
        ("tcp4_announces_handled", stats.tcp4_announces_handled),
        ("tcp4_scrapes_handled", stats.tcp4_scrapes_handled),
    ]);
    group("counter", "counter metrics", &[
        ("tcp6_not_found", stats.tcp6_not_found),
        ("tcp6_failure", stats.tcp6_failure),
        ("tcp6_connections_handled", stats.tcp6_connections_handled),
        ("tcp6_api_handled", stats.tcp6_api_handled),
        ("tcp6_announces_handled", stats.tcp6_announces_handled),
        ("tcp6_scrapes_handled", stats.tcp6_scrapes_handled),
    ]);
    group("counter", "counter metrics", &[
        ("udp4_bad_request", stats.udp4_bad_request),
        ("udp4_invalid_request", stats.udp4_invalid_request),
        ("udp4_connections_handled", stats.udp4_connections_handled),
        ("udp4_announces_handled", stats.udp4_announces_handled),
        ("udp4_scrapes_handled", stats.udp4_scrapes_handled),
    ]);
    group("counter", "counter metrics", &[
        ("udp6_bad_request", stats.udp6_bad_request),
        ("udp6_invalid_request", stats.udp6_invalid_request),
        ("udp6_connections_handled", stats.udp6_connections_handled),
        ("udp6_announces_handled", stats.udp6_announces_handled),
        ("udp6_scrapes_handled", stats.udp6_scrapes_handled),
        ("udp_queue_dropped", stats.udp_queue_dropped),
        ("dht_queries_handled", stats.dht_queries_handled),
        ("dht_bad_request", stats.dht_bad_request),
        ("dht_rate_limited", stats.dht_rate_limited),
    ]);
    group("counter", "WebSocket counter metrics", &[
        ("ws_connections_active", stats.ws_connections_active),
        ("ws_requests_sent", stats.ws_requests_sent),
        ("ws_requests_received", stats.ws_requests_received),
        ("ws_responses_sent", stats.ws_responses_sent),
        ("ws_responses_received", stats.ws_responses_received),
        ("ws_timeouts", stats.ws_timeouts),
        ("ws_reconnects", stats.ws_reconnects),
        ("ws_auth_success", stats.ws_auth_success),
        ("ws_auth_failed", stats.ws_auth_failed),
    ]);
    string_output
}

/// Formats one Prometheus metric line, preceded by `# HELP` / `# TYPE` headers when it has a
/// `description`.
pub fn api_service_prom_generate_line(id: &str, type_metric: &str, metric: &str, value: i64, description: Option<&str>) -> String
{
    let line = format!("{id}_{type_metric}{{metric=\"{metric}\"}} {value}\n");
    match description {
        Some(description) => format!("# HELP {id}_{type_metric} {description}\n# TYPE {id}_{type_metric} {type_metric}\n{line}"),
        None => line,
    }
}