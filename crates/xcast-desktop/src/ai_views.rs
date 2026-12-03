use crate::crypto::Key;
use anyhow::{ensure, Context, Result};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use xcast_core::{
    ai::{self, ProviderCatalog, ProviderProfile},
    ai_commands::{self, AiCommand},
    ai_history::{self, ConversationFilter, History},
    ai_workspace::{
        self, AiAgent, AiAutomation, AiProject, AiSkill, AutomationRunRecord, MemoryStore,
    },
    mcp::{self, McpApprovalStore, McpServerConfig, McpToolInfo},
};
#[cfg(test)]
use xcast_core::ai::ReasoningEffort;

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
    let values = paths
        .iter()
        .map(|path| crate::extension::encode_path(path))
        .collect::<Vec<_>>();
    grants.grant_picker_paths(&json!(values))?;
    let mut total = 0;
    paths
        .iter()
        .zip(values)
        .map(|(path, value)| {
            let extension = path
                .extension()
                .and_then(|value| value.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            ensure!(
                ["txt", "md", "csv", "json", "log", "rs", "js", "ts", "py"]
                    .contains(&extension.as_str()),
                "Choose UTF-8 text, Markdown, CSV, JSON, logs or source files"
            );
            let result = grants.read(&json!({"path": value}))?;
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(result["data"].as_str().context("Selected file data missing")?)?;
            total += bytes.len();
            ensure!(
                bytes.len() <= 256 * 1024 && total <= 1024 * 1024,
                "Attachments exceed 256 KiB per file or 1 MiB total"
            );
            let text = String::from_utf8(bytes).context("Attachment must be UTF-8 text")?;
            ensure!(!text.contains('\0'), "Binary attachments are unsupported");
            Ok(ai::Document {
                name: path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .chars()
                    .filter(|character| !character.is_control())
                    .take(180)
                    .collect(),
                text,
            })
        })
        .collect()
}

pub fn attachments(paths: &[PathBuf]) -> Result<(Vec<ai::Document>, Vec<ai::ImageAttachment>)> {
    match xcast_core::ai_attach::read_attachments(paths) {
        Ok(res) => Ok(res),
        Err(err) => {
            // Fallback per-file with native Apple PDFKit only for verified regular non-symlink PDFs
            // when pure-Rust PDF decompression/parsing fails on complex streams.
            let has_pdf = paths.iter().any(|p| {
                p.extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
            });
            if !has_pdf {
                return Err(err);
            }
            let mut docs = Vec::new();
            let mut images = Vec::new();
            for path in paths {
                let ext = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp" | "gif") {
                    images.push(xcast_core::ai_attach::read_image_attachment(path)?);
                } else if ext == "pdf" {
                    match xcast_core::ai_attach::read_pdf_document(path) {
                        Ok(doc) => docs.push(doc),
                        Err(_) => {
                            let meta = std::fs::symlink_metadata(path)?;
                            ensure!(
                                !meta.file_type().is_symlink() && meta.is_file(),
                                "PDF attachment must be a regular file without symlinks"
                            );
                            ensure!(
                                meta.len() <= xcast_core::ai_attach::MAX_PDF_BYTES as u64,
                                "PDF attachment exceeds 10 MiB limit"
                            );
                            #[cfg(target_os = "macos")]
                            let text = crate::native_apple::extract_pdf_text(path)?;
                            #[cfg(not(target_os = "macos"))]
                            return Err(err);
                            #[cfg(target_os = "macos")]
                            {
                                let name = path
                                    .file_name()
                                    .unwrap_or_default()
                                    .to_string_lossy()
                                    .chars()
                                    .filter(|c| !c.is_control())
                                    .take(180)
                                    .collect();
                                docs.push(ai::Document { name, text });
                            }
                        }
                    }
                } else {
                    docs.push(xcast_core::ai_attach::read_granted_file(path)?);
                }
            }
            ai::validate_documents(&docs)?;
            ai::validate_images(&images)?;
            Ok((docs, images))
        }
    }
}

fn reasoning_options(t: fn(&str) -> String) -> Value {
    json!([
        {"value": "off", "title": t("Off")},
        {"value": "low", "title": t("Low")},
        {"value": "medium", "title": t("Medium")},
        {"value": "high", "title": t("High")}
    ])
}

pub fn form(_settings: &ai::Settings) -> Value {
    let t = crate::i18n::text;
    json!({
        "kind": "form",
        "xcastLocalAI": true,
        "session": uuid::Uuid::new_v4().to_string(),
        "documents": [],
        "fields": [
            {"id": "command", "kind": "dropdown", "title": t("AI Command"), "value": "ask", "options": [
                {"value": "ask", "title": t("Ask AI")},
                {"value": "summarize", "title": t("Summarize")},
                {"value": "translate", "title": t("Translate")},
                {"value": "rewrite", "title": t("Rewrite")}
            ]},
            {"id": "prompt", "kind": "textarea", "title": t("Instructions"), "value": ""},
            {"id": "input", "kind": "textarea", "title": t("Input Preview"), "value": ""},
            {"id": "reasoning", "kind": "dropdown", "title": t("Reasoning Effort"), "value": "off", "options": reasoning_options(t)},
            {"id": "auto_routing", "kind": "checkbox", "title": t("Auto Model Routing"), "label": t("Choose fast vs reasoning model automatically based on prompt complexity"), "value": false},
            {"id": "configuration", "kind": "description", "title": t("AI Configuration"), "text": ai::settings_path().to_string_lossy()},
            {"id": "tools", "kind": "checkbox", "title": t("Tool Permission"), "label": t("Allow calculator, search in attachments and read-only chat search"), "value": false},
            {"id": "attachments", "kind": "description", "title": t("Attachments"), "text": t("No attachments. Choose text files using the action menu.")},
            {"id": "privacy", "kind": "description", "title": t("Privacy"), "text": t("Sending shares this conversation and selected attachment excerpts with the configured provider. API keys stay in the private config file.")}
        ],
        "actions": [
            {"id": "local-send", "title": t("Send to AI")},
            {"id": "local-open-chat", "title": t("Open in Floating AI Chat")},
            {"id": "local-prepare", "title": t("Prepare AI Command Preview…")},
            {"id": "local-selected", "title": t("Use Selected Text")},
            {"id": "local-clipboard", "title": t("Use Clipboard Text")},
            {"id": "local-attach", "title": t("Choose Text Attachments…")},
            {"id": "local-remove", "title": t("Remove Attachments")},
            {"id": "local-library", "title": t("Saved AI Commands")},
            {"id": "local-profiles", "title": t("AI Providers & Models")},
            {"id": "local-config", "title": t("Open AI Configuration")},
            {"id": "local-check", "title": t("Check Models")},
            {"id": "local-history", "title": t("Conversations")}
        ]
    })
}

pub struct CommandDraft {
    pub form: Value,
    pub settings: ai::Settings,
    prepared: xcast_core::PreparedSnippet,
    selection: Option<String>,
    pub prompt: Option<String>,
}

impl CommandDraft {
    pub fn prepare(
        store: &xcast_core::Store,
        form: Value,
        selection: Option<String>,
        settings: ai::Settings,
    ) -> Result<Self> {
        let input = field(&form, "input").as_str().unwrap_or("");
        let command = field(&form, "command").as_str().unwrap_or("ask");
        ensure!(input.len() <= 40_000, "AI input exceeds 40000 bytes");
        ensure!(
            matches!(command, "ask" | "summarize" | "translate" | "rewrite"),
            "Unknown AI command"
        );
        ensure!(
            command == "ask" || !input.trim().is_empty(),
            "Enter a prompt and input for this command"
        );
        let documents: Vec<ai::Document> = serde_json::from_value(form["documents"].clone())?;
        ai::validate_documents(&documents)?;
        let prepared = store.prepare_ai_template(field(&form, "prompt").as_str().unwrap_or(""))?;
        prepared.ai_arguments()?;
        Ok(Self {
            form,
            settings,
            prepared,
            selection,
            prompt: None,
        })
    }

    pub fn argument_view(&self) -> Result<Value> {
        let mut fields = self
            .prepared
            .ai_arguments()?
            .iter()
            .enumerate()
            .map(|(index, arg)| {
                let mut hint = arg.placeholder.clone();
                if let Some(default) = &arg.default {
                    hint.push_str(&format!(" · Default: {default}"));
                }
                if arg.options.is_empty() {
                    json!({"id":format!("argument-{index}"),"kind":"textfield","title":arg.name,"placeholder":hint,"value":""})
                } else {
                    let mut options = vec![json!({"value":"","title":if arg.default.is_some() { format!("{}: {}", crate::i18n::text("Default"), arg.default.as_deref().unwrap_or("")) } else { crate::i18n::text("Select an option") }})];
                    options.extend(
                        arg.options
                            .iter()
                            .map(|option| json!({"value":option,"title":option})),
                    );
                    json!({"id":format!("argument-{index}"),"kind":"dropdown","title":arg.name,"value":"","options":options})
                }
            })
            .collect::<Vec<_>>();
        if fields.is_empty() {
            fields.push(json!({"kind":"description","text":crate::i18n::text("No arguments required. Preview to review the resolved prompt.")}));
        }
        Ok(json!({"kind":"form","xcastLocalAI":true,"fields":fields,
            "actions":[{"id":"local-preview","title":crate::i18n::text("Preview Prompt")},{"id":"local-back","title":crate::i18n::text("Back") }]}))
    }

