use anyhow::{ensure, Context, Result};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use xcast_core::{ai, ai_history::History};
use crate::crypto::Key;

pub fn load_history(path: &Path) -> Result<History> {
    let key = Key::local_history(&path.to_string_lossy(), true)?;
    let mut history = History::load_with(path, Some(key.clone()))?;
    history.set_key(key);
    Ok(history)
}

pub fn load_history_preserving_errors(path: &Path) -> History {
    load_history(path).unwrap_or_else(|_| History::load_preserving_errors(path))
}

pub fn documents(paths: &[PathBuf]) -> Result<Vec<ai::Document>> {
    use base64::Engine;
    ensure!(paths.len() <= 8, "Choose at most 8 text attachments");
    let mut grants = crate::remote_files::SessionFiles::new(&["files.read".into()]);
    let values = paths.iter().map(|path| crate::extension::encode_path(path)).collect::<Vec<_>>();
    grants.grant_picker_paths(&json!(values))?;
    let mut total = 0;
    paths.iter().zip(values).map(|(path, value)| {
        let extension = path.extension().and_then(|value| value.to_str()).unwrap_or("").to_ascii_lowercase();
        ensure!(["txt", "md", "csv", "json", "log", "rs", "js", "ts", "py"].contains(&extension.as_str()), "Choose UTF-8 text, Markdown, CSV, JSON, logs or source files");
        let result = grants.read(&json!({"path": value}))?;
        let bytes = base64::engine::general_purpose::STANDARD.decode(result["data"].as_str().context("Selected file data missing")?)?;
        total += bytes.len();
        ensure!(bytes.len() <= 256 * 1024 && total <= 1024 * 1024, "Attachments exceed 256 KiB per file or 1 MiB total");
        let text = String::from_utf8(bytes).context("Attachment must be UTF-8 text")?;
        ensure!(!text.contains('\0'), "Binary attachments are unsupported");
        Ok(ai::Document { name: path.file_name().unwrap_or_default().to_string_lossy().chars().filter(|character| !character.is_control()).take(180).collect(), text })
    }).collect()
}

pub fn form(_settings: &ai::Settings) -> Value {
    let t = crate::i18n::text;
    json!({"kind":"form","xcastLocalAI":true,"session":uuid::Uuid::new_v4().to_string(),"documents":[],"fields":[
        {"id":"command","kind":"dropdown","title":t("AI Command"),"value":"ask","options":[{"value":"ask","title":t("Ask AI")},{"value":"summarize","title":t("Summarize")},{"value":"translate","title":t("Translate")},{"value":"rewrite","title":t("Rewrite")}]},
        {"id":"prompt","kind":"textarea","title":t("Instructions"),"value":""},
        {"id":"input","kind":"textarea","title":t("Input Preview"),"value":""},
        {"id":"configuration","kind":"description","title":t("AI Configuration"),"text":ai::settings_path().to_string_lossy()},
        {"id":"tools","kind":"checkbox","title":t("Tool Permission"),"label":t("Allow calculator and search within shared attachments"),"value":false},
        {"id":"attachments","kind":"description","title":t("Attachments"),"text":t("No attachments. Choose text files using the action menu.")},
        {"id":"privacy","kind":"description","title":t("Privacy"),"text":t("Sending shares this conversation and selected attachment excerpts with the configured provider. API keys stay in the private config file.")}
    ],"actions":[{"id":"local-send","title":t("Send to AI")},{"id":"local-selected","title":t("Use Selected Text")},{"id":"local-clipboard","title":t("Use Clipboard Text")},{"id":"local-attach","title":t("Choose Text Attachments…")},{"id":"local-remove","title":t("Remove Attachments")},{"id":"local-config","title":t("Open AI Configuration")},{"id":"local-check","title":t("Check Models")},{"id":"local-history","title":t("Conversations")}]})
}

pub fn field<'a>(view: &'a Value, id: &str) -> &'a Value {
    view["fields"].as_array().and_then(|fields| fields.iter().find(|field| field["id"] == id)).map(|field| &field["value"]).unwrap_or(&Value::Null)
}

pub fn set_field(view: &mut Value, id: &str, value: Value) {
    if let Some(field) = view["fields"].as_array_mut().and_then(|fields| fields.iter_mut().find(|field| field["id"] == id)) { field["value"] = value; }
}

pub fn attach(view: &mut Value, docs: Vec<ai::Document>) {
    let preview = docs.iter().enumerate().map(|(index, document)| format!("D{}: {} ({} bytes)\n{}", index + 1, document.name, document.text.len(), document.text.chars().take(240).collect::<String>())).collect::<Vec<_>>().join("\n\n");
    view["documents"] = json!(docs);
    if let Some(field) = view["fields"].as_array_mut().and_then(|fields| fields.iter_mut().find(|field| field["id"] == "attachments")) {
        field["text"] = if preview.is_empty() { crate::i18n::text("No attachments. Choose text files using the action menu.") } else { preview }.into();
    }
}

pub fn settings(_view: &Value) -> Result<ai::Settings> {
    let settings = ai::load()?;
    ai::validate(&settings)?;
    Ok(settings)
}

fn actions(history: &History) -> Value {
    json!([{"id":"new-ai","title":crate::i18n::text("New Conversation…")},
        {"id":"private-ai","title":crate::i18n::text(if history.is_private() { "Enable Conversation History" } else { "Use AI Without Saving History" })},
        {"id":"clear-ai","title":crate::i18n::text("Clear All AI History")}])
}

