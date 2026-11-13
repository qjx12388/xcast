use axum::{
    extract::{Path, Query, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::{PgPool, Postgres, Row, Transaction};
use uuid::Uuid;

use crate::{account_id, error, ApiError, AppState};

fn db_error(err: sqlx::Error) -> ApiError {
    tracing::error!(error = %err, "store database operation failed");
    error(StatusCode::INTERNAL_SERVER_ERROR, "database error")
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/me", get(me))
        .route("/profile", axum::routing::put(profile))
        .route("/releases", get(releases))
        .route(
            "/releases/{kind}/{name}/{version}/decision",
            post(decide_release),
        )
        .route("/releases/{kind}/{name}/{version}/archive", get(preview))
        .route("/releases/{kind}/{name}/{version}/safety", post(decide_safety))
        .route("/reports", get(reports).post(report))
        .route("/reports/{id}/decision", post(decide_report))
        .route("/audit", get(audit))
        .layer(axum::extract::DefaultBodyLimit::max(8192))
        .layer(axum::middleware::from_fn(crate::sharing::private_response))
}

pub async fn web(Path(asset): Path<String>) -> Response {
    let (mime, content) = match asset.as_str() {
        "app.js" => (
            "text/javascript; charset=utf-8",
            include_str!("store_web/app.js"),
        ),
        "style.css" => (
            "text/css; charset=utf-8",
            include_str!("store_web/style.css"),
        ),
        _ => return StatusCode::NOT_FOUND.into_response(),
    };
    web_response(mime, content)
}

pub async fn page() -> Response {
    web_response(
        "text/html; charset=utf-8",
        include_str!("store_web/index.html"),
    )
}

fn web_response(mime: &'static str, content: &'static str) -> Response {
    ([
        (header::CONTENT_TYPE.as_str(), mime),
        (header::CACHE_CONTROL.as_str(), "no-store"),
        ("x-content-type-options", "nosniff"),
        ("referrer-policy", "no-referrer"),
        ("content-security-policy", "default-src 'self'; script-src 'self'; style-src 'self'; connect-src 'self'; img-src 'self' data:; frame-ancestors 'none'; base-uri 'none'; form-action 'self'"),
    ], content).into_response()
}

async fn operator(db: &PgPool, account: Uuid) -> Result<bool, ApiError> {
    sqlx::query_scalar("SELECT store_operator FROM accounts WHERE id=$1")
        .bind(account)
        .fetch_one(db)
        .await
        .map_err(db_error)
}

// Hold the role stable until the decision commits, including concurrent CLI revocations.
async fn locked_operator(
    tx: &mut Transaction<'_, Postgres>,
    account: Uuid,
) -> Result<bool, ApiError> {
    sqlx::query_scalar("SELECT store_operator FROM accounts WHERE id=$1 FOR SHARE")
        .bind(account)
        .fetch_one(&mut **tx)
        .await
        .map_err(db_error)
}

pub async fn set_operator(db: &PgPool, email: &str, grant: bool) -> anyhow::Result<()> {
    let mut tx = db.begin().await?;
    let id: Uuid = sqlx::query_scalar(
        "UPDATE accounts SET store_operator=$2 WHERE lower(email)=lower($1) RETURNING id",
    )
    .bind(email)
    .bind(grant)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| anyhow::anyhow!("account not found; provision it first"))?;
    sqlx::query("INSERT INTO store_audit(action,kind,name,version,reason) VALUES ($1,'operator',$2,'','Local server CLI')")
        .bind(if grant { "operator-granted" } else { "operator-revoked" })
        .bind(id.to_string()).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

pub async fn submit(
    tx: &mut Transaction<'_, Postgres>,
    kind: &str,
    name: &str,
    version: &str,
    publisher: Uuid,
    manifest: Value,
) -> Result<(), ApiError> {
    sqlx::query("SELECT id FROM accounts WHERE id=$1 FOR NO KEY UPDATE")
        .bind(publisher)
        .execute(&mut **tx)
        .await
        .map_err(db_error)?;
    let pending: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM store_releases WHERE publisher_account_id=$1 AND status='pending'",
    )
    .bind(publisher)
    .fetch_one(&mut **tx)
    .await
    .map_err(db_error)?;
    if pending >= 20 {
        return Err(error(
            StatusCode::CONFLICT,
            "pending submission limit reached; withdraw or review existing submissions",
        ));
    }
    sqlx::query("INSERT INTO store_releases(kind,name,version,publisher_account_id,manifest) VALUES ($1,$2,$3,$4,$5)")
        .bind(kind).bind(name).bind(version).bind(publisher).bind(manifest)
        .execute(&mut **tx).await.map_err(db_error)?;
    event(
        tx,
        publisher,
        "submitted",
        kind,
        name,
        version,
        "Awaiting human review",
    )
    .await
}

async fn event(
    tx: &mut Transaction<'_, Postgres>,
    actor: Uuid,
    action: &str,
    kind: &str,
    name: &str,
    version: &str,
    reason: &str,
) -> Result<(), ApiError> {
    sqlx::query("INSERT INTO store_audit(actor_account_id,action,kind,name,version,reason) VALUES ($1,$2,$3,$4,$5,$6)")
        .bind(actor).bind(action).bind(kind).bind(name).bind(version).bind(reason)
        .execute(&mut **tx).await.map_err(db_error)?;
    Ok(())
}

async fn me(State(state): State<AppState>, headers: HeaderMap) -> Result<Json<Value>, ApiError> {
    let id = account_id(&headers, &state.db).await?;
    let ops = operator(&state.db, id).await?;
    let profile = publisher_profile(&state.db, id).await?;
    let stats: Value = sqlx::query_scalar("SELECT jsonb_build_object('pending',count(*) FILTER(WHERE status='pending'),'approved',count(*) FILTER(WHERE status='approved'),'rejected',count(*) FILTER(WHERE status='rejected'),'withdrawn',count(*) FILTER(WHERE status='withdrawn')) FROM store_releases WHERE $2 OR publisher_account_id=$1")
        .bind(id).bind(ops).fetch_one(&state.db).await.map_err(db_error)?;
    Ok(Json(
        json!({"account_id":id,"is_operator":ops,"profile":profile,"stats":stats}),
    ))
}

async fn publisher_profile(db: &PgPool, id: Uuid) -> Result<Value, ApiError> {
    let profile: Option<Value> = sqlx::query_scalar("SELECT jsonb_build_object('account_id',account_id,'display_name',display_name,'website',website,'support_url',support_url) FROM store_publishers WHERE account_id=$1")
        .bind(id).fetch_optional(db).await.map_err(db_error)?;
    Ok(profile.unwrap_or_else(|| json!({"account_id":id,"display_name":format!("Publisher {}", &id.to_string()[..8]),"website":"","support_url":""})))
}

pub async fn publisher(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<Value>, ApiError> {
    let exists: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM store_releases WHERE publisher_account_id=$1 AND status='approved')")
        .bind(id).fetch_one(&state.db).await.map_err(db_error)?;
    if !exists {
        return Err(error(StatusCode::NOT_FOUND, "publisher not found"));
    }
    Ok(Json(publisher_profile(&state.db, id).await?))
}

#[derive(Deserialize)]
struct Profile {
    display_name: String,
    website: String,
    support_url: String,
}
fn valid_link(value: &str) -> bool {
    value.is_empty()
        || (value.len() <= 2048
            && reqwest::Url::parse(value).is_ok_and(|u| {
                u.scheme() == "https"
                    && u.host_str().is_some()
                    && u.username().is_empty()
                    && u.password().is_none()
            }))
}
async fn profile(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Profile>,
) -> Result<Json<Value>, ApiError> {
    let id = account_id(&headers, &state.db).await?;
    let name = body.display_name.trim();
    if name.is_empty()
        || name.chars().count() > 80
        || name.chars().any(char::is_control)
        || !valid_link(&body.website)
        || !valid_link(&body.support_url)
    {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "invalid publisher profile; links must use HTTPS",
        ));
    }
    let mut tx = state.db.begin().await.map_err(db_error)?;
    sqlx::query("INSERT INTO store_publishers(account_id,display_name,website,support_url) VALUES ($1,$2,$3,$4) ON CONFLICT(account_id) DO UPDATE SET display_name=$2,website=$3,support_url=$4")
        .bind(id).bind(name).bind(&body.website).bind(&body.support_url).execute(&mut *tx).await.map_err(db_error)?;
    event(
        &mut tx,
        id,
        "profile-updated",
        "publisher",
        &id.to_string(),
        "",
        name,
    )
    .await?;
    tx.commit().await.map_err(db_error)?;
    Ok(Json(publisher_profile(&state.db, id).await?))
}

