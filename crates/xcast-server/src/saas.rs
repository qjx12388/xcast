use super::{account_id, error, ApiError, AppState};
use argon2::{password_hash::PasswordHash, Argon2, PasswordVerifier};
use axum::{
    body::{Body, Bytes},
    extract::{Path, State},
    http::{header, HeaderMap, StatusCode},
    response::Response,
    Json,
};
use futures_util::TryStreamExt;
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use sqlx::Row;
use std::time::{SystemTime, UNIX_EPOCH};
use uuid::Uuid;

type HmacSha256 = Hmac<Sha256>;
const DB_ERROR: &str = "database error";

#[derive(Deserialize)]
pub struct LoginRequest {
    email: String,
    password: String,
    device_name: Option<String>,
}

#[derive(Serialize)]
pub struct LoginResponse {
    token: String,
    account_id: Uuid,
}

pub async fn login(
    State(state): State<AppState>,
    Json(body): Json<LoginRequest>,
) -> Result<Json<LoginResponse>, ApiError> {
    let name = body.device_name.as_deref().unwrap_or("XCast Desktop");
    if !crate::security::valid_name(name) {
        return Err(error(StatusCode::BAD_REQUEST, "invalid device name"));
    }
    let email = body.email.trim().to_lowercase();
    if email.is_empty() || email.len() > 320 || body.password.len() > 1024 {
        return Err(error(StatusCode::BAD_REQUEST, "invalid login input"));
    }
    let locked: bool = sqlx::query_scalar(
        "SELECT COALESCE(locked_until > now(), false) FROM login_attempts WHERE email=$1",
    )
    .bind(&email)
    .fetch_optional(&state.db)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?
    .unwrap_or(false);
    if locked {
        return Err(error(
            StatusCode::TOO_MANY_REQUESTS,
            "login temporarily locked",
        ));
    }
    let account = sqlx::query("SELECT id, password_hash, email_verified_at IS NOT NULL AS email_verified FROM accounts WHERE lower(email)=$1")
        .bind(&email)
        .fetch_optional(&state.db)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    let verified = account
        .as_ref()
        .and_then(|row| row.get::<Option<String>, _>("password_hash"))
        .is_some_and(|hash| {
            PasswordHash::new(&hash).ok().is_some_and(|parsed| {
                Argon2::default()
                    .verify_password(body.password.as_bytes(), &parsed)
                    .is_ok()
            })
        });
    if !verified {
        sqlx::query("INSERT INTO login_attempts(email,failures,locked_until) VALUES($1,1,NULL)
            ON CONFLICT(email) DO UPDATE SET failures=CASE WHEN login_attempts.updated_at < now()-interval '15 minutes' THEN 1 ELSE login_attempts.failures+1 END,
            locked_until=CASE WHEN login_attempts.failures >= 4 AND login_attempts.updated_at >= now()-interval '15 minutes' THEN now()+interval '15 minutes' ELSE NULL END,
            updated_at=now()")
            .bind(email).execute(&state.db).await
            .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
        return Err(error(StatusCode::UNAUTHORIZED, "invalid credentials"));
    }
    if !account
        .as_ref()
        .is_some_and(|row| row.get::<bool, _>("email_verified"))
    {
        return Err(error(StatusCode::FORBIDDEN, "email verification required"));
    }
    let account_id: Uuid = account.unwrap().get("id");
    sqlx::query("DELETE FROM login_attempts WHERE email=$1")
        .bind(&email)
        .execute(&state.db)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    let token = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
    let hash = hex::encode(Sha256::digest(token.as_bytes()));
    sqlx::query("INSERT INTO api_tokens(token_hash,account_id,device_name) VALUES($1,$2,$3)")
        .bind(hash)
        .bind(account_id)
        .bind(name.trim())
        .execute(&state.db)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    Ok(Json(LoginResponse { token, account_id }))
}

#[derive(Deserialize)]
pub struct CreateTeam {
    name: String,
}
#[derive(Serialize)]
pub struct Team {
    id: Uuid,
    name: String,
    role: String,
}

pub async fn create_team(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<CreateTeam>,
) -> Result<(StatusCode, Json<Team>), ApiError> {
    let account = account_id(&headers, &state.db).await?;
    let name = body.name.trim();
    if name.is_empty() || name.len() > 100 {
        return Err(error(StatusCode::BAD_REQUEST, "invalid team name"));
    }
    let id = Uuid::new_v4();
    let mut tx = state
        .db
        .begin()
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    sqlx::query("INSERT INTO teams(id,name) VALUES($1,$2)")
        .bind(id)
        .bind(name)
        .execute(&mut *tx)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    sqlx::query("INSERT INTO team_members(team_id,account_id,role) VALUES($1,$2,'owner')")
        .bind(id)
        .bind(account)
        .execute(&mut *tx)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    sqlx::query("INSERT INTO team_billing(team_id) VALUES($1)")
        .bind(id)
        .execute(&mut *tx)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    tx.commit()
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    Ok((
        StatusCode::CREATED,
        Json(Team {
            id,
            name: name.to_owned(),
            role: "owner".into(),
        }),
    ))
}

pub async fn list_teams(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Vec<Team>>, ApiError> {
    let account = account_id(&headers, &state.db).await?;
    let rows = sqlx::query("SELECT t.id,t.name,m.role FROM teams t JOIN team_members m ON t.id=m.team_id WHERE m.account_id=$1 ORDER BY t.created_at")
        .bind(account).fetch_all(&state.db).await.map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    Ok(Json(
        rows.into_iter()
            .map(|r| Team {
                id: r.get("id"),
                name: r.get("name"),
                role: r.get("role"),
            })
            .collect(),
    ))
}

pub(crate) async fn role(
    state: &AppState,
    headers: &HeaderMap,
    team: Uuid,
) -> Result<String, ApiError> {
    let account = account_id(headers, &state.db).await?;
    sqlx::query_scalar("SELECT role FROM team_members WHERE team_id=$1 AND account_id=$2")
        .bind(team)
        .bind(account)
        .fetch_optional(&state.db)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?
        .ok_or_else(|| error(StatusCode::FORBIDDEN, "not a team member"))
}

#[derive(Deserialize)]
pub struct AddMember {
    email: String,
    role: String,
}
#[derive(Serialize)]
pub struct Member {
    account_id: Uuid,
    email: String,
    role: String,
}

pub async fn add_member(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(team): Path<Uuid>,
    Json(body): Json<AddMember>,
) -> Result<(StatusCode, Json<Member>), ApiError> {
    let actor = role(&state, &headers, team).await?;
    if !matches!(actor.as_str(), "owner" | "admin") {
        return Err(error(StatusCode::FORBIDDEN, "team admin required"));
    }
    if body.role != "member" && body.role != "admin" {
        return Err(error(StatusCode::BAD_REQUEST, "invalid member role"));
    }
    if body.role == "admin" && actor != "owner" {
        return Err(error(StatusCode::FORBIDDEN, "team owner required"));
    }
    let email = body.email.trim().to_lowercase();
    let account: Uuid = sqlx::query_scalar("SELECT id FROM accounts WHERE lower(email)=$1")
        .bind(&email)
        .fetch_optional(&state.db)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?
        .ok_or_else(|| error(StatusCode::NOT_FOUND, "account not found"))?;
    let inserted = sqlx::query(
        "INSERT INTO team_members(team_id,account_id,role) VALUES($1,$2,$3) ON CONFLICT DO NOTHING",
    )
    .bind(team)
    .bind(account)
    .bind(&body.role)
    .execute(&state.db)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    if inserted.rows_affected() == 0 {
        return Err(error(StatusCode::CONFLICT, "already a team member"));
    }
    Ok((
        StatusCode::CREATED,
        Json(Member {
            account_id: account,
            email,
            role: body.role,
        }),
    ))
}

pub async fn list_members(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(team): Path<Uuid>,
) -> Result<Json<Vec<Member>>, ApiError> {
    role(&state, &headers, team).await?;
    let rows = sqlx::query("SELECT a.id,a.email,m.role FROM team_members m JOIN accounts a ON a.id=m.account_id WHERE m.team_id=$1 ORDER BY a.email")
        .bind(team).fetch_all(&state.db).await.map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    Ok(Json(
        rows.into_iter()
            .map(|r| Member {
                account_id: r.get("id"),
                email: r.get("email"),
                role: r.get("role"),
            })
            .collect(),
    ))
}

pub async fn remove_member(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((team, member)): Path<(Uuid, Uuid)>,
) -> Result<StatusCode, ApiError> {
    let actor = role(&state, &headers, team).await?;
    let account = account_id(&headers, &state.db).await?;
    let target: String =
        sqlx::query_scalar("SELECT role FROM team_members WHERE team_id=$1 AND account_id=$2")
            .bind(team)
            .bind(member)
            .fetch_optional(&state.db)
            .await
            .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?
            .ok_or_else(|| error(StatusCode::NOT_FOUND, "member not found"))?;
    if target == "owner"
        || (account != member && actor != "owner" && !(actor == "admin" && target == "member"))
    {
        return Err(error(StatusCode::FORBIDDEN, "cannot remove this member"));
    }
    sqlx::query("DELETE FROM team_members WHERE team_id=$1 AND account_id=$2")
        .bind(team)
        .bind(member)
        .execute(&state.db)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct ChangeRole {
    role: String,
}
pub async fn change_role(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((team, member)): Path<(Uuid, Uuid)>,
    Json(body): Json<ChangeRole>,
) -> Result<StatusCode, ApiError> {
    if role(&state, &headers, team).await? != "owner" {
        return Err(error(StatusCode::FORBIDDEN, "team owner required"));
    }
    if !matches!(body.role.as_str(), "admin" | "member") {
        return Err(error(StatusCode::BAD_REQUEST, "invalid member role"));
    }
    let changed = sqlx::query(
        "UPDATE team_members SET role=$3 WHERE team_id=$1 AND account_id=$2 AND role<>'owner'",
    )
    .bind(team)
    .bind(member)
    .bind(body.role)
    .execute(&state.db)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    if changed.rows_affected() == 0 {
        return Err(error(StatusCode::NOT_FOUND, "member not found"));
    }
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Serialize)]
pub struct Billing {
    plan: String,
    status: String,
    provider: String,
}

pub async fn billing(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(team): Path<Uuid>,
) -> Result<Json<Billing>, ApiError> {
    role(&state, &headers, team).await?;
    let row = sqlx::query("SELECT plan,status,provider FROM team_billing WHERE team_id=$1")
        .bind(team)
        .fetch_one(&state.db)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    Ok(Json(Billing {
        plan: row.get("plan"),
        status: row.get("status"),
        provider: row.get("provider"),
    }))
}

#[derive(Serialize)]
pub struct Entitlements {
    plan: String,
    status: String,
    provider: String,
    features: Value,
    limits: Value,
    usage: Value,
}

/// Returns the server-enforced capabilities for a team. This is deliberately
/// read-only and remains usable by clients that do not enable SaaS features.
pub async fn entitlements(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(team): Path<Uuid>,
) -> Result<Json<Entitlements>, ApiError> {
    role(&state, &headers, team).await?;
    let row = sqlx::query("SELECT plan,status,provider FROM team_billing WHERE team_id=$1")
        .bind(team)
        .fetch_one(&state.db)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    let plan: String = row.get("plan");
    let status: String = row.get("status");
    let provider: String = row.get("provider");
    let ai_limit = if plan == "pro" { 1000 } else { 20 };
    let month = chrono::Utc::now().format("%Y-%m").to_string();
    let used: i64 = sqlx::query_scalar(
        "SELECT COALESCE(requests,0) FROM ai_usage WHERE team_id=$1 AND month=$2",
    )
    .bind(team)
    .bind(&month)
    .fetch_optional(&state.db)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?
    .unwrap_or(0);
    Ok(Json(Entitlements {
        features: json!({ "teamSync": true, "ai": true }),
        limits: json!({ "aiRequestsPerMonth": ai_limit }),
        usage: json!({ "month": month, "aiRequests": used, "aiRemaining": (ai_limit - used).max(0) }),
        plan,
        status,
        provider,
    }))
}

#[derive(Serialize)]
pub struct Checkout {
    url: String,
}

fn plan_for_subscription_status(status: &str) -> &'static str {
    if matches!(status, "active" | "trialing") {
        "pro"
    } else {
        "free"
    }
}

fn authoritative_subscription_status(
    event_status: &str,
    fetched_status: Option<&str>,
    deleted: bool,
) -> String {
    if deleted {
        "canceled".to_owned()
    } else {
        fetched_status.unwrap_or(event_status).to_owned()
    }
}

fn stripe_url(path: &str) -> String {
    let base = std::env::var("XCAST_STRIPE_API_BASE")
        .unwrap_or_else(|_| "https://api.stripe.com".to_owned());
    format!("{}{path}", base.trim_end_matches('/'))
}

pub async fn checkout(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(team): Path<Uuid>,
) -> Result<Json<Checkout>, ApiError> {
    if !matches!(
        role(&state, &headers, team).await?.as_str(),
        "owner" | "admin"
    ) {
        return Err(error(StatusCode::FORBIDDEN, "team admin required"));
    }
    let key = std::env::var("XCAST_STRIPE_SECRET_KEY").map_err(|_| {
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "billing provider not configured",
        )
    })?;
    let price = std::env::var("XCAST_STRIPE_PRICE_ID").map_err(|_| {
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "billing provider not configured",
        )
    })?;
    let return_url = std::env::var("XCAST_BILLING_RETURN_URL").map_err(|_| {
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "billing return URL not configured",
        )
    })?;
    // Reserve the key in the billing row so concurrent requests share one
    // Stripe session, and failed requests can safely retry the same call.
    let (idempotency_key, existing_url) = {
        let mut tx = state
            .db
            .begin()
            .await
            .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
        let row = sqlx::query(
            "SELECT checkout_idempotency_key,checkout_url FROM team_billing WHERE team_id=$1 FOR UPDATE",
        )
        .bind(team)
        .fetch_one(&mut *tx)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
        let key: Option<String> = row.get("checkout_idempotency_key");
        let url: Option<String> = row.get("checkout_url");
        let key = key.unwrap_or_else(|| Uuid::new_v4().to_string());
        sqlx::query(
            "UPDATE team_billing SET checkout_idempotency_key=$2,updated_at=now() WHERE team_id=$1",
        )
        .bind(team)
        .bind(&key)
        .execute(&mut *tx)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
        tx.commit()
            .await
            .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
        (key, url)
    };
    if let Some(url) = existing_url {
        return Ok(Json(Checkout { url }));
    }
    let fields = [
        ("mode", "subscription".to_owned()),
        ("line_items[0][price]", price),
        ("line_items[0][quantity]", "1".to_owned()),
        ("client_reference_id", team.to_string()),
        ("success_url", return_url.clone()),
        ("cancel_url", return_url),
        ("metadata[team_id]", team.to_string()),
        ("subscription_data[metadata][team_id]", team.to_string()),
    ];
    let response = state
        .http
        .post(stripe_url("/v1/checkout/sessions"))
        .bearer_auth(key)
        .header("Idempotency-Key", &idempotency_key)
        .form(&fields)
        .send()
        .await
        .map_err(|_| error(StatusCode::BAD_GATEWAY, "billing provider unavailable"))?;
    if !response.status().is_success() {
        return Err(error(
            StatusCode::BAD_GATEWAY,
            "billing provider rejected checkout",
        ));
    }
    let value: Value = response
        .json()
        .await
        .map_err(|_| error(StatusCode::BAD_GATEWAY, "invalid billing response"))?;
    let url = value["url"]
        .as_str()
        .ok_or_else(|| error(StatusCode::BAD_GATEWAY, "billing URL missing"))?;
    let session_id = value["id"].as_str().unwrap_or_default();
    sqlx::query(
        "UPDATE team_billing SET checkout_session_id=$2,checkout_url=$3 WHERE team_id=$1 AND checkout_idempotency_key=$4",
    )
    .bind(team)
    .bind(session_id)
    .bind(url)
    .bind(&idempotency_key)
    .execute(&state.db)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    Ok(Json(Checkout {
        url: url.to_owned(),
    }))
}

