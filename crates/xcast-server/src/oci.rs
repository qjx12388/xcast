//! Policy gateway; the backing Distribution registry must not publish a host port.
use crate::{account_id, error, ApiError, AppState};
use axum::{
    body::Body,
    extract::{Request, State},
    http::{header, HeaderMap, Method, StatusCode},
    response::{IntoResponse, Response},
};
use base64::{engine::general_purpose::STANDARD, Engine};
use futures_util::StreamExt;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use uuid::Uuid;

const MAX_MANIFEST: usize = 4 * 1024 * 1024;
const ACCEPT: &str = "application/vnd.oci.image.index.v1+json, application/vnd.oci.image.manifest.v1+json, application/vnd.docker.distribution.manifest.list.v2+json, application/vnd.docker.distribution.manifest.v2+json";
static UPLOADS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(8);
const ANONYMOUS: &str = "xcast-anonymous";
fn unavailable() -> ApiError {
    error(StatusCode::SERVICE_UNAVAILABLE, "OCI gateway unavailable")
}
fn denied() -> ApiError {
    error(
        StatusCode::FORBIDDEN,
        "OCI content is not approved or is suspended",
    )
}
fn bad() -> ApiError {
    error(StatusCode::BAD_REQUEST, "invalid OCI request")
}
fn digest(value: &str) -> bool {
    value.strip_prefix("sha256:").is_some_and(|s| {
        s.len() == 64
            && s.bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    })
}
fn namespace(repo: &str) -> Option<(Uuid, &str)> {
    let parts: Vec<_> = repo.split('/').collect();
    if parts.len() != 3 || parts[0] != "publishers" {
        return None;
    }
    let id = Uuid::parse_str(parts[1]).ok()?;
    let slug = parts[2];
    if slug.is_empty()
        || slug.len() > 128
        || !slug
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    {
        return None;
    }
    Some((id, slug))
}

pub fn validate_image(image: &str, publisher: Uuid, name: &str) -> Result<(), ApiError> {
    if std::env::var_os("XCAST_OCI_UPSTREAM").is_none() {
        return Ok(());
    }
    let host = std::env::var("XCAST_OCI_PUBLIC_REGISTRY").map_err(|_| unavailable())?;
    let (repo, _) = image.split_once('@').ok_or_else(bad)?;
    if repo != format!("{host}/publishers/{publisher}/{name}") {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "image must use this gateway and publishers/<account UUID>/<package name>",
        ));
    }
    Ok(())
}

async fn identity(headers: &HeaderMap, state: &AppState) -> Result<Option<Uuid>, ApiError> {
    let Some(auth) = headers.get(header::AUTHORIZATION) else {
        return Ok(None);
    };
    let auth = auth.to_str().map_err(|_| bad())?;
    if auth == format!("Bearer {ANONYMOUS}") {
        return Ok(None);
    }
    let mut headers = HeaderMap::new();
    if let Some(encoded) = auth.strip_prefix("Basic ") {
        let bytes = STANDARD.decode(encoded).map_err(|_| bad())?;
        let credentials = std::str::from_utf8(&bytes).map_err(|_| bad())?;
        let (user, token) = credentials.split_once(':').ok_or_else(bad)?;
        if user != "xcast" || token.is_empty() {
            return Err(error(
                StatusCode::UNAUTHORIZED,
                "use xcast and an API session token",
            ));
        }
        headers.insert(
            header::AUTHORIZATION,
            format!("Bearer {token}").parse().map_err(|_| bad())?,
        );
    } else {
        headers.insert(header::AUTHORIZATION, auth.parse().map_err(|_| bad())?);
    }
    account_id(&headers, &state.db).await.map(Some)
}

async fn manifest(
    client: &reqwest::Client,
    upstream: &str,
    repo: &str,
    reference: &str,
) -> Result<Value, ApiError> {
    let mut response = client
        .get(format!("{upstream}/v2/{repo}/manifests/{reference}"))
        .header(header::ACCEPT, ACCEPT)
        .send()
        .await
        .map_err(|_| unavailable())?;
    if !response.status().is_success() {
        return Err(denied());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| unavailable())? {
        if bytes.len() + chunk.len() > MAX_MANIFEST {
            return Err(denied());
        }
        bytes.extend_from_slice(&chunk);
    }
    if format!("sha256:{:x}", Sha256::digest(&bytes)) != reference {
        return Err(denied());
    }
    serde_json::from_slice(&bytes).map_err(|_| denied())
}

