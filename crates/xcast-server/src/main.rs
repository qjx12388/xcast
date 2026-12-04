use anyhow::{Context, Result};
use argon2::{
    password_hash::{rand_core::OsRng, PasswordHasher, SaltString},
    Argon2,
};
use axum::{
    extract::{Path, Query, State},
    http::{header, HeaderMap, StatusCode},
    routing::{get, post, put},
    Json, Router,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use sqlx::{PgPool, Row};
use std::net::SocketAddr;
use std::time::Duration;
use uuid::Uuid;
mod auth;
mod enterprise;
mod saas;
mod scim;
mod security;
mod sharing;
mod store;
mod store_operations;
mod oci;
mod oidc;
mod saml;

#[derive(Clone)]
struct AppState {
    db: PgPool,
    http: reqwest::Client,
    store_signing_key: Option<ed25519_dalek::SigningKey>,
}

#[derive(Serialize)]
struct ErrorResponse {
    error: &'static str,
}
type ApiError = (StatusCode, Json<ErrorResponse>);
fn error(status: StatusCode, message: &'static str) -> ApiError {
    (status, Json(ErrorResponse { error: message }))
}

#[derive(Deserialize)]
struct ChangesQuery {
    after: Option<i64>,
}

#[derive(Serialize)]
struct SyncItem {
    collection: String,
    item_id: String,
    payload: Option<Value>,
    deleted: bool,
    revision: i64,
}

#[derive(Serialize)]
struct ChangesResponse {
    items: Vec<SyncItem>,
    next_cursor: i64,
}

#[derive(Deserialize)]
struct PutItem {
    payload: Option<Value>,
    deleted: bool,
    expected_revision: Option<i64>,
}

async fn account_id(headers: &HeaderMap, db: &PgPool) -> Result<Uuid, ApiError> {
    let hash = bearer_hash(headers)?;
    sqlx::query_scalar::<_, Uuid>(
        "UPDATE api_tokens SET last_used_at=now() WHERE token_hash=$1 AND revoked_at IS NULL AND expires_at>now() RETURNING account_id",
    )
    .bind(hash)
    .fetch_optional(db)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "database error"))?
    .ok_or_else(|| error(StatusCode::UNAUTHORIZED, "invalid bearer token"))
}

fn bearer_hash(headers: &HeaderMap) -> Result<String, ApiError> {
    let token = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .filter(|v| v.len() >= 32 && v.len() <= 256)
        .ok_or_else(|| error(StatusCode::UNAUTHORIZED, "missing bearer token"))?;
    Ok(hex::encode(Sha256::digest(token.as_bytes())))
}

#[derive(Serialize)]
struct AccountResponse {
    id: Uuid,
    email: String,
}

async fn account(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<AccountResponse>, ApiError> {
    let id = account_id(&headers, &state.db).await?;
    let email = sqlx::query_scalar("SELECT email FROM accounts WHERE id=$1")
        .bind(id)
        .fetch_one(&state.db)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "database error"))?;
    Ok(Json(AccountResponse { id, email }))
}

#[derive(Serialize)]
struct TokenResponse {
    token: String,
}

async fn issue_token(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<TokenResponse>, ApiError> {
    let account = account_id(&headers, &state.db).await?;
    let token = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
    let hash = hex::encode(Sha256::digest(token.as_bytes()));
    sqlx::query("INSERT INTO api_tokens (token_hash, account_id) VALUES ($1,$2)")
        .bind(hash)
        .bind(account)
        .execute(&state.db)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "database error"))?;
    Ok(Json(TokenResponse { token }))
}

async fn revoke_current_token(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<StatusCode, ApiError> {
    let account = account_id(&headers, &state.db).await?;
    let hash = bearer_hash(&headers)?;
    let result = sqlx::query(
        "UPDATE api_tokens SET revoked_at=now() WHERE account_id=$1 AND token_hash=$2 AND revoked_at IS NULL",
    )
    .bind(account)
    .bind(hash)
    .execute(&state.db)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "database error"))?;
    if result.rows_affected() != 1 {
        return Err(error(StatusCode::UNAUTHORIZED, "invalid bearer token"));
    }
    Ok(StatusCode::NO_CONTENT)
}

pub(crate) fn valid_collection(collection: &str) -> bool {
    xcast_core::sync_config::is_valid_sync_collection(collection)
}