pub async fn billing_portal(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(team): Path<Uuid>,
) -> Result<Json<Checkout>, ApiError> {
    if !matches!(
        role(&state, &headers, team).await?.as_str(),
        "owner" | "admin"
    ) {
        return Err(error(StatusCode::FORBIDDEN, "team admin required"));
    }
    let key = std::env::var("XCAST_STRIPE_SECRET_KEY").map_err(|_| {
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "billing provider not configured",
        )
    })?;
    let return_url = std::env::var("XCAST_BILLING_RETURN_URL").map_err(|_| {
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "billing return URL not configured",
        )
    })?;
    let customer: Option<String> =
        sqlx::query_scalar("SELECT customer_id FROM team_billing WHERE team_id=$1")
            .bind(team)
            .fetch_one(&state.db)
            .await
            .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    let customer =
        customer.ok_or_else(|| error(StatusCode::CONFLICT, "team has no billing customer"))?;
    let response = state
        .http
        .post(stripe_url("/v1/billing_portal/sessions"))
        .bearer_auth(key)
        .form(&[("customer", customer), ("return_url", return_url)])
        .send()
        .await
        .map_err(|_| error(StatusCode::BAD_GATEWAY, "billing provider unavailable"))?;
    if !response.status().is_success() {
        return Err(error(
            StatusCode::BAD_GATEWAY,
            "billing provider rejected portal",
        ));
    }
    let value: Value = response
        .json()
        .await
        .map_err(|_| error(StatusCode::BAD_GATEWAY, "invalid billing response"))?;
    let url = value["url"]
        .as_str()
        .ok_or_else(|| error(StatusCode::BAD_GATEWAY, "billing URL missing"))?;
    Ok(Json(Checkout {
        url: url.to_owned(),
    }))
}

