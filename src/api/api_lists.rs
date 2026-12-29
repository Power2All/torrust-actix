//! The whitelist and blacklist endpoints. Both lists share these handlers: `WHITE` picks the
//! list, registered once per list in [`api_service_routes`](crate::api::api::api_service_routes).
use crate::api::api::{
    api_clear_table,
    api_guard,
    api_json_body,
    parse_hex_id
};
use crate::api::structs::api_service_data::ApiServiceData;
use crate::config::structs::database_structure_config_hash_list::DatabaseStructureConfigHashList;
use crate::tracker::enums::updates_action::UpdatesAction;
use crate::tracker::structs::info_hash::InfoHash;
use crate::tracker::structs::info_hash_list::InfoHashList;
use actix_web::http::header::ContentType;
use actix_web::web::Data;
use actix_web::{
    web,
    HttpRequest,
    HttpResponse
};
use serde::Serialize;
use serde_json::json;
use std::collections::HashMap;
use std::sync::Arc;

/// The whitelist or the blacklist, with its table config.
fn api_list<const WHITE: bool>(data: &ApiServiceData) -> (&InfoHashList, &DatabaseStructureConfigHashList)
{
    let tracker = &data.torrent_tracker;
    if WHITE {
        (&tracker.whitelist, &tracker.config.database_structure.whitelist)
    } else {
        (&tracker.blacklist, &tracker.config.database_structure.blacklist)
    }
}

/// Queues the database write (when the list is persistent), then adds or removes `info_hash`;
/// returns `true` when the list changed.
fn api_list_apply<const WHITE: bool>(data: &ApiServiceData, info_hash: InfoHash, action: UpdatesAction) -> bool
{
    let (list, structure) = api_list::<WHITE>(data);
    if structure.persistent.unwrap_or(data.torrent_tracker.config.database.persistent) {
        let _ = list.add_update(info_hash, action);
    }
    match action {
        UpdatesAction::Add => list.add(info_hash),
        UpdatesAction::Remove => list.remove(info_hash),
    }
}

/// Guards the request and parses a batch body of info-hashes. The whitelist refuses the whole
/// batch on a bad entry (`400`, before anything is changed); the blacklist drops entries that are
/// not 40 characters and keeps the rest, `None` marking one that is not hex.
async fn api_list_batch<const WHITE: bool>(request: &HttpRequest, payload: web::Payload, data: &Data<Arc<ApiServiceData>>) -> Result<Vec<(String, Option<InfoHash>)>, Box<HttpResponse>>
{
    if let Some(response) = api_guard(request, data).await { return Err(Box::new(response)); }
    let items: Vec<String> = api_json_body(payload).await?;
    if WHITE {
        items.into_iter()
            .map(|info| parse_hex_id(&info, "info_hash").map(|info_hash| (info, Some(info_hash))))
            .collect()
    } else {
        Ok(items.into_iter()
            .filter(|info| info.len() == 40)
            .map(|info| {
                let info_hash = info.parse::<InfoHash>().ok();
                (info, info_hash)
            })
            .collect())
    }
}

/// The `200` answer of a batch endpoint: `{"status": "ok", "whitelists"|"blacklists": output}`.
fn api_list_batch_response<const WHITE: bool, V: Serialize>(output: HashMap<String, V>) -> HttpResponse
{
    let label = if WHITE { "whitelists" } else { "blacklists" };
    HttpResponse::Ok().content_type(ContentType::json()).json(json!({
        "status": "ok",
        label: output
    }))
}

/// `GET /api/{white,black}list/{info_hash}` — returns whether the info-hash is on the list.
pub async fn api_service_list_get<const WHITE: bool>(request: HttpRequest, path: web::Path<String>, data: Data<Arc<ApiServiceData>>) -> HttpResponse
{
    if let Some(response) = api_guard(&request, &data).await { return response; }
    let info_hash: InfoHash = match parse_hex_id(&path.into_inner(), "info_hash") {
        Ok(id) => id,
        Err(response) => return *response,
    };
    if api_list::<WHITE>(&data).0.check(info_hash) {
        HttpResponse::Ok().content_type(ContentType::json()).json(json!({"status": "ok"}))
    } else {
        HttpResponse::NotFound().content_type(ContentType::json()).json(json!({"status": "unknown info_hash"}))
    }
}