#[derive(Deserialize, Default)]
struct Page {
    before: Option<i64>,
    status: Option<String>,
}
fn list_page(rows: Vec<Value>) -> Json<Value> {
    let mut items = rows;
    let next = if items.len() > 50 {
        items.truncate(50);
        items.last().and_then(|v| v["id"].as_i64())
    } else {
        None
    };
    Json(json!({"items":items,"next_cursor":next}))
}

async fn releases(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<Page>,
) -> Result<Json<Value>, ApiError> {
    let id = account_id(&headers, &state.db).await?;
    let ops = operator(&state.db, id).await?;
    if query
        .status
        .as_deref()
        .is_some_and(|s| !matches!(s, "pending" | "approved" | "rejected" | "withdrawn"))
    {
        return Err(error(StatusCode::BAD_REQUEST, "invalid status"));
    }
    let rows = sqlx::query_scalar("SELECT to_jsonb(r) || jsonb_build_object('safety', COALESCE((SELECT to_jsonb(s) FROM store_restrictions s WHERE s.kind=r.kind AND s.name=r.name AND s.version=r.version),'{\"revision\":0,\"disabled\":false}'::jsonb),'package_safety',COALESCE((SELECT to_jsonb(s) FROM store_restrictions s WHERE s.kind=r.kind AND s.name=r.name AND s.version=''),'{\"revision\":0,\"disabled\":false}'::jsonb)) FROM store_releases r WHERE ($1 OR publisher_account_id=$2) AND ($3::bigint IS NULL OR id<$3) AND ($4::text IS NULL OR status=$4) ORDER BY id DESC LIMIT 51")
        .bind(ops).bind(id).bind(query.before).bind(query.status).fetch_all(&state.db).await.map_err(db_error)?;
    Ok(list_page(rows))
}

