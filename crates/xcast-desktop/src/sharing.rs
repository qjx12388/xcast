use anyhow::{Context, Result};
use serde_json::Value;
use xcast_core::{validate_shared_entry, Entry, RevocationResult, Store};

pub fn publish(team: &str, entry: &Entry) -> Result<Value> {
    validate_shared_entry(entry)?;
    crate::saas::post_json_body(
        &["v1", "teams", team, "shared"],
        serde_json::to_value(entry)?,
    )
}

fn source(base: &reqwest::Url, token: &str) -> Result<String> {
    let account = crate::saas::get_json_with(base, token, &["v1", "account"])?;
    let account = uuid::Uuid::parse_str(account["id"].as_str().context("account ID missing")?)?;
    Ok(serde_json::to_string(&(
        base.as_str().trim_end_matches('/'),
        account,
    ))?)
}

pub fn fetch_tracked(team: &str, id: &str) -> Result<(Entry, String)> {
    let base = crate::saas::base_url()?;
    let token = crate::saas::token(&base)?;
    let source = source(&base, &token)?;
    let entry: Entry = serde_json::from_value(crate::saas::get_json_with(
        &base,
        &token,
        &["v1", "teams", team, "shared", id],
    )?)?;
    validate_shared_entry(&entry)?;
    anyhow::ensure!(
        uuid::Uuid::parse_str(&entry.id)? == uuid::Uuid::parse_str(id)?,
        "shared item identity mismatch"
    );
    Ok((entry, source))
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
    let memberships = catalog_ids(crate::saas::get_json_with(&base, &token, &["v1", "teams"])?)?;
    let mut teams = Vec::new();
    for (_, team) in sources.into_iter().filter(|(saved, _)| saved == &source) {
        let team_id = uuid::Uuid::parse_str(&team)?.to_string();
        let active = if memberships.contains(&team_id) {
            catalog_ids(crate::saas::get_json_with(
                &base,
                &token,
                &["v1", "teams", &team_id, "shared"],
            )?)?
        } else {
            // Membership absence in a successful team listing is authoritative; HTTP errors are not.
            Vec::new()
        };
        teams.push((team, active));
    }
    Ok(SyncPlan { source, teams })
}

fn catalog_ids(value: Value) -> Result<Vec<String>> {
    let rows = value.as_array().context("invalid shared catalog")?;
    let mut ids = Vec::new();
    for row in rows {
        let id = uuid::Uuid::parse_str(row["id"].as_str().context("shared item ID missing")?)?
            .to_string();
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
        Some("publish") if args.len() == 3 => publish(&args[1], &store.get(&args[2])?.context("local item not found")?)?,
        Some("list") if args.len() == 2 => crate::saas::get_json(&["v1", "teams", &args[1], "shared"])?,
        Some("import") if args.len() == 3 => {
            let (entry, source) = fetch_tracked(&args[1], &args[2])?;
            serde_json::to_value(store.import_shared(&source, &args[1], entry)?)?
        },
        Some("sync") if args.len() == 1 => serde_json::to_value(apply_sync(store, prepare_sync(store.shared_import_sources()?)?)?)?,
        Some("remove") if args.len() == 3 => crate::saas::mutate_json(reqwest::Method::DELETE, &["v1", "teams", &args[1], "shared", &args[2]], None)?,
        _ => anyhow::bail!("usage: sharing publish TEAM_ID LOCAL_ID | list TEAM_ID | import TEAM_ID SHARE_ID | remove TEAM_ID SHARE_ID | sync"),
    };
    println!("{}", serde_json::to_string_pretty(&value)?);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use xcast_core::EntryKind;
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
        assert!(catalog_ids(serde_json::json!([{"id":id},{"id":id}])).is_err());
        assert!(catalog_ids(serde_json::json!([{"id":id},{"id":id.to_uppercase()}])).is_err());
        assert_eq!(
            catalog_ids(serde_json::json!([{"id":id.to_uppercase()}])).unwrap(),
            vec![id]
        );
        assert!(catalog_ids(serde_json::json!([])).unwrap().is_empty());
    }
}