/// `GET /api/{white,black}lists` — checks a JSON array of info-hashes against the list.
pub async fn api_service_lists_get<const WHITE: bool>(request: HttpRequest, payload: web::Payload, data: Data<Arc<ApiServiceData>>) -> HttpResponse
{
    let batch = match api_list_batch::<WHITE>(&request, payload, &data).await {
        Ok(batch) => batch,
        Err(response) => return *response,
    };
    let list = api_list::<WHITE>(&data).0;
    let output: HashMap<String, bool> = batch.into_iter()
        .map(|(info, info_hash)| (info, info_hash.is_some_and(|info_hash| list.check(info_hash))))
        .collect();
    api_list_batch_response::<WHITE, _>(output)
}

/// `POST /api/{white,black}list/{info_hash}` — adds an info-hash to the list.
pub async fn api_service_list_post<const WHITE: bool>(request: HttpRequest, path: web::Path<String>, data: Data<Arc<ApiServiceData>>) -> HttpResponse
{
    api_service_list_change::<WHITE>(request, path, data, UpdatesAction::Add, "info_hash updated").await
}

/// `DELETE /api/{white,black}list/{info_hash}` — removes an info-hash from the list.
pub async fn api_service_list_delete<const WHITE: bool>(request: HttpRequest, path: web::Path<String>, data: Data<Arc<ApiServiceData>>) -> HttpResponse
{
    api_service_list_change::<WHITE>(request, path, data, UpdatesAction::Remove, "unknown info_hash").await
}

/// `POST /api/{white,black}lists` — adds a JSON array of info-hashes to the list.
pub async fn api_service_lists_post<const WHITE: bool>(request: HttpRequest, payload: web::Payload, data: Data<Arc<ApiServiceData>>) -> HttpResponse
{
    api_service_lists_change::<WHITE>(request, payload, data, UpdatesAction::Add, "info_hash updated").await
}

/// `DELETE /api/{white,black}lists` — removes a JSON array of info-hashes from the list.
pub async fn api_service_lists_delete<const WHITE: bool>(request: HttpRequest, payload: web::Payload, data: Data<Arc<ApiServiceData>>) -> HttpResponse
{
    api_service_lists_change::<WHITE>(request, payload, data, UpdatesAction::Remove, "unknown info_hash").await
}

/// `DELETE /api/{white,black}list/clear` — empties the list.
pub async fn api_service_list_clear<const WHITE: bool>(request: HttpRequest, data: Data<Arc<ApiServiceData>>) -> HttpResponse
{
    let (list, structure) = api_list::<WHITE>(&data);
    api_clear_table(&request, &data, structure.persistent, &structure.table_name, || {
        list.clear();
        list.clear_updates();
    }).await
}

/// Single-entry POST/DELETE: `200 ok` when the list changed, else `304` with `unchanged`.
async fn api_service_list_change<const WHITE: bool>(request: HttpRequest, path: web::Path<String>, data: Data<Arc<ApiServiceData>>, action: UpdatesAction, unchanged: &str) -> HttpResponse
{
    if let Some(response) = api_guard(&request, &data).await { return response; }
    let info_hash: InfoHash = match parse_hex_id(&path.into_inner(), "info_hash") {
        Ok(id) => id,
        Err(response) => return *response,
    };
    if api_list_apply::<WHITE>(&data, info_hash, action) {
        HttpResponse::Ok().content_type(ContentType::json()).json(json!({"status": "ok"}))
    } else {
        HttpResponse::NotModified().content_type(ContentType::json()).json(json!({"status": unchanged}))
    }
}

/// Batch POST/DELETE: a per-entry status of `ok`, `unchanged` or (blacklist only) `invalid info_hash`.
async fn api_service_lists_change<const WHITE: bool>(request: HttpRequest, payload: web::Payload, data: Data<Arc<ApiServiceData>>, action: UpdatesAction, unchanged: &str) -> HttpResponse
{
    let batch = match api_list_batch::<WHITE>(&request, payload, &data).await {
        Ok(batch) => batch,
        Err(response) => return *response,
    };
    let output: HashMap<String, serde_json::Value> = batch.into_iter()
        .map(|(info, info_hash)| {
            let status = match info_hash {
                Some(info_hash) if api_list_apply::<WHITE>(&data, info_hash, action) => "ok",
                Some(_) => unchanged,
                None => "invalid info_hash",
            };
            (info, json!({"status": status}))
        })
        .collect();
    api_list_batch_response::<WHITE, _>(output)
}
