use anyhow::{bail, Result};
use std::path::Path;
use xcast_core::{quicklink_json::QuicklinkJson, Store};

const WARNING: &str = "Paths, deeplinks and unsupported placeholders may not launch in XCast.";

pub fn review(items: &[QuicklinkJson], token: &str) -> serde_json::Value {
    let rows: Vec<_> = items.iter().enumerate().map(|(i, item)| {
        let content = format!("Name: {}\nLink: {}\nIcon: {}\nOpen With: {}\n\n{}", item.name, item.link, item.icon_name.as_deref().unwrap_or("None"), item.open_with.as_deref().unwrap_or("None"), WARNING);
        let fence = "`".repeat(content.split(|c| c != '`').map(str::len).max().unwrap_or(0).max(2) + 1);
        serde_json::json!({"id":i.to_string(), "title":item.name, "subtitle":item.link,
            "detail":{"markdown":format!("{fence}text\n{content}\n{fence}")}})
    }).collect();
    serde_json::json!({"kind":"list", "xcastQuicklinkImport":token, "searchBarDisabled":true, "isShowingDetail":true,
        "documents":items, "items":rows, "actions":[{"id":"confirm", "title":"Confirm Import"},{"id":"cancel", "title":"Cancel"}]})
}

pub fn run(store: &Store, args: &[String]) -> Result<()> {
    match args {
        [action, path] if action == "import" => {
            let items = xcast_core::quicklink_json::read(Path::new(path))?;
            let result = store.import_quicklinks(&items)?;
            println!("Imported {} quicklinks; {} duplicates skipped. {}", result.imported, result.skipped_duplicates, WARNING);
        }
        [action, path] if action == "export" => {
            let items = store.export_quicklinks()?;
            xcast_core::quicklink_json::write(Path::new(path), &items)?;
            println!("Exported {} quicklinks as unencrypted JSON.", items.len());
        }
        _ => bail!("usage: xcast-desktop quicklinks import FILE | export NEW_FILE"),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn review_preserves_fields_literally_and_requires_confirmation() {
        let items = vec![QuicklinkJson { name: "Example".into(), link: "~/```/{argument}".into(), icon_name: Some("folder-16".into()), open_with: Some("Finder".into()) }];
        let view = review(&items, "token");
        let detail = view["items"][0]["detail"]["markdown"].as_str().unwrap();
        for text in ["Example", "~/```/{argument}", "folder-16", "Finder", WARNING] { assert!(detail.contains(text)); }
        assert!(detail.starts_with("````text\n"));
        assert_eq!(view["actions"][0]["id"], "confirm");
        assert_eq!(view["actions"][1]["id"], "cancel");
    }
    #[test]
    fn option_like_targets_and_applications_are_not_launched() {
        assert!(crate::validate_quicklink_open_arguments("-e", None).is_err());
        assert!(crate::validate_quicklink_open_arguments("https://example.com", Some("-a" )).is_err());
        assert!(crate::validate_quicklink_open_arguments("https://example.com", Some("Finder")).is_ok());
    }
    #[test]
    fn cli_round_trip_and_no_overwrite() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source.json");
        let output = dir.path().join("output.json");
        std::fs::write(&source, br#"[{"name":"One","link":"https://example.com/{argument}","iconName":"folder-16","openWith":"Finder"}]"#).unwrap();
        let store = Store::open(Path::new(":memory:")).unwrap();
        run(&store, &["import".into(), source.to_string_lossy().into_owned()]).unwrap();
        run(&store, &["export".into(), output.to_string_lossy().into_owned()]).unwrap();
        let bytes = std::fs::read(&output).unwrap();
        let items = xcast_core::quicklink_json::parse(&bytes).unwrap();
        assert_eq!(items[0].link, "https://example.com/{argument}");
        assert_eq!(items[0].icon_name.as_deref(), Some("folder-16"));
        assert_eq!(items[0].open_with.as_deref(), Some("Finder"));
        assert!(run(&store, &["export".into(), output.to_string_lossy().into_owned()]).is_err());
        assert_eq!(std::fs::read(output).unwrap(), bytes);
    }
}