async fn changes(
    State(state): State<AppState>,
    enterprise::PeerIp(peer): enterprise::PeerIp,
    headers: HeaderMap,
    Path(collection): Path<String>,
    Query(query): Query<ChangesQuery>,
) -> Result<Json<ChangesResponse>, ApiError> {
    if !valid_collection(&collection) {
        return Err(error(StatusCode::BAD_REQUEST, "invalid collection"));
    }
    let account = account_id(&headers, &state.db).await?;
    enterprise::check_account_ip_policies(&state.db, account, &headers, peer).await?;
    let after = query.after.unwrap_or(0).max(0);
    let rows = sqlx::query(
        "SELECT collection, item_id, payload, deleted, revision FROM sync_items
         WHERE account_id=$1 AND collection=$2 AND revision>$3 ORDER BY revision LIMIT 500",
    )
    .bind(account)
    .bind(collection)
    .bind(after)
    .fetch_all(&state.db)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "database error"))?;
    let items: Vec<_> = rows
        .into_iter()
        .map(|row| SyncItem {
            collection: row.get("collection"),
            item_id: row.get("item_id"),
            payload: row.get("payload"),
            deleted: row.get("deleted"),
            revision: row.get("revision"),
        })
        .collect();
    let next_cursor = items.last().map(|i| i.revision).unwrap_or(after);
    Ok(Json(ChangesResponse { items, next_cursor }))
}

