use crate::{account_id, error, saas, ApiError, AppState};
use crate::enterprise::PeerIp;
use axum::{
    extract::{Path, Query, Request, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    middleware::Next,
    response::Response,
    Json,
};
use semver::Version;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::Row;
use uuid::Uuid;
use xcast_core::{
    decode_content_document, encode_content_document, validate_shared_entry, ContentDocument, Entry,
};

pub async fn private_response(request: Request, next: Next) -> Response {
    let mut response = next.run(request).await;
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

#[derive(Serialize)]
pub struct SharedItem {
    id: Uuid,
    publisher_id: Uuid,
    entry: Entry,
}

#[derive(Serialize)]
pub struct SharedDocument {
    id: Uuid,
    publisher_id: Uuid,
    document: Value,
}

fn legacy_entry(value: Value, stored: bool) -> Result<Entry, ApiError> {
    let object = value.as_object();
    if stored && object.is_some_and(|o| o.contains_key("version")) {
        return Err(error(
            StatusCode::CONFLICT,
            "client update required to read shared item",
        ));
    }
    let exact = object.is_some_and(|o| {
        o.len() == 5
            && ["id", "kind", "title", "subtitle", "target"]
                .iter()
                .all(|k| o.contains_key(*k))
    });
    if !exact {
        return Err(if stored {
            error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "invalid stored shared item",
            )
        } else {
            error(
                StatusCode::BAD_REQUEST,
                "invalid shared Quicklink or Snippet",
            )
        });
    }
    serde_json::from_value(value).map_err(|_| {
        if stored {
            error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "invalid stored shared item",
            )
        } else {
            error(
                StatusCode::BAD_REQUEST,
                "invalid shared Quicklink or Snippet",
            )
        }
    })
}

fn document(value: Value, stored: bool) -> Result<ContentDocument, ApiError> {
    let doc = decode_content_document(value).map_err(|_| {
        if stored {
            error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "invalid stored shared item",
            )
        } else {
            error(StatusCode::BAD_REQUEST, "invalid shared document")
        }
    })?;
    validate_shared_entry(&doc.entry).map_err(|_| {
        if stored {
            error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "invalid stored shared item",
            )
        } else {
            error(
                StatusCode::BAD_REQUEST,
                "invalid shared Quicklink or Snippet",
            )
        }
    })?;
    Ok(doc)
}

async fn insert(
    state: &AppState,
    team: Uuid,
    publisher: Uuid,
    id: Uuid,
    value: Value,
) -> Result<(), ApiError> {
    let mut tx = state
        .db
        .begin()
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "database error"))?;
    // Serialize publishers so a team cannot exceed the bounded catalog size.
    sqlx::query("SELECT id FROM teams WHERE id=$1 FOR UPDATE")
        .bind(team)
        .fetch_one(&mut *tx)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "database error"))?;
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM shared_items WHERE team_id=$1")
        .bind(team)
        .fetch_one(&mut *tx)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "database error"))?;
    if count >= 500 {
        return Err(error(
            StatusCode::CONFLICT,
            "team sharing limit reached; remove old shares",
        ));
    }
    sqlx::query("INSERT INTO shared_items(id,team_id,publisher_id,entry) VALUES($1,$2,$3,$4)")
        .bind(id)
        .bind(team)
        .bind(publisher)
        .bind(value)
        .execute(&mut *tx)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "database error"))?;
    tx.commit()
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "database error"))?;
    Ok(())
}