#[derive(Deserialize)]
struct Decision {
    status: String,
    reason: String,
    expected_revision: i64,
}
fn valid_reason(reason: &str) -> bool {
    !reason.trim().is_empty() && reason.len() <= 4000 && !reason.contains('\0')
}
fn transition(from: &str, to: &str, ops: bool, own: bool) -> bool {
    match (from, to) {
        ("pending", "approved" | "rejected") | ("withdrawn", "approved") => ops && !own,
        ("pending" | "approved", "withdrawn") => ops || own,
        _ => false,
    }
}

async fn decide_release(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((kind, name, version)): Path<(String, String, String)>,
    Json(body): Json<Decision>,
) -> Result<Json<Value>, ApiError> {
    let actor = account_id(&headers, &state.db).await?;
    if !valid_reason(&body.reason) {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "a reason of 1 to 4000 bytes is required",
        ));
    }
    let mut tx = state.db.begin().await.map_err(db_error)?;
    let ops = locked_operator(&mut tx, actor).await?;
    let row = sqlx::query("SELECT id,publisher_account_id,status,revision FROM store_releases WHERE kind=$1 AND name=$2 AND version=$3 FOR UPDATE")
        .bind(&kind).bind(&name).bind(&version).fetch_optional(&mut *tx).await.map_err(db_error)?
        .ok_or_else(|| error(StatusCode::NOT_FOUND, "submission not found"))?;
    let own = row.get::<Uuid, _>("publisher_account_id") == actor;
    if !ops && !own {
        return Err(error(
            StatusCode::FORBIDDEN,
            "submission belongs to another publisher",
        ));
    }
    if body.expected_revision != row.get::<i64, _>("revision") {
        return Err(error(
            StatusCode::CONFLICT,
            "submission changed; refresh before deciding",
        ));
    }
    if !transition(row.get("status"), &body.status, ops, own) {
        return Err(error(
            StatusCode::FORBIDDEN,
            "transition not allowed; operators cannot approve or reject their own submissions",
        ));
    }
    let result: Value = sqlx::query_scalar("UPDATE store_releases r SET status=$2,reason=$3,revision=revision+1,updated_at=now() WHERE id=$1 RETURNING to_jsonb(r)")
        .bind(row.get::<i64,_>("id")).bind(&body.status).bind(body.reason.trim()).fetch_one(&mut *tx).await.map_err(db_error)?;
    event(
        &mut tx,
        actor,
        &body.status,
        &kind,
        &name,
        &version,
        body.reason.trim(),
    )
    .await?;
    tx.commit().await.map_err(db_error)?;
    Ok(Json(result))
}