    pub fn preview(
        &mut self,
        values: &[String],
        clock: impl FnOnce() -> Result<xcast_core::SnippetClock>,
        clipboard: impl FnOnce() -> Result<String>,
    ) -> Result<()> {
        self.preview_with_browser(values, clock, clipboard, |options| {
            crate::browser_bridge::request("get_content_batch", options)
        })
    }

    fn preview_with_browser(
        &mut self,
        values: &[String],
        clock: impl FnOnce() -> Result<xcast_core::SnippetClock>,
        clipboard: impl FnOnce() -> Result<String>,
        browser: impl FnOnce(&Value) -> Result<Value>,
    ) -> Result<()> {
        self.prompt = None;
        let instruction_len = self.prepared.preflight_ai_len(values)?;
        let input_len = field(&self.form, "input").as_str().unwrap_or("").len();
        ensure!(
            instruction_len.saturating_add(input_len) <= 40_000,
            "AI input exceeds 40000 bytes"
        );
        let specs = self.prepared.browser_tabs()?;
        let selection = if self.prepared.ai_uses_selection()? {
            Some(
                self.selection
                    .as_deref()
                    .context("No selected text captured")?,
            )
        } else {
            None
        };
        let clock = if self.prepared.ai_uses_clock()? {
            Some(clock()?)
        } else {
            None
        };
        let clipboard = if self.prepared.ai_uses_clipboard()? {
            Some(clipboard()?)
        } else {
            None
        };
        let captures = if specs.is_empty() {
            Vec::new()
        } else {
            let requests: Vec<Value> = specs
                .iter()
                .map(|spec| {
                    let mut request = json!({"format": spec.format});
                    if let Some(selector) = &spec.selector {
                        request["cssSelector"] = json!(selector);
                    }
                    request
                })
                .collect();
            let response = browser(&json!({"requests": requests}))
                .map_err(|error| anyhow::anyhow!("Could not capture browser tab: {error:#}"))?;
            let contents = response
                .as_array()
                .context("Invalid browser tab response: expected an array")?;
            ensure!(
                contents.len() == specs.len(),
                "Invalid browser tab response: wrong number of results"
            );
            let mut size = instruction_len.saturating_add(input_len);
            specs
                .into_iter()
                .zip(contents)
                .map(|(spec, content)| {
                    let content = content
                        .as_str()
                        .context("Invalid browser tab response: expected text")?;
                    size = size.saturating_add(content.len());
                    ensure!(size <= 40_000, "AI input exceeds 40000 bytes");
                    Ok((spec, content.to_owned()))
                })
                .collect::<Result<Vec<_>>>()?
        };
        let instruction = self.prepared.render_ai_with_browser(
            values,
            clock.as_ref(),
            clipboard.as_deref(),
            selection,
            &captures,
        )?;
        self.prompt = Some(ai::prompt(
            field(&self.form, "command").as_str().unwrap_or("ask"),
            &instruction,
            field(&self.form, "input").as_str().unwrap_or(""),
        )?);
        Ok(())
    }

    pub fn preview_view(&self) -> Result<Value> {
        let prompt = self.prompt.as_ref().context("AI preview unavailable")?;
        // A fence longer than any run in the prompt keeps its contents literal.
        let max_run = prompt.split(|c| c != '`').map(str::len).max().unwrap_or(0);
        let fence = "`".repeat(max_run.max(2) + 1);
        let documents: Vec<ai::Document> = serde_json::from_value(self.form["documents"].clone())?;
        let attachment_preview = documents
            .iter()
            .enumerate()
            .map(|(index, doc)| {
                format!(
                    "D{}: {} ({} bytes)\n{}",
                    index + 1,
                    doc.name,
                    doc.text.len(),
                    doc.text.chars().take(240).collect::<String>()
                )
            })
            .collect::<Vec<_>>()
            .join("\n\n");
        let t = crate::i18n::text;
        let metadata = format!(
            "{}: {}\n{}: {}\n{}: {}\n{}: {}",
            t("Model"),
            self.settings.model,
            t("Tools"),
            t(if field(&self.form, "tools").as_bool().unwrap_or(false) {
                "Enabled"
            } else {
                "Disabled"
            }),
            t("Conversation"),
            t(if self.form["conversationId"].is_string() {
                "Continuing sends previous messages"
            } else {
                "New conversation"
            }),
            t("Attachments"),
            if attachment_preview.is_empty() {
                t("None")
            } else {
                attachment_preview
            }
        );
        let metadata_fence = "`".repeat(
            metadata
                .split(|c| c != '`')
                .map(str::len)
                .max()
                .unwrap_or(0)
                .max(2)
                + 1,
        );
        Ok(json!({"kind":"detail","xcastLocalAI":true,"markdown":format!("{}\n\n{metadata_fence}\n{metadata}\n{metadata_fence}\n\n{fence}\n{prompt}\n{fence}", crate::i18n::text("Review the exact prompt before sending.")),
            "actions":[{"id":"local-send-preview","title":crate::i18n::text("Send Preview")},{"id":"local-back","title":crate::i18n::text("Back") }]}))
    }
}

pub fn field<'a>(view: &'a Value, id: &str) -> &'a Value {
    view["fields"]
        .as_array()
        .and_then(|fields| fields.iter().find(|field| field["id"] == id))
        .map(|field| &field["value"])
        .unwrap_or(&Value::Null)
}

pub fn set_field(view: &mut Value, id: &str, value: Value) {
    if let Some(field) = view["fields"]
        .as_array_mut()
        .and_then(|fields| fields.iter_mut().find(|field| field["id"] == id))
    {
        field["value"] = value;
    }
}

pub fn attach(view: &mut Value, docs: Vec<ai::Document>) {
    let preview = docs
        .iter()
        .enumerate()
        .map(|(index, document)| {
            format!(
                "D{}: {} ({} bytes)\n{}",
                index + 1,
                document.name,
                document.text.len(),
                document.text.chars().take(240).collect::<String>()
            )
        })
        .collect::<Vec<_>>()
        .join("\n\n");
    view["documents"] = json!(docs);
    if let Some(field) = view["fields"]
        .as_array_mut()
        .and_then(|fields| fields.iter_mut().find(|field| field["id"] == "attachments"))
    {
        field["text"] = if preview.is_empty() {
            crate::i18n::text("No attachments. Choose text files using the action menu.")
        } else {
            preview
        }
        .into();
    }
}

pub fn settings(_view: &Value) -> Result<ai::Settings> {
    let (settings, _) = ai::resolve_active_settings()?;
    ai::validate(&settings)?;
    Ok(settings)
}

fn filter_actions(t: fn(&str) -> String) -> Vec<Value> {
    vec![
        json!({"id": "filter-active", "title": t("Show Active Conversations")}),
        json!({"id": "filter-pinned", "title": t("Show Pinned Conversations")}),
        json!({"id": "filter-archived", "title": t("Show Archived Conversations")}),
        json!({"id": "filter-trash", "title": t("Show Recently Deleted (60d)")}),
    ]
}

fn history_global_actions(history: &History) -> Value {
    let t = crate::i18n::text;
    let mut list = vec![
        json!({"id": "open-floating-chat", "title": t("Open Floating AI Chat")}),
        json!({"id": "new-ai", "title": t("New Conversation…")}),
        json!({"id": "new-saas-ai", "title": t("New Team AI Conversation…")}),
        json!({"id": "open-library", "title": t("Saved AI Commands")}),
        json!({"id": "open-profiles", "title": t("AI Providers & Models")}),
    ];
    list.extend(filter_actions(t));
    list.push(json!({"id": "private-ai", "title": t(if history.is_private() { "Enable Conversation History" } else { "Use AI Without Saving History" })}));
    list.push(json!({"id": "clear-ai", "title": t("Clear All AI History")}));
    json!(list)
}