pub async fn publish(
    State(state): State<AppState>,
    PeerIp(peer): PeerIp,
    headers: HeaderMap,
    Path(team): Path<Uuid>,
    Json(value): Json<Value>,
) -> Result<(StatusCode, Json<SharedItem>), ApiError> {
    let publisher = account_id(&headers, &state.db).await?;
    if saas::role(&state, &headers, peer, team).await? == "auditor" {
        return Err(error(StatusCode::FORBIDDEN, "auditor role is read-only"));
    }
    let mut entry = legacy_entry(value, false)?;
    validate_shared_entry(&entry).map_err(|_| {
        error(
            StatusCode::BAD_REQUEST,
            "invalid shared Quicklink or Snippet",
        )
    })?;
    let id = Uuid::new_v4();
    entry.id = id.to_string();
    insert(&state, team, publisher, id, serde_json::json!(entry)).await?;
    Ok((
        StatusCode::CREATED,
        Json(SharedItem {
            id,
            publisher_id: publisher,
            entry,
        }),
    ))
}

pub async fn publish_v2(
    State(state): State<AppState>,
    PeerIp(peer): PeerIp,
    headers: HeaderMap,
    Path(team): Path<Uuid>,
    Json(value): Json<Value>,
) -> Result<(StatusCode, Json<SharedDocument>), ApiError> {
    let publisher = account_id(&headers, &state.db).await?;
    if saas::role(&state, &headers, peer, team).await? == "auditor" {
        return Err(error(StatusCode::FORBIDDEN, "auditor role is read-only"));
    }
    let mut doc = document(value, false)?;
    let id = Uuid::new_v4();
    doc.entry.id = id.to_string();
    let value = encode_content_document(&doc)
        .map_err(|_| error(StatusCode::BAD_REQUEST, "invalid shared document"))?;
    insert(&state, team, publisher, id, value.clone()).await?;
    Ok((
        StatusCode::CREATED,
        Json(SharedDocument {
            id,
            publisher_id: publisher,
            document: value,
        }),
    ))
}

pub async fn list(
    State(state): State<AppState>,
    PeerIp(peer): PeerIp,
    headers: HeaderMap,
    Path(team): Path<Uuid>,
) -> Result<Json<Vec<SharedItem>>, ApiError> {
    saas::role(&state, &headers, peer, team).await?;
    let rows = sqlx::query("SELECT id,publisher_id,entry FROM shared_items WHERE team_id=$1 ORDER BY created_at DESC,id DESC LIMIT 500")
        .bind(team).fetch_all(&state.db).await.map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "database error"))?;
    let items = rows
        .into_iter()
        .map(|row| {
            let entry = legacy_entry(row.get("entry"), true)?;
            Ok(SharedItem {
                id: row.get("id"),
                publisher_id: row.get("publisher_id"),
                entry,
            })
        })
        .collect::<Result<Vec<_>, ApiError>>()?;
    Ok(Json(items))
}

pub async fn get(
    State(state): State<AppState>,
    PeerIp(peer): PeerIp,
    headers: HeaderMap,
    Path((team, item)): Path<(Uuid, Uuid)>,
) -> Result<Json<serde_json::Value>, ApiError> {
    saas::role(&state, &headers, peer, team).await?;
    let entry: serde_json::Value =
        sqlx::query_scalar("SELECT entry FROM shared_items WHERE team_id=$1 AND id=$2")
            .bind(team)
            .bind(item)
            .fetch_optional(&state.db)
            .await
            .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "database error"))?
            .ok_or_else(|| error(StatusCode::NOT_FOUND, "shared item not found"))?;
    let entry = legacy_entry(entry, true)?;
    Ok(Json(serde_json::json!(entry)))
}

pub async fn list_v2(
    State(state): State<AppState>,
    PeerIp(peer): PeerIp,
    headers: HeaderMap,
    Path(team): Path<Uuid>,
) -> Result<Json<Vec<SharedDocument>>, ApiError> {
    saas::role(&state, &headers, peer, team).await?;
    let rows = sqlx::query("SELECT id,publisher_id,entry FROM shared_items WHERE team_id=$1 ORDER BY created_at DESC,id DESC LIMIT 500")
        .bind(team).fetch_all(&state.db).await.map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "database error"))?;
    let items = rows
        .into_iter()
        .map(|row| {
            let doc = document(row.get("entry"), true)?;
            let value = encode_content_document(&doc).map_err(|_| {
                error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "invalid stored shared item",
                )
            })?;
            Ok(SharedDocument {
                id: row.get("id"),
                publisher_id: row.get("publisher_id"),
                document: value,
            })
        })
        .collect::<Result<Vec<_>, ApiError>>()?;
    Ok(Json(items))
}