async fn preview(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((kind, name, version)): Path<(String, String, String)>,
) -> Result<Response, ApiError> {
    let id = account_id(&headers, &state.db).await?;
    let ops = operator(&state.db, id).await?;
    if kind != "extensions" {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "container images must be inspected by immutable digest",
        ));
    }
    let archive: Option<Vec<u8>> = sqlx::query_scalar("SELECT v.archive FROM store_versions v JOIN store_releases r ON r.kind='extensions' AND r.name=v.name AND r.version=v.version WHERE r.name=$1 AND r.version=$2 AND ($3 OR r.publisher_account_id=$4)")
        .bind(name).bind(version).bind(ops).bind(id).fetch_optional(&state.db).await.map_err(db_error)?;
    Ok((
        [
            (header::CONTENT_TYPE, "application/gzip"),
            (
                header::CONTENT_DISPOSITION,
                "attachment; filename=extension.tar.gz",
            ),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        archive.ok_or_else(|| error(StatusCode::NOT_FOUND, "submission not found"))?,
    )
        .into_response())
}

#[derive(Deserialize)]
struct Report {
    kind: String,
    name: String,
    version: String,
    category: String,
    reason: String,
}
async fn report(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Report>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let id = account_id(&headers, &state.db).await?;
    if !matches!(
        body.category.as_str(),
        "malware" | "privacy" | "broken" | "abuse"
    ) || !valid_reason(&body.reason)
    {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "invalid report category or reason",
        ));
    }
    let mut tx = state.db.begin().await.map_err(db_error)?;
    sqlx::query("SELECT id FROM accounts WHERE id=$1 FOR NO KEY UPDATE")
        .bind(id)
        .execute(&mut *tx)
        .await
        .map_err(db_error)?;
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM store_reports WHERE reporter_account_id=$1 AND status='open'",
    )
    .bind(id)
    .fetch_one(&mut *tx)
    .await
    .map_err(db_error)?;
    if count >= 100 {
        return Err(error(
            StatusCode::TOO_MANY_REQUESTS,
            "open report limit reached",
        ));
    }
    let release: Option<i64> = sqlx::query_scalar("SELECT id FROM store_releases WHERE kind=$1 AND name=$2 AND version=$3 AND status IN ('approved','withdrawn')")
        .bind(&body.kind).bind(&body.name).bind(&body.version).fetch_optional(&mut *tx).await.map_err(db_error)?;
    let release =
        release.ok_or_else(|| error(StatusCode::NOT_FOUND, "public release not found"))?;
    let result: Option<Value> = sqlx::query_scalar("INSERT INTO store_reports(release_id,reporter_account_id,category,reason) VALUES ($1,$2,$3,$4) ON CONFLICT (release_id,reporter_account_id) WHERE status='open' DO NOTHING RETURNING to_jsonb(store_reports)")
        .bind(release).bind(id).bind(&body.category).bind(body.reason.trim()).fetch_optional(&mut *tx).await.map_err(db_error)?;
    let result = result.ok_or_else(|| {
        error(
            StatusCode::CONFLICT,
            "you already have an open report for this release",
        )
    })?;
    // Report details stay in the restricted report queue, not in general audit entries.
    event(
        &mut tx,
        id,
        "reported",
        &body.kind,
        &body.name,
        &body.version,
        &format!("Report {} ({})", result["id"], body.category),
    )
    .await?;
    tx.commit().await.map_err(db_error)?;
    Ok((StatusCode::CREATED, Json(result)))
}

