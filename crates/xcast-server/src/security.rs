//! Account-scoped sessions and a one-way, atomic private-sync encryption upgrade.
use super::{account_id, bearer_hash, error, ApiError, AppState};
use crate::enterprise::PeerIp;
use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    Json,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::Row;
use uuid::Uuid;

fn db_error(_: sqlx::Error) -> ApiError {
    error(StatusCode::INTERNAL_SERVER_ERROR, "database error")
}
pub fn valid_name(name: &str) -> bool {
    !name.trim().is_empty() && name.len() <= 100 && !name.chars().any(char::is_control)
}

pub async fn sessions(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    let account = account_id(&headers, &state.db).await?;
    let hash = bearer_hash(&headers)?;
    let rows = sqlx::query("SELECT id, device_name, created_at::text, last_used_at::text, expires_at::text, revoked_at::text, token_hash=$2 AS current FROM api_tokens WHERE account_id=$1 ORDER BY created_at DESC, id")
        .bind(account).bind(hash).fetch_all(&state.db).await.map_err(db_error)?;
    Ok(Json(Value::Array(rows.into_iter().map(|r| json!({
        "id":r.get::<Uuid,_>("id"), "device_name":r.get::<String,_>("device_name"),
        "created_at":r.get::<String,_>("created_at"), "last_used_at":r.get::<Option<String>,_>("last_used_at"),
        "expires_at":r.get::<String,_>("expires_at"), "revoked_at":r.get::<Option<String>,_>("revoked_at"),
        "current":r.get::<bool,_>("current")
    })).collect())))
}
#[derive(Deserialize)]
pub struct Rename {
    device_name: String,
}
pub async fn rename(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Rename>,
) -> Result<StatusCode, ApiError> {
    if !valid_name(&body.device_name) {
        return Err(error(StatusCode::BAD_REQUEST, "invalid device name"));
    }
    let account = account_id(&headers, &state.db).await?;
    sqlx::query("UPDATE api_tokens SET device_name=$3 WHERE account_id=$1 AND token_hash=$2 AND revoked_at IS NULL AND expires_at>now()")
        .bind(account).bind(bearer_hash(&headers)?).bind(body.device_name.trim()).execute(&state.db).await.map_err(db_error)?;
    Ok(StatusCode::NO_CONTENT)
}
pub async fn revoke(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    let account = account_id(&headers, &state.db).await?;
    let result = sqlx::query(
        "UPDATE api_tokens SET revoked_at=COALESCE(revoked_at,now()) WHERE account_id=$1 AND id=$2",
    )
    .bind(account)
    .bind(id)
    .execute(&state.db)
    .await
    .map_err(db_error)?;
    if result.rows_affected() == 0 {
        return Err(error(StatusCode::NOT_FOUND, "session not found"));
    }
    Ok(StatusCode::NO_CONTENT)
}
pub async fn revoke_others(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<StatusCode, ApiError> {
    let account = account_id(&headers, &state.db).await?;
    sqlx::query("UPDATE api_tokens SET revoked_at=now() WHERE account_id=$1 AND token_hash<>$2 AND revoked_at IS NULL")
        .bind(account).bind(bearer_hash(&headers)?).execute(&state.db).await.map_err(db_error)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Serialize, Deserialize)]