async fn put_item(
    State(state): State<AppState>,
    enterprise::PeerIp(peer): enterprise::PeerIp,
    headers: HeaderMap,
    Path((collection, item_id)): Path<(String, String)>,
    Json(body): Json<PutItem>,
) -> Result<Json<SyncItem>, ApiError> {
    if !valid_collection(&collection) || item_id.is_empty() || item_id.len() > 200 {
        return Err(error(StatusCode::BAD_REQUEST, "invalid item"));
    }
    if !body.deleted && body.payload.is_none() {
        return Err(error(StatusCode::BAD_REQUEST, "payload required"));
    }
    if let Some(ref payload) = body.payload {
        let encoded_len = serde_json::to_vec(payload).map(|v| v.len()).unwrap_or(usize::MAX);
        if encoded_len > xcast_core::sync_config::max_collection_payload_bytes(&collection) {
            return Err(error(StatusCode::PAYLOAD_TOO_LARGE, "sync payload exceeds collection limit"));
        }
    }
    let account = account_id(&headers, &state.db).await?;
    enterprise::check_account_ip_policies(&state.db, account, &headers, peer).await?;
    let mut tx = state
        .db
        .begin()
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "database error"))?;
    // Revisions must commit in the order they are allocated. Otherwise a reader can
    // advance its cursor past a lower revision that commits later and miss that item.
    // Serialize writes for one account, while allowing other accounts to proceed.
    let lock_key = account.to_string();
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
        .bind(lock_key)
        .execute(&mut *tx)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "database error"))?;
    let key_id: Option<String> =
        sqlx::query_scalar("SELECT key_id FROM sync_encryption WHERE account_id=$1")
            .bind(account)
            .fetch_optional(&mut *tx)
            .await
            .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "database error"))?;
    if let Some(ref key_id) = key_id {
        if !security::valid_encrypted_item_for_collection(
            &collection,
            &item_id,
            body.payload.as_ref(),
            key_id,
        ) {
            return Err(error(StatusCode::BAD_REQUEST, "encrypted payload required"));
        }
    }
    let current: Option<i64> = sqlx::query_scalar(
        "SELECT revision FROM sync_items WHERE account_id=$1 AND collection=$2 AND item_id=$3",
    )
    .bind(account)
    .bind(&collection)
    .bind(&item_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "database error"))?;
    if current != body.expected_revision {
        return Err(error(StatusCode::CONFLICT, "revision conflict"));
    }
    let revision: i64 = sqlx::query_scalar("SELECT nextval('sync_revision_seq')")
        .fetch_one(&mut *tx)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "database error"))?;
    let payload = if body.deleted && key_id.is_none() {
        None
    } else {
        body.payload
    };
    sqlx::query(
        "INSERT INTO sync_items (account_id, collection, item_id, payload, deleted, revision)
         VALUES ($1,$2,$3,$4,$5,$6)
         ON CONFLICT (account_id, collection, item_id) DO UPDATE SET
         payload=excluded.payload, deleted=excluded.deleted,
         revision=excluded.revision, updated_at=now()",
    )
    .bind(account)
    .bind(&collection)
    .bind(&item_id)
    .bind(&payload)
    .bind(body.deleted)
    .bind(revision)
    .execute(&mut *tx)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "database error"))?;
    tx.commit()
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "database error"))?;
    Ok(Json(SyncItem {
        collection,
        item_id,
        payload,
        deleted: body.deleted,
        revision,
    }))
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt().with_env_filter("info").init();
    if std::env::args().nth(1).as_deref() == Some("store-public-key") {
        let key = store::signing_key()?.context("XCAST_STORE_SIGNING_KEY_FILE is required")?;
        println!("{}", hex::encode(key.verifying_key().to_bytes()));
        return Ok(());
    }
    let database_url = std::env::var("DATABASE_URL").context("DATABASE_URL is required")?;
    let db = PgPool::connect(&database_url).await?;
    sqlx::migrate!("./migrations").run(&db).await?;
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("provision") {
        let email = args.get(1).context("usage: xcast-server provision EMAIL")?;
        let account_id: Uuid = sqlx::query_scalar(
            "INSERT INTO accounts (id,email,email_verified_at) VALUES ($1,$2,now())
             ON CONFLICT(email) DO UPDATE SET email=excluded.email RETURNING id",
        )
        .bind(Uuid::new_v4())
        .bind(email)
        .fetch_one(&db)
        .await?;
        let token = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
        let hash = hex::encode(Sha256::digest(token.as_bytes()));
        sqlx::query("INSERT INTO api_tokens (token_hash, account_id) VALUES ($1,$2)")
            .bind(hash)
            .bind(account_id)
            .execute(&db)
            .await?;
        println!("Account: {account_id}\nToken (shown once): {token}");
        return Ok(());
    }
    if args.first().map(String::as_str) == Some("set-password") {
        let email = args
            .get(1)
            .context("usage: xcast-server set-password EMAIL")?;
        anyhow::ensure!(
            args.len() <= 2 || (args.len() == 3 && args[2] == "--password-stdin"),
            "usage: xcast-server set-password EMAIL [--password-stdin]"
        );
        let (first, second) = if args.get(2).map(String::as_str) == Some("--password-stdin") {
            use std::io::BufRead;
            let mut lines = std::io::stdin().lock().lines();
            (
                lines.next().context("password missing")??,
                lines.next().context("confirmation missing")??,
            )
        } else {
            (
                rpassword::prompt_password("Password: ")?,
                rpassword::prompt_password("Repeat password: ")?,
            )
        };
        anyhow::ensure!(
            first == second && first.len() >= 12 && first.len() <= 1024,
            "passwords must match and contain 12 to 1024 characters"
        );
        let salt = SaltString::generate(&mut OsRng);
        let hash = Argon2::default()
            .hash_password(first.as_bytes(), &salt)
            .map_err(|e| anyhow::anyhow!("password hashing failed: {e}"))?
            .to_string();
        let mut tx = db.begin().await?;
        let changed = sqlx::query(
            "UPDATE accounts SET password_hash=$2 WHERE lower(email)=lower($1) RETURNING id",
        )
        .bind(email)
        .bind(hash)
        .fetch_optional(&mut *tx)
        .await?;
        let account_id: Uuid = changed
            .context("account not found; provision it first")?
            .get("id");
        sqlx::query("DELETE FROM api_tokens WHERE account_id=$1")
            .bind(account_id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        println!("Password set for {email}");
        return Ok(());
    }
    if args.first().map(String::as_str) == Some("store-operator") {
        anyhow::ensure!(
            args.len() == 3 && matches!(args[2].as_str(), "grant" | "revoke"),
            "usage: xcast-server store-operator EMAIL grant|revoke"
        );
        store_operations::set_operator(&db, &args[1], args[2] == "grant").await?;
        println!("Store operator role {} for {}", args[2], args[1]);
        return Ok(());
    }
    if args.first().map(String::as_str) == Some("enterprise") {
        anyhow::ensure!(
            args.len() == 3 && args[1] == "reset-lockout",
            "usage: xcast-server enterprise reset-lockout TEAM_UUID"
        );
        let team: Uuid = args[2].parse().context("invalid team UUID")?;
        enterprise::cli_reset_lockout(&db, team).await?;
        println!("Enterprise lockout reset for team {team}");
        return Ok(());
    }
    if !args.is_empty() {
        anyhow::bail!("usage: xcast-server [provision EMAIL | set-password EMAIL | store-operator EMAIL grant|revoke | enterprise reset-lockout TEAM_UUID]");
    }
    let state = AppState {
        db,
        store_signing_key: store::signing_key()?,
        http: reqwest::Client::builder()
            .timeout(Duration::from_secs(30))
            .build()?,
    };
    let app = Router::new()
        .route("/v2", axum::routing::any(oci::gateway))
        .route("/v2/", axum::routing::any(oci::gateway))
        .route("/v2/{*path}", axum::routing::any(oci::gateway))
        .route("/health", get(|| async { "ok" }))
        .route("/store", get(store_operations::page))
        .route("/store/", get(store_operations::page))
        .route("/store/{asset}", get(store_operations::web))
        .nest("/v1/store/portal", store_operations::routes())
        .route(
            "/v1/store/publishers/{id}",
            get(store_operations::publisher)
                .layer(axum::middleware::from_fn(sharing::private_response)),
        )
        .route("/v1/store/index", get(store::index))
        .route("/v1/store/safety", get(store_operations::safety))
        .route(
            "/v1/store/containers/{name}/versions/{version}",
            post(store::publish_container).layer(axum::extract::DefaultBodyLimit::max(8192)),
        )
        .route(
            "/v1/store/extensions/{name}/versions/{version}/tarball",
            get(store::download).layer(axum::middleware::from_fn(sharing::private_response)),
        )
        .route(
            "/v1/store/extensions/{name}/versions/{version}",
            post(store::publish)
                .layer(axum::extract::DefaultBodyLimit::max(64 * 1024 * 1024))
                .layer(axum::middleware::from_fn(store::limit_uploads)),
        )
        .route("/v1/account", get(account))
        .route("/v1/login", post(saas::login))
        .route("/v1/auth/register", post(auth::register))
        .route("/v1/auth/verify", get(auth::verify))
        .route("/v1/auth/forgot-password", post(auth::forgot_password))
        .route("/v1/auth/reset-password", post(auth::reset_password))
        .route("/v1/teams", get(saas::list_teams).post(saas::create_team))
        .route(
            "/v1/teams/{team}/shared",
            get(sharing::list)
                .post(sharing::publish)
                .layer(axum::middleware::from_fn(sharing::private_response)),
        )
        .route(
            "/v1/teams/{team}/shared/{item}",
            get(sharing::get)
                .delete(sharing::remove)
                .layer(axum::middleware::from_fn(sharing::private_response)),
        )
        .route(
            "/v2/teams/{team}/shared",
            get(sharing::list_v2).post(sharing::publish_v2)
                .layer(axum::middleware::from_fn(sharing::private_response)),
        )
        .route(
            "/v2/teams/{team}/shared/{item}",
            get(sharing::get_v2).delete(sharing::remove)
                .layer(axum::middleware::from_fn(sharing::private_response)),
        )
        .route(
            "/v1/teams/{team}/members",
            get(saas::list_members).post(saas::add_member),
        )
        .route(
            "/v1/teams/{team}/members/{member}",
            axum::routing::delete(saas::remove_member).patch(saas::change_role),
        )
        .route(
            "/v1/teams/{team}/transfer-ownership",
            post(saas::transfer_ownership),
        )
        .route(
            "/v1/teams/{team}/invitations",
            get(saas::list_invitations).post(saas::create_invitation),
        )
        .route(
            "/v1/teams/{team}/invitations/{invitation}",
            axum::routing::delete(saas::revoke_invitation),
        )
        .route("/v1/invitations/accept", post(saas::accept_invitation))
        .route(
            "/v1/teams/{team}/assets",
            get(sharing::list_assets)
                .post(sharing::publish_asset)
                .layer(axum::middleware::from_fn(sharing::private_response)),
        )
        .route(
            "/v1/teams/{team}/assets/{asset}",
            get(sharing::get_asset)
                .delete(sharing::remove_asset)
                .layer(axum::middleware::from_fn(sharing::private_response)),
        )
        .route("/v1/teams/{team}/billing", get(saas::billing))
        .route("/v1/teams/{team}/entitlements", get(saas::entitlements))
        .route("/v1/teams/{team}/checkout", post(saas::checkout))
        .route("/v1/teams/{team}/portal", post(saas::billing_portal))
        .route("/v1/billing/stripe/webhook", post(saas::stripe_webhook))
        .route("/v1/teams/{team}/ai/chat", post(saas::ai_chat))
        .route("/v1/teams/{team}/ai/topup", post(saas::ai_topup))
        .route(
            "/v1/teams/{team}/ai/spending-limit",
            put(saas::set_ai_spending_limit),
        )
        .route("/v1/teams/{team}/ai/ledger", get(saas::ai_ledger))
        .route("/v1/ai/models", get(saas::ai_models))
        .route("/v1/sessions", get(security::sessions))
        .route(
            "/v1/sessions/current",
            axum::routing::patch(security::rename),
        )
        .route(
            "/v1/sessions/others",
            axum::routing::delete(security::revoke_others),
        )
        .route(
            "/v1/sessions/{id}",
            axum::routing::delete(security::revoke).patch(security::rename_session),
        )
        .route("/v1/sync", axum::routing::delete(security::wipe_sync))
        .route(
            "/v1/sync-encryption",
            get(security::encryption)
                .put(security::upgrade)
                .layer(axum::extract::DefaultBodyLimit::max(64 * 1024 * 1024)),
        )
        .route(
            "/v1/sync-encryption/rotate",
            post(security::rotate).layer(axum::extract::DefaultBodyLimit::max(64 * 1024 * 1024)),
        )
        .route("/v1/tokens", post(issue_token))
        .route(
            "/v1/tokens/current",
            axum::routing::delete(revoke_current_token),
        )
        .route("/v1/sync/{collection}", get(changes))
        .route(
            "/v1/sync/{collection}/{item_id}",
            put(put_item).layer(axum::extract::DefaultBodyLimit::max(8 * 1024 * 1024)),
        )
        .route("/v1/account/2fa/setup", post(enterprise::totp_setup))
        .route("/v1/account/2fa/confirm", post(enterprise::totp_confirm))
        .route(
            "/v1/account/2fa",
            axum::routing::delete(enterprise::totp_disable),
        )
        .route(
            "/v1/enterprise/policy",
            get(enterprise::account_effective_policy),
        )
        .route(
            "/v1/teams/{team}/sso",
            get(enterprise::get_sso).put(enterprise::configure_sso),
        )
        .route(
            "/v1/teams/{team}/sso/import-metadata",
            post(enterprise::import_saml_metadata)
                .layer(axum::extract::DefaultBodyLimit::max(512 * 1024)),
        )
        .route("/v1/sso/{team}/acs", post(enterprise::sso_acs))
        .route("/v1/sso/{team}/saml/metadata", get(enterprise::saml_metadata))
        .route("/v1/sso/{team}/saml/start", post(enterprise::saml_start))
        .route("/v1/sso/{team}/saml/exchange", post(enterprise::saml_exchange))
        .merge(oidc::routes())
        .route(
            "/v1/teams/{team}/domains",
            get(enterprise::list_domains).post(enterprise::add_domain),
        )
        .route(
            "/v1/teams/{team}/domains/{id}/verify",
            post(enterprise::verify_domain),
        )
        .route(
            "/v1/teams/{team}/domains/{id}",
            axum::routing::delete(enterprise::remove_domain),
        )
        .route(
            "/v1/teams/{team}/scim-tokens",
            get(enterprise::list_scim_tokens).post(enterprise::create_scim_token),
        )
        .route(
            "/v1/teams/{team}/scim-tokens/{token_id}",
            axum::routing::delete(enterprise::revoke_scim_token),
        )
        .route(
            "/v1/teams/{team}/policy",
            get(enterprise::get_policy).put(enterprise::put_policy),
        )
        .route(
            "/v1/teams/{team}/recovery/reset-lockout",
            post(enterprise::reset_lockout),
        )
        .route("/v1/teams/{team}/audit-logs", get(enterprise::list_audit_logs))
        .route(
            "/v1/teams/{team}/audit-logs/prune",
            post(enterprise::prune_audit_logs),
        )
        .route(
            "/v1/scim/v2/Users",
            get(scim::list_users).post(enterprise::scim_create_user),
        )
        .route(
            "/v1/scim/v2/Users/{id}",
            get(scim::get_user)
                .patch(enterprise::scim_patch_user)
                .put(enterprise::scim_patch_user)
                .delete(enterprise::scim_delete_user),
        )
        .merge(scim::group_routes())
        .merge(scim::discovery_routes())
        .with_state(state);
    let addr: SocketAddr = std::env::var("XCAST_BIND")
        .unwrap_or_else(|_| "127.0.0.1:8787".into())
        .parse()?;
    let listener = tokio::net::TcpListener::bind(addr).await?;
    tracing::info!(%addr, "xcast server listening");
    axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>()).await?;
    Ok(())
}