async fn reports(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<Page>,
) -> Result<Json<Value>, ApiError> {
    let id = account_id(&headers, &state.db).await?;
    let ops = operator(&state.db, id).await?;
    if query
        .status
        .as_deref()
        .is_some_and(|s| !matches!(s, "open" | "resolved" | "dismissed"))
    {
        return Err(error(StatusCode::BAD_REQUEST, "invalid status"));
    }
    let rows = sqlx::query_scalar("SELECT to_jsonb(p) || jsonb_build_object('kind',r.kind,'name',r.name,'version',r.version) FROM store_reports p JOIN store_releases r ON r.id=p.release_id WHERE ($1 OR p.reporter_account_id=$2) AND ($3::bigint IS NULL OR p.id<$3) AND ($4::text IS NULL OR p.status=$4) ORDER BY p.id DESC LIMIT 51")
        .bind(ops).bind(id).bind(query.before).bind(query.status).fetch_all(&state.db).await.map_err(db_error)?;
    Ok(list_page(rows))
}

async fn decide_report(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Json(body): Json<Decision>,
) -> Result<Json<Value>, ApiError> {
    let actor = account_id(&headers, &state.db).await?;
    if !matches!(body.status.as_str(), "resolved" | "dismissed") || !valid_reason(&body.reason) {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "invalid resolution or reason",
        ));
    }
    let mut tx = state.db.begin().await.map_err(db_error)?;
    if !locked_operator(&mut tx, actor).await? {
        return Err(error(StatusCode::FORBIDDEN, "store operator role required"));
    }
    let row = sqlx::query("SELECT p.status,p.revision,r.kind,r.name,r.version FROM store_reports p JOIN store_releases r ON r.id=p.release_id WHERE p.id=$1 FOR UPDATE OF p")
        .bind(id).fetch_optional(&mut *tx).await.map_err(db_error)?
        .ok_or_else(|| error(StatusCode::NOT_FOUND,"report not found"))?;
    if row.get::<String, _>("status") != "open"
        || row.get::<i64, _>("revision") != body.expected_revision
    {
        return Err(error(
            StatusCode::CONFLICT,
            "report changed; refresh before deciding",
        ));
    }
    let result: Value = sqlx::query_scalar("UPDATE store_reports p SET status=$2,resolution=$3,revision=revision+1,updated_at=now() WHERE id=$1 RETURNING to_jsonb(p)")
        .bind(id).bind(&body.status).bind(body.reason.trim()).fetch_one(&mut *tx).await.map_err(db_error)?;
    event(
        &mut tx,
        actor,
        &format!("report-{}", body.status),
        row.get("kind"),
        row.get("name"),
        row.get("version"),
        &format!("Report {id}: {}", body.reason.trim()),
    )
    .await?;
    tx.commit().await.map_err(db_error)?;
    Ok(Json(result))
}