pub struct Encryption {
    pub key_id: Option<String>,
    pub verifier: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rotated_at: Option<String>,
    #[serde(default)]
    pub rotation_count: i32,
}
pub async fn encryption(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Encryption>, ApiError> {
    let account = account_id(&headers, &state.db).await?;
    let row = sqlx::query(
        "SELECT key_id,verifier,to_char(rotated_at AT TIME ZONE 'UTC','YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS rotated_at,COALESCE(rotation_count,0) AS rotation_count FROM sync_encryption WHERE account_id=$1",
    )
        .bind(account)
        .fetch_optional(&state.db)
        .await
        .map_err(db_error)?;
    Ok(Json(match row {
        Some(r) => Encryption {
            key_id: Some(r.get("key_id")),
            verifier: Some(r.get("verifier")),
            rotated_at: r.get("rotated_at"),
            rotation_count: r.get("rotation_count"),
        },
        None => Encryption {
            key_id: None,
            verifier: None,
            rotated_at: None,
            rotation_count: 0,
        },
    }))
}
pub async fn rename_session(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
    Json(body): Json<Rename>,
) -> Result<StatusCode, ApiError> {
    if !valid_name(&body.device_name) {
        return Err(error(StatusCode::BAD_REQUEST, "invalid device name"));
    }
    let account = account_id(&headers, &state.db).await?;
    let result = sqlx::query(
        "UPDATE api_tokens SET device_name=$3 WHERE id=$1 AND account_id=$2 AND revoked_at IS NULL AND expires_at>now()",
    )
    .bind(id)
    .bind(account)
    .bind(body.device_name.trim())
    .execute(&state.db)
    .await
    .map_err(db_error)?;
    if result.rows_affected() == 0 {
        return Err(error(StatusCode::NOT_FOUND, "session not found"));
    }
    Ok(StatusCode::NO_CONTENT)
}
pub(crate) fn hex_id(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
pub fn valid_envelope_with_limit(value: &Value, key_id: &str, max_ciphertext_bytes: usize) -> bool {
    let max_b64 = (max_ciphertext_bytes / 3 + 1) * 4 + 8;
    value.as_object().is_some_and(|v| v.len() == 4)
        && value["v"] == 1
        && value["key_id"] == key_id
        && hex_id(key_id)
        && value["nonce"]
            .as_str()
            .and_then(|v| STANDARD.decode(v).ok())
            .is_some_and(|v| v.len() == 12)
        && value["ciphertext"]
            .as_str()
            .filter(|v| v.len() <= max_b64)
            .and_then(|v| STANDARD.decode(v).ok())
            .is_some_and(|v| (16..=max_ciphertext_bytes).contains(&v.len()))
}
pub fn valid_envelope(value: &Value, key_id: &str) -> bool {
    valid_envelope_with_limit(value, key_id, 1_100_000)
}
#[cfg(test)]
pub fn valid_encrypted_item(id: &str, payload: Option<&Value>, key_id: &str) -> bool {
    id.strip_prefix("enc:").is_some_and(hex_id)
        && payload.is_some_and(|v| valid_envelope(v, key_id))
}
pub fn valid_encrypted_item_for_collection(
    collection: &str,
    id: &str,
    payload: Option<&Value>,
    key_id: &str,
) -> bool {
    let limit = xcast_core::sync_config::max_collection_payload_bytes(collection).saturating_add(4096);
    id.strip_prefix("enc:").is_some_and(hex_id)
        && payload.is_some_and(|v| valid_envelope_with_limit(v, key_id, limit))
}
#[derive(Deserialize)]
pub struct UpgradeItem {
    collection: String,
    item_id: String,
    expected_revision: i64,
    encrypted_id: String,
    payload: Value,
    deleted: bool,
}
#[derive(Deserialize)]
pub struct Upgrade {
    key_id: String,
    verifier: Value,
    items: Vec<UpgradeItem>,
}
pub async fn upgrade(
    State(state): State<AppState>,
    PeerIp(peer): PeerIp,
    headers: HeaderMap,
    Json(body): Json<Upgrade>,
) -> Result<StatusCode, ApiError> {
    if !valid_envelope(&body.verifier, &body.key_id)
        || body.items.iter().any(|i| {
            !super::valid_collection(&i.collection)
                || !valid_encrypted_item_for_collection(
                    &i.collection,
                    &i.encrypted_id,
                    Some(&i.payload),
                    &body.key_id,
                )
        })
    {
        return Err(error(StatusCode::BAD_REQUEST, "invalid encrypted snapshot"));
    }
    let account = account_id(&headers, &state.db).await?;
    crate::enterprise::check_account_ip_policies(&state.db, account, &headers, peer).await?;
    let mut tx = state.db.begin().await.map_err(db_error)?;
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1,0))")
        .bind(account.to_string())
        .execute(&mut *tx)
        .await
        .map_err(db_error)?;
    let enabled: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM sync_encryption WHERE account_id=$1)")
            .bind(account)
            .fetch_one(&mut *tx)
            .await
            .map_err(db_error)?;
    if enabled {
        return Err(error(StatusCode::CONFLICT, "encryption already enabled"));
    }
    let rows = sqlx::query(
        "SELECT collection,item_id,revision,deleted FROM sync_items WHERE account_id=$1",
    )
    .bind(account)
    .fetch_all(&mut *tx)
    .await
    .map_err(db_error)?;
    let mut snapshot: std::collections::HashMap<_, _> = rows
        .into_iter()
        .map(|r| {
            (
                (
                    r.get::<String, _>("collection"),
                    r.get::<String, _>("item_id"),
                ),
                (r.get::<i64, _>("revision"), r.get::<bool, _>("deleted")),
            )
        })
        .collect();
    let mut ids = std::collections::HashSet::new();
    if snapshot.len() != body.items.len()
        || body.items.iter().any(|i| {
            snapshot.remove(&(i.collection.clone(), i.item_id.clone()))
                != Some((i.expected_revision, i.deleted))
                || !ids.insert((i.collection.clone(), i.encrypted_id.clone()))
        })
    {
        return Err(error(
            StatusCode::CONFLICT,
            "sync changed during encryption upgrade; retry",
        ));
    }
    sqlx::query("DELETE FROM sync_items WHERE account_id=$1")
        .bind(account)
        .execute(&mut *tx)
        .await
        .map_err(db_error)?;
    for i in body.items {
        sqlx::query("INSERT INTO sync_items(account_id,collection,item_id,payload,deleted,revision) VALUES($1,$2,$3,$4,$5,nextval('sync_revision_seq'))")
            .bind(account).bind(i.collection).bind(i.encrypted_id).bind(i.payload).bind(i.deleted).execute(&mut *tx).await.map_err(db_error)?;
    }
    sqlx::query("INSERT INTO sync_encryption(account_id,key_id,verifier) VALUES($1,$2,$3)")
        .bind(account)
        .bind(body.key_id)
        .bind(body.verifier)
        .execute(&mut *tx)
        .await
        .map_err(db_error)?;
    tx.commit().await.map_err(db_error)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct Rotate {
    old_key_id: String,
    new_key_id: String,
    verifier: Value,
    items: Vec<UpgradeItem>,
}

