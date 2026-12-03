use super::{account_id, error, ApiError, AppState};
use crate::enterprise::PeerIp;
use argon2::{
    password_hash::{
        rand_core::{OsRng, RngCore},
        PasswordHash,
    },
    Argon2, PasswordVerifier,
};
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
use sqlx::{PgPool, Row};
use std::net::SocketAddr;
use std::time::{SystemTime, UNIX_EPOCH};
use uuid::Uuid;

type HmacSha256 = Hmac<Sha256>;
const DB_ERROR: &str = "database error";

async fn record_login_failure(db: &PgPool, email: &str) -> Result<(), ApiError> {
    sqlx::query(
        "INSERT INTO login_attempts(email,failures,locked_until) VALUES($1,1,NULL)
         ON CONFLICT(email) DO UPDATE SET failures=CASE WHEN login_attempts.updated_at < now()-interval '15 minutes' THEN 1 ELSE login_attempts.failures+1 END,
         locked_until=CASE WHEN login_attempts.failures >= 4 AND login_attempts.updated_at >= now()-interval '15 minutes' THEN now()+interval '15 minutes' ELSE NULL END,
         updated_at=now()",
    )
    .bind(email)
    .execute(db)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    Ok(())
}

#[derive(Deserialize)]
pub struct LoginRequest {
    email: String,
    password: String,
    device_name: Option<String>,
    #[serde(default)]
    totp_code: Option<String>,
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
        record_login_failure(&state.db, &email).await?;
        if crate::enterprise::domain_requires_sso(&state.db, &email, None).await? {
            return Err(error(StatusCode::FORBIDDEN, "SSO is enforced for this domain"));
        }
        return Err(error(StatusCode::UNAUTHORIZED, "invalid credentials"));
    }
    if !account
        .as_ref()
        .is_some_and(|row| row.get::<bool, _>("email_verified"))
    {
        return Err(error(StatusCode::FORBIDDEN, "email verification required"));
    }
    let account_id: Uuid = account.unwrap().get("id");
    if crate::enterprise::domain_requires_sso(&state.db, &email, Some(account_id)).await? {
        return Err(error(StatusCode::FORBIDDEN, "SSO is enforced for this domain"));
    }
    let mut tx = state
        .db
        .begin()
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    if let Err(err) =
        crate::enterprise::verify_login_2fa_tx(&mut tx, account_id, body.totp_code.as_deref()).await
    {
        drop(tx);
        if err.0 == StatusCode::UNAUTHORIZED {
            record_login_failure(&state.db, &email).await?;
        }
        return Err(err);
    }
    sqlx::query("DELETE FROM login_attempts WHERE email=$1")
        .bind(&email)
        .execute(&mut *tx)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    let token = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
    let hash = hex::encode(Sha256::digest(token.as_bytes()));
    sqlx::query("INSERT INTO api_tokens(token_hash,account_id,device_name) VALUES($1,$2,$3)")
        .bind(hash)
        .bind(account_id)
        .bind(name.trim())
        .execute(&mut *tx)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    tx.commit()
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
    let rows = sqlx::query("SELECT t.id,t.name,m.role FROM teams t JOIN team_members m ON t.id=m.team_id WHERE m.account_id=$1 AND m.disabled_at IS NULL ORDER BY t.created_at")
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

pub(crate) async fn role_without_ip_check(
    state: &AppState,
    headers: &HeaderMap,
    team: Uuid,
) -> Result<String, ApiError> {
    let account = account_id(headers, &state.db).await?;
    sqlx::query_scalar("SELECT role FROM team_members WHERE team_id=$1 AND account_id=$2 AND disabled_at IS NULL")
        .bind(team)
        .bind(account)
        .fetch_optional(&state.db)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?
        .ok_or_else(|| error(StatusCode::FORBIDDEN, "not a team member"))
}