// Traverse only descriptors reachable from an approved immutable manifest. Never authorize a
// repository wholesale: that would expose pending layers beside approved releases.
async fn reachable(
    client: &reqwest::Client,
    upstream: &str,
    repo: &str,
    roots: Vec<String>,
    target: &str,
    blob: bool,
) -> Result<bool, ApiError> {
    for root in roots {
        if reachable_root(client, upstream, repo, root, target, blob)
            .await
            .unwrap_or(false)
        {
            return Ok(true);
        }
    }
    Ok(false)
}
async fn reachable_root(
    client: &reqwest::Client,
    upstream: &str,
    repo: &str,
    root: String,
    target: &str,
    blob: bool,
) -> Result<bool, ApiError> {
    let mut todo = vec![root];
    let mut visited = HashSet::new();
    let mut manifests = HashSet::new();
    let mut blobs = HashSet::new();
    while let Some(reference) = todo.pop() {
        if !digest(&reference) || !visited.insert(reference.clone()) {
            continue;
        }
        if visited.len() > 128 {
            return Err(denied());
        }
        let value = manifest(client, upstream, repo, &reference).await?;
        if value["schemaVersion"] != 2 {
            return Err(denied());
        }
        manifests.insert(reference);
        if let Some(children) = value["manifests"].as_array() {
            if children.len() > 128 {
                return Err(denied());
            }
            for child in children {
                if child.get("urls").is_some() {
                    return Err(denied());
                }
                let d = child["digest"]
                    .as_str()
                    .filter(|s| digest(s))
                    .ok_or_else(denied)?;
                todo.push(d.to_owned());
            }
        } else {
            let config = value["config"]["digest"]
                .as_str()
                .filter(|s| digest(s))
                .ok_or_else(denied)?;
            if value["config"].get("urls").is_some() {
                return Err(denied());
            }
            blobs.insert(config.to_owned());
            let layers = value["layers"].as_array().ok_or_else(denied)?;
            if layers.len() > 1024 {
                return Err(denied());
            }
            for layer in layers {
                if layer.get("urls").is_some() {
                    return Err(denied());
                }
                blobs.insert(
                    layer["digest"]
                        .as_str()
                        .filter(|s| digest(s))
                        .ok_or_else(denied)?
                        .to_owned(),
                );
            }
        }
    }
    Ok(if blob {
        blobs.contains(target)
    } else {
        manifests.contains(target)
    })
}

fn challenge() -> Result<header::HeaderValue, ApiError> {
    let host = std::env::var("XCAST_OCI_PUBLIC_REGISTRY").map_err(|_| unavailable())?;
    let mut realm = reqwest::Url::parse(&format!("https://{host}")).map_err(|_| unavailable())?;
    if realm.host_str().is_none()
        || !realm.username().is_empty()
        || realm.password().is_some()
        || realm.path() != "/"
        || realm.query().is_some()
        || realm.fragment().is_some()
    {
        return Err(unavailable());
    }
    if matches!(realm.host_str(), Some("localhost" | "127.0.0.1" | "[::1]")) {
        realm.set_scheme("http").map_err(|_| unavailable())?;
    }
    realm.set_path("/v2/token");
    format!("Bearer realm=\"{realm}\",service=\"xcast-oci\"")
        .parse()
        .map_err(|_| unavailable())
}

