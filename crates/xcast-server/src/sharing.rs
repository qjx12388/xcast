use crate::{account_id, error, saas, ApiError, AppState};
use axum::{
    extract::{Path, Request, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    middleware::Next,
    response::Response,
    Json,
};
use serde::Serialize;
use sqlx::Row;
use uuid::Uuid;
use xcast_core::{validate_shared_entry, Entry};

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

pub async fn publish(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(team): Path<Uuid>,
    Json(mut entry): Json<Entry>,
) -> Result<(StatusCode, Json<SharedItem>), ApiError> {
    let publisher = account_id(&headers, &state.db).await?;
    saas::role(&state, &headers, team).await?;
    validate_shared_entry(&entry).map_err(|_| {
        error(
            StatusCode::BAD_REQUEST,
            "invalid shared Quicklink or Snippet",
        )
    })?;
    let id = Uuid::new_v4();
    entry.id = id.to_string();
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
        .bind(serde_json::json!(entry))
        .execute(&mut *tx)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "database error"))?;
    tx.commit()
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "database error"))?;
    Ok((
        StatusCode::CREATED,
        Json(SharedItem {
            id,
            publisher_id: publisher,
            entry,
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
            let entry = serde_json::from_value(row.get("entry")).map_err(|_| {
                error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "invalid stored shared item",
                )
            })?;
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
    Ok(Json(entry))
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
