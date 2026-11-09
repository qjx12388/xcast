use std::{
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

use axum::{
    body::Bytes,
    extract::{Path, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use ed25519_dalek::{Signer, SigningKey};
use semver::Version;
use sha2::{Digest, Sha256};
use xcast_core::{StoreIndex, StorePackageManifest};

use crate::{account_id, error, ApiError, AppState};

const MAX_ARCHIVE: usize = 64 * 1024 * 1024;
static UPLOADS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);

pub async fn limit_uploads(
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    let Ok(_permit) = UPLOADS.try_acquire() else {
        return StatusCode::TOO_MANY_REQUESTS.into_response();
    };
    next.run(request).await
}

pub fn signing_key() -> anyhow::Result<Option<SigningKey>> {
    let Some(path) = std::env::var_os("XCAST_STORE_SIGNING_KEY_FILE") else {
        return Ok(None);
    };
    let data = std::fs::read_to_string(path)?;
    let bytes = hex::decode(data.trim())?;
    let bytes: [u8; 32] = bytes
        .try_into()
        .map_err(|_| anyhow::anyhow!("store signing key must be 32 bytes of hex"))?;
    Ok(Some(SigningKey::from_bytes(&bytes)))
}

fn unavailable() -> ApiError {
    error(
        StatusCode::SERVICE_UNAVAILABLE,
        "store registry is not configured",
    )
}
fn database_error() -> ApiError {
    error(StatusCode::INTERNAL_SERVER_ERROR, "database error")
}

pub async fn index(State(state): State<AppState>) -> Result<Response, ApiError> {
    // shortcut: clients cap the index at 4 MiB; paginate before the catalog reaches that size.
    let key = state.store_signing_key.as_ref().ok_or_else(unavailable)?;
    let rows: Vec<serde_json::Value> = sqlx::query_scalar("SELECT v.manifest FROM store_packages p JOIN store_versions v ON v.name=p.name AND v.version=p.latest_version ORDER BY p.name")
        .fetch_all(&state.db)
        .await
        .map_err(|_| database_error())?;
    let mut packages = std::collections::BTreeMap::<String, StorePackageManifest>::new();
    for row in rows {
        let manifest: StorePackageManifest = serde_json::from_value(row)
            .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "invalid store metadata"))?;
        manifest
            .validate()
            .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "invalid store metadata"))?;
        let current = packages
            .entry(manifest.name.clone())
            .or_insert_with(|| manifest.clone());
        if manifest.version.cmp_precedence(&current.version).is_gt() {
            *current = manifest;
        }
    }
    let index = StoreIndex {
        generated_at: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "invalid server clock"))?
            .as_secs(),
        packages: packages.into_values().collect(),
    };
    let bytes = serde_json::to_vec(&index).map_err(|_| {
        error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "index serialization failed",
        )
    })?;
    let signature = hex::encode(key.sign(&bytes).to_bytes());
    Ok((
        [
            (header::CONTENT_TYPE.as_str(), "application/json"),
            ("x-xcast-signature", signature.as_str()),
            (header::CACHE_CONTROL.as_str(), "no-store"),
        ],
        bytes,
    )
        .into_response())
}

pub async fn download(
    State(state): State<AppState>,
    Path((name, version)): Path<(String, String)>,
) -> Result<Response, ApiError> {
    let archive: Option<Vec<u8>> =
        sqlx::query_scalar("SELECT archive FROM store_versions WHERE name=$1 AND version=$2")
            .bind(name)
            .bind(version)
            .fetch_optional(&state.db)
            .await
            .map_err(|_| database_error())?;
    let archive =
        archive.ok_or_else(|| error(StatusCode::NOT_FOUND, "package version not found"))?;
    Ok((
        [
            (header::CONTENT_TYPE, "application/gzip"),
            (header::CACHE_CONTROL, "public, max-age=31536000, immutable"),
        ],
        archive,
    )
        .into_response())
}

