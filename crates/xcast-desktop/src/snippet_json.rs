use anyhow::{bail, Result};
use std::path::Path;
use xcast_core::{snippet_json::SnippetJson, Store};

pub fn review(items: &[SnippetJson], token: &str) -> serde_json::Value {
    let rows: Vec<_> = items.iter().enumerate().map(|(i, item)| {
        let content = format!("Name: {}\nKeyword: {}\n\nText:\n{}", item.name, item.keyword.as_deref().unwrap_or("None"), item.text);
        let fence = "`".repeat(content.split(|c| c != '`').map(str::len).max().unwrap_or(0).max(2) + 1);
        serde_json::json!({"id":i.to_string(), "title":item.name, "subtitle":format!("Keyword: {}", item.keyword.as_deref().unwrap_or("None")),
            "detail":{"markdown":format!("{fence}text\n{content}\n{fence}")}})
    }).collect();
    serde_json::json!({"kind":"list", "xcastSnippetImport":token, "searchBarDisabled":true, "isShowingDetail":true,
        "documents":items, "items":rows, "actions":[{"id":"confirm", "title":"Confirm Import"},{"id":"cancel", "title":"Cancel"}]})
}

pub fn run(store: &Store, args: &[String]) -> Result<()> {
    match args {
        [action, path] if action == "import" => {
            let items = xcast_core::snippet_json::read(Path::new(path))?;
            let result = store.import_snippets(&items)?;
            println!("Imported {} snippets; {} keywords inactive due to duplicates.", result.imported, result.inactive_keywords);
        }
        [action, path] if action == "export" => {
            let items = store.export_snippets()?;
            xcast_core::snippet_json::write(Path::new(path), &items)?;
            println!("Exported {} snippets as unencrypted JSON.", items.len());
        }
        _ => bail!("usage: xcast-desktop snippets import FILE | export NEW_FILE"),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn review_keeps_every_document_and_literal_text() {
        let items = vec![SnippetJson { name: "One".into(), text: "```\nbody".into(), keyword: Some(";one".into()) }, SnippetJson { name: "One".into(), text: "two".into(), keyword: None }];
        let view = review(&items, "token");
        assert_eq!(view["documents"].as_array().unwrap().len(), 2);
        assert!(view["items"][0]["detail"]["markdown"].as_str().unwrap().contains("Text:\n```\nbody\n````"));
        assert_eq!(view["actions"][0]["id"], "confirm");
    }

    #[test]
    fn cli_import_and_export_preserve_input_and_refuse_overwrite() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source.json");
        let output = dir.path().join("output.json");
        std::fs::write(&source, br#"[{"name":"One","text":"body","keyword":";one"}]"#).unwrap();
        let store = Store::open(Path::new(":memory:")).unwrap();
        run(&store, &["import".into(), source.to_string_lossy().into_owned()]).unwrap();
        run(&store, &["export".into(), output.to_string_lossy().into_owned()]).unwrap();
        let exported = std::fs::read(&output).unwrap();
        assert_eq!(xcast_core::snippet_json::parse(&exported).unwrap()[0].text, "body");
        assert!(run(&store, &["export".into(), output.to_string_lossy().into_owned()]).is_err());
        assert_eq!(std::fs::read(output).unwrap(), exported);
    }
}
