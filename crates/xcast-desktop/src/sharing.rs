use anyhow::{Context, Result};
use serde_json::Value;
use xcast_core::{validate_shared_entry, Entry, EntryKind, Store};

pub fn publish(team: &str, entry: &Entry) -> Result<Value> {
    validate_shared_entry(entry)?;
    crate::saas::post_json_body(
        &["v1", "teams", team, "shared"],
        serde_json::to_value(entry)?,
    )
}

pub fn fetch(team: &str, id: &str) -> Result<Entry> {
    let entry: Entry =
        serde_json::from_value(crate::saas::get_json(&["v1", "teams", team, "shared", id])?)?;
    validate_shared_entry(&entry)?;
    Ok(entry)
}

pub fn save_copy(store: &Store, mut entry: Entry) -> Result<Entry> {
    validate_shared_entry(&entry)?;
    let prefix = if entry.kind == EntryKind::Quicklink {
        "link"
    } else {
        "snippet"
    };
    entry.id = format!("{prefix}:{}", uuid::Uuid::new_v4());
    entry.title.push_str(" (shared copy)");
    store.upsert(&entry)?;
    Ok(entry)
}

pub fn run(store: &Store, args: &[String]) -> Result<()> {
    let value = match args.first().map(String::as_str) {
        Some("publish") if args.len() == 3 => publish(&args[1], &store.get(&args[2])?.context("local item not found")?)?,
        Some("list") if args.len() == 2 => crate::saas::get_json(&["v1", "teams", &args[1], "shared"])?,
        Some("import") if args.len() == 3 => serde_json::to_value(save_copy(store, fetch(&args[1], &args[2])?)?)?,
        Some("remove") if args.len() == 3 => crate::saas::mutate_json(reqwest::Method::DELETE, &["v1", "teams", &args[1], "shared", &args[2]], None)?,
        _ => anyhow::bail!("usage: sharing publish TEAM_ID LOCAL_ID | list TEAM_ID | import TEAM_ID SHARE_ID | remove TEAM_ID SHARE_ID"),
    };
    println!("{}", serde_json::to_string_pretty(&value)?);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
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
        let first = save_copy(&store, remote.clone()).unwrap();
        let second = save_copy(&store, remote).unwrap();
        assert_ne!(first.id, second.id);
        assert_eq!(store.get(&original.id).unwrap(), Some(original));
        assert_eq!(first.target, "shared text");
        assert!(first.id.starts_with("snippet:"));
        let mut unsafe_entry = first;
        unsafe_entry.kind = EntryKind::ScriptCommand;
        assert!(save_copy(&store, unsafe_entry).is_err());
        assert_eq!(store.list().unwrap().len(), 3);
    }
}
