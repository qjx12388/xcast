use crate::{account_id, error, saas, ApiError, AppState};
use axum::{
    extract::{Path, Request, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    middleware::Next,
    response::Response,
    Json,
};
use serde::Serialize;
use serde_json::Value;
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
    headers: HeaderMap,
    Path(team): Path<Uuid>,
    Json(value): Json<Value>,
) -> Result<(StatusCode, Json<SharedItem>), ApiError> {
    let publisher = account_id(&headers, &state.db).await?;
    saas::role(&state, &headers, team).await?;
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
    headers: HeaderMap,
    Path(team): Path<Uuid>,
    Json(value): Json<Value>,
) -> Result<(StatusCode, Json<SharedDocument>), ApiError> {
    let publisher = account_id(&headers, &state.db).await?;
    saas::role(&state, &headers, team).await?;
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
    headers: HeaderMap,
    Path(team): Path<Uuid>,
) -> Result<Json<Vec<SharedItem>>, ApiError> {
    saas::role(&state, &headers, team).await?;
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
    headers: HeaderMap,
    Path((team, item)): Path<(Uuid, Uuid)>,
) -> Result<Json<serde_json::Value>, ApiError> {
    saas::role(&state, &headers, team).await?;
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
    headers: HeaderMap,
    Path(team): Path<Uuid>,
) -> Result<Json<Vec<SharedDocument>>, ApiError> {
    saas::role(&state, &headers, team).await?;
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
    headers: HeaderMap,
    Path((team, item)): Path<(Uuid, Uuid)>,
) -> Result<Json<Value>, ApiError> {
    saas::role(&state, &headers, team).await?;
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
    headers: HeaderMap,
    Path((team, item)): Path<(Uuid, Uuid)>,
) -> Result<StatusCode, ApiError> {
    let actor = account_id(&headers, &state.db).await?;
    let role = saas::role(&state, &headers, team).await?;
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
}