pub async fn get_v2(
    State(state): State<AppState>,
    PeerIp(peer): PeerIp,
    headers: HeaderMap,
    Path((team, item)): Path<(Uuid, Uuid)>,
) -> Result<Json<Value>, ApiError> {
    saas::role(&state, &headers, peer, team).await?;
    let value: Value =
        sqlx::query_scalar("SELECT entry FROM shared_items WHERE team_id=$1 AND id=$2")
            .bind(team)
            .bind(item)
            .fetch_optional(&state.db)
            .await
            .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "database error"))?
            .ok_or_else(|| error(StatusCode::NOT_FOUND, "shared item not found"))?;
    let doc = document(value, true)?;
    Ok(Json(encode_content_document(&doc).map_err(|_| {
        error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "invalid stored shared item",
        )
    })?))
}

pub async fn remove(
    State(state): State<AppState>,
    PeerIp(peer): PeerIp,
    headers: HeaderMap,
    Path((team, item)): Path<(Uuid, Uuid)>,
) -> Result<StatusCode, ApiError> {
    let actor = account_id(&headers, &state.db).await?;
    let role = saas::role(&state, &headers, peer, team).await?;
    if role == "auditor" {
        return Err(error(StatusCode::FORBIDDEN, "auditor role is read-only"));
    }
    let deleted = sqlx::query(
        "DELETE FROM shared_items WHERE team_id=$1 AND id=$2 AND (publisher_id=$3 OR $4)",
    )
    .bind(team)
    .bind(item)
    .bind(actor)
    .bind(matches!(role.as_str(), "owner" | "admin"))
    .execute(&state.db)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "database error"))?;
    if deleted.rows_affected() == 0 {
        return Err(error(
            StatusCode::NOT_FOUND,
            "shared item not found or removal not allowed",
        ));
    }
    Ok(StatusCode::NO_CONTENT)
}

fn non_control_text(value: Option<&Value>, max_len: usize, allow_empty: bool) -> Option<String> {
    let raw = value?.as_str()?.trim();
    if (!allow_empty && raw.is_empty()) || raw.len() > max_len || raw.chars().any(char::is_control)
    {
        return None;
    }
    Some(raw.to_owned())
}

fn body_text(value: Option<&Value>, max_len: usize) -> Option<String> {
    let raw = value?.as_str()?;
    if raw.trim().is_empty() || raw.len() > max_len || raw.contains('\0') {
        return None;
    }
    Some(raw.to_owned())
}

fn valid_reasoning_effort(value: Option<&Value>) -> Result<String, &'static str> {
    match value.and_then(Value::as_str).unwrap_or("off") {
        s @ ("off" | "low" | "medium" | "high") => Ok(s.to_owned()),
        _ => Err("invalid reasoning_effort"),
    }
}

fn valid_model_override(value: Option<&Value>) -> Result<Option<String>, &'static str> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(v) => match non_control_text(Some(v), 128, true) {
            Some(s) if s.is_empty() => Ok(None),
            Some(s) => Ok(Some(s)),
            None => Err("invalid model_override"),
        },
    }
}

fn valid_ext_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .bytes()
            .next()
            .is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_' | b'.'))
        && !name.contains("..")
}