pub async fn stripe_webhook(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<StatusCode, ApiError> {
    if body.len() > 1_048_576 {
        return Err(error(StatusCode::PAYLOAD_TOO_LARGE, "webhook too large"));
    }
    let secret = std::env::var("XCAST_STRIPE_WEBHOOK_SECRET").map_err(|_| {
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "billing webhook not configured",
        )
    })?;
    let header = headers
        .get("stripe-signature")
        .and_then(|h| h.to_str().ok())
        .ok_or_else(|| error(StatusCode::UNAUTHORIZED, "missing webhook signature"))?;
    let timestamp = header
        .split(',')
        .find_map(|s| s.strip_prefix("t="))
        .and_then(|s| s.parse::<u64>().ok())
        .ok_or_else(|| error(StatusCode::UNAUTHORIZED, "invalid webhook signature"))?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    if now.abs_diff(timestamp) > 300 {
        return Err(error(StatusCode::UNAUTHORIZED, "webhook timestamp expired"));
    }
    let mut signed = format!("{timestamp}.").into_bytes();
    signed.extend_from_slice(&body);
    let valid = header
        .split(',')
        .filter_map(|s| s.strip_prefix("v1="))
        .any(|signature| {
            hex::decode(signature).ok().is_some_and(|bytes| {
                let mut mac = HmacSha256::new_from_slice(secret.as_bytes()).expect("HMAC key");
                mac.update(&signed);
                mac.verify_slice(&bytes).is_ok()
            })
        });
    if !valid {
        return Err(error(StatusCode::UNAUTHORIZED, "invalid webhook signature"));
    }
    let event: Value = serde_json::from_slice(&body)
        .map_err(|_| error(StatusCode::BAD_REQUEST, "invalid webhook"))?;
    let event_id = event["id"]
        .as_str()
        .filter(|s| s.len() < 255)
        .ok_or_else(|| error(StatusCode::BAD_REQUEST, "webhook ID missing"))?;
    let created = event["created"]
        .as_i64()
        .ok_or_else(|| error(StatusCode::BAD_REQUEST, "webhook timestamp missing"))?;
    let event_type = event["type"].as_str().unwrap_or("");
    let object = &event["data"]["object"];
    let mut tx = state
        .db
        .begin()
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    let inserted = sqlx::query("INSERT INTO stripe_events(id) VALUES($1) ON CONFLICT DO NOTHING")
        .bind(event_id)
        .execute(&mut *tx)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    if inserted.rows_affected() == 0 {
        return Ok(StatusCode::NO_CONTENT);
    }
    match event_type {
        "checkout.session.completed" if object["mode"] == "subscription" => {
            let team = object["client_reference_id"]
                .as_str()
                .and_then(|s| Uuid::parse_str(s).ok())
                .ok_or_else(|| error(StatusCode::BAD_REQUEST, "team ID missing"))?;
            let customer = object["customer"]
                .as_str()
                .ok_or_else(|| error(StatusCode::BAD_REQUEST, "customer ID missing"))?;
            let subscription = object["subscription"]
                .as_str()
                .ok_or_else(|| error(StatusCode::BAD_REQUEST, "subscription ID missing"))?;
            let session_id = object["id"]
                .as_str()
                .ok_or_else(|| error(StatusCode::BAD_REQUEST, "checkout session ID missing"))?;
            let changed = sqlx::query("UPDATE team_billing SET provider='stripe',customer_id=$2,subscription_id=$3,updated_at=now() WHERE team_id=$1 AND last_event_created <= $4")
                .bind(team).bind(customer).bind(subscription).bind(created).execute(&mut *tx).await
                .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
            sqlx::query("UPDATE team_billing SET checkout_idempotency_key=NULL,checkout_session_id=NULL,checkout_url=NULL WHERE team_id=$1 AND checkout_session_id=$2")
                .bind(team).bind(session_id).execute(&mut *tx).await
                .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
            if changed.rows_affected() == 0 {
                let exists: bool = sqlx::query_scalar(
                    "SELECT EXISTS(SELECT 1 FROM team_billing WHERE team_id=$1)",
                )
                .bind(team)
                .fetch_one(&mut *tx)
                .await
                .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
                if !exists {
                    return Err(error(StatusCode::BAD_REQUEST, "unknown team"));
                }
            }
        }
        "customer.subscription.created"
        | "customer.subscription.updated"
        | "customer.subscription.deleted" => {
            let subscription = object["id"]
                .as_str()
                .ok_or_else(|| error(StatusCode::BAD_REQUEST, "subscription ID missing"))?;
            let event_status = object["status"].as_str().unwrap_or("unknown");
            let deleted = event_type.ends_with("deleted");
            let fetched = if deleted {
                None
            } else {
                let response = state
                    .http
                    .get(stripe_url(&format!("/v1/subscriptions/{subscription}")))
                    .bearer_auth(&secret)
                    .send()
                    .await
                    .map_err(|_| error(StatusCode::BAD_GATEWAY, "billing provider unavailable"))?;
                if !response.status().is_success() {
                    return Err(error(
                        StatusCode::BAD_GATEWAY,
                        "billing provider rejected subscription lookup",
                    ));
                }
                let current: Value = response.json().await.map_err(|_| {
                    error(
                        StatusCode::BAD_GATEWAY,
                        "invalid billing subscription response",
                    )
                })?;
                Some(current)
            };
            let status = authoritative_subscription_status(
                event_status,
                fetched.as_ref().and_then(|value| value["status"].as_str()),
                deleted,
            );
            let plan = plan_for_subscription_status(&status);
            let team = object["metadata"]["team_id"]
                .as_str()
                .and_then(|s| Uuid::parse_str(s).ok())
                .ok_or_else(|| error(StatusCode::BAD_REQUEST, "subscription team ID missing"))?;
            let customer = fetched
                .as_ref()
                .and_then(|value| value["customer"].as_str())
                .or_else(|| object["customer"].as_str())
                .ok_or_else(|| error(StatusCode::BAD_REQUEST, "customer ID missing"))?;
            let changed = sqlx::query("UPDATE team_billing SET provider='stripe',customer_id=$2,subscription_id=$3,plan=$4,status=$5,
                last_event_created=$6,last_event_id=$7,updated_at=now() WHERE team_id=$1 AND last_event_created <= $6")
                .bind(team).bind(customer).bind(subscription).bind(plan).bind(&status).bind(created).bind(event_id).execute(&mut *tx).await
                .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
            if changed.rows_affected() == 0 {
                let exists: bool = sqlx::query_scalar(
                    "SELECT EXISTS(SELECT 1 FROM team_billing WHERE team_id=$1)",
                )
                .bind(team)
                .fetch_one(&mut *tx)
                .await
                .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
                if !exists {
                    return Err(error(StatusCode::BAD_REQUEST, "unknown team"));
                }
            }
        }
        _ => {}
    }
    tx.commit()
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize, Serialize)]
pub struct ChatMessage {
    role: String,
    content: String,
}
#[derive(Deserialize)]
pub struct ChatRequest {
    messages: Vec<ChatMessage>,
    model: Option<String>,
}