async fn audit(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<Page>,
) -> Result<Json<Value>, ApiError> {
    let id = account_id(&headers, &state.db).await?;
    if !operator(&state.db, id).await? {
        return Err(error(StatusCode::FORBIDDEN, "store operator role required"));
    }
    Ok(list_page(sqlx::query_scalar("SELECT to_jsonb(a) FROM store_audit a WHERE $1::bigint IS NULL OR id<$1 ORDER BY id DESC LIMIT 51")
        .bind(query.before).fetch_all(&state.db).await.map_err(db_error)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn moderation_requires_independent_operator_and_valid_transition() {
        assert!(transition("pending", "approved", true, false));
        assert!(transition("pending", "rejected", true, false));
        assert!(!transition("pending", "approved", false, true));
        assert!(!transition("pending", "approved", true, true));
        assert!(transition("approved", "withdrawn", false, true));
        assert!(transition("approved", "withdrawn", true, false));
        assert!(!transition("approved", "withdrawn", false, false));
        assert!(transition("withdrawn", "approved", true, false));
        assert!(!transition("rejected", "approved", true, false));
        assert!(!transition("approved", "approved", true, false));
    }
    #[test]
    fn profile_and_reasons_reject_unsafe_values() {
        assert!(valid_link("https://example.com/support?a=b"));
        assert!(valid_link(""));
        for link in [
            "javascript:alert(1)",
            "http://example.com",
            "https://user:secret@example.com",
            "data:text/html,hello",
        ] {
            assert!(!valid_link(link));
        }
        assert!(!valid_reason("  "));
        assert!(!valid_reason("a\0b"));
        assert!(!valid_reason(&"a".repeat(4001)));
        assert!(valid_reason("Requires new permissions"));
    }
}

#[derive(Deserialize)]
struct SafetyDecision {
    scope: String,
    disabled: bool,
    reason: String,
    expected_revision: i64,
}
async fn decide_safety(
    State(state): State<AppState>, headers: HeaderMap,
    Path((kind,name,version)): Path<(String,String,String)>,
    Json(body): Json<SafetyDecision>,
) -> Result<Json<Value>, ApiError> {
    let actor = account_id(&headers, &state.db).await?;
    if !matches!(body.scope.as_str(), "version" | "package") || !valid_reason(&body.reason) {
        return Err(error(StatusCode::BAD_REQUEST, "invalid scope or public safety reason"));
    }
    let mut tx = state.db.begin().await.map_err(db_error)?;
    if !locked_operator(&mut tx, actor).await? {
        return Err(error(StatusCode::FORBIDDEN, "operator role required"));
    }
    let publisher: Uuid = sqlx::query_scalar("SELECT publisher_account_id FROM store_releases WHERE kind=$1 AND name=$2 AND version=$3")
        .bind(&kind).bind(&name).bind(&version).fetch_optional(&mut *tx).await.map_err(db_error)?
        .ok_or_else(|| error(StatusCode::NOT_FOUND, "submission not found"))?;
    if !body.disabled && publisher == actor {
        return Err(error(StatusCode::FORBIDDEN, "independent operator required for safety restoration"));
    }
    let target = if body.scope == "package" { "" } else { &version };
    sqlx::query("INSERT INTO store_restrictions(kind,name,version,publisher_account_id) VALUES($1,$2,$3,$4) ON CONFLICT DO NOTHING")
        .bind(&kind).bind(&name).bind(target).bind(publisher).execute(&mut *tx).await.map_err(db_error)?;
    let revision: i64 = sqlx::query_scalar("SELECT revision FROM store_restrictions WHERE kind=$1 AND name=$2 AND version=$3 FOR UPDATE")
        .bind(&kind).bind(&name).bind(target).fetch_one(&mut *tx).await.map_err(db_error)?;
    if revision != body.expected_revision {
        return Err(error(StatusCode::CONFLICT, "safety state changed; refresh before deciding"));
    }
    let result: Value = sqlx::query_scalar("UPDATE store_restrictions s SET disabled=$4,reason=$5,revision=revision+1 WHERE kind=$1 AND name=$2 AND version=$3 RETURNING to_jsonb(s)")
        .bind(&kind).bind(&name).bind(target).bind(body.disabled).bind(body.reason.trim())
        .fetch_one(&mut *tx).await.map_err(db_error)?;
    sqlx::query("UPDATE store_safety_state SET revision=revision+1").execute(&mut *tx).await.map_err(db_error)?;
    event(&mut tx, actor, match (body.scope.as_str(),body.disabled) {
        ("package",true) => "package-suspended", ("package",false) => "package-resumed",
        (_,true) => "safety-disabled", (_,false) => "safety-restored",
    }, &kind, &name, target, body.reason.trim()).await?;
    tx.commit().await.map_err(db_error)?;
    Ok(Json(result))
}

pub async fn safety(State(state): State<AppState>) -> Result<Response, ApiError> {
    use ed25519_dalek::Signer;
    let key = state.store_signing_key.as_ref().ok_or_else(|| error(StatusCode::SERVICE_UNAVAILABLE,"store signing unavailable"))?;
    // One statement gives the revision and rules the same MVCC snapshot.
    let data: Value = sqlx::query_scalar("SELECT jsonb_build_object('generated_at',floor(extract(epoch FROM now()))::bigint,'revision',revision,'restrictions',COALESCE((SELECT jsonb_agg(jsonb_build_object('kind',kind,'name',name,'publisher_account_id',publisher_account_id,'version',NULLIF(version,''),'reason',reason) ORDER BY kind,name,version) FROM store_restrictions WHERE disabled),'[]'::jsonb)) FROM store_safety_state")
        .fetch_one(&state.db).await.map_err(db_error)?;
    let bytes = serde_json::to_vec(&data).map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR,"safety serialization failed"))?;
    let signature = hex::encode(key.sign(&bytes).to_bytes());
    Ok(([(header::CONTENT_TYPE.as_str(),"application/json"),(header::CACHE_CONTROL.as_str(),"no-store"),("x-xcast-signature",signature.as_str())],bytes).into_response())
}