pub(crate) fn validate_shared_asset(kind: &str, payload: &Value) -> Result<(String, Value), &'static str> {
    let Some(obj) = payload.as_object() else {
        return Err("shared asset payload must be an object");
    };
    if obj.keys().any(|k| xcast_core::sync_config::is_secret_key_name(k)) {
        return Err("shared asset payload must not include credentials or tokens");
    }
    match kind {
        "ai_command" => {
            for k in obj.keys() {
                if !matches!(
                    k.as_str(),
                    "title"
                        | "subtitle"
                        | "prompt"
                        | "model_override"
                        | "reasoning_effort"
                        | "allow_tools"
                ) {
                    return Err("unsupported ai_command field");
                }
            }
            let title = non_control_text(obj.get("title"), 120, false)
                .ok_or("ai_command title must be 1..=120 characters")?;
            let subtitle = match obj.get("subtitle") {
                None | Some(Value::Null) => String::new(),
                Some(v) => non_control_text(Some(v), 240, true)
                    .ok_or("ai_command subtitle exceeds 240 characters")?,
            };
            let prompt = body_text(obj.get("prompt"), 32_768)
                .ok_or("ai_command prompt must be 1..=32768 bytes")?;
            let model_override = valid_model_override(obj.get("model_override"))?;
            let reasoning_effort = valid_reasoning_effort(obj.get("reasoning_effort"))?;
            let allow_tools = match obj.get("allow_tools") {
                None | Some(Value::Null) => false,
                Some(v) => v.as_bool().ok_or("allow_tools must be boolean")?,
            };
            Ok((
                title.clone(),
                json!({
                    "title": title,
                    "subtitle": subtitle,
                    "prompt": prompt,
                    "model_override": model_override,
                    "reasoning_effort": reasoning_effort,
                    "allow_tools": allow_tools,
                }),
            ))
        }
        "ai_agent" => {
            for k in obj.keys() {
                if !matches!(
                    k.as_str(),
                    "name"
                        | "description"
                        | "instructions"
                        | "model_override"
                        | "reasoning_effort"
                        | "allow_builtin_tools"
                        | "allow_web_fetch"
                        | "mcp_servers"
                ) {
                    return Err("unsupported ai_agent field");
                }
            }
            let name = non_control_text(obj.get("name"), 120, false)
                .ok_or("ai_agent name must be 1..=120 characters")?;
            let description = match obj.get("description") {
                None | Some(Value::Null) => String::new(),
                Some(v) => non_control_text(Some(v), 500, true)
                    .ok_or("ai_agent description exceeds 500 characters")?,
            };
            let instructions = body_text(obj.get("instructions"), 32_768)
                .ok_or("ai_agent instructions must be 1..=32768 bytes")?;
            let model_override = valid_model_override(obj.get("model_override"))?;
            let reasoning_effort = valid_reasoning_effort(obj.get("reasoning_effort"))?;
            let allow_builtin_tools = match obj.get("allow_builtin_tools") {
                None | Some(Value::Null) => false,
                Some(v) => v.as_bool().ok_or("allow_builtin_tools must be boolean")?,
            };
            let allow_web_fetch = match obj.get("allow_web_fetch") {
                None | Some(Value::Null) => false,
                Some(v) => v.as_bool().ok_or("allow_web_fetch must be boolean")?,
            };
            let mut mcp_servers = Vec::new();
            if let Some(raw_servers) = obj.get("mcp_servers") {
                let arr = raw_servers
                    .as_array()
                    .ok_or("mcp_servers must be an array of server names")?;
                if arr.len() > 16 {
                    return Err("at most 16 mcp_servers allowed");
                }
                for item in arr {
                    let s = non_control_text(Some(item), 64, false)
                        .ok_or("mcp_servers entries must be non-empty server names")?;
                    mcp_servers.push(s);
                }
            }
            Ok((
                name.clone(),
                json!({
                    "name": name,
                    "description": description,
                    "instructions": instructions,
                    "model_override": model_override,
                    "reasoning_effort": reasoning_effort,
                    "allow_builtin_tools": allow_builtin_tools,
                    "allow_web_fetch": allow_web_fetch,
                    "mcp_servers": mcp_servers,
                }),
            ))
        }
        "dictation_style" => {
            for k in obj.keys() {
                if !matches!(k.as_str(), "title" | "instruction" | "base_style") {
                    return Err("unsupported dictation_style field");
                }
            }
            let title = non_control_text(obj.get("title"), 120, false)
                .ok_or("dictation_style title must be 1..=120 characters")?;
            let instruction = body_text(obj.get("instruction"), 8_192)
                .ok_or("dictation_style instruction must be 1..=8192 bytes")?;
            let base_style = match obj.get("base_style").and_then(Value::as_str) {
                None => "default",
                Some(s @ ("default" | "clean" | "email" | "note" | "code_comment")) => s,
                Some(_) => return Err("invalid dictation base_style"),
            };
            Ok((
                title.clone(),
                json!({
                    "title": title,
                    "instruction": instruction,
                    "base_style": base_style,
                }),
            ))
        }
        "private_extension" => {
            for k in obj.keys() {
                if !matches!(
                    k.as_str(),
                    "name" | "version" | "sha256" | "title" | "description" | "package_url" | "permissions"
                ) {
                    return Err("unsupported private_extension field");
                }
            }
            let name = obj
                .get("name")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| valid_ext_name(s))
                .ok_or("invalid private_extension name")?
                .to_owned();
            let version_raw = obj
                .get("version")
                .and_then(Value::as_str)
                .map(str::trim)
                .ok_or("private_extension version required")?;
            Version::parse(version_raw).map_err(|_| "invalid private_extension semver")?;
            let sha256 = obj
                .get("sha256")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')))
                .ok_or("private_extension sha256 must be 64 lowercase hex characters")?
                .to_owned();
            let title = match obj.get("title") {
                None | Some(Value::Null) => name.clone(),
                Some(v) => non_control_text(Some(v), 120, false)
                    .ok_or("private_extension title must be 1..=120 characters")?,
            };
            let description = match obj.get("description") {
                None | Some(Value::Null) => String::new(),
                Some(v) => non_control_text(Some(v), 1000, true)
                    .ok_or("private_extension description exceeds 1000 characters")?,
            };
            let package_url = match obj.get("package_url") {
                None | Some(Value::Null) => None,
                Some(v) => {
                    let s = v
                        .as_str()
                        .map(str::trim)
                        .filter(|u| {
                            !u.is_empty() && u.len() <= 512 && !u.chars().any(char::is_control)
                        })
                        .ok_or("private_extension package_url must use https:// or /v1/store/")?;
                    if s.starts_with("https://") {
                        let url = reqwest::Url::parse(s)
                            .map_err(|_| "invalid private_extension package_url")?;
                        if url.scheme() != "https"
                            || url.host_str().is_none_or(str::is_empty)
                            || !url.username().is_empty()
                            || url.password().is_some()
                            || url.query().is_some()
                            || url.fragment().is_some()
                        {
                            return Err("private_extension package_url must not contain credentials, query, or fragment");
                        }
                    } else if let Some(rest) = s.strip_prefix("/v1/store/") {
                        if rest.is_empty()
                            || s.contains("..")
                            || s.contains('\\')
                            || s.contains('?')
                            || s.contains('#')
                            || rest.split('/').any(|seg| {
                                seg.is_empty()
                                    || !seg.bytes().all(|b| {
                                        b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.')
                                    })
                            })
                        {
                            return Err("invalid private_extension store path");
                        }
                    } else {
                        return Err(
                            "private_extension package_url must use https:// or /v1/store/",
                        );
                    }
                    Some(s.to_owned())
                }
            };
            let mut permissions = Vec::new();
            if let Some(raw_perms) = obj.get("permissions") {
                let arr = raw_perms
                    .as_array()
                    .ok_or("permissions must be an array")?;
                if arr.len() > 32 {
                    return Err("at most 32 permissions allowed");
                }
                for p in arr {
                    let item = non_control_text(Some(p), 64, false)
                        .ok_or("permission entry must be non-empty string <= 64 chars")?;
                    permissions.push(item);
                }
            }
            Ok((
                title.clone(),
                json!({
                    "name": name,
                    "version": version_raw,
                    "sha256": sha256,
                    "title": title,
                    "description": description,
                    "package_url": package_url,
                    "permissions": permissions,
                }),
            ))
        }
        _ => Err("invalid shared asset kind"),
    }
}