fn configured_models(default: &str, additional: &str) -> Result<Vec<String>, &'static str> {
    let mut models = vec![];
    for model in std::iter::once(default).chain(additional.split(',')) {
        let model = model.trim();
        if model.is_empty() { continue; }
        if model.len() > 256 || model.chars().any(char::is_control) { return Err("Invalid AI model configuration"); }
        if !models.iter().any(|value| value == model) { models.push(model.to_owned()); }
    }
    if default.trim().is_empty() || models.len() > 32 { return Err("Invalid AI model configuration"); }
    Ok(models)
}

fn available_models() -> Result<Vec<String>, ApiError> {
    let default = std::env::var("XCAST_AI_MODEL").unwrap_or_default();
    configured_models(&default, &std::env::var("XCAST_AI_MODELS").unwrap_or_default())
        .map_err(|message| error(StatusCode::SERVICE_UNAVAILABLE, message))
}

pub async fn ai_models(State(state): State<AppState>, headers: HeaderMap) -> Result<Json<Value>, ApiError> {
    account_id(&headers, &state.db).await?;
    Ok(Json(json!({"models":available_models()?})))
}

pub async fn ai_chat(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(team): Path<Uuid>,
    Json(body): Json<ChatRequest>,
) -> Result<Response, ApiError> {
    role(&state, &headers, team).await?;
    let endpoint = std::env::var("XCAST_AI_ENDPOINT").map_err(|_| {
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "AI provider not configured",
        )
    })?;
    let models = available_models()?;
    let model = body.model.as_deref().filter(|value| !value.is_empty()).unwrap_or(&models[0]);
    if !models.iter().any(|allowed| allowed == model) {
        return Err(error(StatusCode::BAD_REQUEST, "AI model is not allowed by this server"));
    }
    if !endpoint.starts_with("https://")
        && !endpoint.starts_with("http://127.0.0.1:")
        && !endpoint.starts_with("http://localhost:")
    {
        return Err(error(
            StatusCode::SERVICE_UNAVAILABLE,
            "AI endpoint must use HTTPS or local loopback",
        ));
    }
    if body.messages.is_empty()
        || body.messages.len() > 100
        || body.messages.iter().any(|m| {
            !matches!(m.role.as_str(), "system" | "user" | "assistant")
                || m.content.is_empty()
                || m.content.len() > 50_000
        })
    {
        return Err(error(StatusCode::BAD_REQUEST, "invalid AI messages"));
    }
    let plan: String = sqlx::query_scalar("SELECT plan FROM team_billing WHERE team_id=$1")
        .bind(team)
        .fetch_one(&state.db)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    let limit = if plan == "pro" { 1000 } else { 20 };
    let month = chrono::Utc::now().format("%Y-%m").to_string();
    let count: Option<i64> = sqlx::query_scalar("INSERT INTO ai_usage(team_id,month,requests) VALUES($1,$2,1)
        ON CONFLICT(team_id,month) DO UPDATE SET requests=ai_usage.requests+1 WHERE ai_usage.requests < $3 RETURNING requests")
        .bind(team).bind(&month).bind(limit).fetch_optional(&state.db).await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    if count.is_none() {
        return Err(error(
            StatusCode::PAYMENT_REQUIRED,
            "AI monthly quota reached",
        ));
    }
    let mut request = state
        .http
        .post(endpoint)
        .json(&json!({"model":model,"messages":body.messages,"stream":true}));
    if let Ok(key) = std::env::var("XCAST_AI_API_KEY") {
        request = request.bearer_auth(key);
    }
    let response = request
        .send()
        .await
        .map_err(|_| error(StatusCode::BAD_GATEWAY, "AI provider unavailable"))?;
    if !response.status().is_success() {
        let _ = sqlx::query(
            "UPDATE ai_usage SET requests=GREATEST(0,requests-1) WHERE team_id=$1 AND month=$2",
        )
        .bind(team)
        .bind(month)
        .execute(&state.db)
        .await;
        return Err(error(
            StatusCode::BAD_GATEWAY,
            "AI provider rejected request",
        ));
    }
    let content_type = response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("");
    if !content_type.starts_with("text/event-stream") {
        let _ = sqlx::query(
            "UPDATE ai_usage SET requests=GREATEST(0,requests-1) WHERE team_id=$1 AND month=$2",
        )
        .bind(team)
        .bind(&month)
        .execute(&state.db)
        .await;
        return Err(error(
            StatusCode::BAD_GATEWAY,
            "AI provider did not return an SSE stream",
        ));
    }
    let stream = response
        .bytes_stream()
        .map_err(|error| std::io::Error::other(format!("AI provider stream failed: {error}")));
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "text/event-stream")
        .header(header::CACHE_CONTROL, "no-cache")
        .header("x-accel-buffering", "no")
        .body(Body::from_stream(stream))
        .map_err(|_| {
            error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "failed to create AI stream",
            )
        })
}