pub async fn publish(
    State(state): State<AppState>,
    Path((name, version)): Path<(String, String)>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<(StatusCode, Json<StorePackageManifest>), ApiError> {
    state.store_signing_key.as_ref().ok_or_else(unavailable)?;
    let publisher = account_id(&headers, &state.db).await?;
    let version: Version = version
        .parse()
        .map_err(|_| error(StatusCode::BAD_REQUEST, "invalid version"))?;
    let min_version: Version = headers
        .get("x-xcast-min-version")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse().ok())
        .ok_or_else(|| error(StatusCode::BAD_REQUEST, "invalid x-xcast-min-version"))?;
    if name.len() > 128 || version.to_string().len() > 128 || body.len() > MAX_ARCHIVE {
        return Err(error(StatusCode::BAD_REQUEST, "package limits exceeded"));
    }
    let manifest = StorePackageManifest {
        name: name.clone(),
        publisher_account_id: publisher,
        version: version.clone(),
        sha256: hex::encode(Sha256::digest(&body)),
        size_bytes: body.len() as u64,
        min_xcast_version: min_version,
        tarball_path: format!("/v1/store/extensions/{name}/versions/{version}/tarball"),
    };
    manifest
        .validate()
        .map_err(|_| error(StatusCode::BAD_REQUEST, "invalid package metadata"))?;
    let validate_name = name.clone();
    let validate_version = version.to_string();
    let bytes_for_validation = body.clone();
    tokio::task::spawn_blocking(move || {
        validate_archive(&bytes_for_validation, &validate_name, &validate_version)
    })
    .await
    .map_err(|_| {
        error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "package validation failed",
        )
    })?
    .map_err(|_| error(StatusCode::BAD_REQUEST, "invalid extension archive"))?;

    let mut tx = state.db.begin().await.map_err(|_| database_error())?;
    sqlx::query("INSERT INTO store_packages (name,publisher_account_id) VALUES ($1,$2) ON CONFLICT (name) DO NOTHING")
        .bind(&name).bind(publisher).execute(&mut *tx).await.map_err(|_| database_error())?;
    let owner: uuid::Uuid = sqlx::query_scalar(
        "SELECT publisher_account_id FROM store_packages WHERE name=$1 FOR UPDATE",
    )
    .bind(&name)
    .fetch_one(&mut *tx)
    .await
    .map_err(|_| database_error())?;
    if owner != publisher {
        return Err(error(
            StatusCode::FORBIDDEN,
            "package name belongs to another publisher",
        ));
    }
    let versions: Vec<String> =
        sqlx::query_scalar("SELECT version FROM store_versions WHERE name=$1")
            .bind(&name)
            .fetch_all(&mut *tx)
            .await
            .map_err(|_| database_error())?;
    for previous in versions {
        let previous: Version = previous.parse().map_err(|_| database_error())?;
        if !version.cmp_precedence(&previous).is_gt() {
            return Err(error(
                StatusCode::CONFLICT,
                "version must be newer than all published versions",
            ));
        }
    }
    let value = serde_json::to_value(&manifest).map_err(|_| database_error())?;
    sqlx::query("INSERT INTO store_versions (name,version,manifest,archive) VALUES ($1,$2,$3,$4)")
        .bind(&name)
        .bind(version.to_string())
        .bind(value)
        .bind(body.as_ref())
        .execute(&mut *tx)
        .await
        .map_err(|_| database_error())?;
    sqlx::query("UPDATE store_packages SET latest_version=$2 WHERE name=$1")
        .bind(&name)
        .bind(version.to_string())
        .execute(&mut *tx)
        .await
        .map_err(|_| database_error())?;
    tx.commit().await.map_err(|_| database_error())?;
    Ok((StatusCode::CREATED, Json(manifest)))
}

fn validate_archive(bytes: &[u8], name: &str, version: &str) -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    xcast_core::extract_store_package(bytes, dir.path(), name)?;
    let path: PathBuf = dir.path().join("package.json");
    let package: serde_json::Value = serde_json::from_slice(&std::fs::read(path)?)?;
    anyhow::ensure!(
        package["version"].as_str() == Some(version),
        "archive version mismatch"
    );
    Ok(())
}