#[derive(Deserialize)]
pub struct AssetFilter {
    kind: Option<String>,
}

#[derive(Deserialize)]
pub struct PublishAsset {
    kind: String,
    payload: Value,
}

#[derive(Serialize)]
pub struct SharedAsset {
    id: Uuid,
    team_id: Uuid,
    kind: String,
    title: String,
    payload: Value,
    created_by: Uuid,
    created_at: String,
    updated_at: String,
}

pub async fn list_assets(
    State(state): State<AppState>,
    PeerIp(peer): PeerIp,
    headers: HeaderMap,
    Path(team): Path<Uuid>,
    Query(filter): Query<AssetFilter>,
) -> Result<Json<Vec<SharedAsset>>, ApiError> {
    saas::role(&state, &headers, peer, team).await?;
    if let Some(ref kind) = filter.kind {
        if !matches!(
            kind.as_str(),
            "ai_command" | "ai_agent" | "dictation_style" | "private_extension"
        ) {
            return Err(error(StatusCode::BAD_REQUEST, "invalid shared asset kind"));
        }
    }
    let rows = sqlx::query(
        "SELECT id,team_id,kind,title,payload,created_by,
                to_char(created_at AT TIME ZONE 'UTC','YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS created_at,
                to_char(updated_at AT TIME ZONE 'UTC','YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS updated_at
         FROM team_shared_assets
         WHERE team_id=$1 AND deleted_at IS NULL AND ($2::text IS NULL OR kind=$2)
         ORDER BY updated_at DESC, id DESC LIMIT 500",
    )
    .bind(team)
    .bind(filter.kind.as_deref())
    .fetch_all(&state.db)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "database error"))?;
    Ok(Json(
        rows.into_iter()
            .map(|r| SharedAsset {
                id: r.get("id"),
                team_id: r.get("team_id"),
                kind: r.get("kind"),
                title: r.get("title"),
                payload: r.get("payload"),
                created_by: r.get("created_by"),
                created_at: r.get("created_at"),
                updated_at: r.get("updated_at"),
            })
            .collect(),
    ))
}