#[cfg(test)]
mod tests {
    use super::{authoritative_subscription_status, plan_for_subscription_status};

    #[test]
    fn model_allowlist_is_bounded_ordered_and_deduplicated() {
        assert_eq!(super::configured_models("default", "fast,default, fast ,accurate").unwrap(), ["default", "fast", "accurate"]);
        assert!(super::configured_models("", "fast").is_err());
        assert!(super::configured_models("default", "bad\nmodel").is_err());
        assert!(super::configured_models("default", &"x".repeat(257)).is_err());
        assert!(super::configured_models("default", &(0..32).map(|n|n.to_string()).collect::<Vec<_>>().join(",")).is_err());
    }
    #[test]
    fn same_second_events_use_provider_snapshot_not_event_id_order() {
        // Stripe event IDs are opaque; whichever event arrives first must not
        // decide the entitlement when the provider reports the current state.
        assert_eq!(
            authoritative_subscription_status("active", Some("unpaid"), false),
            "unpaid"
        );
        assert_eq!(
            authoritative_subscription_status("unpaid", Some("active"), false),
            "active"
        );
        assert_eq!(
            authoritative_subscription_status("active", Some("active"), true),
            "canceled"
        );
    }

    #[test]
    fn only_active_and_trialing_grant_pro() {
        for status in ["active", "trialing"] {
            assert_eq!(plan_for_subscription_status(status), "pro");
        }
        for status in [
            "incomplete",
            "incomplete_expired",
            "past_due",
            "unpaid",
            "canceled",
            "paused",
            "unknown",
        ] {
            assert_eq!(plan_for_subscription_status(status), "free");
        }
    }
}