pub(crate) async fn role(
    state: &AppState,
    headers: &HeaderMap,
    peer: Option<SocketAddr>,
    team: Uuid,
) -> Result<String, ApiError> {
    let member_role = role_without_ip_check(state, headers, team).await?;
    crate::enterprise::check_team_ip_policy(&state.db, team, headers, peer).await?;
    Ok(member_role)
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
    PeerIp(peer): PeerIp,
    headers: HeaderMap,
    Path(team): Path<Uuid>,
    Json(body): Json<AddMember>,
) -> Result<(StatusCode, Json<Member>), ApiError> {
    let actor = role(&state, &headers, peer, team).await?;
    if !matches!(actor.as_str(), "owner" | "admin") {
        return Err(error(StatusCode::FORBIDDEN, "team admin required"));
    }
    if !matches!(
        body.role.as_str(),
        "member" | "admin" | "security_admin" | "auditor"
    ) {
        return Err(error(StatusCode::BAD_REQUEST, "invalid member role"));
    }
    if matches!(body.role.as_str(), "admin" | "security_admin") && actor != "owner" {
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
    PeerIp(peer): PeerIp,
    headers: HeaderMap,
    Path(team): Path<Uuid>,
) -> Result<Json<Vec<Member>>, ApiError> {
    role(&state, &headers, peer, team).await?;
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
    PeerIp(peer): PeerIp,
    headers: HeaderMap,
    Path((team, member)): Path<(Uuid, Uuid)>,
) -> Result<StatusCode, ApiError> {
    let actor = role(&state, &headers, peer, team).await?;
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
    PeerIp(peer): PeerIp,
    headers: HeaderMap,
    Path((team, member)): Path<(Uuid, Uuid)>,
    Json(body): Json<ChangeRole>,
) -> Result<StatusCode, ApiError> {
    if role(&state, &headers, peer, team).await? != "owner" {
        return Err(error(StatusCode::FORBIDDEN, "team owner required"));
    }
    if !matches!(
        body.role.as_str(),
        "admin" | "security_admin" | "member" | "auditor"
    ) {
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

pub(crate) const FREE_SHARED_ASSET_LIMIT: usize = 10;

pub(crate) fn check_shared_asset_entitlement(
    plan: &str,
    status: &str,
    kind: &str,
    current_active_count: usize,
) -> Result<(), (StatusCode, &'static str)> {
    let pro = plan == "pro" && matches!(status, "active" | "trialing");
    if kind == "private_extension" && !pro {
        return Err((
            StatusCode::PAYMENT_REQUIRED,
            "private team extensions require an active Pro plan",
        ));
    }
    if !pro && current_active_count >= FREE_SHARED_ASSET_LIMIT {
        return Err((
            StatusCode::PAYMENT_REQUIRED,
            "free team shared asset limit reached; upgrade to Pro",
        ));
    }
    Ok(())
}

pub(crate) fn validate_invite_email(raw: &str) -> Result<String, &'static str> {
    let email = raw.trim().to_lowercase();
    let Some((local, domain)) = email.split_once('@') else {
        return Err("invalid email address");
    };
    if email.len() > 320
        || local.is_empty()
        || !domain.contains('.')
        || domain.starts_with('.')
        || domain.ends_with('.')
        || email.chars().any(char::is_control)
        || email.contains(char::is_whitespace)
    {
        return Err("invalid email address");
    }
    Ok(email)
}

pub(crate) fn hash_invitation_token(token: &str) -> String {
    hex::encode(Sha256::digest(token.as_bytes()))
}

pub(crate) fn generate_invitation_token() -> (String, String) {
    let mut bytes = [0u8; 32];
    OsRng.fill_bytes(&mut bytes);
    let token = hex::encode(bytes);
    let hash = hash_invitation_token(&token);
    (token, hash)
}

#[derive(Deserialize)]
pub struct TransferOwnership {
    member_id: Uuid,
}

pub async fn transfer_ownership(
    State(state): State<AppState>,
    PeerIp(peer): PeerIp,
    headers: HeaderMap,
    Path(team): Path<Uuid>,
    Json(body): Json<TransferOwnership>,
) -> Result<StatusCode, ApiError> {
    if role(&state, &headers, peer, team).await? != "owner" {
        return Err(error(StatusCode::FORBIDDEN, "team owner required"));
    }
    let actor = account_id(&headers, &state.db).await?;
    if body.member_id == actor {
        return Err(error(StatusCode::BAD_REQUEST, "choose another team member"));
    }
    let mut tx = state
        .db
        .begin()
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    let actor_role: Option<String> = sqlx::query_scalar(
        "SELECT role FROM team_members WHERE team_id=$1 AND account_id=$2 AND disabled_at IS NULL FOR UPDATE",
    )
    .bind(team)
    .bind(actor)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    if actor_role.as_deref() != Some("owner") {
        return Err(error(StatusCode::FORBIDDEN, "team owner required"));
    }
    let target_exists: Option<String> = sqlx::query_scalar(
        "SELECT role FROM team_members WHERE team_id=$1 AND account_id=$2 AND disabled_at IS NULL FOR UPDATE",
    )
    .bind(team)
    .bind(body.member_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    if target_exists.is_none() {
        return Err(error(StatusCode::NOT_FOUND, "target member not found"));
    }
    sqlx::query("UPDATE team_members SET role='admin' WHERE team_id=$1 AND account_id=$2")
        .bind(team)
        .bind(actor)
        .execute(&mut *tx)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    sqlx::query("UPDATE team_members SET role='owner' WHERE team_id=$1 AND account_id=$2")
        .bind(team)
        .bind(body.member_id)
        .execute(&mut *tx)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    tx.commit()
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct CreateInvitation {
    email: String,
    #[serde(default = "default_member_role")]
    role: String,
}

fn default_member_role() -> String {
    "member".to_owned()
}

pub async fn create_invitation(
    State(state): State<AppState>,
    PeerIp(peer): PeerIp,
    headers: HeaderMap,
    Path(team): Path<Uuid>,
    Json(body): Json<CreateInvitation>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let actor = account_id(&headers, &state.db).await?;
    let actor_role = role(&state, &headers, peer, team).await?;
    if !matches!(actor_role.as_str(), "owner" | "admin") {
        return Err(error(StatusCode::FORBIDDEN, "team admin required"));
    }
    if !matches!(body.role.as_str(), "admin" | "member") {
        return Err(error(StatusCode::BAD_REQUEST, "invalid invitation role"));
    }
    if body.role == "admin" && actor_role != "owner" {
        return Err(error(StatusCode::FORBIDDEN, "team owner required"));
    }
    let email = validate_invite_email(&body.email).map_err(|msg| error(StatusCode::BAD_REQUEST, msg))?;
    let already_member: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM team_members m JOIN accounts a ON a.id=m.account_id WHERE m.team_id=$1 AND lower(a.email)=$2)",
    )
    .bind(team)
    .bind(&email)
    .fetch_one(&state.db)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    if already_member {
        return Err(error(StatusCode::CONFLICT, "account is already a team member"));
    }
    let id = Uuid::new_v4();
    let (token, token_hash) = generate_invitation_token();
    let expires_at: String = sqlx::query_scalar(
        "INSERT INTO team_invitations(id,team_id,email,role,token_hash,invited_by,expires_at)
         VALUES($1,$2,$3,$4,$5,$6,now() + interval '7 days')
         RETURNING to_char(expires_at AT TIME ZONE 'UTC','YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"')",
    )
    .bind(id)
    .bind(team)
    .bind(&email)
    .bind(&body.role)
    .bind(&token_hash)
    .bind(actor)
    .fetch_one(&state.db)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    Ok((
        StatusCode::CREATED,
        Json(json!({
            "id": id,
            "team_id": team,
            "email": email,
            "role": body.role,
            "token": token,
            "expires_at": expires_at,
        })),
    ))
}

pub async fn list_invitations(
    State(state): State<AppState>,
    PeerIp(peer): PeerIp,
    headers: HeaderMap,
    Path(team): Path<Uuid>,
) -> Result<Json<Vec<Value>>, ApiError> {
    if !matches!(role(&state, &headers, peer, team).await?.as_str(), "owner" | "admin") {
        return Err(error(StatusCode::FORBIDDEN, "team admin required"));
    }
    let rows = sqlx::query(
        "SELECT id,team_id,email,role,
                to_char(expires_at AT TIME ZONE 'UTC','YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS expires_at,
                to_char(created_at AT TIME ZONE 'UTC','YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS created_at
         FROM team_invitations
         WHERE team_id=$1 AND accepted_at IS NULL AND revoked_at IS NULL AND expires_at>now()
         ORDER BY created_at DESC",
    )
    .bind(team)
    .fetch_all(&state.db)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    Ok(Json(
        rows.into_iter()
            .map(|r| {
                json!({
                    "id": r.get::<Uuid, _>("id"),
                    "team_id": r.get::<Uuid, _>("team_id"),
                    "email": r.get::<String, _>("email"),
                    "role": r.get::<String, _>("role"),
                    "expires_at": r.get::<String, _>("expires_at"),
                    "created_at": r.get::<String, _>("created_at"),
                })
            })
            .collect(),
    ))
}

pub async fn revoke_invitation(
    State(state): State<AppState>,
    PeerIp(peer): PeerIp,
    headers: HeaderMap,
    Path((team, invitation)): Path<(Uuid, Uuid)>,
) -> Result<StatusCode, ApiError> {
    if !matches!(role(&state, &headers, peer, team).await?.as_str(), "owner" | "admin") {
        return Err(error(StatusCode::FORBIDDEN, "team admin required"));
    }
    let res = sqlx::query(
        "UPDATE team_invitations SET revoked_at=COALESCE(revoked_at,now())
         WHERE team_id=$1 AND id=$2 AND accepted_at IS NULL",
    )
    .bind(team)
    .bind(invitation)
    .execute(&state.db)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    if res.rows_affected() == 0 {
        return Err(error(StatusCode::NOT_FOUND, "invitation not found"));
    }
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct AcceptInvitation {
    token: String,
}

pub async fn accept_invitation(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<AcceptInvitation>,
) -> Result<Json<Value>, ApiError> {
    let token = body.token.trim();
    if token.len() != 64 || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(error(StatusCode::BAD_REQUEST, "invalid invitation token"));
    }
    let account = account_id(&headers, &state.db).await?;
    let mut tx = state
        .db
        .begin()
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    let account_email: String = sqlx::query_scalar("SELECT lower(email) FROM accounts WHERE id=$1")
        .bind(account)
        .fetch_one(&mut *tx)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    let hash = hash_invitation_token(token);
    let invite = sqlx::query(
        "SELECT id,team_id,lower(email) AS email,role
         FROM team_invitations
         WHERE token_hash=$1 AND accepted_at IS NULL AND revoked_at IS NULL AND expires_at>now()
         FOR UPDATE",
    )
    .bind(&hash)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?
    .ok_or_else(|| error(StatusCode::NOT_FOUND, "invitation invalid or expired"))?;
    let invite_email: String = invite.get("email");
    if invite_email != account_email {
        return Err(error(
            StatusCode::FORBIDDEN,
            "invitation email does not match signed-in account",
        ));
    }
    let invite_id: Uuid = invite.get("id");
    let team_id: Uuid = invite.get("team_id");
    let invite_role: String = invite.get("role");
    sqlx::query(
        "INSERT INTO team_members(team_id,account_id,role) VALUES($1,$2,$3) ON CONFLICT DO NOTHING",
    )
    .bind(team_id)
    .bind(account)
    .bind(&invite_role)
    .execute(&mut *tx)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    sqlx::query("UPDATE team_invitations SET accepted_at=now() WHERE id=$1")
        .bind(invite_id)
        .execute(&mut *tx)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    tx.commit()
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    Ok(Json(json!({
        "team_id": team_id,
        "role": invite_role,
    })))
}

#[derive(Serialize)]
pub struct Billing {
    plan: String,
    status: String,
    provider: String,
}

pub async fn billing(
    State(state): State<AppState>,
    PeerIp(peer): PeerIp,
    headers: HeaderMap,
    Path(team): Path<Uuid>,
) -> Result<Json<Billing>, ApiError> {
    role(&state, &headers, peer, team).await?;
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
    credits: Value,
}

/// Returns the server-enforced capabilities for a team. This is deliberately
/// read-only and remains usable by clients that do not enable SaaS features.
pub async fn entitlements(
    State(state): State<AppState>,
    PeerIp(peer): PeerIp,
    headers: HeaderMap,
    Path(team): Path<Uuid>,
) -> Result<Json<Entitlements>, ApiError> {
    role(&state, &headers, peer, team).await?;
    let row = sqlx::query(
        "SELECT plan,status,provider,ai_credit_cents,ai_spending_limit_cents FROM team_billing WHERE team_id=$1",
    )
    .bind(team)
    .fetch_one(&state.db)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    let plan: String = row.get("plan");
    let status: String = row.get("status");
    let provider: String = row.get("provider");
    let credit_cents: i64 = row.get("ai_credit_cents");
    let spending_limit_cents: Option<i64> = row.get("ai_spending_limit_cents");
    let ai_limit = if plan == "pro" { 1000 } else { 20 };
    let month = chrono::Utc::now().format("%Y-%m").to_string();
    let usage_row = sqlx::query(
        "SELECT COALESCE(requests,0) AS requests, COALESCE(spend_cents,0) AS spend_cents FROM ai_usage WHERE team_id=$1 AND month=$2",
    )
    .bind(team)
    .bind(&month)
    .fetch_optional(&state.db)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    let (used, spend_cents) = match usage_row {
        Some(r) => (r.get::<i64, _>("requests"), r.get::<i64, _>("spend_cents")),
        None => (0, 0),
    };
    let pro = plan == "pro" && matches!(status.as_str(), "active" | "trialing");
    Ok(Json(Entitlements {
        features: json!({
            "teamSync": true,
            "ai": true,
            "privateExtensions": pro,
            "syncCategories": true,
            "syncKeyRotation": true,
        }),
        limits: json!({
            "aiRequestsPerMonth": ai_limit,
            "aiSpendingLimitCents": spending_limit_cents,
            "sharedAssetsLimit": if pro { Value::Null } else { json!(FREE_SHARED_ASSET_LIMIT) },
        }),
        usage: json!({ "month": month, "aiRequests": used, "aiRemaining": (ai_limit - used).max(0), "aiSpendCents": spend_cents }),
        credits: json!({ "balanceCents": credit_cents }),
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
    PeerIp(peer): PeerIp,
    headers: HeaderMap,
    Path(team): Path<Uuid>,
) -> Result<Json<Checkout>, ApiError> {
    if !matches!(
        role(&state, &headers, peer, team).await?.as_str(),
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
    PeerIp(peer): PeerIp,
    headers: HeaderMap,
    Path(team): Path<Uuid>,
) -> Result<Json<Checkout>, ApiError> {
    if !matches!(
        role(&state, &headers, peer, team).await?.as_str(),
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
                let api_key = std::env::var("XCAST_STRIPE_SECRET_KEY").map_err(|_| {
                    error(
                        StatusCode::SERVICE_UNAVAILABLE,
                        "billing provider not configured",
                    )
                })?;
                let response = state
                    .http
                    .get(stripe_url(&format!("/v1/subscriptions/{subscription}")))
                    .bearer_auth(&api_key)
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MeteringDecision {
    IncludedQuota,
    PrepaidCredits { cents: i64 },
    MonthlyOverage { cents: i64 },
    DeniedQuotaAndLimit,
}

impl MeteringDecision {
    fn source_label(self) -> &'static str {
        match self {
            Self::IncludedQuota => "quota",
            Self::PrepaidCredits { .. } => "credits",
            Self::MonthlyOverage { .. } => "overage",
            Self::DeniedQuotaAndLimit => "denied",
        }
    }

    fn estimated_cents(self) -> i64 {
        match self {
            Self::PrepaidCredits { cents } | Self::MonthlyOverage { cents } => cents,
            Self::IncludedQuota | Self::DeniedQuotaAndLimit => 0,
        }
    }
}

pub fn validate_idempotency_key(raw: Option<&str>) -> Result<Option<String>, &'static str> {
    let Some(raw) = raw else {
        return Ok(None);
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if !(8..=128).contains(&trimmed.len()) || !trimmed.bytes().all(|b| b.is_ascii_graphic()) {
        return Err("invalid Idempotency-Key header");
    }
    Ok(Some(trimmed.to_owned()))
}

pub fn estimate_request_cost_cents(messages: &[ChatMessage]) -> i64 {
    let total_chars: usize = messages.iter().map(|m| m.content.len()).sum();
    (1 + (total_chars / 4_000) as i64).clamp(1, 500)
}

pub fn decide_ai_charge(
    used_requests: i64,
    included_requests: i64,
    credit_cents: i64,
    month_spend_cents: i64,
    spending_limit_cents: Option<i64>,
    request_cost_cents: i64,
) -> MeteringDecision {
    if used_requests < included_requests {
        return MeteringDecision::IncludedQuota;
    }
    if credit_cents >= request_cost_cents && request_cost_cents > 0 {
        return MeteringDecision::PrepaidCredits {
            cents: request_cost_cents,
        };
    }
    if spending_limit_cents
        .is_some_and(|cap| cap > 0 && month_spend_cents.saturating_add(request_cost_cents) <= cap)
    {
        return MeteringDecision::MonthlyOverage {
            cents: request_cost_cents,
        };
    }
    MeteringDecision::DeniedQuotaAndLimit
}

pub fn validate_topup_cents(amount_cents: i64) -> Result<i64, &'static str> {
    if !(100..=1_000_000).contains(&amount_cents) {
        return Err("top-up amount must be between 100 and 1000000 cents");
    }
    Ok(amount_cents)
}

pub fn validate_spending_limit_cents(limit: Option<i64>) -> Result<Option<i64>, &'static str> {
    if let Some(cents) = limit {
        if !(0..=10_000_000).contains(&cents) {
            return Err("spending limit must be between 0 and 10000000 cents");
        }
    }
    Ok(limit)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiTopupRequest {
    idempotency_key: String,
    amount_cents: i64,
    #[serde(default)]
    note: String,
}

pub async fn ai_topup(
    State(state): State<AppState>,
    PeerIp(peer): PeerIp,
    headers: HeaderMap,
    Path(team): Path<Uuid>,
    Json(body): Json<AiTopupRequest>,
) -> Result<Json<Value>, ApiError> {
    if !matches!(
        role(&state, &headers, peer, team).await?.as_str(),
        "owner" | "admin"
    ) {
        return Err(error(StatusCode::FORBIDDEN, "team admin required"));
    }
    let key = validate_idempotency_key(Some(&body.idempotency_key))
        .map_err(|msg| error(StatusCode::BAD_REQUEST, msg))?
        .ok_or_else(|| error(StatusCode::BAD_REQUEST, "idempotencyKey required"))?;
    let amount = validate_topup_cents(body.amount_cents)
        .map_err(|msg| error(StatusCode::BAD_REQUEST, msg))?;
    let note = body.note.trim().chars().take(128).collect::<String>();

    let mut tx = state
        .db
        .begin()
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    let ledger_key = format!("topup:{team}:{key}");
    let inserted = sqlx::query(
        "INSERT INTO ai_credit_ledger(id,team_id,delta_cents,kind,idempotency_key,note)
         VALUES($1,$2,$3,'topup',$4,$5) ON CONFLICT(idempotency_key) DO NOTHING",
    )
    .bind(Uuid::new_v4())
    .bind(team)
    .bind(amount)
    .bind(&ledger_key)
    .bind(&note)
    .execute(&mut *tx)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;

    let applied = inserted.rows_affected() > 0;
    let balance: i64 = if applied {
        sqlx::query_scalar(
            "UPDATE team_billing SET ai_credit_cents=ai_credit_cents+$2,updated_at=now() WHERE team_id=$1 RETURNING ai_credit_cents",
        )
        .bind(team)
        .bind(amount)
        .fetch_one(&mut *tx)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?
    } else {
        sqlx::query_scalar("SELECT ai_credit_cents FROM team_billing WHERE team_id=$1")
            .bind(team)
            .fetch_one(&mut *tx)
            .await
            .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?
    };
    tx.commit()
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    Ok(Json(json!({ "balanceCents": balance, "applied": applied })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpendingLimitRequest {
    spending_limit_cents: Option<i64>,
}

pub async fn set_ai_spending_limit(
    State(state): State<AppState>,
    PeerIp(peer): PeerIp,
    headers: HeaderMap,
    Path(team): Path<Uuid>,
    Json(body): Json<SpendingLimitRequest>,
) -> Result<Json<Value>, ApiError> {
    if !matches!(
        role(&state, &headers, peer, team).await?.as_str(),
        "owner" | "admin"
    ) {
        return Err(error(StatusCode::FORBIDDEN, "team admin required"));
    }
    let limit = validate_spending_limit_cents(body.spending_limit_cents)
        .map_err(|msg| error(StatusCode::BAD_REQUEST, msg))?;
    let updated: Option<i64> = sqlx::query_scalar(
        "UPDATE team_billing SET ai_spending_limit_cents=$2,updated_at=now() WHERE team_id=$1 RETURNING ai_spending_limit_cents",
    )
    .bind(team)
    .bind(limit)
    .fetch_one(&state.db)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    Ok(Json(json!({ "spendingLimitCents": updated })))
}

pub async fn ai_ledger(
    State(state): State<AppState>,
    PeerIp(peer): PeerIp,
    headers: HeaderMap,
    Path(team): Path<Uuid>,
) -> Result<Json<Value>, ApiError> {
    role(&state, &headers, peer, team).await?;
    let billing = sqlx::query(
        "SELECT ai_credit_cents, ai_spending_limit_cents FROM team_billing WHERE team_id=$1",
    )
    .bind(team)
    .fetch_one(&state.db)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    let rows = sqlx::query(
        "SELECT id,delta_cents,kind,note,created_at::text AS created_at FROM ai_credit_ledger
         WHERE team_id=$1 ORDER BY created_at DESC LIMIT 50",
    )
    .bind(team)
    .fetch_all(&state.db)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    let entries: Vec<Value> = rows
        .into_iter()
        .map(|r| {
            json!({
                "id": r.get::<Uuid, _>("id"),
                "deltaCents": r.get::<i64, _>("delta_cents"),
                "kind": r.get::<String, _>("kind"),
                "note": r.get::<String, _>("note"),
                "createdAt": r.get::<String, _>("created_at"),
            })
        })
        .collect();
    Ok(Json(json!({
        "balanceCents": billing.get::<i64, _>("ai_credit_cents"),
        "spendingLimitCents": billing.get::<Option<i64>, _>("ai_spending_limit_cents"),
        "entries": entries,
    })))
}

async fn refund_ai_charge(
    db: &sqlx::PgPool,
    team: Uuid,
    month: &str,
    decision: MeteringDecision,
    input_chars: i64,
    idem_key: Option<&str>,
) {
    let Ok(mut tx) = db.begin().await else {
        return;
    };
    let overage_cents = match decision {
        MeteringDecision::MonthlyOverage { cents } => cents,
        _ => 0,
    };
    let _ = sqlx::query(
        "UPDATE ai_usage SET requests=GREATEST(0,requests-1), spend_cents=GREATEST(0,spend_cents-$3), input_chars=GREATEST(0,input_chars-$4) WHERE team_id=$1 AND month=$2",
    )
    .bind(team)
    .bind(month)
    .bind(overage_cents)
    .bind(input_chars)
    .execute(&mut *tx)
    .await;
    if let MeteringDecision::PrepaidCredits { cents } = decision {
        let _ = sqlx::query(
            "UPDATE team_billing SET ai_credit_cents=ai_credit_cents+$2,updated_at=now() WHERE team_id=$1",
        )
        .bind(team)
        .bind(cents)
        .execute(&mut *tx)
        .await;
        let _ = sqlx::query(
            "INSERT INTO ai_credit_ledger(id,team_id,delta_cents,kind,note) VALUES($1,$2,$3,'refund','AI request failed before stream')",
        )
        .bind(Uuid::new_v4())
        .bind(team)
        .bind(cents)
        .execute(&mut *tx)
        .await;
    }
    if let Some(key) = idem_key {
        let _ = sqlx::query(
            "UPDATE ai_request_meter SET status='refunded', updated_at=now() WHERE team_id=$1 AND idempotency_key=$2",
        )
        .bind(team)
        .bind(key)
        .execute(&mut *tx)
        .await;
    }
    let _ = tx.commit().await;
}

pub async fn ai_chat(
    State(state): State<AppState>,
    PeerIp(peer): PeerIp,
    headers: HeaderMap,
    Path(team): Path<Uuid>,
    Json(body): Json<ChatRequest>,
) -> Result<Response, ApiError> {
    let member_role = role(&state, &headers, peer, team).await?;
    if member_role == "auditor" {
        return Err(error(StatusCode::FORBIDDEN, "auditor role is read-only"));
    }
    let idem_key = validate_idempotency_key(
        headers
            .get("Idempotency-Key")
            .and_then(|v| v.to_str().ok()),
    )
    .map_err(|msg| error(StatusCode::BAD_REQUEST, msg))?;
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
    let month = chrono::Utc::now().format("%Y-%m").to_string();
    let input_chars: i64 = body.messages.iter().map(|m| m.content.len() as i64).sum();
    let est_cents = estimate_request_cost_cents(&body.messages);

    let mut tx = state
        .db
        .begin()
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    let billing_row = sqlx::query(
        "SELECT plan, ai_credit_cents, ai_spending_limit_cents FROM team_billing WHERE team_id=$1 FOR UPDATE",
    )
    .bind(team)
    .fetch_one(&mut *tx)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    let plan: String = billing_row.get("plan");
    let credit_cents: i64 = billing_row.get("ai_credit_cents");
    let spending_limit_cents: Option<i64> = billing_row.get("ai_spending_limit_cents");
    let included_requests = if plan == "pro" { 1000 } else { 20 };

    sqlx::query(
        "INSERT INTO ai_usage(team_id,month,requests,spend_cents,input_chars) VALUES($1,$2,0,0,0)
         ON CONFLICT(team_id,month) DO NOTHING",
    )
    .bind(team)
    .bind(&month)
    .execute(&mut *tx)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    let usage_row = sqlx::query(
        "SELECT requests, spend_cents FROM ai_usage WHERE team_id=$1 AND month=$2 FOR UPDATE",
    )
    .bind(team)
    .bind(&month)
    .fetch_one(&mut *tx)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    let used_requests: i64 = usage_row.get("requests");
    let month_spend_cents: i64 = usage_row.get("spend_cents");

    if let Some(ref key) = idem_key {
        let existing: Option<String> = sqlx::query_scalar(
            "SELECT status FROM ai_request_meter WHERE team_id=$1 AND idempotency_key=$2 FOR UPDATE",
        )
        .bind(team)
        .bind(key)
        .fetch_optional(&mut *tx)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
        match existing.as_deref() {
            Some("reserved") => {
                return Err(error(
                    StatusCode::CONFLICT,
                    "AI request with this Idempotency-Key is already in progress",
                ));
            }
            Some("completed") => {
                return Err(error(
                    StatusCode::CONFLICT,
                    "AI request with this Idempotency-Key was already billed",
                ));
            }
            _ => {}
        }
    }

    let decision = decide_ai_charge(
        used_requests,
        included_requests,
        credit_cents,
        month_spend_cents,
        spending_limit_cents,
        est_cents,
    );
    if decision == MeteringDecision::DeniedQuotaAndLimit {
        return Err(error(
            StatusCode::PAYMENT_REQUIRED,
            "AI monthly quota, credits and spending cap reached",
        ));
    }

    let overage_cents = match decision {
        MeteringDecision::MonthlyOverage { cents } => cents,
        _ => 0,
    };
    sqlx::query(
        "UPDATE ai_usage SET requests=requests+1, spend_cents=spend_cents+$3, input_chars=input_chars+$4 WHERE team_id=$1 AND month=$2",
    )
    .bind(team)
    .bind(&month)
    .bind(overage_cents)
    .bind(input_chars)
    .execute(&mut *tx)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;

    if let MeteringDecision::PrepaidCredits { cents } = decision {
        sqlx::query(
            "UPDATE team_billing SET ai_credit_cents=ai_credit_cents-$2,updated_at=now() WHERE team_id=$1",
        )
        .bind(team)
        .bind(cents)
        .execute(&mut *tx)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
        sqlx::query(
            "INSERT INTO ai_credit_ledger(id,team_id,delta_cents,kind,note) VALUES($1,$2,$3,'usage',$4)",
        )
        .bind(Uuid::new_v4())
        .bind(team)
        .bind(-cents)
        .bind(format!("AI request ({model})"))
        .execute(&mut *tx)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    }

    if let Some(ref key) = idem_key {
        sqlx::query(
            "INSERT INTO ai_request_meter(team_id,idempotency_key,month,model,estimated_cents,charged_from,status)
             VALUES($1,$2,$3,$4,$5,$6,'reserved')
             ON CONFLICT(team_id,idempotency_key) DO UPDATE SET
               month=excluded.month, model=excluded.model, estimated_cents=excluded.estimated_cents,
               charged_from=excluded.charged_from, status='reserved', updated_at=now()",
        )
        .bind(team)
        .bind(key)
        .bind(&month)
        .bind(model)
        .bind(decision.estimated_cents())
        .bind(decision.source_label())
        .execute(&mut *tx)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    }
    tx.commit()
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;

    let mut request = state
        .http
        .post(endpoint)
        .json(&json!({"model":model,"messages":body.messages,"stream":true}));
    if let Ok(key) = std::env::var("XCAST_AI_API_KEY") {
        request = request.bearer_auth(key);
    }
    let response = match request.send().await {
        Ok(resp) => resp,
        Err(_) => {
            refund_ai_charge(
                &state.db,
                team,
                &month,
                decision,
                input_chars,
                idem_key.as_deref(),
            )
            .await;
            return Err(error(StatusCode::BAD_GATEWAY, "AI provider unavailable"));
        }
    };
    if !response.status().is_success() {
        refund_ai_charge(
            &state.db,
            team,
            &month,
            decision,
            input_chars,
            idem_key.as_deref(),
        )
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
        refund_ai_charge(
            &state.db,
            team,
            &month,
            decision,
            input_chars,
            idem_key.as_deref(),
        )
        .await;
        return Err(error(
            StatusCode::BAD_GATEWAY,
            "AI provider did not return an SSE stream",
        ));
    }
    if let Some(ref key) = idem_key {
        let _ = sqlx::query(
            "UPDATE ai_request_meter SET status='completed', updated_at=now() WHERE team_id=$1 AND idempotency_key=$2",
        )
        .bind(team)
        .bind(key)
        .execute(&state.db)
        .await;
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

    #[test]
    fn ai_metering_decisions_and_validators_cover_quota_credits_and_caps() {
        assert_eq!(
            super::decide_ai_charge(5, 20, 0, 0, None, 2),
            super::MeteringDecision::IncludedQuota
        );
        assert_eq!(
            super::decide_ai_charge(20, 20, 50, 0, Some(100), 5),
            super::MeteringDecision::PrepaidCredits { cents: 5 }
        );
        assert_eq!(
            super::decide_ai_charge(20, 20, 2, 95, Some(100), 5),
            super::MeteringDecision::MonthlyOverage { cents: 5 }
        );
        assert_eq!(
            super::decide_ai_charge(20, 20, 2, 96, Some(100), 5),
            super::MeteringDecision::DeniedQuotaAndLimit
        );
        assert_eq!(
            super::decide_ai_charge(20, 20, 0, 0, None, 1),
            super::MeteringDecision::DeniedQuotaAndLimit
        );

        assert_eq!(super::validate_idempotency_key(None).unwrap(), None);
        assert_eq!(super::validate_idempotency_key(Some("   ")).unwrap(), None);
        assert_eq!(
            super::validate_idempotency_key(Some(" req-12345678 ")).unwrap().as_deref(),
            Some("req-12345678")
        );
        assert!(super::validate_idempotency_key(Some("short")).is_err());
        assert!(super::validate_idempotency_key(Some("bad key space")).is_err());

        assert!(super::validate_topup_cents(99).is_err());
        assert_eq!(super::validate_topup_cents(500).unwrap(), 500);
        assert!(super::validate_spending_limit_cents(Some(-1)).is_err());
        assert_eq!(super::validate_spending_limit_cents(None).unwrap(), None);
        assert_eq!(super::validate_spending_limit_cents(Some(2500)).unwrap(), Some(2500));

        let msg = super::ChatMessage {
            role: "user".into(),
            content: "a".repeat(8_000),
        };
        assert_eq!(super::estimate_request_cost_cents(&[msg]), 3);
    }

    #[test]
    fn shared_asset_entitlements_and_invitations_are_strict() {
        use axum::http::StatusCode;
        assert!(super::check_shared_asset_entitlement("free", "inactive", "ai_command", 0).is_ok());
        assert_eq!(
            super::check_shared_asset_entitlement(
                "free",
                "inactive",
                "ai_command",
                super::FREE_SHARED_ASSET_LIMIT
            )
            .unwrap_err()
            .0,
            StatusCode::PAYMENT_REQUIRED
        );
        assert_eq!(
            super::check_shared_asset_entitlement("free", "inactive", "private_extension", 0)
                .unwrap_err()
                .0,
            StatusCode::PAYMENT_REQUIRED
        );
        assert!(
            super::check_shared_asset_entitlement("pro", "active", "private_extension", 500)
                .is_ok()
        );
        assert_eq!(
            super::validate_invite_email("  Alice@Example.COM ").unwrap(),
            "alice@example.com"
        );
        assert!(super::validate_invite_email("invalid").is_err());
        assert!(super::validate_invite_email("bad@localhost").is_err());

        let (token, hash) = super::generate_invitation_token();
        assert_eq!(token.len(), 64);
        assert_eq!(hash.len(), 64);
        assert_ne!(token, hash);
        assert_eq!(super::hash_invitation_token(&token), hash);
    }
}