pub async fn get_asset(
    State(state): State<AppState>,
    PeerIp(peer): PeerIp,
    headers: HeaderMap,
    Path((team, asset)): Path<(Uuid, Uuid)>,
) -> Result<Json<SharedAsset>, ApiError> {
    saas::role(&state, &headers, peer, team).await?;
    let r = sqlx::query(
        "SELECT id,team_id,kind,title,payload,created_by,
                to_char(created_at AT TIME ZONE 'UTC','YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS created_at,
                to_char(updated_at AT TIME ZONE 'UTC','YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS updated_at
         FROM team_shared_assets
         WHERE team_id=$1 AND id=$2 AND deleted_at IS NULL",
    )
    .bind(team)
    .bind(asset)
    .fetch_optional(&state.db)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "database error"))?
    .ok_or_else(|| error(StatusCode::NOT_FOUND, "shared asset not found"))?;
    Ok(Json(SharedAsset {
        id: r.get("id"),
        team_id: r.get("team_id"),
        kind: r.get("kind"),
        title: r.get("title"),
        payload: r.get("payload"),
        created_by: r.get("created_by"),
        created_at: r.get("created_at"),
        updated_at: r.get("updated_at"),
    }))
}

pub async fn publish_asset(
    State(state): State<AppState>,
    PeerIp(peer): PeerIp,
    headers: HeaderMap,
    Path(team): Path<Uuid>,
    Json(body): Json<PublishAsset>,
) -> Result<(StatusCode, Json<SharedAsset>), ApiError> {
    let publisher = account_id(&headers, &state.db).await?;
    if saas::role(&state, &headers, peer, team).await? == "auditor" {
        return Err(error(StatusCode::FORBIDDEN, "auditor role is read-only"));
    }
    let (title, sanitized) =
        validate_shared_asset(&body.kind, &body.payload).map_err(|msg| error(StatusCode::BAD_REQUEST, msg))?;
    let mut tx = state
        .db
        .begin()
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "database error"))?;
    let billing = sqlx::query(
        "SELECT plan,status FROM team_billing WHERE team_id=$1 FOR UPDATE",
    )
    .bind(team)
    .fetch_one(&mut *tx)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "database error"))?;
    let plan: String = billing.get("plan");
    let status: String = billing.get("status");
    let active_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM team_shared_assets WHERE team_id=$1 AND deleted_at IS NULL",
    )
    .bind(team)
    .fetch_one(&mut *tx)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "database error"))?;
    saas::check_shared_asset_entitlement(
        &plan,
        &status,
        &body.kind,
        active_count.max(0) as usize,
    )
    .map_err(|(code, msg)| error(code, msg))?;
    let id = Uuid::new_v4();
    let row = sqlx::query(
        "INSERT INTO team_shared_assets(id,team_id,kind,title,payload,created_by)
         VALUES($1,$2,$3,$4,$5,$6)
         RETURNING to_char(created_at AT TIME ZONE 'UTC','YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS created_at,
                   to_char(updated_at AT TIME ZONE 'UTC','YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS updated_at",
    )
    .bind(id)
    .bind(team)
    .bind(&body.kind)
    .bind(&title)
    .bind(&sanitized)
    .bind(publisher)
    .fetch_one(&mut *tx)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "database error"))?;
    tx.commit()
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "database error"))?;
    Ok((
        StatusCode::CREATED,
        Json(SharedAsset {
            id,
            team_id: team,
            kind: body.kind,
            title,
            payload: sanitized,
            created_by: publisher,
            created_at: row.get("created_at"),
            updated_at: row.get("updated_at"),
        }),
    ))
}

