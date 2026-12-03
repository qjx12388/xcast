use anyhow::{Context, Result};
use serde_json::Value;
use xcast_core::{validate_shared_entry, ContentDocument, RevocationResult, Store};

fn v2_error(error: anyhow::Error) -> anyhow::Error {
    if error.downcast_ref::<reqwest::Error>().and_then(reqwest::Error::status) == Some(reqwest::StatusCode::NOT_FOUND) {
        error.context("Team sharing v2 unavailable or item not found; upgrade the server if needed")
    } else { error }
}

pub fn publish(team: &str, document: &ContentDocument) -> Result<Value> {
    let base = crate::saas::base_url()?;
    publish_with(&base, &crate::saas::token(&base)?, team, document)
}

fn request(base: &reqwest::Url, token: &str, method: reqwest::Method, path: &[&str], body: Option<Value>) -> Result<Value> {
    let client = reqwest::blocking::Client::builder().timeout(std::time::Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::none()).build()?;
    let mut request = client.request(method, crate::saas::endpoint(base, path)?).bearer_auth(token);
    if let Some(body) = body { request = request.json(&body); }
    let response = request.send()?.error_for_status().map_err(|error| v2_error(error.into()))?;
    if response.status() == reqwest::StatusCode::NO_CONTENT { return Ok(Value::Null); }
    Ok(response.json()?)
}

fn publish_with(base: &reqwest::Url, token: &str, team: &str, document: &ContentDocument) -> Result<Value> {
    validate_shared_entry(&document.entry)?;
    let body = xcast_core::encode_content_document(document)?;
    let response = request(base, token, reqwest::Method::POST, &["v2", "teams", team, "shared"], Some(body))?;
    let returned = validate_row(&response)?;
    let mut expected = document.clone();
    expected.entry.id = returned.entry.id.clone();
    anyhow::ensure!(returned == expected, "server returned a different shared document");
    Ok(response)
}

pub fn remove(team: &str, id: &str) -> Result<Value> {
    let base = crate::saas::base_url()?;
    request(&base, &crate::saas::token(&base)?, reqwest::Method::DELETE, &["v2", "teams", team, "shared", id], None)
}

pub fn list(team: &str) -> Result<Value> {
    let base = crate::saas::base_url()?;
    let value = request(&base, &crate::saas::token(&base)?, reqwest::Method::GET, &["v2", "teams", team, "shared"], None)?;
    catalog_ids(value.clone())?;
    Ok(value)
}

// The existing shared-items view consumes entry rows; decode strictly before adapting.
pub fn view_rows(value: Value) -> Result<Value> {
    catalog_ids(value.clone())?;
    let mut rows = value.as_array().context("invalid shared catalog")?.clone();
    for row in &mut rows {
        let document = validate_row(row)?;
        row["entry"] = serde_json::to_value(document.entry)?;
    }
    Ok(Value::Array(rows))
}

fn source(base: &reqwest::Url, token: &str) -> Result<String> {
    let account = crate::saas::get_json_with(base, token, &["v1", "account"])?;
    let account = uuid::Uuid::parse_str(account["id"].as_str().context("account ID missing")?)?;
    Ok(serde_json::to_string(&(
        base.as_str().trim_end_matches('/'),
        account,
    ))?)
}

pub fn fetch_tracked(team: &str, id: &str) -> Result<(ContentDocument, String)> {
    let base = crate::saas::base_url()?;
    let token = crate::saas::token(&base)?;
    let source = source(&base, &token)?;
    let document = fetch_with(&base, &token, team, id)?;
    Ok((document, source))
}

fn fetch_with(base: &reqwest::Url, token: &str, team: &str, id: &str) -> Result<ContentDocument> {
    let value = request(base, token, reqwest::Method::GET, &["v2", "teams", team, "shared", id], None)?;
    let document = xcast_core::decode_content_document(value)?;
    validate_shared_entry(&document.entry)?;
    anyhow::ensure!(
        uuid::Uuid::parse_str(&document.entry.id)? == uuid::Uuid::parse_str(id)?,
        "shared item identity mismatch"
    );
    Ok(document)
}

pub struct SyncPlan {
    source: String,
    teams: Vec<(String, Vec<String>)>,
}

