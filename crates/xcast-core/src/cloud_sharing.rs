use crate::{
    cloud_sync::endpoint, decode_content_document, encode_content_document, validate_shared_entry,
    ContentDocument, RevocationResult, Store,
};
use anyhow::{bail, Context, Result};
use reqwest::{blocking::Client, Method, StatusCode, Url};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::time::Duration;
use uuid::Uuid;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct TeamSummary {
    pub id: String,
    pub name: String,
    pub role: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct TeamInvitation {
    pub id: String,
    pub team_id: String,
    pub email: String,
    pub role: String,
    pub expires_at: String,
    pub created_at: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct SharedAssetItem {
    pub id: String,
    pub team_id: String,
    pub kind: String,
    pub title: String,
    pub payload: Value,
    pub created_at: String,
}

fn v2_error(error: anyhow::Error) -> anyhow::Error {
    if error
        .downcast_ref::<reqwest::Error>()
        .and_then(reqwest::Error::status)
        == Some(StatusCode::NOT_FOUND)
    {
        error.context("Team sharing v2 unavailable or item not found; upgrade the server if needed")
    } else {
        error
    }
}

fn client() -> Result<Client> {
    Ok(Client::builder()
        .timeout(Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::none())
        .build()?)
}

fn request(
    base: &Url,
    token: &str,
    method: Method,
    path: &[&str],
    body: Option<Value>,
) -> Result<Value> {
    let mut req = client()?
        .request(method, endpoint(base, path)?)
        .bearer_auth(token);
    if let Some(body) = body {
        req = req.json(&body);
    }
    let resp = req
        .send()?
        .error_for_status()
        .map_err(|err| v2_error(err.into()))?;
    if resp.status() == StatusCode::NO_CONTENT {
        return Ok(Value::Null);
    }
    Ok(resp.json()?)
}

fn parse_uuid_str(raw: &str, label: &str) -> Result<String> {
    Ok(Uuid::parse_str(raw.trim())
        .with_context(|| format!("invalid {label} UUID"))?
        .to_string())
}

fn validate_row(row: &Value) -> Result<ContentDocument> {
    let id = parse_uuid_str(
        row["id"].as_str().context("shared item ID missing")?,
        "shared item ID",
    )?;
    parse_uuid_str(
        row["publisher_id"]
            .as_str()
            .context("publisher ID missing")?,
        "publisher ID",
    )?;
    let document = decode_content_document(
        row.get("document")
            .context("shared document missing")?
            .clone(),
    )?;
    validate_shared_entry(&document.entry)?;
    anyhow::ensure!(
        parse_uuid_str(&document.entry.id, "shared document ID")? == id,
        "shared item identity mismatch"
    );
    Ok(document)
}

fn catalog_ids(value: Value, validate_docs: bool) -> Result<Vec<String>> {
    let rows = value.as_array().context("invalid shared catalog")?;
    let mut ids = Vec::with_capacity(rows.len());
    for row in rows {
        if validate_docs {
            validate_row(row)?;
        }
        let id = parse_uuid_str(
            row["id"].as_str().context("shared item ID missing")?,
            "shared item ID",
        )?;
        anyhow::ensure!(!ids.contains(&id), "duplicate shared item ID");
        ids.push(id);
    }
    Ok(ids)
}

fn account_source(base: &Url, token: &str) -> Result<String> {
    let account = request(base, token, Method::GET, &["v1", "account"], None)?;
    let account_id = Uuid::parse_str(account["id"].as_str().context("account ID missing")?)?;
    Ok(serde_json::to_string(&(
        base.as_str().trim_end_matches('/'),
        account_id,
    ))?)
}

pub fn publish(base: &Url, token: &str, team: &str, document: &ContentDocument) -> Result<Value> {
    let team_id = parse_uuid_str(team, "team ID")?;
    validate_shared_entry(&document.entry)?;
    let body = encode_content_document(document)?;
    let resp = request(
        base,
        token,
        Method::POST,
        &["v2", "teams", &team_id, "shared"],
        Some(body),
    )?;
    let returned = validate_row(&resp)?;
    let mut expected = document.clone();
    expected.entry.id = returned.entry.id.clone();
    anyhow::ensure!(
        returned == expected,
        "server returned a different shared document"
    );
    Ok(resp)
}

pub fn list(base: &Url, token: &str, team: &str) -> Result<Value> {
    let team_id = parse_uuid_str(team, "team ID")?;
    let val = request(
        base,
        token,
        Method::GET,
        &["v2", "teams", &team_id, "shared"],
        None,
    )?;
    catalog_ids(val.clone(), true)?;
    Ok(val)
}

pub fn remove(base: &Url, token: &str, team: &str, id: &str) -> Result<Value> {
    let team_id = parse_uuid_str(team, "team ID")?;
    let share_id = parse_uuid_str(id, "shared item ID")?;
    request(
        base,
        token,
        Method::DELETE,
        &["v2", "teams", &team_id, "shared", &share_id],
        None,
    )
}

pub fn list_teams(base: &Url, token: &str) -> Result<Vec<TeamSummary>> {
    let val = request(base, token, Method::GET, &["v1", "teams"], None)?;
    Ok(serde_json::from_value(val)?)
}

pub fn list_invitations(base: &Url, token: &str, team: &str) -> Result<Vec<TeamInvitation>> {
    let team_id = parse_uuid_str(team, "team ID")?;
    let val = request(
        base,
        token,
        Method::GET,
        &["v1", "teams", &team_id, "invitations"],
        None,
    )?;
    Ok(serde_json::from_value(val)?)
}

pub fn create_invitation(
    base: &Url,
    token: &str,
    team: &str,
    email: &str,
    role: &str,
) -> Result<Value> {
    let team_id = parse_uuid_str(team, "team ID")?;
    let clean_email = email.trim();
    anyhow::ensure!(!clean_email.is_empty(), "invitation email required");
    let clean_role = match role.trim() {
        "" => "member",
        other => other,
    };
    anyhow::ensure!(
        matches!(clean_role, "admin" | "member"),
        "invitation role must be member or admin"
    );
    request(
        base,
        token,
        Method::POST,
        &["v1", "teams", &team_id, "invitations"],
        Some(json!({ "email": clean_email, "role": clean_role })),
    )
}

pub fn revoke_invitation(base: &Url, token: &str, team: &str, invitation_id: &str) -> Result<()> {
    let team_id = parse_uuid_str(team, "team ID")?;
    let inv_id = parse_uuid_str(invitation_id, "invitation ID")?;
    request(
        base,
        token,
        Method::DELETE,
        &["v1", "teams", &team_id, "invitations", &inv_id],
        None,
    )?;
    Ok(())
}

pub fn accept_invitation(base: &Url, token: &str, invite_token: &str) -> Result<Value> {
    let clean = invite_token.trim();
    anyhow::ensure!(
        clean.len() == 64 && clean.bytes().all(|b| b.is_ascii_hexdigit()),
        "invitation token must be 64 hex characters"
    );
    request(
        base,
        token,
        Method::POST,
        &["v1", "invitations", "accept"],
        Some(json!({ "token": clean })),
    )
}

pub fn list_shared_assets(base: &Url, token: &str, team: &str) -> Result<Vec<SharedAssetItem>> {
    let team_id = parse_uuid_str(team, "team ID")?;
    let val = request(
        base,
        token,
        Method::GET,
        &["v1", "teams", &team_id, "assets"],
        None,
    )?;
    Ok(serde_json::from_value(val)?)
}

pub fn publish_shared_asset(
    base: &Url,
    token: &str,
    team: &str,
    kind: &str,
    payload: Value,
) -> Result<SharedAssetItem> {
    let team_id = parse_uuid_str(team, "team ID")?;
    anyhow::ensure!(
        matches!(
            kind.trim(),
            "ai_command" | "ai_agent" | "dictation_style" | "private_extension"
        ),
        "invalid shared asset kind"
    );
    let val = request(
        base,
        token,
        Method::POST,
        &["v1", "teams", &team_id, "assets"],
        Some(json!({ "kind": kind.trim(), "payload": payload })),
    )?;
    Ok(serde_json::from_value(val)?)
}

pub fn remove_shared_asset(base: &Url, token: &str, team: &str, asset_id: &str) -> Result<()> {
    let team_id = parse_uuid_str(team, "team ID")?;
    let aid = parse_uuid_str(asset_id, "shared asset ID")?;
    request(
        base,
        token,
        Method::DELETE,
        &["v1", "teams", &team_id, "assets", &aid],
        None,
    )?;
    Ok(())
}

pub fn fetch_tracked(
    base: &Url,
    token: &str,
    team: &str,
    id: &str,
) -> Result<(ContentDocument, String)> {
    let team_id = parse_uuid_str(team, "team ID")?;
    let share_id = parse_uuid_str(id, "shared item ID")?;
    let src = account_source(base, token)?;
    let value = request(
        base,
        token,
        Method::GET,
        &["v2", "teams", &team_id, "shared", &share_id],
        None,
    )?;
    let document = decode_content_document(value)?;
    validate_shared_entry(&document.entry)?;
    anyhow::ensure!(
        parse_uuid_str(&document.entry.id, "shared entry ID")? == share_id,
        "shared item identity mismatch"
    );
    Ok((document, src))
}

pub fn sync_tracked_imports(store: &Store, base: &Url, token: &str) -> Result<RevocationResult> {
    let sources = store.shared_import_sources()?;
    if sources.is_empty() {
        return Ok(RevocationResult::default());
    }
    let src = account_source(base, token)?;
    let memberships = catalog_ids(
        request(base, token, Method::GET, &["v1", "teams"], None)?,
        false,
    )?;
    let mut result = RevocationResult::default();
    for (_, team) in sources.into_iter().filter(|(saved, _)| saved == &src) {
        let team_id = parse_uuid_str(&team, "team ID")?;
        let active = if memberships.contains(&team_id) {
            catalog_ids(
                request(
                    base,
                    token,
                    Method::GET,
                    &["v2", "teams", &team_id, "shared"],
                    None,
                )?,
                true,
            )?
        } else {
            Vec::new()
        };
        let change = store.reconcile_shared_imports(&src, &team, &active)?;
        result.removed += change.removed;
        result.preserved += change.preserved;
    }
    Ok(result)
}

pub fn run_cli(store: &Store, base: &Url, token: &str, args: &[String]) -> Result<()> {
    let value = match args.first().map(String::as_str) {
        Some("publish") if args.len() == 3 => publish(
            base,
            token,
            &args[1],
            &store
                .content_document(&args[2])?
                .context("local item not found")?,
        )?,
        Some("list") if args.len() == 2 => list(base, token, &args[1])?,
        Some("import") if args.len() == 3 => {
            let (document, src) = fetch_tracked(base, token, &args[1], &args[2])?;
            let imported = store.import_shared_content_document(&src, &args[1], document)?;
            if !imported.metadata.snippet_keyword.is_empty()
                && !store.snippet_keyword_is_active(&imported.entry.id)?
            {
                eprintln!(
                    "Warning: imported snippet keyword is inactive because it is already in use."
                );
            }
            encode_content_document(&imported)?
        }
        Some("sync") if args.len() == 1 => {
            serde_json::to_value(sync_tracked_imports(store, base, token)?)?
        }
        Some("remove") if args.len() == 3 => remove(base, token, &args[1], &args[2])?,
        _ => bail!(
            "usage: sharing publish TEAM_ID LOCAL_ID | list TEAM_ID | import TEAM_ID SHARE_ID | remove TEAM_ID SHARE_ID | sync"
        ),
    };
    println!("{}", serde_json::to_string_pretty(&value)?);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ContentMetadata, Entry, EntryKind};
    use serde_json::json;
    use std::{
        io::{Read, Write},
        net::TcpListener,
    };

    fn sample_doc(id: &str) -> ContentDocument {
        ContentDocument {
            entry: Entry {
                id: id.into(),
                kind: EntryKind::Snippet,
                title: "Shared Template".into(),
                subtitle: String::new(),
                target: "Hello {clipboard}".into(),
            },
            metadata: ContentMetadata {
                tags: vec!["ops".into()],
                snippet_keyword: ";ops".into(),
                ..Default::default()
            },
        }
    }

    fn spawn_server(
        routes: Vec<(&'static str, &'static str, Value)>,
    ) -> (Url, std::thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
        let handle = std::thread::spawn(move || {
            for (expected_status, expected_prefix, body) in routes {
                let (mut stream, _) = listener.accept().unwrap();
                let mut bytes = Vec::new();
                let (end, len) = loop {
                    let mut buf = [0u8; 4096];
                    let n = stream.read(&mut buf).unwrap();
                    assert!(n > 0);
                    bytes.extend_from_slice(&buf[..n]);
                    if let Some(pos) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
                        let e = pos + 4;
                        let hdrs = String::from_utf8_lossy(&bytes[..e]);
                        let cl = hdrs
                            .lines()
                            .find_map(|l| {
                                l.to_ascii_lowercase()
                                    .strip_prefix("content-length:")
                                    .map(|v| v.trim().parse::<usize>().unwrap())
                            })
                            .unwrap_or(0);
                        break (e, cl);
                    }
                };
                while bytes.len() < end + len {
                    let mut buf = [0u8; 4096];
                    let n = stream.read(&mut buf).unwrap();
                    assert!(n > 0);
                    bytes.extend_from_slice(&buf[..n]);
                }
                let req_line = String::from_utf8_lossy(&bytes[..end]);
                assert!(
                    req_line.starts_with(expected_prefix),
                    "expected prefix {expected_prefix}, got {req_line}"
                );
                let raw = if expected_status.starts_with("204") {
                    String::new()
                } else {
                    body.to_string()
                };
                write!(
                    stream,
                    "HTTP/1.1 {expected_status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{raw}",
                    raw.len()
                )
                .unwrap();
            }
        });
        (base, handle)
    }

    #[test]
    fn cloud_sharing_v2_publish_import_and_revoke_work() {
        let acct_id = "11111111-1111-1111-1111-111111111111";
        let team_id = "22222222-2222-2222-2222-222222222222";
        let share_id = "33333333-3333-3333-3333-333333333333";
        let doc = sample_doc(share_id);
        let wire = encode_content_document(&doc).unwrap();
        let row = json!({"id": share_id, "publisher_id": acct_id, "document": wire});

        let (base, thread) = spawn_server(vec![
            ("201 Created", "POST /v2/teams/", row.clone()),
            ("200 OK", "GET /v2/teams/", json!([row.clone()])),
            ("200 OK", "GET /v1/account ", json!({"id": acct_id})),
            ("200 OK", "GET /v2/teams/", wire.clone()),
            ("200 OK", "GET /v1/account ", json!({"id": acct_id})),
            ("200 OK", "GET /v1/teams ", json!([{"id": team_id}])),
            ("200 OK", "GET /v2/teams/", json!([])),
        ]);

        let published = publish(&base, "tok", team_id, &doc).unwrap();
        assert_eq!(published["id"], share_id);
        assert_eq!(list(&base, "tok", team_id).unwrap().as_array().unwrap().len(), 1);

        let store = Store::open(std::path::Path::new(":memory:")).unwrap();
        let (fetched, source) = fetch_tracked(&base, "tok", team_id, share_id).unwrap();
        let imported = store
            .import_shared_content_document(&source, team_id, fetched)
            .unwrap();
        assert!(store.content_document(&imported.entry.id).unwrap().is_some());

        let revoked = sync_tracked_imports(&store, &base, "tok").unwrap();
        assert_eq!(revoked.removed, 1);
        assert!(store.content_document(&imported.entry.id).unwrap().is_none());
        thread.join().unwrap();

        let mut bad = row;
        bad["document"]["extra"] = json!(true);
        assert!(catalog_ids(json!([bad]), true).is_err());
    }

    #[test]
    fn cloud_teams_invitations_and_shared_assets_work() {
        let team_id = "22222222-2222-2222-2222-222222222222";
        let inv_id = "44444444-4444-4444-4444-444444444444";
        let asset_id = "55555555-5555-5555-5555-555555555555";
        let inv_tok = "a".repeat(64);
        let asset_row = json!({
            "id": asset_id,
            "team_id": team_id,
            "kind": "ai_command",
            "title": "Team Review",
            "payload": {"title": "Team Review", "prompt": "Review diff"},
            "created_at": "2026-12-03T18:00:00Z"
        });
        let (base, thread) = spawn_server(vec![
            ("200 OK", "GET /v1/teams ", json!([{"id": team_id, "name": "Acme", "role": "owner"}])),
            ("201 Created", "POST /v1/teams/", json!({"id": inv_id, "team_id": team_id, "email": "new@acme.test", "role": "member", "token": inv_tok})),
            ("200 OK", "GET /v1/teams/", json!([{"id": inv_id, "team_id": team_id, "email": "new@acme.test", "role": "member", "expires_at": "2026-12-10T18:00:00Z", "created_at": "2026-12-03T18:00:00Z"}])),
            ("200 OK", "POST /v1/invitations/accept ", json!({"team_id": team_id, "role": "member"})),
            ("204 No Content", "DELETE /v1/teams/", Value::Null),
            ("201 Created", "POST /v1/teams/", asset_row.clone()),
            ("200 OK", "GET /v1/teams/", json!([asset_row])),
            ("204 No Content", "DELETE /v1/teams/", Value::Null),
        ]);

        let teams = list_teams(&base, "tok").unwrap();
        assert_eq!(teams.len(), 1);
        assert_eq!(teams[0].name, "Acme");

        let created_inv = create_invitation(&base, "tok", team_id, "new@acme.test", "member").unwrap();
        assert_eq!(created_inv["token"], inv_tok);
        let invites = list_invitations(&base, "tok", team_id).unwrap();
        assert_eq!(invites.len(), 1);
        accept_invitation(&base, "tok", &inv_tok).unwrap();
        revoke_invitation(&base, "tok", team_id, inv_id).unwrap();

        let published_asset = publish_shared_asset(
            &base,
            "tok",
            team_id,
            "ai_command",
            json!({"title": "Team Review", "prompt": "Review diff"}),
        )
        .unwrap();
        assert_eq!(published_asset.id, asset_id);
        let assets = list_shared_assets(&base, "tok", team_id).unwrap();
        assert_eq!(assets.len(), 1);
        remove_shared_asset(&base, "tok", team_id, asset_id).unwrap();
        thread.join().unwrap();
    }
}