pub fn view(history: &History, id: &str, running: bool) -> Result<Value> {
    let chat = history.get(id)?;
    let transcript = chat.messages.iter().map(|message| format!("### {}\n\n{}", crate::i18n::text(if message.role == "user" { "You" } else { "Assistant" }), message.content)).collect::<Vec<_>>().join("\n\n");
    let markdown = format!("{}\n\n{}", crate::i18n::text(if !chat.protocol.is_empty() { "Continuing sends this conversation and selected attachment excerpts to the configured provider. Saved history is encrypted locally; private mode keeps new conversations in memory." } else if history.is_private() { "This conversation is kept in memory only. Continuing sends it to the selected team AI. Existing saved history is retained until you clear it." } else { "Conversations are encrypted locally with a separate Keychain key. Continuing sends this conversation to the selected team AI. You can disable saving or clear all history." }), transcript);
    Ok(json!({"kind":"detail","xcastAi":id,"markdown":format!("{} · {}\n\n{}", crate::i18n::text("AI Model"), if chat.model.is_empty() { crate::i18n::text("Server Default") } else { chat.model.clone() }, markdown),
        "actions": if running { json!([{"id":"stop-ai","title":crate::i18n::text("Stop Generating")}]) }
            else { json!([{"id":"continue-ai","title":crate::i18n::text("Continue Conversation…")},{"id":"retry-ai","title":crate::i18n::text("Retry Last Reply")},{"id":"copy-ai","title":crate::i18n::text("Copy Answer")},{"id":"paste-ai","title":crate::i18n::text("Insert Answer")},{"id":"ai-history","title":crate::i18n::text("Conversations")},{"id":"delete-ai","title":crate::i18n::text("Delete Conversation")}])} }))
}

pub fn list(history: &History) -> Value {
    if let Some(error) = history.load_error() {
        return json!({"kind":"detail", "markdown":format!("{}\n\n{error}", crate::i18n::text("AI history could not be read. The original file has been preserved; repair or move it and restart XCast.")), "xcastAiHistory":true, "actions":actions(history)});
    }
    let items = history.conversations.iter().rev().map(|chat| json!({"id":chat.id,
        "title":chat.messages.first().map(|message| message.content.chars().take(80).collect::<String>()).unwrap_or_default(),
        "subtitle":format!("{} · {}", if chat.team_name.is_empty() { crate::i18n::text("Team AI") } else { chat.team_name.clone() }, crate::i18n::text(&format!("{} messages", chat.messages.len()))),
        "actions":[{"id":"open-ai","title":crate::i18n::text("Open Conversation")},{"id":"new-ai","title":crate::i18n::text("New Conversation…")},{"id":"delete-ai","title":crate::i18n::text("Delete Conversation")},
            {"id":"private-ai","title":crate::i18n::text(if history.is_private() { "Enable Conversation History" } else { "Use AI Without Saving History" })},
            {"id":"clear-ai","title":crate::i18n::text("Clear All AI History")}]})).collect::<Vec<_>>();
    json!({"kind":"list","xcastAiHistory":true,"items":items,"empty":crate::i18n::text("No conversations yet"), "actions":actions(history)})
}

pub fn cli(args: &[String]) -> Result<()> {
    use std::io::{Read, Write};
    if args == ["init"] {
        println!("{}", ai::init()?.display());
        return Ok(());
    }
    let settings = settings(&Value::Null)?;
    if args == ["models"] {
        println!("{}", serde_json::to_string(&ai::models(&settings)?)?);
        return Ok(());
    }
    ensure!(args.first().is_some_and(|value| value == "ask"), "usage: ai-provider init | models | ask [--tools] [ATTACHMENT ...] < PROMPT");
    let allow_tools = args.get(1).is_some_and(|value| value == "--tools");
    let docs = documents(&args[if allow_tools { 2 } else { 1 }..].iter().map(PathBuf::from).collect::<Vec<_>>())?;
    let mut input = String::new();
    std::io::stdin().take(40001).read_to_string(&mut input)?;
    let input = ai::prompt("ask", &input, "")?;
    ai::run(&settings, &[xcast_core::ai_history::Message { role: "user".into(), content: input }], &docs, allow_tools, &ai::RunLabels { shared_sources: "Shared Sources", read_only_tool: "Read-only Tool" }, || true, |chunk| {
        print!("{chunk}");
        std::io::stdout().flush()?;
        Ok(())
    })?;
    println!();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_form_never_contains_credentials() {
        let settings = ai::Settings {
            protocol: "openai".into(),
            base_url: "http://127.0.0.1:1234/v1".into(),
            model: "fixture".into(),
            api_key: "fixture-secret".into(),
        };
        let view = form(&settings).to_string();
        assert!(!view.contains("fixture-secret"));
        assert!(!view.contains("api_key"));
    }

    #[test]
    fn native_picker_attachments_remain_bounded() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("note.md");
        std::fs::write(&path, "explicit text").unwrap();
        assert_eq!(documents(&[path]).unwrap()[0].text, "explicit text");
        let path = dir.path().join("secret.bin");
        std::fs::write(&path, b"binary").unwrap();
        assert!(documents(&[path]).is_err());
    }
}
