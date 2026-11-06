use super::{error, ApiError, AppState};
use argon2::{
    password_hash::{rand_core::OsRng, PasswordHasher, SaltString},
    Argon2,
};
use axum::{
    extract::{Query, State},
    http::StatusCode,
    Json,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use sqlx::Row;
use uuid::Uuid;

const DB_ERROR: &str = "database error";

#[derive(Deserialize)]
pub struct Credentials {
    pub email: String,
    pub password: String,
}
#[derive(Deserialize)]
pub struct EmailRequest {
    pub email: String,
}
#[derive(Deserialize)]
pub struct TokenRequest {
    pub token: String,
}
#[derive(Serialize)]
pub struct AuthMessage {
    pub message: &'static str,
}
#[derive(Deserialize)]
pub struct ResetRequest {
    pub token: String,
    pub password: String,
}

fn email(value: &str) -> Option<String> {
    let value = value.trim().to_lowercase();
    (value.len() <= 320 && value.contains('@') && !value.contains(['\n', '\r', '\0']))
        .then_some(value)
}

fn password(value: &str) -> bool {
    (12..=1024).contains(&value.len())
}
fn token() -> String {
    format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
}
fn digest(value: &str) -> String {
    hex::encode(Sha256::digest(value.as_bytes()))
}
fn hash_password(value: &str) -> Result<String, ApiError> {
    Argon2::default()
        .hash_password(value.as_bytes(), &SaltString::generate(&mut OsRng))
        .map(|hash| hash.to_string())
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "password hashing failed"))
}

async fn send_email(state: &AppState, to: &str, subject: &str, html: &str) -> Result<(), ApiError> {
    let endpoint = std::env::var("XCAST_EMAIL_ENDPOINT").map_err(|_| {
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "email delivery not configured",
        )
    })?;
    let key = std::env::var("XCAST_EMAIL_API_KEY").map_err(|_| {
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "email delivery not configured",
        )
    })?;
    let from = std::env::var("XCAST_EMAIL_FROM").map_err(|_| {
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "email delivery not configured",
        )
    })?;
    if !endpoint.starts_with("https://")
        && !endpoint.starts_with("http://127.0.0.1:")
        && !endpoint.starts_with("http://localhost:")
    {
        return Err(error(
            StatusCode::SERVICE_UNAVAILABLE,
            "email endpoint must use HTTPS or local loopback",
        ));
    }
    let response = state
        .http
        .post(endpoint)
        .bearer_auth(key)
        .json(&json!({"from": from, "to": [to], "subject": subject, "html": html}))
        .send()
        .await
        .map_err(|_| error(StatusCode::BAD_GATEWAY, "email provider unavailable"))?;
    if !response.status().is_success() {
        return Err(error(
            StatusCode::BAD_GATEWAY,
            "email provider rejected message",
        ));
    }
    Ok(())
}

pub async fn register(
    State(state): State<AppState>,
    Json(body): Json<Credentials>,
) -> Result<(StatusCode, Json<AuthMessage>), ApiError> {
    let email =
        email(&body.email).ok_or_else(|| error(StatusCode::BAD_REQUEST, "invalid email"))?;
    if !password(&body.password) {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "password must contain 12 to 1024 characters",
        ));
    }
    // Fail honestly before creating an account; local/offline features remain unaffected.
    for key in [
        "XCAST_EMAIL_ENDPOINT",
        "XCAST_EMAIL_API_KEY",
        "XCAST_EMAIL_FROM",
    ] {
        if std::env::var(key).is_err() {
            return Err(error(
                StatusCode::SERVICE_UNAVAILABLE,
                "email delivery not configured",
            ));
        }
    }
    let existing = sqlx::query("SELECT id,email_verified_at IS NOT NULL AS email_verified FROM accounts WHERE lower(email)=$1")
        .bind(&email)
        .fetch_optional(&state.db)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    if let Some(row) = existing {
        if row.get::<bool, _>("email_verified") {
            return Ok((
                StatusCode::ACCEPTED,
                Json(AuthMessage {
                    message: "If the account is eligible, a verification email has been sent",
                }),
            ));
        }
        let id: Uuid = row.get("id");
        sqlx::query("DELETE FROM email_tokens WHERE account_id=$1 AND kind='verify'")
            .bind(id)
            .execute(&state.db)
            .await
            .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
        let raw = token();
        sqlx::query("INSERT INTO email_tokens(token_hash,account_id,kind,expires_at) VALUES($1,$2,'verify',now()+interval '24 hours')").bind(digest(&raw)).bind(id).execute(&state.db).await.map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
        send_email(&state, &email, "Verify your XCast account", &format!("<p>Verify your account:</p><p><a href=\"{}/v1/auth/verify?token={}\">Verify email</a></p>", std::env::var("XCAST_PUBLIC_URL").unwrap_or_default(), raw)).await?;
        return Ok((
            StatusCode::ACCEPTED,
            Json(AuthMessage {
                message: "If the account is eligible, a verification email has been sent",
            }),
        ));
    }
    let id = Uuid::new_v4();
    let hash = hash_password(&body.password)?;
    let raw = token();
    let mut tx = state
        .db
        .begin()
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    sqlx::query("INSERT INTO accounts(id,email,password_hash) VALUES($1,$2,$3)")
        .bind(id)
        .bind(&email)
        .bind(hash)
        .execute(&mut *tx)
        .await
        .map_err(|_| error(StatusCode::CONFLICT, "account registration unavailable"))?;
    sqlx::query("INSERT INTO email_tokens(token_hash,account_id,kind,expires_at) VALUES($1,$2,'verify',now()+interval '24 hours')").bind(digest(&raw)).bind(id).execute(&mut *tx).await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    send_email(&state, &email, "Verify your XCast account", &format!("<p>Verify your account:</p><p><a href=\"{}/v1/auth/verify?token={}\">Verify email</a></p>", std::env::var("XCAST_PUBLIC_URL").unwrap_or_default(), raw)).await?;
    tx.commit()
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    Ok((
        StatusCode::ACCEPTED,
        Json(AuthMessage {
            message: "If the account is eligible, a verification email has been sent",
        }),
    ))
}