pub async fn gateway(State(state): State<AppState>, request: Request) -> Response {
    match forward(state, request).await {
        Ok(mut response) => {
            response
                .headers_mut()
                .insert(header::CACHE_CONTROL, "no-store".parse().unwrap());
            response
        }
        Err((status, body)) => {
            let mut response = (status, body).into_response();
            response
                .headers_mut()
                .insert(header::CACHE_CONTROL, "no-store".parse().unwrap());
            if status == StatusCode::UNAUTHORIZED {
                match challenge() {
                    Ok(value) => {
                        response
                            .headers_mut()
                            .insert(header::WWW_AUTHENTICATE, value);
                    }
                    Err(error) => return error.into_response(),
                }
            }
            response
        }
    }
}
async fn forward(state: AppState, request: Request) -> Result<Response, ApiError> {
    let upstream = std::env::var("XCAST_OCI_UPSTREAM").map_err(|_| unavailable())?;
    let upstream = upstream.trim_end_matches('/');
    let parsed = reqwest::Url::parse(upstream).map_err(|_| unavailable())?;
    if !matches!(parsed.scheme(), "http" | "https")
        || parsed.path() != "/"
        || parsed.query().is_some()
        || parsed.fragment().is_some()
        || !parsed.username().is_empty()
        || parsed.password().is_some()
    {
        return Err(unavailable());
    }
    let actor = identity(request.headers(), &state).await?;
    let path = request.uri().path();
    // Reject ambiguous path encodings before policy matching or upstream URL parsing.
    if path.contains('%') || path.contains("..") || path.contains("//") {
        return Err(bad());
    }
    let method = request.method().clone();
    let read = method == Method::GET || method == Method::HEAD;
    if path == "/v2/token" {
        if method != Method::GET {
            return Err(denied());
        }
        // Reuse the validated, revocable session token; anonymous tokens grant no identity.
        let token = if actor.is_some() {
            let auth = request.headers()[header::AUTHORIZATION]
                .to_str()
                .map_err(|_| bad())?;
            if let Some(encoded) = auth.strip_prefix("Basic ") {
                let bytes = STANDARD.decode(encoded).map_err(|_| bad())?;
                std::str::from_utf8(&bytes)
                    .map_err(|_| bad())?
                    .split_once(':')
                    .ok_or_else(bad)?
                    .1
                    .to_owned()
            } else {
                auth.strip_prefix("Bearer ").ok_or_else(bad)?.to_owned()
            }
        } else {
            ANONYMOUS.to_owned()
        };
        return Ok(axum::Json(serde_json::json!({"token":token,"expires_in":300})).into_response());
    }
    let root = path == "/v2/" || path == "/v2";
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .timeout(std::time::Duration::from_secs(120))
        .build()
        .map_err(|_| unavailable())?;
    if root {
        if !read {
            return Err(denied());
        }
        if actor.is_none() && !request.headers().contains_key(header::AUTHORIZATION) {
            return Err(error(StatusCode::UNAUTHORIZED, "registry token required"));
        }
    } else {
        let tail = path.strip_prefix("/v2/").ok_or_else(bad)?;
        let (repo, operation, reference) =
            if let Some((repo, reference)) = tail.split_once("/manifests/") {
                (repo, "manifests", reference)
            } else if let Some((repo, reference)) = tail.split_once("/blobs/") {
                (repo, "blobs", reference)
            } else {
                return Err(denied());
            };
        let (owner, _) = namespace(repo).ok_or_else(denied)?;
        let ops = if let Some(actor) = actor {
            sqlx::query_scalar::<_, bool>("SELECT store_operator FROM accounts WHERE id=$1")
                .bind(actor)
                .fetch_one(&state.db)
                .await
                .map_err(|_| unavailable())?
        } else {
            false
        };
        let privileged = actor == Some(owner) || (read && ops);
        if !read && actor.is_none() {
            return Err(error(
                StatusCode::UNAUTHORIZED,
                "publisher authentication required",
            ));
        }
        if !read && actor != Some(owner) {
            return Err(denied());
        }
        if let Some(query) = request.uri().query() {
            for (key, _) in reqwest::Url::parse(&format!("http://localhost/?{query}"))
                .map_err(|_| bad())?
                .query_pairs()
            {
                if !matches!(key.as_ref(), "digest" | "_state") {
                    return Err(bad());
                }
            }
        }
        // Delete and cross-repository mounts are never exposed through this gateway.
        if !read && !matches!(method, Method::POST | Method::PATCH | Method::PUT) {
            return Err(denied());
        }
        if !privileged {
            if !read || !digest(reference) {
                return Err(if actor.is_none() {
                    error(
                        StatusCode::UNAUTHORIZED,
                        "publisher authentication required",
                    )
                } else {
                    denied()
                });
            }
            let prefix = format!(
                "{}/{}@",
                std::env::var("XCAST_OCI_PUBLIC_REGISTRY").map_err(|_| unavailable())?,
                repo
            );
            let images:Vec<String>=sqlx::query_scalar("SELECT manifest->>'image' FROM store_releases r WHERE r.kind='containers' AND r.publisher_account_id=$1 AND r.status='approved' AND starts_with(r.manifest->>'image',$2) AND NOT EXISTS (SELECT 1 FROM store_restrictions s WHERE s.disabled AND s.kind=r.kind AND s.name=r.name AND s.version IN ('',r.version))")
                .bind(owner).bind(&prefix).fetch_all(&state.db).await.map_err(|_| unavailable())?;
            let roots = images
                .into_iter()
                .filter_map(|image| image.strip_prefix(&prefix).map(str::to_owned))
                .collect();
            if !tokio::time::timeout(
                std::time::Duration::from_secs(10),
                reachable(
                    &client,
                    upstream,
                    repo,
                    roots,
                    reference,
                    operation == "blobs",
                ),
            )
            .await
            .map_err(|_| unavailable())??
            {
                return Err(if actor.is_none() {
                    error(
                        StatusCode::UNAUTHORIZED,
                        "OCI content requires approval or publisher authentication",
                    )
                } else {
                    denied()
                });
            }
        }
    }
    let _permit = if !read {
        Some(
            tokio::time::timeout(std::time::Duration::from_secs(30), UPLOADS.acquire())
                .await
                .map_err(|_| error(StatusCode::TOO_MANY_REQUESTS, "OCI upload limit"))?
                .map_err(|_| unavailable())?,
        )
    } else {
        None
    };
    let target = format!(
        "{upstream}{}",
        request
            .uri()
            .path_and_query()
            .map(|v| v.as_str())
            .unwrap_or("/v2/")
    );
    let mut outgoing = client.request(method, &target);
    for name in [
        header::CONTENT_TYPE,
        header::CONTENT_LENGTH,
        header::CONTENT_RANGE,
        header::RANGE,
        header::ACCEPT,
    ] {
        if let Some(value) = request.headers().get(&name) {
            outgoing = outgoing.header(name, value);
        }
    }
    let is_read = read;
    let mut total = 0usize;
    let stream = request.into_body().into_data_stream().map(move |part| {
        let part = part.map_err(std::io::Error::other)?;
        total = total.saturating_add(part.len());
        if total > 512 * 1024 * 1024 {
            return Err(std::io::Error::other("OCI upload exceeds 512 MiB"));
        }
        Ok(part)
    });
    let outgoing = if is_read {
        outgoing
    } else {
        outgoing.body(reqwest::Body::wrap_stream(stream))
    };
    let upstream_response = outgoing.send().await.map_err(|_| unavailable())?;
    let status = upstream_response.status();
    // Distribution upload redirects must return through this policy gateway.
    let mut headers = HeaderMap::new();
    for name in [
        "content-type",
        "content-length",
        "content-range",
        "range",
        "etag",
        "docker-content-digest",
        "docker-upload-uuid",
        "docker-distribution-api-version",
    ] {
        if let Some(value) = upstream_response.headers().get(name) {
            headers.insert(name, value.clone());
        }
    }
    if let Some(location) = upstream_response.headers().get(header::LOCATION) {
        let location = parsed
            .join(location.to_str().map_err(|_| unavailable())?)
            .map_err(|_| unavailable())?;
        if location.origin() != parsed.origin() || !location.path().starts_with("/v2/") {
            return Err(unavailable());
        }
        let path = format!(
            "{}{}",
            location.path(),
            location
                .query()
                .map(|s| format!("?{s}"))
                .unwrap_or_default()
        );
        headers.insert(header::LOCATION, path.parse().map_err(|_| unavailable())?);
    }
    Ok((
        status,
        headers,
        Body::from_stream(upstream_response.bytes_stream()),
    )
        .into_response())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn strict_namespace_and_digest() {
        assert!(namespace("publishers/d26da655-e370-4a6b-bae1-f31b90a7b6cc/demo").is_some());
        for repo in [
            "other/demo",
            "publishers/invalid/demo",
            "publishers/d26da655-e370-4a6b-bae1-f31b90a7b6cc/demo/more",
        ] {
            assert!(namespace(repo).is_none());
        }
        assert!(digest(&format!("sha256:{}", "ab".repeat(32))));
        assert!(!digest("latest"));
        assert!(!digest(&format!("sha256:{}", "AB".repeat(32))));
    }
}