pub async fn remove_asset(
    State(state): State<AppState>,
    PeerIp(peer): PeerIp,
    headers: HeaderMap,
    Path((team, asset)): Path<(Uuid, Uuid)>,
) -> Result<StatusCode, ApiError> {
    let actor = account_id(&headers, &state.db).await?;
    let role = saas::role(&state, &headers, peer, team).await?;
    if role == "auditor" {
        return Err(error(StatusCode::FORBIDDEN, "auditor role is read-only"));
    }
    let res = sqlx::query(
        "UPDATE team_shared_assets SET deleted_at=now(),updated_at=now()
         WHERE team_id=$1 AND id=$2 AND deleted_at IS NULL AND (created_by=$3 OR $4)",
    )
    .bind(team)
    .bind(asset)
    .bind(actor)
    .bind(matches!(role.as_str(), "owner" | "admin"))
    .execute(&state.db)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "database error"))?;
    if res.rows_affected() == 0 {
        return Err(error(
            StatusCode::NOT_FOUND,
            "shared asset not found or removal not allowed",
        ));
    }
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn legacy() -> Value {
        json!({"id":"old", "kind":"snippet", "title":"Greeting", "subtitle":"", "target":"Hello"})
    }

    #[test]
    fn legacy_rejects_unknown_fields_and_versioned_reads() {
        let mut extra = legacy();
        extra["metadata"] = json!({"tags":["work"]});
        assert_eq!(
            legacy_entry(extra, false).unwrap_err().0,
            StatusCode::BAD_REQUEST
        );
        for version in [2, 99] {
            let envelope = json!({"version":version,"entry":legacy(),"metadata":{"tags":["work"],"snippet_keyword":"hi"}});
            assert_eq!(
                legacy_entry(envelope, true).unwrap_err().0,
                StatusCode::CONFLICT
            );
        }
    }

    #[test]
    fn documents_preserve_metadata_and_reject_invalid_input() {
        let old = document(legacy(), false).ok().unwrap();
        assert_eq!(encode_content_document(&old).unwrap(), legacy());
        let value = json!({"version":2,"entry":legacy(),"metadata":{"tags":["work"],"snippet_keyword":"hi"}});
        let doc = document(value.clone(), false).ok().unwrap();
        assert_eq!(encode_content_document(&doc).unwrap(), value);
        let mut unknown = value.clone();
        unknown["version"] = json!(3);
        assert_eq!(
            document(unknown, false).unwrap_err().0,
            StatusCode::BAD_REQUEST
        );
        let mut invalid = value.clone();
        invalid["metadata"]["snippet_keyword"] = json!("has spaces");
        assert_eq!(
            document(invalid, false).unwrap_err().0,
            StatusCode::BAD_REQUEST
        );
        let mut invalid_kind = value;
        invalid_kind["entry"]["kind"] = json!("script_command");
        assert_eq!(
            document(invalid_kind, false).unwrap_err().0,
            StatusCode::BAD_REQUEST
        );
        let mut extra = legacy();
        extra["surprise"] = json!(true);
        assert_eq!(
            document(extra, false).unwrap_err().0,
            StatusCode::BAD_REQUEST
        );
    }

    #[test]
    fn shared_assets_enforce_allowlist_and_strip_dangerous_fields() {
        let (title, cmd) = validate_shared_asset(
            "ai_command",
            &json!({
                "title": "Summarize Diff",
                "prompt": "Summarize {selection}",
                "allow_tools": true
            }),
        )
        .unwrap();
        assert_eq!(title, "Summarize Diff");
        assert_eq!(cmd["allow_tools"], true);

        let (name, agent) = validate_shared_asset(
            "ai_agent",
            &json!({
                "name": "Reviewer",
                "instructions": "Review carefully",
                "mcp_servers": ["github", "linear"]
            }),
        )
        .unwrap();
        assert_eq!(name, "Reviewer");
        assert_eq!(agent["mcp_servers"].as_array().unwrap().len(), 2);

        let (_, style) = validate_shared_asset(
            "dictation_style",
            &json!({
                "title": "Concise Notes",
                "instruction": "Convert into bullets",
                "base_style": "note"
            }),
        )
        .unwrap();
        assert_eq!(style["base_style"], "note");

        let ext_ok = validate_shared_asset(
            "private_extension",
            &json!({
                "name": "acme-tools",
                "version": "1.2.3",
                "sha256": "a".repeat(64),
                "package_url": "https://packages.acme.test/acme-tools-1.2.3.tgz",
                "permissions": ["network:https"]
            }),
        );
        assert!(ext_ok.is_ok());

        assert!(validate_shared_asset(
            "private_extension",
            &json!({
                "name": "acme-tools",
                "version": "not-semver",
                "sha256": "a".repeat(64),
                "package_url": "file:///etc/passwd"
            }),
        )
        .is_err());

        assert!(validate_shared_asset(
            "private_extension",
            &json!({
                "name": "acme-tools",
                "version": "1.2.3",
                "sha256": "a".repeat(64),
                "package_url": "https://user:pass@packages.acme.test/acme-tools.tgz"
            }),
        )
        .is_err());

        assert!(validate_shared_asset(
            "private_extension",
            &json!({
                "name": "acme-tools",
                "version": "1.2.3",
                "sha256": "a".repeat(64),
                "package_url": "/v1/store/../admin/secret"
            }),
        )
        .is_err());

        assert!(validate_shared_asset(
            "ai_agent",
            &json!({
                "name": "Bad Agent",
                "instructions": "Hi",
                "api_token": "secret"
            }),
        )
        .is_err());
    }
}
