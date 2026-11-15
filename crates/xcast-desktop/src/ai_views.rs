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
    ],"actions":[{"id":"local-send","title":t("Send to AI")},{"id":"local-prepare","title":t("Prepare AI Command Preview…")},{"id":"local-selected","title":t("Use Selected Text")},{"id":"local-clipboard","title":t("Use Clipboard Text")},{"id":"local-attach","title":t("Choose Text Attachments…")},{"id":"local-remove","title":t("Remove Attachments")},{"id":"local-config","title":t("Open AI Configuration")},{"id":"local-check","title":t("Check Models")},{"id":"local-history","title":t("Conversations")}]})
}

pub struct CommandDraft {
    pub form: Value,
    pub settings: ai::Settings,
    prepared: xcast_core::PreparedSnippet,
    selection: Option<String>,
    pub prompt: Option<String>,
}

impl CommandDraft {
    pub fn prepare(store: &xcast_core::Store, form: Value, selection: Option<String>, settings: ai::Settings) -> Result<Self> {
        let input = field(&form, "input").as_str().unwrap_or("");
        let command = field(&form, "command").as_str().unwrap_or("ask");
        ensure!(input.len() <= 40_000, "AI input exceeds 40000 bytes");
        ensure!(matches!(command, "ask" | "summarize" | "translate" | "rewrite"), "Unknown AI command");
        ensure!(command == "ask" || !input.trim().is_empty(), "Enter a prompt and input for this command");
        let documents: Vec<ai::Document> = serde_json::from_value(form["documents"].clone())?;
        ai::validate_documents(&documents)?;
        let prepared = store.prepare_ai_template(field(&form, "prompt").as_str().unwrap_or(""))?;
        prepared.ai_arguments()?;
        Ok(Self { form, settings, prepared, selection, prompt: None })
    }

    pub fn argument_view(&self) -> Result<Value> {
        let mut fields = self.prepared.ai_arguments()?.iter().enumerate().map(|(index, arg)| {
            let mut hint = arg.placeholder.clone();
            if let Some(default) = &arg.default { hint.push_str(&format!(" · Default: {default}")); }
            if arg.options.is_empty() {
                json!({"id":format!("argument-{index}"),"kind":"textfield","title":arg.name,"placeholder":hint,"value":""})
            } else {
                let mut options = vec![json!({"value":"","title":if arg.default.is_some() { format!("{}: {}", crate::i18n::text("Default"), arg.default.as_deref().unwrap_or("")) } else { crate::i18n::text("Select an option") }})];
                options.extend(arg.options.iter().map(|option| json!({"value":option,"title":option})));
                json!({"id":format!("argument-{index}"),"kind":"dropdown","title":arg.name,"value":"","options":options})
            }
        }).collect::<Vec<_>>();
        if fields.is_empty() { fields.push(json!({"kind":"description","text":crate::i18n::text("No arguments required. Preview to review the resolved prompt.")})); }
        Ok(json!({"kind":"form","xcastLocalAI":true,"fields":fields,
            "actions":[{"id":"local-preview","title":crate::i18n::text("Preview Prompt")},{"id":"local-back","title":crate::i18n::text("Back") }]}))
    }

    pub fn preview(&mut self, values: &[String], clock: impl FnOnce() -> Result<xcast_core::SnippetClock>, clipboard: impl FnOnce() -> Result<String>) -> Result<()> {
        self.preview_with_browser(values, clock, clipboard, |options| crate::browser_bridge::request("get_content_batch", options))
    }

    fn preview_with_browser(&mut self, values: &[String], clock: impl FnOnce() -> Result<xcast_core::SnippetClock>, clipboard: impl FnOnce() -> Result<String>, browser: impl FnOnce(&Value) -> Result<Value>) -> Result<()> {
        self.prompt = None;
        let instruction_len = self.prepared.preflight_ai_len(values)?;
        let input_len = field(&self.form, "input").as_str().unwrap_or("").len();
        ensure!(instruction_len.saturating_add(input_len) <= 40_000, "AI input exceeds 40000 bytes");
        let specs = self.prepared.browser_tabs()?;
        let selection = if self.prepared.ai_uses_selection()? { Some(self.selection.as_deref().context("No selected text captured")?) } else { None };
        let clock = if self.prepared.ai_uses_clock()? { Some(clock()?) } else { None };
        let clipboard = if self.prepared.ai_uses_clipboard()? { Some(clipboard()?) } else { None };
        let captures = if specs.is_empty() { Vec::new() } else {
            let requests: Vec<Value> = specs.iter().map(|spec| {
                let mut request = json!({"format": spec.format});
                if let Some(selector) = &spec.selector { request["cssSelector"] = json!(selector); }
                request
            }).collect();
            let response = browser(&json!({"requests": requests}))
                .map_err(|error| anyhow::anyhow!("Could not capture browser tab: {error:#}"))?;
            let contents = response.as_array().context("Invalid browser tab response: expected an array")?;
            ensure!(contents.len() == specs.len(), "Invalid browser tab response: wrong number of results");
            let mut size = instruction_len.saturating_add(input_len);
            specs.into_iter().zip(contents).map(|(spec, content)| {
                let content = content.as_str().context("Invalid browser tab response: expected text")?;
                size = size.saturating_add(content.len());
                ensure!(size <= 40_000, "AI input exceeds 40000 bytes");
                Ok((spec, content.to_owned()))
            }).collect::<Result<Vec<_>>>()?
        };
        let instruction = self.prepared.render_ai_with_browser(values, clock.as_ref(), clipboard.as_deref(), selection, &captures)?;
        self.prompt = Some(ai::prompt(field(&self.form,"command").as_str().unwrap_or("ask"), &instruction, field(&self.form,"input").as_str().unwrap_or(""))?);
        Ok(())
    }