pub fn prepare_sync(sources: Vec<(String, String)>) -> Result<SyncPlan> {
    // Pin credentials so an account change cannot mix catalogs from different accounts.
    let base = crate::saas::base_url()?;
    let token = crate::saas::token(&base)?;
    let source = source(&base, &token)?;
    let memberships = ids(crate::saas::get_json_with(&base, &token, &["v1", "teams"])?, false)?;
    let mut teams = Vec::new();
    for (_, team) in sources.into_iter().filter(|(saved, _)| saved == &source) {
        let team_id = uuid::Uuid::parse_str(&team)?.to_string();
        let active = if memberships.contains(&team_id) {
            catalog_ids(crate::saas::get_json_with(
                &base,
                &token,
                &["v2", "teams", &team_id, "shared"],
            ).map_err(v2_error)?)?
        } else {
            // Membership absence in a successful team listing is authoritative; HTTP errors are not.
            Vec::new()
        };
        teams.push((team, active));
    }
    Ok(SyncPlan { source, teams })
}

fn validate_row(row: &Value) -> Result<ContentDocument> {
    let id = uuid::Uuid::parse_str(row["id"].as_str().context("shared item ID missing")?)?;
    uuid::Uuid::parse_str(row["publisher_id"].as_str().context("publisher ID missing")?)?;
    let document = xcast_core::decode_content_document(row.get("document").context("shared document missing")?.clone())?;
    validate_shared_entry(&document.entry)?;
    anyhow::ensure!(uuid::Uuid::parse_str(&document.entry.id)? == id, "shared item identity mismatch");
    Ok(document)
}

fn catalog_ids(value: Value) -> Result<Vec<String>> {
    ids(value, true)
}

fn ids(value: Value, documents: bool) -> Result<Vec<String>> {
    let rows = value.as_array().context("invalid shared catalog")?;
    let mut ids = Vec::new();
    for row in rows {
        if documents { validate_row(row)?; }
        let id = uuid::Uuid::parse_str(row["id"].as_str().context("shared item ID missing")?)?.to_string();
        anyhow::ensure!(!ids.contains(&id), "duplicate shared item ID");
        ids.push(id);
    }
    Ok(ids)
}

pub fn apply_sync(store: &Store, plan: SyncPlan) -> Result<RevocationResult> {
    let mut result = RevocationResult::default();
    for (team, active) in plan.teams {
        let change = store.reconcile_shared_imports(&plan.source, &team, &active)?;
        result.removed += change.removed;
        result.preserved += change.preserved;
    }
    Ok(result)
}

pub fn run(store: &Store, args: &[String]) -> Result<()> {
    let value = match args.first().map(String::as_str) {
        Some("publish") if args.len() == 3 => publish(&args[1], &store.content_document(&args[2])?.context("local item not found")?)?,
        Some("list") if args.len() == 2 => list(&args[1])?,
        Some("import") if args.len() == 3 => {
            let (document, source) = fetch_tracked(&args[1], &args[2])?;
            let imported = store.import_shared_content_document(&source, &args[1], document)?;
            if keyword_inactive(store, &imported)? {
                eprintln!("Warning: imported snippet keyword is inactive because it is already in use.");
            }
            xcast_core::encode_content_document(&imported)?
        },
        Some("sync") if args.len() == 1 => serde_json::to_value(apply_sync(store, prepare_sync(store.shared_import_sources()?)?)?)?,
        Some("remove") if args.len() == 3 => remove(&args[1], &args[2])?,
        _ => anyhow::bail!("usage: sharing publish TEAM_ID LOCAL_ID | list TEAM_ID | import TEAM_ID SHARE_ID | remove TEAM_ID SHARE_ID | sync"),
    };
    println!("{}", serde_json::to_string_pretty(&value)?);
    Ok(())
}