pub fn view(history: &History, id: &str, running: bool) -> Result<Value> {
    let t = crate::i18n::text;
    let chat = history.get(id)?;
    let transcript = chat
        .messages
        .iter()
        .map(|message| {
            format!(
                "### {}\n\n{}",
                t(if message.role == "user" {
                    "You"
                } else {
                    "Assistant"
                }),
                message.content
            )
        })
        .collect::<Vec<_>>()
        .join("\n\n");
    let disclaimer = t(if !chat.protocol.is_empty() {
        "Continuing sends this conversation and selected attachment excerpts to the configured provider. Saved history is encrypted locally; private mode keeps new conversations in memory."
    } else if history.is_private() {
        "This conversation is kept in memory only. Continuing sends it to the selected team AI. Existing saved history is retained until you clear it."
    } else {
        "Conversations are encrypted locally with a separate Keychain key. Continuing sends this conversation to the selected team AI. You can disable saving or clear all history."
    });
    let mut header = format!(
        "{} · {}",
        t("AI Model"),
        if !chat.auto_selected_model.is_empty() && chat.auto_routing {
            format!("{} ({})", chat.auto_selected_model, t("Auto"))
        } else if chat.model.is_empty() {
            t("Server Default")
        } else {
            chat.model.clone()
        }
    );
    if !chat.reasoning_effort.is_empty() && chat.reasoning_effort != "off" {
        header.push_str(&format!(" · {}: {}", t("Reasoning Effort"), chat.reasoning_effort));
    }
    header.push_str(&format!(" · ~{} tok", chat.estimate_tokens()));
    let summary_section = if chat.compacted_summary.trim().is_empty() {
        String::new()
    } else {
        format!(
            "\n\n### {} ({})\n\n{}",
            t("Compacted Context Summary"),
            chat.compacted_turns,
            chat.compacted_summary.trim()
        )
    };
    let tools_section = if chat.tool_calls.is_empty() {
        String::new()
    } else {
        let rows = chat
            .tool_calls
            .iter()
            .map(|rec| {
                let target = rec
                    .server_name
                    .as_deref()
                    .map(|s| format!("{s}/{}", rec.tool_name))
                    .unwrap_or_else(|| rec.tool_name.clone());
                let badge = if rec.is_error { "Error" } else { "OK" };
                format!(
                    "- `{target}` ({badge}, {}ms) args: `{}`\n  > {}",
                    rec.duration_ms, rec.arguments_summary, rec.result_excerpt
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        format!("\n\n### {} ({})\n\n{}", t("Tool Calls & Results"), chat.tool_calls.len(), rows)
    };
    let mut actions = if running {
        vec![
            json!({"id": "stop-ai", "title": t("Stop Generating")}),
            json!({"id": "open-floating-chat", "title": t("Open in Floating AI Chat")}),
        ]
    } else {
        vec![
            json!({"id": "open-floating-chat", "title": t("Open in Floating AI Chat")}),
            json!({"id": "continue-ai", "title": t("Continue Conversation…")}),
            json!({"id": "retry-ai", "title": t("Retry Last Reply")}),
            json!({"id": "copy-ai", "title": t("Copy Answer")}),
            json!({"id": "paste-ai", "title": t("Insert Answer")}),
            json!({"id": "compact-ai", "title": t("Compact Context")}),
            json!({"id": "pin-ai", "title": t(if chat.pinned { "Unpin Conversation" } else { "Pin Conversation" })}),
            json!({"id": "archive-ai", "title": t(if chat.archived { "Unarchive Conversation" } else { "Archive Conversation" })}),
            json!({"id": "export-ai", "title": t("Copy Markdown Transcript")}),
            json!({"id": "ai-history", "title": t("Conversations")}),
            json!({"id": "delete-ai", "title": t(if chat.is_trashed() { "Delete Permanently" } else { "Move to Trash" })}),
        ]
    };
    if chat.is_trashed() && !running {
        actions.insert(0, json!({"id": "restore-ai", "title": t("Restore Conversation")}));
    }
    if !chat.agent_id.is_empty() {
        header.push_str(&format!(" · {}: {}", t("Agent"), chat.agent_id));
    }
    if !chat.project_id.is_empty() {
        header.push_str(&format!(" · {}: {}", t("Project"), chat.project_id));
    }
    Ok(json!({
        "kind": "detail",
        "xcastAi": id,
        "markdown": format!("{header}\n\n{disclaimer}{summary_section}{tools_section}\n\n{transcript}"),
        "actions": actions
    }))
}

pub fn list(history: &History) -> Value {
    list_filtered(history, ConversationFilter::Active, "")
}

pub fn list_filtered(history: &History, filter: ConversationFilter, query: &str) -> Value {
    let t = crate::i18n::text;
    if let Some(error) = history.load_error() {
        return json!({
            "kind": "detail",
            "markdown": format!(
                "{}\n\n{error}",
                t("AI history could not be read. The original file has been preserved; repair or move it and restart XCast.")
            ),
            "xcastAiHistory": true,
            "actions": history_global_actions(history)
        });
    }
    let now = ai_history::unix_now();
    let filter_name = match filter {
        ConversationFilter::Active => "active",
        ConversationFilter::Pinned => "pinned",
        ConversationFilter::Archived => "archived",
        ConversationFilter::Trash => "trash",
    };
    let items = history
        .filtered(filter, query)
        .into_iter()
        .map(|chat| {
            let prefix = if chat.pinned { "★ " } else { "" };
            let title = format!("{prefix}{}", chat.display_title());
            let mut subtitle = format!(
                "{} · {} · ~{} tok",
                if chat.team_name.is_empty() {
                    t("Team AI")
                } else {
                    chat.team_name.clone()
                },
                t(&format!("{} messages", chat.messages.len())),
                chat.estimate_tokens()
            );
            if chat.is_trashed() {
                subtitle.push_str(&format!(" · {}d", chat.days_until_purge(now)));
            }
            let mut actions = if chat.is_trashed() {
                vec![
                    json!({"id": "restore-ai", "title": t("Restore Conversation")}),
                    json!({"id": "open-ai", "title": t("Open Conversation")}),
                    json!({"id": "purge-ai", "title": t("Delete Permanently")}),
                ]
            } else {
                vec![
                    json!({"id": "open-ai", "title": t("Open Conversation")}),
                    json!({"id": "open-floating-chat", "title": t("Open in Floating AI Chat")}),
                    json!({"id": "pin-ai", "title": t(if chat.pinned { "Unpin Conversation" } else { "Pin Conversation" })}),
                    json!({"id": "archive-ai", "title": t(if chat.archived { "Unarchive Conversation" } else { "Archive Conversation" })}),
                    json!({"id": "new-ai", "title": t("New Conversation…")}),
                    json!({"id": "new-saas-ai", "title": t("New Team AI Conversation…")}),
                    json!({"id": "delete-ai", "title": t("Move to Trash")}),
                ]
            };
            actions.extend(filter_actions(t));
            actions.push(json!({"id": "private-ai", "title": t(if history.is_private() { "Enable Conversation History" } else { "Use AI Without Saving History" })}));
            actions.push(json!({"id": "clear-ai", "title": t("Clear All AI History")}));
            json!({
                "id": chat.id,
                "title": title,
                "subtitle": subtitle,
                "actions": actions
            })
        })
        .collect::<Vec<_>>();
    let empty_key = match filter {
        ConversationFilter::Active => "No conversations yet",
        ConversationFilter::Pinned => "No pinned conversations",
        ConversationFilter::Archived => "No archived conversations",
        ConversationFilter::Trash => "Trash is empty",
    };
    json!({
        "kind": "list",
        "xcastAiHistory": true,
        "xcastAiHistoryFilter": filter_name,
        "items": items,
        "empty": t(empty_key),
        "actions": history_global_actions(history)
    })
}

pub fn commands_list(commands: &[AiCommand], query: &str) -> Value {
    let t = crate::i18n::text;
    let items = ai_commands::search_commands(commands, query)
        .into_iter()
        .map(|cmd| {
            let badge = t(if cmd.builtin { "Built-in" } else { "Custom" });
            let desc = if cmd.subtitle.is_empty() {
                cmd.prompt.lines().next().unwrap_or_default().to_owned()
            } else {
                cmd.subtitle.clone()
            };
            let mut actions = vec![
                json!({"id": "run-ai-cmd", "title": t("Run AI Command")}),
                json!({"id": "new-ai-cmd", "title": t("New Saved AI Command…")}),
                json!({"id": "open-floating-chat", "title": t("Open Floating AI Chat")}),
            ];
            if !cmd.builtin {
                actions.push(json!({"id": "edit-ai-cmd", "title": t("Edit Saved AI Command…")}));
                actions.push(json!({"id": "delete-ai-cmd", "title": t("Delete Saved AI Command")}));
            }
            json!({
                "id": cmd.id,
                "title": cmd.title,
                "subtitle": format!("{badge} · {desc}"),
                "keywords": [cmd.prompt, cmd.subtitle, badge],
                "actions": actions
            })
        })
        .collect::<Vec<_>>();
    json!({
        "kind": "list",
        "xcastAiLibrary": true,
        "items": items,
        "empty": t("No saved AI commands"),
        "actions": [
            {"id": "new-ai-cmd", "title": t("New Saved AI Command…")},
            {"id": "open-floating-chat", "title": t("Open Floating AI Chat")}
        ]
    })
}

pub fn command_form(existing: Option<&AiCommand>) -> Value {
    let t = crate::i18n::text;
    json!({
        "kind": "form",
        "xcastLocalSettings": true,
        "xcastAiCommandEditor": true,
        "editingId": existing.map(|c| c.id.as_str()),
        "fields": [
            {"id": "title", "kind": "textfield", "title": t("Title"), "placeholder": t("e.g. Draft Commit Message"), "value": existing.map_or("", |c| c.title.as_str())},
            {"id": "subtitle", "kind": "textfield", "title": t("Subtitle"), "placeholder": t("Optional description"), "value": existing.map_or("", |c| c.subtitle.as_str())},
            {"id": "prompt", "kind": "textarea", "title": t("Prompt Template"), "placeholder": t("Use {selection}, {clipboard}, {argument}…"), "value": existing.map_or("", |c| c.prompt.as_str())},
            {"id": "reasoning", "kind": "dropdown", "title": t("Reasoning Effort"), "value": existing.map_or("off", |c| c.reasoning_effort.as_str()), "options": reasoning_options(t)},
            {"id": "tools", "kind": "checkbox", "title": t("Tool Permission"), "label": t("Allow calculator, search in attachments and read-only chat search"), "value": existing.is_some_and(|c| c.allow_tools)}
        ],
        "actions": [
            {"id": "save-ai-cmd", "title": t("Save AI Command")},
            {"id": "back-ai-library", "title": t("Saved AI Commands")}
        ]
    })
}

pub fn profiles_list(catalog: &ProviderCatalog, legacy: Option<&ai::Settings>) -> Value {
    let t = crate::i18n::text;
    let active_id = catalog.active_id.as_deref();
    let mut items: Vec<Value> = catalog
        .profiles
        .iter()
        .map(|profile| {
            let active_marker = if Some(profile.id.as_str()) == active_id {
                format!("✓ {}", profile.name)
            } else {
                profile.name.clone()
            };
            let key_state = if profile.api_key.is_empty() {
                t("No API Key")
            } else {
                t("Key Configured")
            };
            let mut subtitle = format!(
                "{} · {} · {} · {}k ctx · {key_state}",
                profile.protocol,
                profile.model,
                profile.base_url,
                profile.effective_context_window() / 1000
            );
            if !profile.fast_model.is_empty() || !profile.reasoning_model.is_empty() {
                subtitle.push_str(&format!(
                    " · Auto({}/{})",
                    if profile.fast_model.is_empty() {
                        "-"
                    } else {
                        profile.fast_model.as_str()
                    },
                    if profile.reasoning_model.is_empty() {
                        "-"
                    } else {
                        profile.reasoning_model.as_str()
                    }
                ));
            }
            json!({
                "id": profile.id,
                "title": active_marker,
                "subtitle": subtitle,
                "keywords": [profile.name, profile.protocol, profile.model, profile.base_url],
                "actions": [
                    {"id": "activate-ai-profile", "title": t("Set Active Provider")},
                    {"id": "edit-ai-profile", "title": t("Edit AI Profile…")},
                    {"id": "new-ai-profile", "title": t("New AI Profile…")},
                    {"id": "add-ollama-profile", "title": t("Add Ollama Local Preset")},
                    {"id": "add-lmstudio-profile", "title": t("Add LM Studio Local Preset")},
                    {"id": "add-claude-cli-profile", "title": t("Add Claude Code CLI Preset")},
                    {"id": "add-codex-cli-profile", "title": t("Add Codex CLI Preset")},
                    {"id": "delete-ai-profile", "title": t("Delete AI Profile")},
                    {"id": "open-floating-chat", "title": t("Open Floating AI Chat")}
                ]
            })
        })
        .collect();
    if let Some(settings) = legacy.filter(|s| !s.base_url.trim().is_empty()) {
        items.push(json!({
            "id": "__legacy__",
            "title": format!("{}ai-provider.json", if catalog.active_profile().is_none() { "✓ " } else { "" }),
            "subtitle": format!("{} · {} · {}", settings.protocol, settings.model, settings.base_url),
            "keywords": ["legacy", "ai-provider.json", settings.protocol, settings.model, settings.base_url],
            "actions": [
                {"id": "new-ai-profile", "title": t("New AI Profile…")},
                {"id": "add-ollama-profile", "title": t("Add Ollama Local Preset")},
                {"id": "add-lmstudio-profile", "title": t("Add LM Studio Local Preset")},
                {"id": "add-claude-cli-profile", "title": t("Add Claude Code CLI Preset")},
                {"id": "add-codex-cli-profile", "title": t("Add Codex CLI Preset")},
                {"id": "open-floating-chat", "title": t("Open Floating AI Chat")}
            ]
        }));
    }
    json!({
        "kind": "list",
        "xcastAiProfiles": true,
        "items": items,
        "empty": t("No AI provider profiles configured yet"),
        "actions": [
            {"id": "new-ai-profile", "title": t("New AI Profile…")},
            {"id": "add-ollama-profile", "title": t("Add Ollama Local Preset")},
            {"id": "add-lmstudio-profile", "title": t("Add LM Studio Local Preset")},
            {"id": "add-claude-cli-profile", "title": t("Add Claude Code CLI Preset")},
            {"id": "add-codex-cli-profile", "title": t("Add Codex CLI Preset")},
            {"id": "open-floating-chat", "title": t("Open Floating AI Chat")}
        ]
    })
}

pub fn profile_form(existing: Option<&ProviderProfile>) -> Value {
    let t = crate::i18n::text;
    json!({
        "kind": "form",
        "xcastLocalSettings": true,
        "xcastAiProfileEditor": true,
        "editingId": existing.map(|p| p.id.as_str()),
        "fields": [
            {"id": "name", "kind": "textfield", "title": t("Profile Name"), "placeholder": "OpenAI / Ollama Local", "value": existing.map_or("", |p| p.name.as_str())},
            {"id": "protocol", "kind": "dropdown", "title": t("Protocol"), "value": existing.map_or("openai", |p| p.protocol.as_str()), "options": [
                {"value": "openai", "title": "OpenAI Compatible"},
                {"value": "anthropic", "title": "Anthropic"},
                {"value": "claude-cli", "title": t("Claude Code CLI (Local Subscription)")},
                {"value": "codex-cli", "title": t("Codex CLI (Local Subscription)")}
            ]},
            {"id": "base_url", "kind": "textfield", "title": t("Base URL"), "placeholder": "https://api.openai.com/v1 or http://127.0.0.1:11434/v1", "value": existing.map_or("https://api.openai.com/v1", |p| p.base_url.as_str())},
            {"id": "model", "kind": "textfield", "title": t("Default Model"), "placeholder": "gpt-4o or llama3.2", "value": existing.map_or("", |p| p.model.as_str())},
            // Credential value is never echoed back into UI JSON; blank preserves existing saved key.
            {"id": "credential", "kind": "textfield", "title": t("API Key (leave blank to keep existing)"), "placeholder": "Optional for localhost Ollama/LM Studio", "value": ""},
            {"id": "fast_model", "kind": "textfield", "title": t("Fast Model (Auto Routing)"), "placeholder": "Optional · e.g. gpt-4o-mini", "value": existing.map_or("", |p| p.fast_model.as_str())},
            {"id": "reasoning_model", "kind": "textfield", "title": t("Reasoning Model (Auto Routing)"), "placeholder": "Optional · e.g. o3-mini", "value": existing.map_or("", |p| p.reasoning_model.as_str())},
            {"id": "default_reasoning", "kind": "dropdown", "title": t("Default Reasoning Effort"), "value": existing.map_or("off", |p| p.default_reasoning.as_str()), "options": reasoning_options(t)}
        ],
        "actions": [
            {"id": "save-ai-profile", "title": t("Save AI Profile")},
            {"id": "back-ai-profiles", "title": t("AI Providers & Models")}
        ]
    })
}

pub use xcast_core::ai_workspace::compose_workspace_context;

pub fn mcp_servers_view(servers: &[McpServerConfig], approvals: &McpApprovalStore) -> Value {
    let t = crate::i18n::text;
    let items = servers
        .iter()
        .map(|srv| {
            let approved_count = approvals.approved.get(&srv.name).map_or(0, Vec::len);
            let cached_count = approvals.cached_tools.get(&srv.name).map_or(0, Vec::len);
            let loc = srv
                .url
                .as_deref()
                .or(srv.command.as_deref())
                .unwrap_or("configured");
            let mut actions = vec![
                json!({"id": "discover", "title": t("Discover Tools")}),
                json!({"id": "add-stdio", "title": t("Add Stdio MCP Server…")}),
                json!({"id": "add-http", "title": t("Add HTTP MCP Server…")}),
                json!({"id": "export", "title": t("Export Standard Config")}),
            ];
            if srv.transport != "stdio" {
                actions.push(json!({"id": "oauth-pkce", "title": t("OAuth PKCE Connect…")}));
                actions.push(json!({"id": "oauth-disconnect", "title": t("Disconnect OAuth")}));
            }
            if approved_count > 0 {
                actions.push(json!({"id": "revoke-server", "title": t("Revoke All Approvals on Server")}));
            }
            actions.push(json!({"id": "remove", "title": t("Remove")}));
            json!({
                "id": srv.name,
                "title": srv.name,
                "subtitle": format!("{} · {loc} · {} cached · {} approved", srv.transport, cached_count, approved_count),
                "source": srv.source.clone().unwrap_or_else(|| mcp::user_servers_path().to_string_lossy().into_owned()),
                "keywords": [srv.name, srv.transport, loc],
                "actions": actions
            })
        })
        .collect::<Vec<_>>();
    json!({
        "kind": "list",
        "xcastMcp": true,
        "items": items,
        "actions": [
            {"id": "add-stdio", "title": t("Add Stdio MCP Server…")},
            {"id": "add-http", "title": t("Add HTTP MCP Server…")},
            {"id": "export", "title": t("Export Standard Config")}
        ],
        "empty": t("No MCP servers installed")
    })
}

pub fn mcp_oauth_form(server_name: &str, pkce: &mcp::McpOAuthPkce) -> Value {
    let t = crate::i18n::text;
    json!({
        "kind": "form",
        "xcastLocalSettings": true,
        "fields": [
            {"id": "client_id", "kind": "textfield", "title": t("OAuth Client ID"), "placeholder": "mcp-client", "value": ""},
            {"id": "authorize_url", "kind": "textfield", "title": t("Authorize URL"), "placeholder": "https://example.com/oauth/authorize", "value": ""},
            {"id": "token_url", "kind": "textfield", "title": t("Token URL"), "placeholder": "https://example.com/oauth/token", "value": ""},
            {"id": "redirect_uri", "kind": "textfield", "title": t("Redirect URI"), "placeholder": "http://127.0.0.1:8765/callback", "value": "http://127.0.0.1:8765/callback"},
            {"id": "scopes", "kind": "textfield", "title": t("Scopes (space-separated)"), "placeholder": "read", "value": ""},
            {"id": "code", "kind": "textfield", "title": t("Authorization Code (paste after browser login)"), "placeholder": "", "value": ""},
            {"id": "returned_state", "kind": "textfield", "title": t("State Parameter"), "placeholder": &pkce.state, "value": &pkce.state},
            {"kind": "description", "title": t("PKCE S256 Server"), "text": format!("{server_name} · S256 verifier active · tokens stored in 0600 file")}
        ],
        "actions": [
            {"id": "open-auth-url", "title": t("Open OAuth Authorize URL in Browser")},
            {"id": "exchange-code", "title": t("Exchange Code & Save Token")},
            {"id": "back-mcp", "title": t("Back to MCP Servers")}
        ]
    })
}

pub fn mcp_tools_list(server_name: &str, tools: &[McpToolInfo], approvals: &McpApprovalStore) -> Value {
    let t = crate::i18n::text;
    let items = tools
        .iter()
        .map(|tool| {
            let is_approved = mcp::is_tool_approved(approvals, server_name, &tool.name);
            let title = if is_approved {
                format!("✓ {}", tool.name)
            } else {
                tool.name.clone()
            };
            let state = t(if is_approved { "Approved for AI" } else { "Not Approved" });
            let desc = if tool.description.is_empty() {
                t("No description provided")
            } else {
                tool.description.clone()
            };
            json!({
                "id": tool.name,
                "title": title,
                "subtitle": format!("{state} · {desc}"),
                "keywords": [tool.name, desc, state],
                "actions": [
                    {"id": "toggle-approve", "title": t(if is_approved { "Revoke Tool Approval" } else { "Approve Tool Execution" })},
                    {"id": "revoke-all", "title": t("Revoke All Approvals on Server")},
                    {"id": "back-mcp", "title": t("Back to MCP Servers")}
                ]
            })
        })
        .collect::<Vec<_>>();
    json!({
        "kind": "list",
        "xcastMcpTools": server_name,
        "items": items,
        "empty": t("No tools advertised by this MCP server"),
        "actions": [
            {"id": "revoke-all", "title": t("Revoke All Approvals on Server")},
            {"id": "back-mcp", "title": t("Back to MCP Servers")}
        ]
    })
}

pub fn mcp_server_form(is_http: bool) -> Value {
    let t = crate::i18n::text;
    let fields = if is_http {
        json!([
            {"id": "name", "kind": "textfield", "title": t("Server Name"), "placeholder": "local-mcp", "value": ""},
            {"id": "transport", "kind": "dropdown", "title": t("Transport"), "value": "streamable_http", "options": [
                {"value": "streamable_http", "title": "Streamable HTTP"},
                {"value": "http", "title": "HTTP JSON-RPC"},
                {"value": "sse", "title": "SSE"}
            ]},
            {"id": "url", "kind": "textfield", "title": t("Endpoint URL"), "placeholder": "https://... or http://127.0.0.1:8080/mcp", "value": ""},
            {"id": "headers", "kind": "textfield", "title": t("Headers (optional, KEY=VAL, ...)"), "placeholder": "Authorization=Bearer ...", "value": ""},
            {"id": "description", "kind": "textfield", "title": t("Description"), "placeholder": t("Optional description"), "value": ""}
        ])
    } else {
        json!([
            {"id": "name", "kind": "textfield", "title": t("Server Name"), "placeholder": "filesystem", "value": ""},
            {"id": "command", "kind": "textfield", "title": t("Command"), "placeholder": "npx / python3 / /path/to/bin", "value": ""},
            {"id": "args", "kind": "textfield", "title": t("Arguments (space-separated)"), "placeholder": "-y @modelcontextprotocol/server-memory", "value": ""},
            {"id": "env", "kind": "textfield", "title": t("Environment (optional, KEY=VAL, ...)"), "placeholder": "KEY=value", "value": ""},
            {"id": "description", "kind": "textfield", "title": t("Description"), "placeholder": t("Optional description"), "value": ""}
        ])
    };
    json!({
        "kind": "form",
        "xcastLocalSettings": true,
        "xcastMcpEditor": is_http,
        "fields": fields,
        "actions": [
            {"id": "save-mcp-server", "title": t("Save MCP Server")},
            {"id": "back-mcp", "title": t("Back to MCP Servers")}
        ]
    })
}

pub fn agents_list(agents: &[AiAgent]) -> Value {
    let t = crate::i18n::text;
    let items = agents
        .iter()
        .map(|agent| {
            let badge = t(if agent.builtin { "Built-in" } else { "Custom" });
            let mcp_note = if agent.allowed_mcp_servers.is_empty() {
                t("No MCP servers")
            } else {
                format!("MCP: {}", agent.allowed_mcp_servers.join(", "))
            };
            let mut actions = vec![
                json!({"id": "chat-with-agent", "title": t("Open Floating AI Chat with Agent")}),
                json!({"id": "new-ai-agent", "title": t("New AI Agent…")}),
            ];
            if !agent.builtin {
                actions.push(json!({"id": "edit-ai-agent", "title": t("Edit AI Agent…")}));
                actions.push(json!({"id": "delete-ai-agent", "title": t("Delete AI Agent")}));
            }
            json!({
                "id": agent.id,
                "title": agent.name,
                "subtitle": format!("{badge} · {} · {} · {mcp_note}", agent.reasoning_effort.label(), agent.description),
                "keywords": [agent.name, agent.description, agent.instructions, badge],
                "actions": actions
            })
        })
        .collect::<Vec<_>>();
    json!({
        "kind": "list",
        "xcastAiAgents": true,
        "items": items,
        "empty": t("No AI agents configured"),
        "actions": [
            {"id": "new-ai-agent", "title": t("New AI Agent…")},
            {"id": "open-floating-chat", "title": t("Open Floating AI Chat")}
        ]
    })
}

pub fn agent_form(existing: Option<&AiAgent>) -> Value {
    let t = crate::i18n::text;
    json!({
        "kind": "form",
        "xcastLocalSettings": true,
        "xcastAiAgentEditor": true,
        "fields": [
            {"id": "name", "kind": "textfield", "title": t("Agent Name"), "placeholder": "Code Security Reviewer", "value": existing.map_or("", |a| a.name.as_str())},
            {"id": "description", "kind": "textfield", "title": t("Description"), "placeholder": t("Optional description"), "value": existing.map_or("", |a| a.description.as_str())},
            {"id": "instructions", "kind": "textarea", "title": t("Instructions"), "placeholder": "System role instructions for this agent…", "value": existing.map_or("", |a| a.instructions.as_str())},
            {"id": "reasoning", "kind": "dropdown", "title": t("Reasoning Effort"), "value": existing.map_or("off", |a| a.reasoning_effort.as_str()), "options": reasoning_options(t)},
            {"id": "allow_builtin_tools", "kind": "checkbox", "title": t("Built-in Tools"), "label": t("Allow calculator, document and conversation search tools"), "value": existing.is_some_and(|a| a.allow_builtin_tools)},
            {"id": "allow_web_fetch", "kind": "checkbox", "title": t("Safe Web Fetch"), "label": t("Allow SSRF-guarded read-only HTTPS page excerpt fetch"), "value": existing.is_some_and(|a| a.allow_web_fetch)},
            {"id": "memory_enabled", "kind": "checkbox", "title": t("Use AI Memory"), "label": t("Include user memory & personalization when history is non-private"), "value": existing.is_none_or(|a| a.memory_enabled)},
            {"id": "mcp_servers", "kind": "textfield", "title": t("Allowed MCP Servers (comma-separated)"), "placeholder": "Optional · empty = none", "value": existing.map(|a| a.allowed_mcp_servers.join(", ")).unwrap_or_default()}
        ],
        "actions": [
            {"id": "save-ai-agent", "title": t("Save AI Agent")},
            {"id": "back-ai-agents", "title": t("AI Agents")}
        ]
    })
}

pub fn projects_list(projects: &[AiProject]) -> Value {
    let t = crate::i18n::text;
    let items = projects
        .iter()
        .map(|p| {
            json!({
                "id": p.id,
                "title": p.name,
                "subtitle": format!("{} files · {}", p.files.len(), if p.description.is_empty() { p.instructions.lines().next().unwrap_or_default() } else { p.description.as_str() }),
                "keywords": [p.name, p.description, p.instructions],
                "actions": [
                    {"id": "chat-with-project", "title": t("Open Floating AI Chat in Project")},
                    {"id": "attach-project-files", "title": t("Attach Project Files…")},
                    {"id": "edit-ai-project", "title": t("Edit AI Project…")},
                    {"id": "clear-project-files", "title": t("Clear Project Files")},
                    {"id": "new-ai-project", "title": t("New AI Project…")},
                    {"id": "delete-ai-project", "title": t("Delete AI Project")}
                ]
            })
        })
        .collect::<Vec<_>>();
    json!({
        "kind": "list",
        "xcastAiProjects": true,
        "items": items,
        "empty": t("No AI projects yet"),
        "actions": [
            {"id": "new-ai-project", "title": t("New AI Project…")},
            {"id": "open-floating-chat", "title": t("Open Floating AI Chat")}
        ]
    })
}

pub fn project_form(existing: Option<&AiProject>, agents: &[AiAgent]) -> Value {
    let t = crate::i18n::text;
    let mut agent_options = vec![json!({"value": "", "title": t("None")})];
    agent_options.extend(
        agents
            .iter()
            .map(|a| json!({"value": a.id, "title": a.name})),
    );
    json!({
        "kind": "form",
        "xcastLocalSettings": true,
        "xcastAiProjectEditor": true,
        "fields": [
            {"id": "name", "kind": "textfield", "title": t("Project Name"), "placeholder": "Q4 Launch Plan", "value": existing.map_or("", |p| p.name.as_str())},
            {"id": "description", "kind": "textfield", "title": t("Description"), "placeholder": t("Optional description"), "value": existing.map_or("", |p| p.description.as_str())},
            {"id": "instructions", "kind": "textarea", "title": t("Instructions"), "placeholder": "Scoped instructions applied to chats in this project…", "value": existing.map_or("", |p| p.instructions.as_str())},
            {"id": "agent_id", "kind": "dropdown", "title": t("Default Agent"), "value": existing.and_then(|p| p.agent_id.as_deref()).unwrap_or(""), "options": agent_options}
        ],
        "actions": [
            {"id": "save-ai-project", "title": t("Save AI Project")},
            {"id": "back-ai-projects", "title": t("AI Projects")}
        ]
    })
}

pub fn memory_list(store: &MemoryStore) -> Value {
    let t = crate::i18n::text;
    let toggle_label = t(if store.enabled {
        "Disable AI Memory"
    } else {
        "Enable AI Memory"
    });
    let mut items = Vec::new();
    for item in &store.items {
        let prefix = if item.pinned { "★ " } else { "" };
        items.push(json!({
            "id": item.id,
            "title": format!("{prefix}{}", item.content),
            "subtitle": if item.category.is_empty() { t("Memory") } else { item.category.clone() },
            "keywords": [item.content, item.category],
            "actions": [
                {"id": "add-ai-memory", "title": t("Add Memory Fact…")},
                {"id": "edit-ai-personalization", "title": t("Edit Personalization…")},
                {"id": "toggle-ai-memory", "title": toggle_label},
                {"id": "delete-ai-memory", "title": t("Delete Memory Fact")},
                {"id": "clear-ai-memory", "title": t("Clear All Memories")}
            ]
        }));
    }
    json!({
        "kind": "list",
        "xcastAiMemory": true,
        "items": items,
        "empty": if store.personalization.is_empty() {
            t("No AI memories saved yet")
        } else {
            format!("{} ({}): {}", t("Personalization"), t(if store.enabled { "Enabled" } else { "Disabled" }), store.personalization)
        },
        "actions": [
            {"id": "add-ai-memory", "title": t("Add Memory Fact…")},
            {"id": "edit-ai-personalization", "title": t("Edit Personalization…")},
            {"id": "toggle-ai-memory", "title": toggle_label},
            {"id": "clear-ai-memory", "title": t("Clear All Memories")}
        ]
    })
}

pub fn memory_item_form() -> Value {
    let t = crate::i18n::text;
    json!({
        "kind": "form",
        "xcastLocalSettings": true,
        "xcastAiMemoryItemEditor": true,
        "fields": [
            {"id": "content", "kind": "textarea", "title": t("Memory Fact"), "placeholder": "e.g. Prefer Rust 2021 idioms and concise replies", "value": ""},
            {"id": "category", "kind": "textfield", "title": t("Category"), "placeholder": "preferences / context", "value": "preferences"},
            {"id": "pinned", "kind": "checkbox", "title": t("Pin"), "label": t("Prioritize this memory within context budget"), "value": true}
        ],
        "actions": [
            {"id": "save-ai-memory-item", "title": t("Save Memory Fact")},
            {"id": "back-ai-memory", "title": t("AI Memory & Personalization")}
        ]
    })
}

pub fn personalization_form(current: &str) -> Value {
    let t = crate::i18n::text;
    json!({
        "kind": "form",
        "xcastLocalSettings": true,
        "xcastAiPersonalizationEditor": true,
        "fields": [
            {"id": "personalization", "kind": "textarea", "title": t("Personalization Instructions"), "placeholder": "Tone, output format, or coding style preferences…", "value": current}
        ],
        "actions": [
            {"id": "save-ai-personalization", "title": t("Save Personalization")},
            {"id": "back-ai-memory", "title": t("AI Memory & Personalization")}
        ]
    })
}

pub fn skills_list(skills: &[AiSkill], skills_dir: &Path) -> Value {
    let t = crate::i18n::text;
    let items = skills
        .iter()
        .map(|s| {
            let state = t(if s.enabled { "Enabled" } else { "Disabled" });
            json!({
                "id": s.slug,
                "title": format!("@{} · {}", s.slug, s.name),
                "subtitle": format!("{state} · {}", if s.description.is_empty() { s.content.lines().next().unwrap_or_default() } else { s.description.as_str() }),
                "keywords": [s.slug, s.name, s.description],
                "actions": [
                    {"id": "view-ai-skill", "title": t("Inspect Skill")},
                    {"id": "toggle-ai-skill", "title": t(if s.enabled { "Disable Skill" } else { "Enable Skill" })},
                    {"id": "open-skills-folder", "title": t("Open Skills Folder")},
                    {"id": "open-floating-chat", "title": t("Open Floating AI Chat")}
                ]
            })
        })
        .collect::<Vec<_>>();
    json!({
        "kind": "list",
        "xcastAiSkills": true,
        "items": items,
        "empty": format!("{} ({})", t("No .md skill files found in folder"), skills_dir.display()),
        "actions": [
            {"id": "open-skills-folder", "title": t("Open Skills Folder")},
            {"id": "open-floating-chat", "title": t("Open Floating AI Chat")}
        ]
    })
}

pub fn skill_detail(skill: &AiSkill) -> Value {
    let t = crate::i18n::text;
    json!({
        "kind": "detail",
        "xcastAiSkillDetail": skill.slug,
        "markdown": format!("# @{} · {}\n\n- {}: `{}`\n- {}: {}\n\n---\n\n{}", skill.slug, skill.name, t("File"), skill.source_path.display(), t("Status"), t(if skill.enabled { "Enabled" } else { "Disabled" }), skill.content),
        "actions": [
            {"id": "toggle-ai-skill", "title": t(if skill.enabled { "Disable Skill" } else { "Enable Skill" })},
            {"id": "back-ai-skills", "title": t("AI Skills")}
        ]
    })
}

pub fn automations_list(automations: &[AiAutomation], runs: &[AutomationRunRecord]) -> Value {
    let t = crate::i18n::text;
    let items = automations
        .iter()
        .map(|a| {
            let state = t(if a.enabled { "Enabled" } else { "Disabled" });
            let run_count = runs.iter().filter(|r| r.automation_id == a.id).count();
            json!({
                "id": a.id,
                "title": a.name,
                "subtitle": format!("{state} · {} · {} · {run_count} runs", a.schedule.describe(), a.last_status),
                "keywords": [a.name, a.prompt, a.last_status],
                "actions": [
                    {"id": "run-ai-automation", "title": t("Run Automation Now")},
                    {"id": "toggle-ai-automation", "title": t(if a.enabled { "Disable Automation" } else { "Enable Automation" })},
                    {"id": "new-ai-automation", "title": t("New AI Automation…")},
                    {"id": "edit-ai-automation", "title": t("Edit AI Automation…")},
                    {"id": "view-automation-runs", "title": t("View Run History")},
                    {"id": "delete-ai-automation", "title": t("Delete AI Automation")}
                ]
            })
        })
        .collect::<Vec<_>>();
    json!({
        "kind": "list",
        "xcastAiAutomations": true,
        "items": items,
        "empty": t("No AI automations scheduled"),
        "actions": [
            {"id": "new-ai-automation", "title": t("New AI Automation…")},
            {"id": "view-automation-runs", "title": t("View Run History")}
        ]
    })
}

pub fn automation_runs_list(runs: &[AutomationRunRecord]) -> Value {
    let t = crate::i18n::text;
    let items = runs
        .iter()
        .map(|r| {
            let badge = if r.success { "✓" } else { "✗" };
            let detail = r.error.as_deref().unwrap_or(&r.summary);
            let mut action_vals = Vec::new();
            if r.conversation_id.is_some() {
                action_vals.push(json!({"id": "open-automation-run-chat", "title": t("Open Output Conversation")}));
            }
            action_vals.push(json!({"id": "back-ai-automations", "title": t("Back to AI Automations")}));
            json!({
                "id": r.conversation_id.clone().unwrap_or_else(|| r.id.clone()),
                "conversationId": r.conversation_id,
                "title": format!("{badge} {}", r.automation_name),
                "subtitle": detail,
                "actions": action_vals
            })
        })
        .collect::<Vec<_>>();
    json!({
        "kind": "list",
        "xcastAiAutomationRuns": true,
        "items": items,
        "empty": t("No automation runs recorded yet"),
        "actions": [
            {"id": "back-ai-automations", "title": t("Back to AI Automations")}
        ]
    })
}

pub fn automation_form(existing: Option<&AiAutomation>, agents: &[AiAgent], projects: &[AiProject]) -> Value {
    let t = crate::i18n::text;
    let (kind_val, spec_val) = match existing.map(|a| &a.schedule) {
        Some(ai_workspace::AutomationSchedule::Hourly { minute }) => ("hourly", format!("{minute}")),
        Some(ai_workspace::AutomationSchedule::Daily { hour, minute }) => ("daily", format!("{hour:02}:{minute:02}")),
        Some(ai_workspace::AutomationSchedule::Once { run_at_unix }) => ("once", format!("{run_at_unix}")),
        None => ("daily", "09:00".into()),
    };
    let mut agent_options = vec![json!({"value": "", "title": t("None")})];
    agent_options.extend(agents.iter().map(|a| json!({"value": a.id, "title": a.name})));
    let mut project_options = vec![json!({"value": "", "title": t("None")})];
    project_options.extend(projects.iter().map(|p| json!({"value": p.id, "title": p.name})));
    json!({
        "kind": "form",
        "xcastLocalSettings": true,
        "xcastAiAutomationEditor": true,
        "fields": [
            {"id": "name", "kind": "textfield", "title": t("Automation Name"), "placeholder": "Morning Summary", "value": existing.map_or("", |a| a.name.as_str())},
            {"id": "prompt", "kind": "textarea", "title": t("Prompt"), "placeholder": "Prompt executed on schedule…", "value": existing.map_or("", |a| a.prompt.as_str())},
            {"id": "schedule_kind", "kind": "dropdown", "title": t("Schedule"), "value": kind_val, "options": [
                {"value": "daily", "title": t("Daily (HH:MM)")},
                {"value": "hourly", "title": t("Hourly (minute 0–59)")},
                {"value": "once", "title": t("Once (+Xm/+Xh or Unix ts)")}
            ]},
            {"id": "schedule_value", "kind": "textfield", "title": t("Schedule Time"), "placeholder": "09:00 or 15 or +30m", "value": spec_val},
            {"id": "agent_id", "kind": "dropdown", "title": t("Agent"), "value": existing.and_then(|a| a.agent_id.as_deref()).unwrap_or(""), "options": agent_options},
            {"id": "project_id", "kind": "dropdown", "title": t("Project"), "value": existing.and_then(|a| a.project_id.as_deref()).unwrap_or(""), "options": project_options},
            {"id": "allow_tools", "kind": "checkbox", "title": t("Tool Permission"), "label": t("Allow approved tools and read-only builtins"), "value": existing.is_some_and(|a| a.allow_tools)},
            {"id": "enabled", "kind": "checkbox", "title": t("Enabled"), "label": t("Run automatically when due"), "value": existing.is_none_or(|a| a.enabled)}
        ],
        "actions": [
            {"id": "save-ai-automation", "title": t("Save AI Automation")},
            {"id": "back-ai-automations", "title": t("AI Automations")}
        ]
    })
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
    ensure!(
        args.first().is_some_and(|value| value == "ask"),
        "usage: ai-provider init | models | ask [--tools] [ATTACHMENT ...] < PROMPT"
    );
    let allow_tools = args.get(1).is_some_and(|value| value == "--tools");
    let docs = documents(
        &args[if allow_tools { 2 } else { 1 }..]
            .iter()
            .map(PathBuf::from)
            .collect::<Vec<_>>(),
    )?;
    let mut input = String::new();
    std::io::stdin().take(40001).read_to_string(&mut input)?;
    let input = ai::prompt("ask", &input, "")?;
    ai::run(
        &settings,
        &[xcast_core::ai_history::Message {
            role: "user".into(),
            content: input,
        }],
        &docs,
        allow_tools,
        &ai::RunLabels {
            shared_sources: "Shared Sources",
            read_only_tool: "Read-only Tool",
        },
        || true,
        |chunk| {
            print!("{chunk}");
            std::io::stdout().flush()?;
            Ok(())
        },
    )?;
    println!();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture_settings() -> ai::Settings {
        ai::Settings {
            protocol: "openai".into(),
            base_url: "http://127.0.0.1:1234/v1".into(),
            model: "fixture".into(),
            api_key: String::new(),
        }
    }

    #[test]
    fn command_preview_snapshots_references_and_literal_input() {
        let store = xcast_core::Store::open(Path::new(":memory:")).unwrap();
        let mut child = xcast_core::Entry {
            id: "child".into(),
            kind: xcast_core::EntryKind::Snippet,
            title: "Child".into(),
            subtitle: String::new(),
            target: r#"{argument name="x"} {selection} {clipboard}"#.into(),
        };
        store.upsert(&child).unwrap();
        let mut form = super::form(&fixture_settings());
        set_field(&mut form, "prompt", r#"Use {snippet name="Child"}"#.into());
        set_field(&mut form, "input", "{clipboard}".into());
        let mut draft =
            CommandDraft::prepare(&store, form, Some("selected".into()), fixture_settings())
                .unwrap();
        child.target = "changed".into();
        store.upsert(&child).unwrap();
        let reads = std::cell::Cell::new(0);
        draft
            .preview(
                &["value".into()],
                || panic!("no clock"),
                || {
                    reads.set(reads.get() + 1);
                    Ok("copied".into())
                },
            )
            .unwrap();
        let result = draft.prompt.as_ref().unwrap();
        assert!(result.contains("value selected copied"));
        assert!(result.ends_with("<user_input>\n{clipboard}\n</user_input>"));
        assert_eq!(reads.get(), 1);
        assert!(draft.preview_view().unwrap()["markdown"]
            .as_str()
            .unwrap()
            .contains(result));
    }

    #[test]
    fn command_preview_rejects_before_context_and_clears_old_preview() {
        let store = xcast_core::Store::open(Path::new(":memory:")).unwrap();
        let mut form = super::form(&fixture_settings());
        set_field(
            &mut form,
            "prompt",
            r#"{argument options="one,two"} {date} {clipboard}"#.into(),
        );
        let mut draft =
            CommandDraft::prepare(&store, form, None, fixture_settings()).unwrap();
        let arguments = draft.argument_view().unwrap();
        assert_eq!(arguments["fields"][0]["kind"], "dropdown");
        assert_eq!(arguments["fields"][0]["options"][1]["value"], "one");
        draft.prompt = Some("stale".into());
        assert!(draft
            .preview(&["invalid".into()], || panic!("clock"), || panic!("clipboard"))
            .is_err());
        assert!(draft.prompt.is_none());
        assert!(draft.preview_view().is_err());
        let mut form = super::form(&fixture_settings());
        set_field(&mut form, "prompt", "{clipboard}".into());
        set_field(&mut form, "input", "x".repeat(40_001).into());
        assert!(CommandDraft::prepare(&store, form, None, fixture_settings()).is_err());
        let mut form = super::form(&fixture_settings());
        set_field(
            &mut form,
            "prompt",
            format!("{}{{clipboard}}", "x".repeat(39_000)).into(),
        );
        set_field(&mut form, "input", "x".repeat(2_000).into());
        let mut draft =
            CommandDraft::prepare(&store, form, None, fixture_settings()).unwrap();
        assert!(draft
            .preview(&[], || panic!("clock"), || panic!("clipboard"))
            .is_err());
    }

    #[test]
    fn browser_preview_batches_distinct_specs_and_rejects_bad_responses() {
        let store = xcast_core::Store::open(Path::new(":memory:")).unwrap();
        let mut form = super::form(&fixture_settings());
        set_field(
            &mut form,
            "prompt",
            r#"{browser-tab format="text"} {browser-tab format="text"} {browser-tab format="html"}"#
                .into(),
        );
        let mut draft =
            CommandDraft::prepare(&store, form, None, fixture_settings()).unwrap();
        draft
            .preview_with_browser(
                &[],
                || panic!("clock"),
                || panic!("clipboard"),
                |options| {
                    assert_eq!(options["requests"].as_array().unwrap().len(), 2);
                    assert_eq!(options["requests"][0]["format"], "text");
                    Ok(json!(["page", "<p>page</p>"]))
                },
            )
            .unwrap();
        let prompt = draft.prompt.as_ref().unwrap();
        assert_eq!(prompt.matches("\"\"\"page\"\"\"").count(), 2);
        assert!(prompt.contains("<p>page</p>"));
        for reply in [
            json!(["only one"]),
            json!(["page", null]),
            json!(["x".repeat(40_001), "page"]),
        ] {
            assert!(draft
                .preview_with_browser(&[], || panic!("clock"), || panic!("clipboard"), |_| Ok(reply))
                .is_err());
            assert!(draft.prompt.is_none());
        }
        let error = draft
            .preview_with_browser(
                &[],
                || panic!("clock"),
                || panic!("clipboard"),
                |_| anyhow::bail!("XCast browser extension is not connected"),
            )
            .unwrap_err();
        assert!(format!("{error:#}").contains("not connected"));
    }

    #[test]
    fn browser_preview_validates_arguments_before_capture() {
        let store = xcast_core::Store::open(Path::new(":memory:")).unwrap();
        let mut form = super::form(&fixture_settings());
        set_field(
            &mut form,
            "prompt",
            r#"{argument options="one,two"} {browser-tab}"#.into(),
        );
        let mut draft =
            CommandDraft::prepare(&store, form, None, fixture_settings()).unwrap();
        assert!(draft
            .preview_with_browser(
                &["invalid".into()],
                || panic!("clock"),
                || panic!("clipboard"),
                |_| panic!("browser capture")
            )
            .is_err());
    }

    #[test]
    fn browser_selector_is_opaque_to_template_preparation() {
        let store = xcast_core::Store::open(Path::new(":memory:")).unwrap();
        let mut form = super::form(&fixture_settings());
        let selector = "[data-value='{argument} {snippet} {clipboard} {date} {selection}']";
        set_field(
            &mut form,
            "prompt",
            format!(r#"{{browser-tab format="text" selector="{selector}"}}"#).into(),
        );
        let mut draft =
            CommandDraft::prepare(&store, form, None, fixture_settings()).unwrap();
        assert!(draft.prepared.ai_arguments().unwrap().is_empty());
        draft
            .preview_with_browser(
                &[],
                || panic!("clock"),
                || panic!("clipboard"),
                |options| {
                    assert_eq!(options["requests"][0]["cssSelector"], selector);
                    Ok(json!(["page"]))
                },
            )
            .unwrap();
    }

    #[test]
    fn too_many_browser_specs_fail_before_context_reads() {
        let store = xcast_core::Store::open(Path::new(":memory:")).unwrap();
        let mut form = super::form(&fixture_settings());
        let mut template = (0..129)
            .map(|i| format!(r#"{{browser-tab format="text" selector=".item-{i}"}}"#))
            .collect::<String>();
        template.push_str("{clipboard}");
        set_field(&mut form, "prompt", template.into());
        let mut draft =
            CommandDraft::prepare(&store, form, None, fixture_settings()).unwrap();
        let error = draft
            .preview_with_browser(
                &[],
                || panic!("clock"),
                || panic!("clipboard"),
                |_| panic!("browser capture"),
            )
            .unwrap_err();
        assert!(error.to_string().contains("128 browser requests"));
    }

    #[test]
    fn provider_form_and_profiles_never_contain_credentials() {
        let settings = ai::Settings {
            protocol: "openai".into(),
            base_url: "http://127.0.0.1:1234/v1".into(),
            model: "fixture".into(),
            api_key: "fixture-secret".into(),
        };
        let view = form(&settings).to_string();
        assert!(!view.contains("fixture-secret"));
        assert!(!view.contains("api_key"));

        let profile = ProviderProfile {
            id: "openai".into(),
            name: "OpenAI".into(),
            protocol: "openai".into(),
            base_url: "https://api.openai.com/v1".into(),
            model: "gpt-4o".into(),
            api_key: "sk-super-secret-value".into(),
            fast_model: "gpt-4o-mini".into(),
            reasoning_model: "o3-mini".into(),
            default_reasoning: ReasoningEffort::Medium,
            context_window: Some(128_000),
        };
        let catalog = ProviderCatalog {
            active_id: Some("openai".into()),
            profiles: vec![profile.clone()],
        };
        let profiles_json = profiles_list(&catalog, Some(&settings)).to_string();
        let profile_editor_json = profile_form(Some(&profile)).to_string();
        assert!(!profiles_json.contains("sk-super-secret-value"));
        assert!(!profiles_json.contains("fixture-secret"));
        assert!(!profile_editor_json.contains("sk-super-secret-value"));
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

    #[test]
    fn workspace_context_enforces_private_isolation_and_project_scoping() {
        let agent = AiAgent {
            id: "a1".into(),
            name: "Scoped".into(),
            description: String::new(),
            instructions: "Be strict".into(),
            model_override: None,
            reasoning_effort: ReasoningEffort::Medium,
            allow_builtin_tools: true,
            allow_web_fetch: false,
            allowed_mcp_servers: vec!["allowed-srv".into()],
            memory_enabled: true,
            builtin: false,
            updated_at_unix: 0,
        };
        let project = AiProject {
            id: "p1".into(),
            name: "Core".into(),
            description: String::new(),
            instructions: "Repo context".into(),
            model_override: None,
            agent_id: None,
            files: vec![ai::Document {
                name: "spec.md".into(),
                text: "project file".into(),
            }],
            updated_at_unix: 0,
        };
        let memory = MemoryStore {
            enabled: true,
            personalization: "Prefer concise diffs".into(),
            items: vec![],
        };
        let skill = AiSkill {
            slug: "audit".into(),
            name: "Audit".into(),
            description: String::new(),
            content: "Audit steps".into(),
            enabled: true,
            source_path: PathBuf::from("audit.md"),
        };
        let srv_allowed = McpServerConfig {
            name: "allowed-srv".into(),
            transport: "http".into(),
            command: None,
            args: vec![],
            env: Default::default(),
            url: Some("http://127.0.0.1:9/mcp".into()),
            headers: Default::default(),
            description: None,
            source: None,
        };
        let srv_other = McpServerConfig {
            name: "other-srv".into(),
            ..srv_allowed.clone()
        };
        let mut approvals = McpApprovalStore::default();
        approvals.cached_tools.insert(
            "allowed-srv".into(),
            vec![McpToolInfo {
                server_name: "allowed-srv".into(),
                name: "ok".into(),
                description: String::new(),
                input_schema: json!({"type":"object"}),
            }],
        );
        approvals.cached_tools.insert(
            "other-srv".into(),
            vec![McpToolInfo {
                server_name: "other-srv".into(),
                name: "blocked".into(),
                description: String::new(),
                input_schema: json!({"type":"object"}),
            }],
        );
        approvals.approved.insert("allowed-srv".into(), vec!["ok".into()]);
        approvals.approved.insert("other-srv".into(), vec!["blocked".into()]);

        let normal = compose_workspace_context(
            Some(&agent),
            Some(&project),
            &memory,
            std::slice::from_ref(&skill),
            "Run @audit now",
            &[],
            &[srv_allowed.clone(), srv_other.clone()],
            &approvals,
            false,
            false,
        );
        let instr = normal.system_instructions.unwrap();
        assert!(instr.contains("Be strict"));
        assert!(instr.contains("Repo context"));
        assert!(instr.contains("Prefer concise diffs"));
        assert!(instr.contains("Audit steps"));
        assert_eq!(normal.documents.len(), 1);
        assert_eq!(normal.active_mcp_tools.len(), 1);
        assert_eq!(normal.active_mcp_tools[0].server.name, "allowed-srv");

        let private_ctx = compose_workspace_context(
            Some(&agent),
            None,
            &memory,
            &[skill],
            "Plain prompt",
            &[],
            &[srv_allowed, srv_other],
            &approvals,
            true,
            false,
        );
        let priv_instr = private_ctx.system_instructions.unwrap();
        assert!(!priv_instr.contains("Prefer concise diffs"));
        assert!(private_ctx.documents.is_empty());
    }
}