    pub fn preview_view(&self) -> Result<Value> {
        let prompt = self.prompt.as_ref().context("AI preview unavailable")?;
        // A fence longer than any run in the prompt keeps its contents literal.
        let max_run = prompt.split(|c| c != '`').map(str::len).max().unwrap_or(0);
        let fence = "`".repeat(max_run.max(2) + 1);
        let documents: Vec<ai::Document> = serde_json::from_value(self.form["documents"].clone())?;
        let attachment_preview = documents.iter().enumerate().map(|(index, doc)| format!("D{}: {} ({} bytes)\n{}", index + 1, doc.name, doc.text.len(), doc.text.chars().take(240).collect::<String>())).collect::<Vec<_>>().join("\n\n");
        let t = crate::i18n::text;
        let metadata = format!("{}: {}\n{}: {}\n{}: {}\n{}: {}", t("Model"), self.settings.model, t("Tools"), t(if field(&self.form, "tools").as_bool().unwrap_or(false) { "Enabled" } else { "Disabled" }), t("Conversation"), t(if self.form["conversationId"].is_string() { "Continuing sends previous messages" } else { "New conversation" }), t("Attachments"), if attachment_preview.is_empty() { t("None") } else { attachment_preview });
        let metadata_fence = "`".repeat(metadata.split(|c| c != '`').map(str::len).max().unwrap_or(0).max(2) + 1);
        Ok(json!({"kind":"detail","xcastLocalAI":true,"markdown":format!("{}\n\n{metadata_fence}\n{metadata}\n{metadata_fence}\n\n{fence}\n{prompt}\n{fence}", crate::i18n::text("Review the exact prompt before sending.")),
            "actions":[{"id":"local-send-preview","title":crate::i18n::text("Send Preview")},{"id":"local-back","title":crate::i18n::text("Back") }]}))
    }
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

    fn fixture_settings() -> ai::Settings {
        ai::Settings { protocol:"openai".into(), base_url:"http://127.0.0.1:1234/v1".into(), model:"fixture".into(), api_key:String::new() }
    }