pub fn keyword_inactive(store: &Store, document: &xcast_core::ContentDocument) -> Result<bool> {
    Ok(!document.metadata.snippet_keyword.is_empty()
        && !store.snippet_keyword_is_active(&document.entry.id)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use xcast_core::{ContentMetadata, Entry, EntryKind};

    fn document(id: &str) -> ContentDocument {
        ContentDocument { entry: Entry { id: id.into(), kind: EntryKind::Snippet, title: "Shared".into(), subtitle: "".into(), target: "hello".into() },
            metadata: ContentMetadata { tags: vec!["Work".into()], snippet_keyword: ";hello".into(), ..Default::default() } }
    }

    fn server(status: &str, body: Value) -> (reqwest::Url, std::thread::JoinHandle<(String, Value)>) {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = reqwest::Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
        let status = status.to_owned();
        let thread = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
            let mut bytes = Vec::new();
            let (headers_end, length) = loop {
                let mut buf = [0; 4096];
                let n = stream.read(&mut buf).unwrap(); assert!(n > 0); bytes.extend_from_slice(&buf[..n]);
                if let Some(pos) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
                    let end = pos + 4;
                    let headers = String::from_utf8_lossy(&bytes[..end]);
                    let len = headers.lines().find_map(|line| line.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap())).unwrap_or(0);
                    break (end, len);
                }
            };
            while bytes.len() < headers_end + length { let mut buf = [0; 4096]; let n = stream.read(&mut buf).unwrap(); assert!(n > 0); bytes.extend_from_slice(&buf[..n]); }
            let request = String::from_utf8_lossy(&bytes[..headers_end]).into_owned();
            let request_body = if length == 0 { Value::Null } else { serde_json::from_slice(&bytes[headers_end..headers_end + length]).unwrap() };
            let response = body.to_string();
            write!(stream, "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}", response.len()).unwrap();
            (request, request_body)
        });
        (base, thread)
    }

    #[test]
    fn v2_transport_preserves_metadata_and_rejects_unsupported_documents() {
        let id = uuid::Uuid::new_v4().to_string();
        let doc = document(&id);
        let wire = xcast_core::encode_content_document(&doc).unwrap();
        let row = serde_json::json!({"id": id, "publisher_id": uuid::Uuid::new_v4(), "document":wire});
        let (base, received) = server("201 Created", row.clone());
        publish_with(&base, "token", "team", &doc).unwrap();
        let (request, body) = received.join().unwrap();
        assert!(request.starts_with("POST /v2/teams/team/shared "));
        assert_eq!(body, wire);
        let (base, received) = server("200 OK", wire.clone());
        let fetched = fetch_with(&base, "token", "team", &id).unwrap();
        assert_eq!(fetched, doc);
        assert!(received.join().unwrap().0.starts_with(&format!("GET /v2/teams/team/shared/{id} ")));
        let store = Store::open(std::path::Path::new(":memory:")).unwrap();
        let mut imported = store.import_shared_content_document("source", "team", fetched).unwrap();
        assert_eq!(store.content_document(&imported.entry.id).unwrap(), Some(imported.clone()));
        imported.metadata.tags.push("Local".into());
        store.upsert_content_document(&imported).unwrap();
        let result = store.reconcile_shared_imports("source", "team", &[]).unwrap();
        assert_eq!(result.preserved, 1);
        assert_eq!(store.content_document(&imported.entry.id).unwrap(), Some(imported));
        let mut future = wire.clone(); future["version"] = 99.into();
        let (base, received) = server("200 OK", future);
        assert!(fetch_with(&base, "token", "team", &id).is_err()); received.join().unwrap();
        let (base, received) = server("404 Not Found", serde_json::json!({}));
        assert!(fetch_with(&base, "token", "team", &id).unwrap_err().to_string().contains("upgrade the server")); received.join().unwrap();
        let mut unknown = row; unknown["document"]["extra"] = true.into();
        assert!(catalog_ids(serde_json::json!([unknown])).is_err());
    }
    #[test]
    fn importing_copies_never_overwrites_or_executes_local_entries() {
        let store = Store::open(std::path::Path::new(":memory:")).unwrap();
        let original = Entry {
            id: "snippet:mine".into(),
            kind: EntryKind::Snippet,
            title: "Greeting".into(),
            subtitle: "".into(),
            target: "hello".into(),
        };
        store.upsert(&original).unwrap();
        let mut remote = original.clone();
        remote.target = "shared text".into();
        let first = store
            .import_shared("server/account", "team", remote.clone())
            .unwrap();
        let second = store
            .import_shared("server/account", "team", remote)
            .unwrap();
        assert_ne!(first.id, second.id);
        assert_eq!(store.get(&original.id).unwrap(), Some(original));
        assert_eq!(first.target, "shared text");
        assert!(first.id.starts_with("snippet:"));
        let mut unsafe_entry = first;
        unsafe_entry.kind = EntryKind::ScriptCommand;
        assert!(store
            .import_shared("server/account", "team", unsafe_entry)
            .is_err());
        assert_eq!(store.list().unwrap().len(), 3);
    }

    #[test]
    fn malformed_catalogs_cannot_be_interpreted_as_revocation() {
        for value in [
            serde_json::json!({}),
            serde_json::json!([{}]),
            serde_json::json!([{"id":"invalid"}]),
        ] {
            assert!(catalog_ids(value).is_err());
        }
        let id = uuid::Uuid::new_v4().to_string();
        let row = serde_json::json!({"id":id,"publisher_id":uuid::Uuid::new_v4(),"document":{"id":id,"kind":"snippet","title":"Test","subtitle":"","target":"text"}});
        assert!(catalog_ids(serde_json::json!([row,row])).is_err());
        let mut upper = row.clone(); upper["id"] = id.to_uppercase().into();
        assert!(catalog_ids(serde_json::json!([row,upper])).is_err());
        assert_eq!(
            catalog_ids(serde_json::json!([upper])).unwrap(),
            vec![id]
        );
        assert!(catalog_ids(serde_json::json!([])).unwrap().is_empty());
    }
}