pub async fn verify(
    State(state): State<AppState>,
    Query(query): Query<TokenRequest>,
) -> Result<Json<AuthMessage>, ApiError> {
    let mut tx = state
        .db
        .begin()
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    let row = sqlx::query("UPDATE email_tokens SET used_at=now() WHERE token_hash=$1 AND kind='verify' AND used_at IS NULL AND expires_at>now() RETURNING account_id").bind(digest(&query.token)).fetch_optional(&mut *tx).await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?.ok_or_else(|| error(StatusCode::BAD_REQUEST, "invalid or expired verification token"))?;
    let id: Uuid = row.get("account_id");
    sqlx::query("UPDATE accounts SET email_verified_at=now() WHERE id=$1")
        .bind(id)
        .execute(&mut *tx)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    tx.commit()
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    Ok(Json(AuthMessage {
        message: "email verified",
    }))
}

pub async fn forgot_password(
    State(state): State<AppState>,
    Json(body): Json<EmailRequest>,
) -> Result<(StatusCode, Json<AuthMessage>), ApiError> {
    let Some(email) = email(&body.email) else {
        return Err(error(StatusCode::BAD_REQUEST, "invalid email"));
    };
    for key in [
        "XCAST_EMAIL_ENDPOINT",
        "XCAST_EMAIL_API_KEY",
        "XCAST_EMAIL_FROM",
    ] {
        if std::env::var(key).is_err() {
            return Err(error(
                StatusCode::SERVICE_UNAVAILABLE,
                "email delivery not configured",
            ));
        }
    }
    if let Some(id) = sqlx::query_scalar::<_, Uuid>(
        "SELECT id FROM accounts WHERE lower(email)=$1 AND email_verified_at IS NOT NULL",
    )
    .bind(&email)
    .fetch_optional(&state.db)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?
    {
        let raw = token();
        sqlx::query("DELETE FROM email_tokens WHERE account_id=$1 AND kind='reset'")
            .bind(id)
            .execute(&state.db)
            .await
            .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
        sqlx::query("INSERT INTO email_tokens(token_hash,account_id,kind,expires_at) VALUES($1,$2,'reset',now()+interval '1 hour')").bind(digest(&raw)).bind(id).execute(&state.db).await.map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
        send_email(
            &state,
            &email,
            "Reset your XCast password",
            &format!(
                "<p><a href=\"{}/reset-password?token={}\">Reset password</a></p>",
                std::env::var("XCAST_PUBLIC_URL").unwrap_or_default(),
                raw
            ),
        )
        .await?;
    }
    Ok((
        StatusCode::ACCEPTED,
        Json(AuthMessage {
            message: "If an account exists, a password reset email has been sent",
        }),
    ))
}

pub async fn reset_password(
    State(state): State<AppState>,
    Json(body): Json<ResetRequest>,
) -> Result<Json<AuthMessage>, ApiError> {
    if !password(&body.password) {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "password must contain 12 to 1024 characters",
        ));
    }
    let hash = hash_password(&body.password)?;
    let mut tx = state
        .db
        .begin()
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    let row = sqlx::query("UPDATE email_tokens SET used_at=now() WHERE token_hash=$1 AND kind='reset' AND used_at IS NULL AND expires_at>now() RETURNING account_id").bind(digest(&body.token)).fetch_optional(&mut *tx).await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?.ok_or_else(|| error(StatusCode::BAD_REQUEST, "invalid or expired reset token"))?;
    let id: Uuid = row.get("account_id");
    sqlx::query("UPDATE accounts SET password_hash=$2 WHERE id=$1")
        .bind(id)
        .bind(hash)
        .execute(&mut *tx)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    sqlx::query(
        "UPDATE api_tokens SET revoked_at=now() WHERE account_id=$1 AND revoked_at IS NULL",
    )
    .bind(id)
    .execute(&mut *tx)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    tx.commit()
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, DB_ERROR))?;
    Ok(Json(AuthMessage {
        message: "password reset",
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn credentials_are_normalized_and_bounded() {
        assert_eq!(
            email("  User@Example.COM "),
            Some("user@example.com".into())
        );
        assert!(email("bad\n@example.com").is_none());
        assert!(password(&"p".repeat(12)));
        assert!(!password("short"));
        assert!(!password(&"p".repeat(1025)));
    }

    #[test]
    fn reset_tokens_are_unstored_and_unpredictable_length() {
        let raw = token();
        assert_eq!(raw.len(), 64);
        assert_ne!(digest(&raw), raw);
        assert_eq!(digest(&raw).len(), 64);
    }
}