    #[test]
    fn command_preview_snapshots_references_and_literal_input() {
        let store = xcast_core::Store::open(Path::new(":memory:")).unwrap();
        let mut child = xcast_core::Entry { id:"child".into(), kind:xcast_core::EntryKind::Snippet, title:"Child".into(), subtitle:String::new(), target:r#"{argument name="x"} {selection} {clipboard}"#.into() };
        store.upsert(&child).unwrap();
        let mut form = super::form(&fixture_settings());
        set_field(&mut form, "prompt", r#"Use {snippet name="Child"}"#.into());
        set_field(&mut form, "input", "{clipboard}".into());
        let mut draft = CommandDraft::prepare(&store, form, Some("selected".into()), fixture_settings()).unwrap();
        child.target = "changed".into();
        store.upsert(&child).unwrap();
        let reads = std::cell::Cell::new(0);
        draft.preview(&["value".into()], || panic!("no clock"), || { reads.set(reads.get()+1); Ok("copied".into()) }).unwrap();
        let result = draft.prompt.as_ref().unwrap();
        assert!(result.contains("value selected copied"));
        assert!(result.ends_with("<user_input>\n{clipboard}\n</user_input>"));
        assert_eq!(reads.get(), 1);
        assert!(draft.preview_view().unwrap()["markdown"].as_str().unwrap().contains(result));
    }

    #[test]
    fn command_preview_rejects_before_context_and_clears_old_preview() {
        let store = xcast_core::Store::open(Path::new(":memory:")).unwrap();
        let mut form = super::form(&fixture_settings());
        set_field(&mut form, "prompt", r#"{argument options="one,two"} {date} {clipboard}"#.into());
        let mut draft = CommandDraft::prepare(&store, form, None, fixture_settings()).unwrap();
        let arguments = draft.argument_view().unwrap();
        assert_eq!(arguments["fields"][0]["kind"], "dropdown");
        assert_eq!(arguments["fields"][0]["options"][1]["value"], "one");
        draft.prompt = Some("stale".into());
        assert!(draft.preview(&["invalid".into()], || panic!("clock"), || panic!("clipboard")).is_err());
        assert!(draft.prompt.is_none());
        assert!(draft.preview_view().is_err());
        let mut form = super::form(&fixture_settings());
        set_field(&mut form, "prompt", "{clipboard}".into());
        set_field(&mut form, "input", "x".repeat(40_001).into());
        assert!(CommandDraft::prepare(&store, form, None, fixture_settings()).is_err());
        let mut form = super::form(&fixture_settings());
        set_field(&mut form, "prompt", format!("{}{{clipboard}}", "x".repeat(39_000)).into());
        set_field(&mut form, "input", "x".repeat(2_000).into());
        let mut draft = CommandDraft::prepare(&store, form, None, fixture_settings()).unwrap();
        assert!(draft.preview(&[], || panic!("clock"), || panic!("clipboard")).is_err());
    }

    #[test]
    fn browser_preview_batches_distinct_specs_and_rejects_bad_responses() {
        let store = xcast_core::Store::open(Path::new(":memory:")).unwrap();
        let mut form = super::form(&fixture_settings());
        set_field(&mut form, "prompt", r#"{browser-tab format="text"} {browser-tab format="text"} {browser-tab format="html"}"#.into());
        let mut draft = CommandDraft::prepare(&store, form, None, fixture_settings()).unwrap();
        draft.preview_with_browser(&[], || panic!("clock"), || panic!("clipboard"), |options| {
            assert_eq!(options["requests"].as_array().unwrap().len(), 2);
            assert_eq!(options["requests"][0]["format"], "text");
            Ok(json!(["page", "<p>page</p>"]))
        }).unwrap();
        let prompt = draft.prompt.as_ref().unwrap();
        assert_eq!(prompt.matches("\"\"\"page\"\"\"").count(), 2);
        assert!(prompt.contains("<p>page</p>"));
        for reply in [json!(["only one"]), json!(["page", null]), json!(["x".repeat(40_001), "page"])] {
            assert!(draft.preview_with_browser(&[], || panic!("clock"), || panic!("clipboard"), |_| Ok(reply)).is_err());
            assert!(draft.prompt.is_none());
        }
        let error = draft.preview_with_browser(&[], || panic!("clock"), || panic!("clipboard"), |_| anyhow::bail!("XCast browser extension is not connected")).unwrap_err();
        assert!(format!("{error:#}").contains("not connected"));
    }

    #[test]
    fn browser_preview_validates_arguments_before_capture() {
        let store = xcast_core::Store::open(Path::new(":memory:")).unwrap();
        let mut form = super::form(&fixture_settings());
        set_field(&mut form, "prompt", r#"{argument options="one,two"} {browser-tab}"#.into());
        let mut draft = CommandDraft::prepare(&store, form, None, fixture_settings()).unwrap();
        assert!(draft.preview_with_browser(&["invalid".into()], || panic!("clock"), || panic!("clipboard"), |_| panic!("browser capture")).is_err());
    }

    #[test]
    fn browser_selector_is_opaque_to_template_preparation() {
        let store = xcast_core::Store::open(Path::new(":memory:")).unwrap();
        let mut form = super::form(&fixture_settings());
        let selector = "[data-value='{argument} {snippet} {clipboard} {date} {selection}']";
        set_field(&mut form, "prompt", format!(r#"{{browser-tab format="text" selector="{selector}"}}"#).into());
        let mut draft = CommandDraft::prepare(&store, form, None, fixture_settings()).unwrap();
        assert!(draft.prepared.ai_arguments().unwrap().is_empty());
        draft.preview_with_browser(&[], || panic!("clock"), || panic!("clipboard"), |options| {
            assert_eq!(options["requests"][0]["cssSelector"], selector);
            Ok(json!(["page"]))
        }).unwrap();
    }

    #[test]
    fn too_many_browser_specs_fail_before_context_reads() {
        let store = xcast_core::Store::open(Path::new(":memory:")).unwrap();
        let mut form = super::form(&fixture_settings());
        let mut template = (0..129).map(|i| format!(r#"{{browser-tab format="text" selector=".item-{i}"}}"#)).collect::<String>();
        template.push_str("{clipboard}");
        set_field(&mut form, "prompt", template.into());
        let mut draft = CommandDraft::prepare(&store, form, None, fixture_settings()).unwrap();
        let error = draft.preview_with_browser(&[], || panic!("clock"), || panic!("clipboard"), |_| panic!("browser capture")).unwrap_err();
        assert!(error.to_string().contains("128 browser requests"));
    }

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