pub(crate) fn validate_rotation_request(body: &Rotate) -> Result<(), &'static str> {
    if !hex_id(&body.old_key_id)
        || body.old_key_id == body.new_key_id
        || !valid_envelope(&body.verifier, &body.new_key_id)
    {
        return Err("invalid rotation key or verifier");
    }
    if body.items.iter().any(|i| {
        !super::valid_collection(&i.collection)
            || !valid_encrypted_item_for_collection(
                &i.collection,
                &i.encrypted_id,
                Some(&i.payload),
                &body.new_key_id,
            )
    }) {
        return Err("invalid rotated encrypted snapshot");
    }
    Ok(())
}

pub async fn rotate(
    State(state): State<AppState>,
    PeerIp(peer): PeerIp,
    headers: HeaderMap,
    Json(body): Json<Rotate>,
) -> Result<StatusCode, ApiError> {
    validate_rotation_request(&body).map_err(|msg| error(StatusCode::BAD_REQUEST, msg))?;
    let account = account_id(&headers, &state.db).await?;
    crate::enterprise::check_account_ip_policies(&state.db, account, &headers, peer).await?;
    let current_hash = bearer_hash(&headers)?;
    let mut tx = state.db.begin().await.map_err(db_error)?;
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1,0))")
        .bind(account.to_string())
        .execute(&mut *tx)
        .await
        .map_err(db_error)?;
    let current_key: Option<String> =
        sqlx::query_scalar("SELECT key_id FROM sync_encryption WHERE account_id=$1")
            .bind(account)
            .fetch_optional(&mut *tx)
            .await
            .map_err(db_error)?;
    match current_key.as_deref() {
        None => return Err(error(StatusCode::CONFLICT, "encryption not enabled")),
        Some(key) if key != body.old_key_id => {
            return Err(error(StatusCode::CONFLICT, "encryption key id mismatch"))
        }
        Some(_) => {}
    }
    let rows = sqlx::query(
        "SELECT collection,item_id,revision,deleted FROM sync_items WHERE account_id=$1",
    )
    .bind(account)
    .fetch_all(&mut *tx)
    .await
    .map_err(db_error)?;
    let mut snapshot: std::collections::HashMap<_, _> = rows
        .into_iter()
        .map(|r| {
            (
                (
                    r.get::<String, _>("collection"),
                    r.get::<String, _>("item_id"),
                ),
                (r.get::<i64, _>("revision"), r.get::<bool, _>("deleted")),
            )
        })
        .collect();
    let mut ids = std::collections::HashSet::new();
    if snapshot.len() != body.items.len()
        || body.items.iter().any(|i| {
            snapshot.remove(&(i.collection.clone(), i.item_id.clone()))
                != Some((i.expected_revision, i.deleted))
                || !ids.insert((i.collection.clone(), i.encrypted_id.clone()))
        })
    {
        return Err(error(
            StatusCode::CONFLICT,
            "sync changed during key rotation; retry",
        ));
    }
    sqlx::query("DELETE FROM sync_items WHERE account_id=$1")
        .bind(account)
        .execute(&mut *tx)
        .await
        .map_err(db_error)?;
    for i in body.items {
        sqlx::query("INSERT INTO sync_items(account_id,collection,item_id,payload,deleted,revision) VALUES($1,$2,$3,$4,$5,nextval('sync_revision_seq'))")
            .bind(account).bind(i.collection).bind(i.encrypted_id).bind(i.payload).bind(i.deleted).execute(&mut *tx).await.map_err(db_error)?;
    }
    sqlx::query("UPDATE sync_encryption SET key_id=$2,verifier=$3,rotated_at=now(),rotation_count=rotation_count+1 WHERE account_id=$1")
        .bind(account)
        .bind(body.new_key_id)
        .bind(body.verifier)
        .execute(&mut *tx)
        .await
        .map_err(db_error)?;
    sqlx::query(
        "UPDATE api_tokens SET revoked_at=COALESCE(revoked_at,now()) WHERE account_id=$1 AND token_hash<>$2 AND revoked_at IS NULL",
    )
    .bind(account)
    .bind(current_hash)
    .execute(&mut *tx)
    .await
    .map_err(db_error)?;
    tx.commit().await.map_err(db_error)?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn wipe_sync(
    State(state): State<AppState>,
    PeerIp(peer): PeerIp,
    headers: HeaderMap,
) -> Result<StatusCode, ApiError> {
    let account = account_id(&headers, &state.db).await?;
    crate::enterprise::check_account_ip_policies(&state.db, account, &headers, peer).await?;
    let mut tx = state.db.begin().await.map_err(db_error)?;
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1,0))")
        .bind(account.to_string())
        .execute(&mut *tx)
        .await
        .map_err(db_error)?;
    sqlx::query("DELETE FROM sync_items WHERE account_id=$1")
        .bind(account)
        .execute(&mut *tx)
        .await
        .map_err(db_error)?;
    sqlx::query("DELETE FROM sync_encryption WHERE account_id=$1")
        .bind(account)
        .execute(&mut *tx)
        .await
        .map_err(db_error)?;
    tx.commit().await.map_err(db_error)?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names_and_envelopes_are_bounded_and_strict() {
        assert!(valid_name("Office Mac"));
        assert!(!valid_name(" "));
        assert!(!valid_name("Mac\n"));
        assert!(!valid_name(&"x".repeat(101)));
        let id = "a".repeat(64);
        let mut v = json!({"v":1,"key_id":id,"nonce":STANDARD.encode([0;12]),"ciphertext":STANDARD.encode([0;16])});
        assert!(valid_encrypted_item(&format!("enc:{id}"), Some(&v), &id));
        assert!(!valid_encrypted_item("snippet:secret title", Some(&v), &id));
        assert!(!valid_encrypted_item(&format!("enc:{id}"), None, &id));
        v["nonce"] = json!("invalid");
        assert!(!valid_envelope(&v, &id));
        v["nonce"] = json!(STANDARD.encode([0; 12]));
        v["extra"] = json!("plaintext");
        assert!(!valid_envelope(&v, &id));
    }

    #[test]
    fn rotation_validator_enforces_distinct_keys_and_r10_collections() {
        let old_id = "a".repeat(64);
        let new_id = "b".repeat(64);
        let verifier = json!({"v":1,"key_id":new_id,"nonce":STANDARD.encode([1;12]),"ciphertext":STANDARD.encode([2;32])});
        let item_payload = json!({"v":1,"key_id":new_id,"nonce":STANDARD.encode([3;12]),"ciphertext":STANDARD.encode([4;32])});
        let valid = Rotate {
            old_key_id: old_id.clone(),
            new_key_id: new_id.clone(),
            verifier: verifier.clone(),
            items: vec![UpgradeItem {
                collection: "ai_commands".into(),
                item_id: format!("enc:{old_id}"),
                expected_revision: 5,
                encrypted_id: format!("enc:{new_id}"),
                payload: item_payload.clone(),
                deleted: false,
            }],
        };
        assert!(validate_rotation_request(&valid).is_ok());

        let same_key = Rotate {
            old_key_id: new_id.clone(),
            new_key_id: new_id.clone(),
            verifier: verifier.clone(),
            items: vec![],
        };
        assert!(validate_rotation_request(&same_key).is_err());

        let bad_collection = Rotate {
            old_key_id: old_id.clone(),
            new_key_id: new_id.clone(),
            verifier,
            items: vec![UpgradeItem {
                collection: "clipboard_history".into(),
                item_id: format!("enc:{old_id}"),
                expected_revision: 1,
                encrypted_id: format!("enc:{new_id}"),
                payload: item_payload,
                deleted: false,
            }],
        };
        assert!(validate_rotation_request(&bad_collection).is_err());
    }
}
