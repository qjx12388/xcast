use anyhow::{Context as _, Result};
use gpui::{
    div, prelude::*, px, size, App, Bounds, Context, Entity, Focusable, KeyDownEvent,
    PathPromptOptions, ScrollHandle, StyledText, Window, WindowBounds, WindowHandle, WindowKind,
    WindowOptions,
};
use std::{
    collections::{BTreeMap, HashMap, HashSet, VecDeque},
    io::Read,
    path::PathBuf,
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc, Arc, Mutex,
    },
    time::Duration,
};
use xcast_core::{
    ai::{self, ProviderCatalog, ProviderProfile, ReasoningEffort},
    ai_commands::{self, AiCommand},
    ai_history::{self, Conversation, ConversationFilter, History},
    ai_workspace::{
        self, active_at_mention_query, parse_at_mentions, AiAgent, AiProject, AiSkill, MemoryStore,
        MentionCandidate, MentionKind,
    },
    mcp::{self, BoundMcpTool, McpApprovalStore, McpServerConfig, ToolCallRecord},
    EntryKind, Store,
};

use crate::{ai_views, clipboard, i18n, input::TextInput, markdown, theme};

const MAX_QUEUED_FOLLOWUPS: usize = 8;

pub fn format_token_usage(tokens: usize, context_window: usize) -> String {
    let window = context_window.max(1024);
    let pct = ((tokens.saturating_mul(100)) / window).min(999);
    let tok_label = if tokens >= 1_000 {
        format!("{:.1}k", (tokens as f64) / 1000.0)
    } else {
        tokens.to_string()
    };
    let win_label = format!("{}k", window / 1000);
    format!("~{tok_label} / {win_label} tok ({pct}%)")
}

pub fn enqueue_followup(queue: &mut VecDeque<String>, prompt: &str) -> Result<usize> {
    let trimmed = prompt.trim();
    anyhow::ensure!(!trimmed.is_empty(), "Enter a follow-up message to queue");
    anyhow::ensure!(
        prompt.len() <= 50_000,
        "Queued message exceeds 50000 bytes"
    );
    anyhow::ensure!(
        queue.len() < MAX_QUEUED_FOLLOWUPS,
        "Follow-up queue limit reached ({MAX_QUEUED_FOLLOWUPS})"
    );
    queue.push_back(prompt.to_owned());
    Ok(queue.len())
}

pub fn dequeue_followup(queue: &mut VecDeque<String>) -> Option<String> {
    queue.pop_front()
}

pub fn sanitize_ext_tool_name(ext: &str, tool: &str) -> String {
    let clean = |s: &str| -> String {
        s.chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect()
    };
    let mut name = format!("ext__{}__{}", clean(ext), clean(tool));
    if name.len() > 64 {
        name.truncate(64);
    }
    name
}

#[derive(Clone, Debug)]
pub enum ExtensionToolBackend {
    Local {
        directory: PathBuf,
        tool: String,
    },
    Remote {
        runtime_id: String,
        extension_id: String,
        tool: String,
    },
}

#[derive(Clone)]
pub struct DiscoveredExtensionTool {
    pub extension_slug: String,
    pub extension_title: String,
    pub spec: ai::HostToolSpec,
    pub backend: ExtensionToolBackend,
}

pub fn normalize_mention_slug(raw: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for c in raw.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
            prev_dash = false;
        } else if c == '_' {
            out.push('_');
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if out.len() > 48 {
        out.truncate(48);
        while out.ends_with('-') {
            out.pop();
        }
    }
    out
}

pub fn discover_extension_tools_detailed() -> Vec<DiscoveredExtensionTool> {
    const MAX_EXT_TOOLS: usize = 32;
    const MAX_MANIFEST_BYTES: u64 = 256 * 1024;
    let mut discovered: Vec<DiscoveredExtensionTool> = Vec::new();
    let mut used_names = HashSet::new();

    let mut register = |ext_id: &str,
                        ext_title: &str,
                        tool_name: &str,
                        desc: Option<&str>,
                        backend: ExtensionToolBackend| {
        if discovered.len() >= MAX_EXT_TOOLS {
            return;
        }
        let base = sanitize_ext_tool_name(ext_id, tool_name);
        let mut final_name = base.clone();
        let mut suffix = 2usize;
        while !used_names.insert(final_name.clone()) {
            let tail = format!("_{suffix}");
            let head_len = base.len().min(64usize.saturating_sub(tail.len()));
            final_name = format!("{}{tail}", &base[..head_len]);
            suffix += 1;
        }
        let description = desc
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|d| format!("[Extension {ext_id}] {d}"))
            .unwrap_or_else(|| format!("[Extension {ext_id}] Run tool '{tool_name}'."));
        let slug = normalize_mention_slug(ext_id);
        let extension_slug = if slug.is_empty() {
            "extension".to_owned()
        } else {
            slug
        };
        let extension_title = if ext_title.trim().is_empty() {
            ext_id.to_owned()
        } else {
            ext_title.trim().to_owned()
        };
        discovered.push(DiscoveredExtensionTool {
            extension_slug,
            extension_title,
            spec: ai::HostToolSpec {
                name: final_name,
                description,
                parameters: serde_json::json!({
                    "type": "object",
                    "description": "JSON object matching extension tool input parameters.",
                    "additionalProperties": true
                }),
            },
            backend,
        });
    };

    if let Ok(store) = Store::open(&xcast_core::default_db_path()) {
        if let Ok(entries) = store.list() {
            let mut seen_dirs = HashSet::new();
            for entry in entries.into_iter().filter(|e| e.kind == EntryKind::Extension) {
                if let Ok(target) =
                    serde_json::from_str::<crate::extension::ExtensionTarget>(&entry.target)
                {
                    if !target.directory.as_os_str().is_empty()
                        && seen_dirs.insert(target.directory.clone())
                    {
                        let manifest_path = target.directory.join("package.json");
                        if let Ok(file) = std::fs::File::open(&manifest_path) {
                            let mut bytes = Vec::new();
                            if file
                                .take(MAX_MANIFEST_BYTES + 1)
                                .read_to_end(&mut bytes)
                                .is_ok()
                                && (bytes.len() as u64) <= MAX_MANIFEST_BYTES
                            {
                                if let Ok(manifest) =
                                    serde_json::from_slice::<serde_json::Value>(&bytes)
                                {
                                    let ext_id = manifest["name"].as_str().unwrap_or("extension");
                                    let ext_title = manifest["title"].as_str().unwrap_or(ext_id);
                                    for tool in manifest["tools"].as_array().into_iter().flatten() {
                                        if let Some(tname) = tool["name"].as_str() {
                                            register(
                                                ext_id,
                                                ext_title,
                                                tname,
                                                tool["description"]
                                                    .as_str()
                                                    .or(tool["title"].as_str()),
                                                ExtensionToolBackend::Local {
                                                    directory: target.directory.clone(),
                                                    tool: tname.to_owned(),
                                                },
                                            );
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    if let Ok(runtimes) = crate::extension::remote_extensions::runtimes() {
        for runtime in runtimes {
            if runtime.url.is_empty() {
                continue;
            }
            if let Ok(client) = crate::extension::remote_extensions::client_for(&runtime.id) {
                if let Ok(exts) = client.extensions_with_timeout(Duration::from_secs(2)) {
                    for ext in exts {
                        for tool in ext.tools {
                            register(
                                &ext.id,
                                &ext.title,
                                &tool.name,
                                tool.description.as_deref().or(Some(&tool.title)),
                                ExtensionToolBackend::Remote {
                                    runtime_id: runtime.id.clone(),
                                    extension_id: ext.id.clone(),
                                    tool: tool.name.clone(),
                                },
                            );
                        }
                    }
                }
            }
        }
    }

    discovered
}

/// Build unified `@mention` candidates across enabled AI Skills (`@<skill>`), installed local
/// & remote Extensions that expose AI `tools` (`@<ext>`), and configured MCP servers (`@<mcp>`).
pub fn collect_mention_candidates(
    skills: &[AiSkill],
    ext_tools: &[DiscoveredExtensionTool],
    mcp_servers: &[McpServerConfig],
    mcp_approvals: &McpApprovalStore,
) -> Vec<MentionCandidate> {
    let mut candidates = Vec::new();
    let mut seen_skills = HashSet::new();
    for skill in skills.iter().filter(|s| s.enabled) {
        let slug = normalize_mention_slug(&skill.slug);
        if slug.is_empty() || !seen_skills.insert(slug.clone()) {
            continue;
        }
        let subtitle = if skill.description.trim().is_empty() {
            "AI Skill".to_owned()
        } else {
            skill.description.trim().to_owned()
        };
        candidates.push(MentionCandidate {
            slug,
            title: skill.name.clone(),
            subtitle,
            kind: MentionKind::Skill,
        });
    }

    let mut ext_groups: BTreeMap<String, (String, Vec<String>)> = BTreeMap::new();
    for tool in ext_tools {
        if tool.extension_slug.is_empty() {
            continue;
        }
        let entry = ext_groups
            .entry(tool.extension_slug.clone())
            .or_insert_with(|| (tool.extension_title.clone(), Vec::new()));
        let tname = match &tool.backend {
            ExtensionToolBackend::Local { tool, .. } => tool.clone(),
            ExtensionToolBackend::Remote { tool, .. } => tool.clone(),
        };
        if !entry.1.contains(&tname) {
            entry.1.push(tname);
        }
    }
    for (slug, (title, tool_names)) in ext_groups {
        let subtitle = if tool_names.len() == 1 {
            format!("Extension tool: {}", tool_names[0])
        } else {
            format!("{} extension tools", tool_names.len())
        };
        candidates.push(MentionCandidate {
            slug,
            title,
            subtitle,
            kind: MentionKind::Extension,
        });
    }

    let mut seen_mcp = HashSet::new();
    for srv in mcp_servers {
        let slug = normalize_mention_slug(&srv.name);
        if slug.is_empty() || !seen_mcp.insert(slug.clone()) {
            continue;
        }
        let approved = mcp_approvals.approved.get(&srv.name).map_or(0, Vec::len);
        let subtitle = if let Some(desc) = srv
            .description
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            format!("MCP ({approved} approved) · {desc}")
        } else if approved > 0 {
            format!("MCP server · {approved} approved tool(s)")
        } else {
            format!("MCP server ({}) · approve tools in MCP Servers", srv.transport)
        };
        candidates.push(MentionCandidate {
            slug,
            title: srv.name.clone(),
            subtitle,
            kind: MentionKind::McpServer,
        });
    }

    candidates
}

/// Filter and rank `@mention` candidates for a live autocomplete prefix (capped at 8 rows).
pub fn filter_mention_candidates(
    candidates: &[MentionCandidate],
    prefix: &str,
) -> Vec<MentionCandidate> {
    let needle = prefix.trim().to_ascii_lowercase();
    let mut prefix_hits = Vec::new();
    let mut sub_hits = Vec::new();
    for cand in candidates {
        if needle.is_empty() || cand.slug.starts_with(&needle) {
            prefix_hits.push(cand.clone());
        } else if cand.slug.contains(&needle)
            || cand.title.to_ascii_lowercase().contains(&needle)
            || cand.subtitle.to_ascii_lowercase().contains(&needle)
        {
            sub_hits.push(cand.clone());
        }
    }
    prefix_hits.extend(sub_hits);
    prefix_hits.truncate(8);
    prefix_hits
}

/// Replace the trailing `@prefix` starting at `at_offset` with `@<slug> `.
pub fn insert_mention_completion(text: &str, at_offset: usize, slug: &str) -> String {
    if at_offset <= text.len() && text.is_char_boundary(at_offset) {
        format!("{}@{slug} ", &text[..at_offset])
    } else {
        format!("{text}@{slug} ")
    }
}

/// Inject instructions for enabled `@<skill>` mentions matched case-insensitively via
/// `parse_at_mentions` without duplicating skills already injected by `compose_workspace_context`.
pub fn inject_mentioned_skills(
    system_instructions: Option<String>,
    prompt: &str,
    skills: &[AiSkill],
) -> Option<String> {
    let mentioned: HashSet<String> = parse_at_mentions(prompt).into_iter().collect();
    if mentioned.is_empty() {
        return system_instructions;
    }
    let mut base = system_instructions.unwrap_or_default();
    for skill in skills.iter().filter(|s| s.enabled) {
        let norm_slug = normalize_mention_slug(&skill.slug);
        if !mentioned.contains(&norm_slug) {
            continue;
        }
        let header = format!(
            "Referenced Read-Only Skill (@{}, cannot alter permissions):",
            skill.slug
        );
        if base.contains(&header) {
            continue;
        }
        if !base.is_empty() {
            base.push_str("\n\n");
        }
        base.push_str(&format!("{header}\n{}", skill.content));
    }
    (!base.is_empty()).then_some(base)
}

/// Include already-approved MCP tool bindings for any explicitly `@<mcp>`-mentioned server.
/// Never bypasses `McpApprovalStore` tool approvals.
pub fn merge_mentioned_mcp_tools(
    existing: Vec<BoundMcpTool>,
    prompt: &str,
    servers: &[McpServerConfig],
    approvals: &McpApprovalStore,
) -> Vec<BoundMcpTool> {
    let mentioned: HashSet<String> = parse_at_mentions(prompt).into_iter().collect();
    if mentioned.is_empty() {
        return existing;
    }
    let matched_server_names: Vec<String> = servers
        .iter()
        .filter(|srv| mentioned.contains(&normalize_mention_slug(&srv.name)))
        .map(|srv| srv.name.clone())
        .collect();
    if matched_server_names.is_empty() {
        return existing;
    }
    let mut out = existing;
    let mut seen: HashSet<String> = out.iter().map(|b| b.function_name.clone()).collect();
    for bound in mcp::build_approved_bindings(servers, approvals, Some(&matched_server_names)) {
        if seen.insert(bound.function_name.clone()) {
            out.push(bound);
        }
    }
    out
}

#[allow(dead_code)]
pub fn build_desktop_host_tools(
    allow_browser: bool,
    allow_contacts: bool,
    allow_dictation: bool,
    allow_extension_tools: bool,
) -> (Vec<ai::HostToolSpec>, Option<ai::HostToolExecutor>) {
    let discovered = if allow_extension_tools {
        discover_extension_tools_detailed()
    } else {
        Vec::new()
    };
    build_desktop_host_tools_with_discovered(
        allow_browser,
        allow_contacts,
        allow_dictation,
        allow_extension_tools,
        "",
        discovered,
    )
}

/// Build host tools for a prompt turn: includes all extension tools if `allow_extension_tools` is
/// enabled, or scopes in matching extension tools for explicit `@<ext>` mentions even when the
/// global toggle is off (preserving per-tool worker confirmation via `tools.mjs` and tool call logs).
pub fn build_desktop_host_tools_for_prompt(
    allow_browser: bool,
    allow_contacts: bool,
    allow_dictation: bool,
    allow_extension_tools: bool,
    prompt: &str,
) -> (Vec<ai::HostToolSpec>, Option<ai::HostToolExecutor>) {
    let has_mentions = !parse_at_mentions(prompt).is_empty();
    let discovered = if allow_extension_tools || has_mentions {
        discover_extension_tools_detailed()
    } else {
        Vec::new()
    };
    build_desktop_host_tools_with_discovered(
        allow_browser,
        allow_contacts,
        allow_dictation,
        allow_extension_tools,
        prompt,
        discovered,
    )
}

pub fn build_desktop_host_tools_with_discovered(
    allow_browser: bool,
    allow_contacts: bool,
    allow_dictation: bool,
    allow_extension_tools: bool,
    prompt: &str,
    discovered: Vec<DiscoveredExtensionTool>,
) -> (Vec<ai::HostToolSpec>, Option<ai::HostToolExecutor>) {
    use serde_json::{json, Value};

    let mut specs = Vec::new();
    if allow_browser {
        specs.push(ai::HostToolSpec {
            name: "browser_get_tabs".into(),
            description: "List open browser tabs via the local XCast Chromium extension bridge.".into(),
            parameters: json!({"type":"object","properties":{},"additionalProperties":false}),
        });
        specs.push(ai::HostToolSpec {
            name: "browser_get_content".into(),
            description: "Read bounded text/markdown/html content from a browser tab via XCast browser bridge.".into(),
            parameters: json!({
                "type":"object",
                "properties":{
                    "tabId":{"type":"integer"},
                    "format":{"type":"string"},
                    "cssSelector":{"type":"string"}
                },
                "additionalProperties":false
            }),
        });
        specs.push(ai::HostToolSpec {
            name: "browser_search_history".into(),
            description: "Search recent browser history (requires Chrome extension history permission).".into(),
            parameters: json!({
                "type":"object",
                "properties":{"text":{"type":"string"},"maxResults":{"type":"integer"}},
                "additionalProperties":false
            }),
        });
        specs.push(ai::HostToolSpec {
            name: "browser_search_bookmarks".into(),
            description: "Search Chrome bookmarks (requires Chrome extension bookmarks permission).".into(),
            parameters: json!({
                "type":"object",
                "properties":{"query":{"type":"string"},"maxResults":{"type":"integer"}},
                "required":["query"],
                "additionalProperties":false
            }),
        });
        specs.push(ai::HostToolSpec {
            name: "browser_open_tab".into(),
            description: "Open an http:// or https:// URL in a new browser tab.".into(),
            parameters: json!({
                "type":"object",
                "properties":{"url":{"type":"string"},"active":{"type":"boolean"}},
                "required":["url"],
                "additionalProperties":false
            }),
        });
        specs.push(ai::HostToolSpec {
            name: "browser_focus_tab".into(),
            description: "Focus an existing browser tab by integer tabId.".into(),
            parameters: json!({
                "type":"object",
                "properties":{"tabId":{"type":"integer"}},
                "required":["tabId"],
                "additionalProperties":false
            }),
        });
    }
    if allow_contacts {
        specs.push(ai::HostToolSpec {
            name: "contacts_search".into(),
            description: "Search local macOS Contacts by name, email or phone.".into(),
            parameters: json!({
                "type":"object",
                "properties":{"query":{"type":"string"}},
                "required":["query"],
                "additionalProperties":false
            }),
        });
    }
    if allow_dictation {
        specs.push(ai::HostToolSpec {
            name: "dictation_recent_history".into(),
            description: "Read recent local speech dictation entries stored in private history.".into(),
            parameters: json!({"type":"object","properties":{"limit":{"type":"integer"}},"additionalProperties":false}),
        });
    }

    let mentioned: HashSet<String> = parse_at_mentions(prompt).into_iter().collect();
    let mut ext_backends: HashMap<String, ExtensionToolBackend> = HashMap::new();
    for item in discovered {
        if allow_extension_tools || mentioned.contains(&item.extension_slug) {
            ext_backends.insert(item.spec.name.clone(), item.backend);
            specs.push(item.spec);
        }
    }

    if specs.is_empty() {
        return (specs, None);
    }

    let exec: ai::HostToolExecutor = Arc::new(move |name, raw_args| -> Result<Value> {
        let args: Value = if raw_args.trim().is_empty() {
            json!({})
        } else {
            serde_json::from_str(raw_args).context("Invalid host tool JSON arguments")?
        };
        if let Some(backend) = ext_backends.get(name) {
            // Only extensions permitted globally OR explicitly @mentioned in this turn enter `ext_backends`.
            anyhow::ensure!(args.is_object(), "Extension tool arguments must be a JSON object");
            let value = match backend {
                ExtensionToolBackend::Local { directory, tool } => {
                    crate::extension::run_tool_value(directory, tool, args)?
                }
                ExtensionToolBackend::Remote {
                    runtime_id,
                    extension_id,
                    tool,
                } => {
                    let client = crate::extension::remote_extensions::client_for(runtime_id)?;
                    client.invoke_tool(extension_id, tool, args)?
                }
            };
            let serialized = serde_json::to_string(&value)?;
            if serialized.len() > 32 * 1024 {
                anyhow::bail!("Extension tool output exceeds 32 KiB limit");
            }
            return Ok(value);
        }
        match name {
            "browser_get_tabs" if allow_browser => {
                crate::browser_bridge::request("get_tabs", &json!({}))
            }
            "browser_get_content" if allow_browser => {
                crate::browser_bridge::request("get_content", &args)
            }
            "browser_search_history" if allow_browser => {
                crate::browser_bridge::request("search_history", &args)
            }
            "browser_search_bookmarks" if allow_browser => {
                crate::browser_bridge::request("search_bookmarks", &args)
            }
            "browser_open_tab" if allow_browser => {
                crate::browser_bridge::request("open_tab", &args)
            }
            "browser_focus_tab" if allow_browser => {
                crate::browser_bridge::request("focus_tab", &args)
            }
            "contacts_search" if allow_contacts => {
                let query = args["query"].as_str().context("contacts_search requires query")?;
                let items = crate::native_apple::contacts_search(query)?;
                Ok(json!({"contacts": items}))
            }
            "dictation_recent_history" if allow_dictation => {
                let limit = args["limit"].as_u64().unwrap_or(5).clamp(1, 20) as usize;
                let history = xcast_core::dictation::load_dictation_history()?;
                let entries: Vec<_> = history.entries.into_iter().take(limit).collect();
                Ok(json!({"entries": entries}))
            }
            _ => anyhow::bail!("Host tool permission not granted: {name}"),
        }
    });

    (specs, Some(exec))
}

pub fn expand_command_snippet(
    template: &str,
    clipboard_reader: impl FnOnce() -> Option<String>,
) -> String {
    let mut text = template.to_owned();
    if text.contains("{clipboard}") {
        let clip = clipboard_reader().unwrap_or_default();
        text = text.replace("{clipboard}", &clip);
    }
    text.replace("{selection}", "")
}

fn filter_tab_label(filter: ConversationFilter) -> &'static str {
    match filter {
        ConversationFilter::Active => "Active",
        ConversationFilter::Pinned => "Pinned",
        ConversationFilter::Archived => "Archived",
        ConversationFilter::Trash => "Trash",
    }
}

#[cfg(target_os = "macos")]
fn set_window_floating(floating: bool) {
    use cocoa::base::{id, nil};
    use objc::{class, msg_send, sel, sel_impl};
    unsafe {
        let app: id = msg_send![class!(NSApplication), sharedApplication];
        let windows: id = msg_send![app, windows];
        let count: usize = msg_send![windows, count];
        for index in 0..count {
            let window: id = msg_send![windows, objectAtIndex: index];
            if window == nil {
                continue;
            }
            let title: id = msg_send![window, title];
            if title == nil {
                continue;
            }
            let text: *const std::ffi::c_char = msg_send![title, UTF8String];
            if !text.is_null() && std::ffi::CStr::from_ptr(text).to_bytes() == b"XCast AI Chat" {
                let level: isize = if floating { 3 } else { 0 };
                let _: () = msg_send![window, setLevel: level];
                break;
            }
        }
    }
}

#[cfg(not(target_os = "macos"))]
fn set_window_floating(_floating: bool) {}

pub struct AiChatWindow {
    revision: Arc<AtomicU64>,
    hud_outbox: Arc<Mutex<Option<String>>>,
    history: History,
    filter: ConversationFilter,
    selected_id: Option<String>,
    catalog: ProviderCatalog,
    active_settings: ai::Settings,
    active_profile: Option<ProviderProfile>,
    settings_configured: bool,
    commands: Vec<AiCommand>,
    agents: Vec<AiAgent>,
    projects: Vec<AiProject>,
    memory: MemoryStore,
    skills: Vec<AiSkill>,
    mcp_servers: Vec<McpServerConfig>,
    mcp_approvals: McpApprovalStore,
    selected_agent_id: Option<String>,
    selected_project_id: Option<String>,
    allow_web_fetch: bool,
    reasoning_effort: ReasoningEffort,
    auto_routing: bool,
    last_route_note: Option<String>,
    float_on_top: bool,
    running: bool,
    generation: Arc<AtomicU64>,
    queued_followups: VecDeque<String>,
    editing_turn: Option<usize>,
    pending_tools: bool,
    pending_documents: Vec<ai::Document>,
    pending_images: Vec<ai::ImageAttachment>,
    allow_browser_tools: bool,
    allow_contacts_tools: bool,
    allow_dictation_tools: bool,
    allow_extension_tools: bool,
    discovered_ext_tools: Vec<DiscoveredExtensionTool>,
    mention_candidates: Vec<MentionCandidate>,
    mention_selected: usize,
    mention_dismissed_query: Option<(usize, String)>,
    memory_candidates: Vec<ai_workspace::MemoryCandidate>,
    last_citations: Vec<ai::CitationRef>,
    dictating: bool,
    search_input: Entity<TextInput>,
    composer_input: Entity<TextInput>,
    list_scroll: ScrollHandle,
    chat_scroll: ScrollHandle,
    status: Option<String>,
    focus: gpui::FocusHandle,
}

impl AiChatWindow {
    pub fn open(
        cx: &mut App,
        revision: Arc<AtomicU64>,
        hud_outbox: Arc<Mutex<Option<String>>>,
        select_id: Option<String>,
        handoff_chat: Option<Conversation>,
        initial_prompt: Option<String>,
    ) -> Result<WindowHandle<Self>> {
        let handle = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    size(px(980.), px(660.)),
                    cx,
                ))),
                window_min_size: Some(size(px(720.), px(480.))),
                window_background: gpui::WindowBackgroundAppearance::Blurred,
                titlebar: Some(gpui::TitlebarOptions {
                    title: Some("XCast AI Chat".into()),
                    ..Default::default()
                }),
                focus: true,
                kind: WindowKind::Normal,
                is_movable: true,
                is_resizable: true,
                ..Default::default()
            },
            move |window, cx| {
                cx.new(|cx| {
                    window.set_window_title("XCast AI Chat");
                    Self::new(
                        revision,
                        hud_outbox,
                        select_id,
                        handoff_chat,
                        initial_prompt,
                        window,
                        cx,
                    )
                })
            },
        )?;
        set_window_floating(true);
        Ok(handle)
    }

    fn new(
        revision: Arc<AtomicU64>,
        hud_outbox: Arc<Mutex<Option<String>>>,
        select_id: Option<String>,
        handoff_chat: Option<Conversation>,
        initial_prompt: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search_input = cx.new(|cx| {
            let mut input = TextInput::new(cx);
            input.set_compact(true);
            input.set_placeholder(&i18n::text("Search conversations"), cx);
            input
        });
        let composer_input = cx.new(|cx| {
            let mut input = TextInput::new(cx);
            input.set_multiline(true, cx);
            input.set_placeholder(&i18n::text("Ask anything… (Enter to send, Shift+Enter for newline)"), cx);
            input
        });

        cx.observe(&search_input, |_, _, cx| {
            cx.notify();
        })
        .detach();
        cx.observe(&composer_input, |this, input, cx| {
            let text = input.read(cx).text().to_owned();
            let active = active_at_mention_query(&text);
            if active != this.mention_dismissed_query {
                this.mention_dismissed_query = None;
            }
            this.mention_selected = 0;
            cx.notify();
        })
        .detach();

        let history = ai_views::load_history_preserving_errors(&ai_history::path());
        let catalog = ai::load_profiles().unwrap_or_default();
        let (active_settings, active_profile, settings_configured) =
            match ai::resolve_active_settings() {
                Ok((settings, profile)) => (settings, profile, true),
                Err(_) => (ai::Settings::default(), None, false),
            };
        let default_reasoning = active_profile
            .as_ref()
            .map(|p| p.default_reasoning)
            .unwrap_or(ReasoningEffort::Off);
        let commands = ai_commands::load_all_commands().unwrap_or_else(|_| ai_commands::builtin_commands());
        let agents = ai_workspace::load_all_agents().unwrap_or_else(|_| ai_workspace::builtin_agents());
        let projects = ai_workspace::load_projects().unwrap_or_default();
        let memory = ai_workspace::load_memory().unwrap_or_default();
        let skills = ai_workspace::discover_skills().unwrap_or_default();
        let data_dir = xcast_core::default_db_path()
            .parent()
            .map(std::path::Path::to_path_buf)
            .unwrap_or_default();
        let mcp_servers = mcp::load_all_servers(&data_dir).unwrap_or_default();
        let mcp_approvals = mcp::load_approvals().unwrap_or_default();
        let discovered_ext_tools = discover_extension_tools_detailed();
        let mention_candidates = collect_mention_candidates(
            &skills,
            &discovered_ext_tools,
            &mcp_servers,
            &mcp_approvals,
        );

        let focus = cx.focus_handle();
        let mut this = Self {
            revision,
            hud_outbox,
            history,
            filter: ConversationFilter::Active,
            selected_id: None,
            catalog,
            active_settings,
            active_profile,
            settings_configured,
            commands,
            agents,
            projects,
            memory,
            skills,
            mcp_servers,
            mcp_approvals,
            selected_agent_id: None,
            selected_project_id: None,
            allow_web_fetch: false,
            reasoning_effort: default_reasoning,
            auto_routing: false,
            last_route_note: None,
            float_on_top: true,
            running: false,
            generation: Arc::new(AtomicU64::new(1)),
            queued_followups: VecDeque::new(),
            editing_turn: None,
            pending_tools: false,
            pending_documents: Vec::new(),
            pending_images: Vec::new(),
            allow_browser_tools: false,
            allow_contacts_tools: false,
            allow_dictation_tools: false,
            allow_extension_tools: false,
            discovered_ext_tools,
            mention_candidates,
            mention_selected: 0,
            mention_dismissed_query: None,
            memory_candidates: Vec::new(),
            last_citations: Vec::new(),
            dictating: false,
            search_input,
            composer_input,
            list_scroll: ScrollHandle::new(),
            chat_scroll: ScrollHandle::new(),
            status: None,
            focus,
        };
        this.select_or_handoff(
            select_id.as_deref(),
            handoff_chat,
            initial_prompt.as_deref(),
            window,
            cx,
        );
        this
    }

    pub fn select_or_handoff(
        &mut self,
        select_id: Option<&str>,
        handoff_chat: Option<Conversation>,
        initial_prompt: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.reload_state();
        if let Some(chat) = handoff_chat {
            let chat_id = chat.id.clone();
            if self.history.get(&chat_id).is_err() {
                self.history.conversations.push(chat);
            }
            self.selected_id = Some(chat_id);
        } else if let Some(id) = select_id {
            if let Ok(chat) = self.history.get(id) {
                self.filter = if chat.is_trashed() {
                    ConversationFilter::Trash
                } else if chat.archived {
                    ConversationFilter::Archived
                } else {
                    ConversationFilter::Active
                };
                self.selected_id = Some(id.to_owned());
            }
        }
        if self.selected_id.is_none() {
            self.selected_id = self
                .history
                .filtered(ConversationFilter::Active, "")
                .first()
                .map(|c| c.id.clone());
        }
        if let Some(chat) = self
            .selected_id
            .as_deref()
            .and_then(|id| self.history.get(id).ok())
            .cloned()
        {
            if !chat.reasoning_effort.is_empty() {
                self.reasoning_effort = ReasoningEffort::parse_str(&chat.reasoning_effort);
            }
            self.auto_routing = chat.auto_routing;
            self.pending_tools = chat.tools;
            self.pending_documents = chat.documents.clone();
            self.selected_agent_id = (!chat.agent_id.is_empty()).then_some(chat.agent_id);
            self.selected_project_id = (!chat.project_id.is_empty()).then_some(chat.project_id);
            if let Some(agent) = self.active_agent().cloned() {
                self.allow_web_fetch = agent.allow_web_fetch;
            }
        }
        if let Some(prompt) = initial_prompt {
            self.composer_input
                .update(cx, |input, cx| input.set_text(prompt, cx));
        }
        let composer_focus = self.composer_input.read(cx).focus_handle(cx);
        window.focus(&composer_focus);
        cx.notify();
    }

    pub fn select_workspace(
        &mut self,
        agent_id: Option<String>,
        project_id: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.reload_state();
        self.selected_id = None;
        self.selected_project_id =
            project_id.filter(|id| self.projects.iter().any(|p| p.id == *id));
        let resolved_agent = agent_id.or_else(|| {
            self.active_project()
                .and_then(|project| project.agent_id.clone())
        });
        self.selected_agent_id =
            resolved_agent.filter(|id| self.agents.iter().any(|a| a.id == *id));
        if let Some(agent) = self.active_agent().cloned() {
            self.reasoning_effort = agent.reasoning_effort;
            self.pending_tools = agent.allow_builtin_tools;
            self.allow_web_fetch = agent.allow_web_fetch;
        } else {
            self.allow_web_fetch = false;
        }
        let composer_focus = self.composer_input.read(cx).focus_handle(cx);
        window.focus(&composer_focus);
        cx.notify();
    }

    fn reload_state(&mut self) {
        if !self.history.is_private() {
            self.history = ai_views::load_history_preserving_errors(&ai_history::path());
        }
        self.catalog = ai::load_profiles().unwrap_or_default();
        match ai::resolve_active_settings() {
            Ok((settings, profile)) => {
                self.active_settings = settings;
                self.active_profile = profile;
                self.settings_configured = true;
            }
            Err(_) => {
                self.settings_configured = false;
            }
        }
        self.commands =
            ai_commands::load_all_commands().unwrap_or_else(|_| ai_commands::builtin_commands());
        self.agents = ai_workspace::load_all_agents().unwrap_or_else(|_| ai_workspace::builtin_agents());
        self.projects = ai_workspace::load_projects().unwrap_or_default();
        self.memory = ai_workspace::load_memory().unwrap_or_default();
        self.skills = ai_workspace::discover_skills().unwrap_or_default();
        if let Some(data_dir) = xcast_core::default_db_path().parent() {
            self.mcp_servers = mcp::load_all_servers(data_dir).unwrap_or_default();
        }
        self.mcp_approvals = mcp::load_approvals().unwrap_or_default();
        self.discovered_ext_tools = discover_extension_tools_detailed();
        self.mention_candidates = collect_mention_candidates(
            &self.skills,
            &self.discovered_ext_tools,
            &self.mcp_servers,
            &self.mcp_approvals,
        );
    }

    fn active_mention_popover(
        &self,
        composer_text: &str,
    ) -> Option<(usize, String, Vec<MentionCandidate>)> {
        let (at_offset, prefix) = active_at_mention_query(composer_text)?;
        if self
            .mention_dismissed_query
            .as_ref()
            .is_some_and(|(off, pref)| *off == at_offset && pref == &prefix)
        {
            return None;
        }
        let matches = filter_mention_candidates(&self.mention_candidates, &prefix);
        if matches.is_empty() {
            return None;
        }
        Some((at_offset, prefix, matches))
    }

    fn accept_mention(
        &mut self,
        at_offset: usize,
        slug: &str,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        let current = self.composer_input.read(cx).text().to_owned();
        let updated = insert_mention_completion(&current, at_offset, slug);
        self.composer_input
            .update(cx, |input, cx| input.set_text(&updated, cx));
        self.mention_selected = 0;
        self.mention_dismissed_query = None;
        if let Some(win) = window {
            let composer_focus = self.composer_input.read(cx).focus_handle(cx);
            win.focus(&composer_focus);
        }
        cx.notify();
    }

    fn active_agent(&self) -> Option<&AiAgent> {
        self.selected_agent_id
            .as_deref()
            .and_then(|id| self.agents.iter().find(|a| a.id == id))
    }

    fn active_project(&self) -> Option<&AiProject> {
        self.selected_project_id
            .as_deref()
            .and_then(|id| self.projects.iter().find(|p| p.id == id))
    }

    fn cycle_agent(&mut self, cx: &mut Context<Self>) {
        if self.agents.is_empty() {
            return;
        }
        let next_idx = self
            .selected_agent_id
            .as_deref()
            .and_then(|id| self.agents.iter().position(|a| a.id == id))
            .map(|idx| idx + 1)
            .unwrap_or(0);
        if next_idx >= self.agents.len() {
            self.selected_agent_id = None;
            self.allow_web_fetch = false;
        } else {
            let agent = self.agents[next_idx].clone();
            self.selected_agent_id = Some(agent.id);
            self.reasoning_effort = agent.reasoning_effort;
            self.pending_tools = agent.allow_builtin_tools;
            self.allow_web_fetch = agent.allow_web_fetch;
        }
        if let Some(id) = self.selected_id.clone() {
            if let Ok(chat) = self.history.get_mut(&id) {
                chat.agent_id = self.selected_agent_id.clone().unwrap_or_default();
            }
            self.persist_history();
        }
        cx.notify();
    }

    fn cycle_project(&mut self, cx: &mut Context<Self>) {
        if self.projects.is_empty() {
            self.status = Some(i18n::text("Create a project via AI Projects to scope chats and files"));
            cx.notify();
            return;
        }
        let next_idx = self
            .selected_project_id
            .as_deref()
            .and_then(|id| self.projects.iter().position(|p| p.id == id))
            .map(|idx| idx + 1)
            .unwrap_or(0);
        if next_idx >= self.projects.len() {
            self.selected_project_id = None;
        } else {
            let project = self.projects[next_idx].clone();
            self.selected_project_id = Some(project.id);
            if let Some(aid) = project.agent_id.filter(|id| self.agents.iter().any(|a| &a.id == id)) {
                self.selected_agent_id = Some(aid);
            }
        }
        if let Some(id) = self.selected_id.clone() {
            if let Ok(chat) = self.history.get_mut(&id) {
                chat.project_id = self.selected_project_id.clone().unwrap_or_default();
                chat.agent_id = self.selected_agent_id.clone().unwrap_or_default();
            }
            self.persist_history();
        }
        cx.notify();
    }

    fn persist_history(&mut self) {
        if let Err(error) = self.history.save(&ai_history::path()) {
            self.status = Some(error.to_string());
        } else {
            self.revision.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn active_chat(&self) -> Option<&Conversation> {
        self.selected_id
            .as_deref()
            .and_then(|id| self.history.get(id).ok())
    }

    fn effective_context_window(&self) -> usize {
        if let Some(profile) = &self.active_profile {
            return profile.effective_context_window();
        }
        let model = self
            .active_chat()
            .map(|c| {
                if !c.auto_selected_model.is_empty() && c.auto_routing {
                    c.auto_selected_model.as_str()
                } else {
                    c.model.as_str()
                }
            })
            .filter(|m| !m.is_empty())
            .unwrap_or(self.active_settings.model.as_str());
        ai::infer_capabilities(model).context_window
    }

    fn begin_new_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.stop_generation(cx);
        self.editing_turn = None;
        self.last_route_note = None;
        self.last_citations.clear();
        self.memory_candidates.clear();
        self.queued_followups.clear();
        if self.settings_configured {
            match self.history.start_provider(
                &self.active_settings,
                self.pending_tools,
                self.pending_documents.clone(),
            ) {
                Ok(id) => {
                    if let Ok(chat) = self.history.get_mut(&id) {
                        chat.team_name = i18n::text("AI Commands");
                        chat.reasoning_effort = self.reasoning_effort.as_str().into();
                        chat.auto_routing = self.auto_routing;
                        chat.agent_id = self.selected_agent_id.clone().unwrap_or_default();
                        chat.project_id = self.selected_project_id.clone().unwrap_or_default();
                        if let Some(profile) = &self.active_profile {
                            chat.profile_id = profile.id.clone();
                        }
                    }
                    self.selected_id = Some(id);
                    self.filter = ConversationFilter::Active;
                    self.persist_history();
                    self.status = None;
                }
                Err(error) => self.status = Some(error.to_string()),
            }
        } else {
            self.selected_id = None;
            self.status = Some(i18n::text("Configure an AI provider in AI Providers & Models"));
        }
        let composer_focus = self.composer_input.read(cx).focus_handle(cx);
        window.focus(&composer_focus);
        cx.notify();
    }

    fn select_chat(&mut self, id: &str, cx: &mut Context<Self>) {
        self.stop_generation(cx);
        self.editing_turn = None;
        self.last_route_note = None;
        self.last_citations.clear();
        self.memory_candidates.clear();
        self.selected_id = Some(id.to_owned());
        if let Ok(chat) = self.history.get(id).cloned() {
            if !chat.reasoning_effort.is_empty() {
                self.reasoning_effort = ReasoningEffort::parse_str(&chat.reasoning_effort);
            }
            self.auto_routing = chat.auto_routing;
            self.pending_tools = chat.tools;
            self.pending_documents = chat.documents;
            self.selected_agent_id = (!chat.agent_id.is_empty()).then_some(chat.agent_id);
            self.selected_project_id = (!chat.project_id.is_empty()).then_some(chat.project_id);
        }
        self.status = None;
        cx.notify();
    }

    fn cycle_provider(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.catalog.profiles.len() <= 1 {
            self.status = Some(i18n::text("Add multiple profiles in AI Providers & Models to switch quickly"));
            cx.notify();
            return;
        }
        let current_idx = self
            .catalog
            .active_id
            .as_deref()
            .and_then(|id| self.catalog.profiles.iter().position(|p| p.id == id))
            .unwrap_or(0);
        let next = &self.catalog.profiles[(current_idx + 1) % self.catalog.profiles.len()];
        let next_id = next.id.clone();
        match ai::activate_profile(&next_id) {
            Ok(updated) => {
                self.catalog = updated;
                if let Some(profile) = self.catalog.active_profile().cloned() {
                    self.active_settings = profile.to_settings();
                    self.reasoning_effort = profile.default_reasoning;
                    self.active_profile = Some(profile);
                    self.settings_configured = ai::validate(&self.active_settings).is_ok();
                    // Start a clean chat bound to the newly activated provider so transcripts stay isolated.
                    self.begin_new_chat(window, cx);
                    self.status = Some(format!(
                        "{}: {}",
                        i18n::text("Active Provider"),
                        self.active_profile
                            .as_ref()
                            .map_or("", |p| p.name.as_str())
                    ));
                }
            }
            Err(error) => self.status = Some(error.to_string()),
        }
        cx.notify();
    }

    fn toggle_float_on_top(&mut self, cx: &mut Context<Self>) {
        self.float_on_top = !self.float_on_top;
        set_window_floating(self.float_on_top);
        self.status = Some(i18n::text(if self.float_on_top {
            "Window pinned on top"
        } else {
            "Window unpinned"
        }));
        cx.notify();
    }

    fn stop_generation(&mut self, cx: &mut Context<Self>) {
        self.generation.fetch_add(1, Ordering::Relaxed);
        if self.running {
            self.running = false;
            self.persist_history();
            self.status = Some(i18n::text("Generation stopped"));
            cx.notify();
        }
    }

    fn submit_composer(&mut self, cx: &mut Context<Self>) {
        let prompt = self.composer_input.read(cx).text().to_owned();
        if prompt.trim().is_empty() {
            return;
        }
        if self.running {
            match enqueue_followup(&mut self.queued_followups, &prompt) {
                Ok(count) => {
                    self.composer_input
                        .update(cx, |input, cx| input.set_text("", cx));
                    self.status = Some(format!("{} ({count})", i18n::text("Follow-up queued")));
                }
                Err(error) => self.status = Some(error.to_string()),
            }
            cx.notify();
            return;
        }
        self.composer_input
            .update(cx, |input, cx| input.set_text("", cx));
        self.dispatch_prompt(prompt, cx);
    }

    fn dispatch_prompt(&mut self, prompt: String, cx: &mut Context<Self>) {
        if !self.settings_configured || ai::validate(&self.active_settings).is_err() {
            self.status = Some(i18n::text("Configure an AI provider in AI Providers & Models"));
            cx.notify();
            return;
        }
        let target_id = match self.selected_id.clone() {
            Some(id) if self.history.get(&id).is_ok_and(|c| !c.is_trashed()) => id,
            _ => match self.history.start_provider(
                &self.active_settings,
                self.pending_tools,
                self.pending_documents.clone(),
            ) {
                Ok(id) => {
                    if let Ok(chat) = self.history.get_mut(&id) {
                        chat.team_name = i18n::text("AI Commands");
                    }
                    self.selected_id = Some(id.clone());
                    self.filter = ConversationFilter::Active;
                    id
                }
                Err(error) => {
                    self.status = Some(error.to_string());
                    cx.notify();
                    return;
                }
            },
        };

        let mut dispatch_settings = self.active_settings.clone();
        let mut dispatch_effort = self.reasoning_effort;
        let route_note = if self.auto_routing {
            let (fast_model, reasoning_model) = self
                .active_profile
                .as_ref()
                .map(|p| (p.fast_model.as_str(), p.reasoning_model.as_str()))
                .unwrap_or(("", ""));
            let decision = ai::route_model(
                &dispatch_settings.model,
                fast_model,
                reasoning_model,
                &prompt,
                !self.pending_documents.is_empty(),
                dispatch_effort,
            );
            dispatch_settings.model = decision.model.clone();
            dispatch_effort = decision.reasoning;
            Some(format!("Auto → {} ({})", decision.model, decision.reason))
        } else {
            None
        };

        if let Ok(chat) = self.history.get_mut(&target_id) {
            if chat.protocol.is_empty() {
                self.status = Some(i18n::text("SaaS conversations must be continued from Main Launcher"));
                cx.notify();
                return;
            }
            if chat.protocol == dispatch_settings.protocol && chat.server == dispatch_settings.base_url
            {
                chat.model = dispatch_settings.model.clone();
            } else if let Err(error) = ai::check_conversation(&dispatch_settings, chat) {
                self.status = Some(error.to_string());
                cx.notify();
                return;
            }
            chat.tools = self.pending_tools;
            chat.documents = self.pending_documents.clone();
            chat.reasoning_effort = dispatch_effort.as_str().into();
            chat.auto_routing = self.auto_routing;
            chat.auto_selected_model = if self.auto_routing {
                dispatch_settings.model.clone()
            } else {
                String::new()
            };
            chat.agent_id = self.selected_agent_id.clone().unwrap_or_default();
            chat.project_id = self.selected_project_id.clone().unwrap_or_default();
        }

        let edit_idx = self.editing_turn.take();
        let send_result = match edit_idx {
            Some(index) => self.history.edit_and_truncate(&target_id, index, &prompt),
            None => self.history.send(&target_id, &prompt),
        };
        let messages = match send_result {
            Ok(messages) => messages,
            Err(error) => {
                self.status = Some(error.to_string());
                cx.notify();
                return;
            }
        };

        let agent = self.active_agent().cloned();
        let project = self.active_project().cloned();
        let workspace_ctx = ai_views::compose_workspace_context(
            agent.as_ref(),
            project.as_ref(),
            &self.memory,
            &self.skills,
            &prompt,
            &self.pending_documents,
            &self.mcp_servers,
            &self.mcp_approvals,
            self.history.is_private(),
            self.allow_web_fetch,
        );
        let system_instructions =
            inject_mentioned_skills(workspace_ctx.system_instructions, &prompt, &self.skills);
        let active_mcp_tools = merge_mentioned_mcp_tools(
            workspace_ctx.active_mcp_tools,
            &prompt,
            &self.mcp_servers,
            &self.mcp_approvals,
        );
        let (host_tools, host_tool_executor) = build_desktop_host_tools_for_prompt(
            self.allow_browser_tools,
            self.allow_contacts_tools,
            self.allow_dictation_tools,
            self.allow_extension_tools,
            &prompt,
        );
        let allow_builtin_tools = self.pending_tools
            || agent.as_ref().is_some_and(|a| a.allow_builtin_tools)
            || !host_tools.is_empty();

        self.last_route_note = route_note;
        self.last_citations.clear();
        self.memory_candidates.clear();
        self.running = true;
        self.status = Some(i18n::text("Generating AI response…"));
        let generation = self.generation.fetch_add(1, Ordering::Relaxed) + 1;
        let guard = self.generation.clone();
        let chat_snapshot = match self.history.get(&target_id) {
            Ok(chat) => chat.clone(),
            Err(error) => {
                self.running = false;
                self.status = Some(error.to_string());
                cx.notify();
                return;
            }
        };
        let tool_log = Arc::new(Mutex::new(Vec::<ToolCallRecord>::new()));
        let options = ai::RunOptions {
            reasoning_effort: dispatch_effort,
            compacted_summary: (!chat_snapshot.compacted_summary.trim().is_empty())
                .then(|| chat_snapshot.compacted_summary.clone()),
            search_pool: self.history.search_sources(Some(&target_id)),
            system_instructions,
            allow_web_fetch: workspace_ctx.allow_web_fetch,
            mcp_tools: active_mcp_tools,
            tool_log: Some(tool_log.clone()),
            images: self.pending_images.clone(),
            host_tools,
            host_tool_executor,
        };
        let run_docs = workspace_ctx.documents;
        let docs_for_cites = run_docs.clone();
        let prompt_for_mem = prompt;
        let shared_sources = i18n::text("Shared Sources");
        let read_only_tool = i18n::text("Read-only Tool");
        let (tx, rx) = mpsc::sync_channel::<Result<Option<String>>>(32);
        std::thread::spawn(move || {
            let active = || guard.load(Ordering::Relaxed) == generation;
            let output = |chunk: &str| {
                anyhow::ensure!(active(), "AI generation stopped");
                tx.send(Ok(Some(chunk.into())))
                    .context("Floating AI Chat closed")?;
                Ok(())
            };
            let result = ai::run_with_options(
                &dispatch_settings,
                &messages,
                &run_docs,
                allow_builtin_tools,
                &options,
                &ai::RunLabels {
                    shared_sources: &shared_sources,
                    read_only_tool: &read_only_tool,
                },
                active,
                output,
            );
            let _ = tx.send(result.map(|_| None));
        });

        cx.spawn(async move |this, cx| loop {
            let mut chunks = String::new();
            let mut completed = None;
            loop {
                match rx.try_recv() {
                    Ok(Ok(Some(chunk))) => chunks.push_str(&chunk),
                    Ok(Ok(None)) => {
                        completed = Some(Ok(()));
                        break;
                    }
                    Ok(Err(error)) => {
                        completed = Some(Err(error));
                        break;
                    }
                    Err(mpsc::TryRecvError::Disconnected) => {
                        completed = Some(Err(anyhow::anyhow!("AI connection closed")));
                        break;
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                }
                if chunks.len() > 50_000 {
                    completed = Some(Err(anyhow::anyhow!("AI response exceeds 50000 bytes")));
                    break;
                }
            }
            let finished = completed.is_some();
            let active = this
                .update(cx, |win, cx| {
                    if win.generation.load(Ordering::Relaxed) != generation {
                        return false;
                    }
                    if !chunks.is_empty() {
                        if let Err(error) = win.history.append(&target_id, &chunks) {
                            completed = Some(Err(error));
                        }
                    }
                    if let Some(result) = completed.take() {
                        win.running = false;
                        win.generation.fetch_add(1, Ordering::Relaxed);
                        if let Ok(mut list) = tool_log.lock() {
                            let records = std::mem::take(&mut *list);
                            let _ = win.history.append_tool_calls(&target_id, records);
                        }
                        win.persist_history();
                        match result {
                            Ok(()) => {
                                win.status = None;
                                win.pending_images.clear();
                                if let Ok(chat) = win.history.get(&target_id) {
                                    let reply_text = chat
                                        .messages
                                        .iter()
                                        .rev()
                                        .find(|m| m.role == "assistant")
                                        .map(|m| m.content.as_str())
                                        .unwrap_or("");
                                    win.last_citations =
                                        ai::extract_verified_citations(reply_text, &docs_for_cites);
                                    if !win.history.is_private() && win.memory.enabled {
                                        win.memory_candidates =
                                            ai_workspace::extract_memory_candidates(
                                                &prompt_for_mem,
                                                reply_text,
                                                &win.memory,
                                            );
                                    }
                                }
                                if let Ok(mut outbox) = win.hud_outbox.lock() {
                                    *outbox = Some(i18n::text("AI reply ready"));
                                }
                                if let Some(next_prompt) = dequeue_followup(&mut win.queued_followups) {
                                    win.dispatch_prompt(next_prompt, cx);
                                }
                            }
                            Err(error) => {
                                win.status = Some(error.to_string());
                            }
                        }
                    }
                    cx.notify();
                    win.running
                })
                .unwrap_or(false);
            if !active || finished {
                break;
            }
            gpui::Timer::after(Duration::from_millis(50)).await;
        })
        .detach();
        cx.notify();
    }

    fn retry_last(&mut self, cx: &mut Context<Self>) {
        if self.running {
            return;
        }
        let Some(id) = self.selected_id.clone() else {
            return;
        };
        match self.history.retry(&id) {
            Ok(prompt) => self.dispatch_prompt(prompt, cx),
            Err(error) => {
                self.status = Some(error.to_string());
                cx.notify();
            }
        }
    }

    fn compact_active(&mut self, cx: &mut Context<Self>) {
        if self.running {
            return;
        }
        let Some(id) = self.selected_id.clone() else {
            return;
        };
        match self.history.compact_conversation(&id, 4) {
            Ok(removed) => {
                self.persist_history();
                self.status = Some(format!("{}: -{removed} msg", i18n::text("Context compacted")));
            }
            Err(error) => self.status = Some(error.to_string()),
        }
        cx.notify();
    }

    fn attach_files(&mut self, cx: &mut Context<Self>) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(i18n::text("Choose Text, PDF, or Image Attachments…").into()),
        });
        cx.spawn(async move |this, cx| {
            let paths = match receiver.await {
                Ok(Ok(Some(paths))) => paths,
                _ => return,
            };
            let result = cx
                .background_executor()
                .spawn(async move { ai_views::attachments(&paths) })
                .await;
            let _ = this.update(cx, |win, cx| {
                match result {
                    Ok((docs, images)) => {
                        let doc_count = docs.len();
                        let img_count = images.len();
                        win.pending_documents = docs.clone();
                        win.pending_images = images;
                        if let Some(id) = win.selected_id.clone() {
                            if let Ok(chat) = win.history.get_mut(&id) {
                                chat.documents = docs;
                            }
                        }
                        win.status = Some(format!(
                            "{doc_count} docs, {img_count} images — {}",
                            i18n::text("attachments ready")
                        ));
                    }
                    Err(error) => win.status = Some(error.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn capture_screen(&mut self, cx: &mut Context<Self>) {
        self.status = Some(i18n::text("Select a region or window to capture…"));
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    #[cfg(target_os = "macos")]
                    {
                        crate::native_apple::screen_capture()
                    }
                    #[cfg(not(target_os = "macos"))]
                    {
                        anyhow::bail!("Interactive screen capture currently requires macOS")
                    }
                })
                .await;
            let _ = this.update(cx, |win, cx| {
                match result {
                    Ok(image) => {
                        if win.pending_images.len() >= 4 {
                            win.status = Some(i18n::text("Attach at most 4 images per message"));
                        } else {
                            let name = image.name.clone();
                            win.pending_images.push(image);
                            win.status = Some(format!(
                                "{}: {name} ({} total)",
                                i18n::text("Captured screen attachment"),
                                win.pending_images.len()
                            ));
                        }
                    }
                    Err(error) => win.status = Some(error.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn run_dictation(&mut self, cx: &mut Context<Self>) {
        if self.dictating {
            return;
        }
        self.dictating = true;
        self.status = Some(i18n::text("Listening for speech dictation (up to 8s)…"));
        cx.notify();
        let settings_ai = self.active_settings.clone();
        let settings_configured = self.settings_configured;
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    #[cfg(target_os = "macos")]
                    {
                        let capture = crate::native_apple::dictate_once(8)?;
                        let dict_cfg = xcast_core::dictation::load_dictation_settings()
                            .unwrap_or_default();
                        let (formatted, used_ai) = if dict_cfg.ai_cleanup && settings_configured {
                            match xcast_core::dictation::post_process_transcript(
                                &settings_ai,
                                &capture.text,
                                dict_cfg.style,
                                || true,
                            ) {
                                Ok(cleaned) if !cleaned.trim().is_empty() => (cleaned, true),
                                _ => (
                                    xcast_core::dictation::format_transcript_offline(
                                        &capture.text,
                                        dict_cfg.style,
                                    ),
                                    false,
                                ),
                            }
                        } else {
                            (
                                xcast_core::dictation::format_transcript_offline(
                                    &capture.text,
                                    dict_cfg.style,
                                ),
                                false,
                            )
                        };
                        if dict_cfg.history_enabled {
                            let _ = xcast_core::dictation::record_dictation(
                                &capture.text,
                                &formatted,
                                dict_cfg.style,
                                used_ai,
                            );
                        }
                        Ok::<String, anyhow::Error>(formatted)
                    }
                    #[cfg(not(target_os = "macos"))]
                    {
                        let _ = (settings_ai, settings_configured);
                        anyhow::bail!("On-device speech dictation currently requires macOS Speech framework")
                    }
                })
                .await;
            let _ = this.update(cx, |win, cx| {
                win.dictating = false;
                match res {
                    Ok(formatted) => {
                        let current = win.composer_input.read(cx).text();
                        let next_text = if current.trim().is_empty() {
                            formatted
                        } else {
                            format!("{}\n{formatted}", current.trim_end())
                        };
                        win.composer_input
                            .update(cx, |input, cx| input.set_text(&next_text, cx));
                        win.status = Some(i18n::text("Dictation inserted into composer"));
                    }
                    Err(error) => win.status = Some(error.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn save_memory_candidate(&mut self, index: usize, cx: &mut Context<Self>) {
        if index >= self.memory_candidates.len() {
            return;
        }
        let cand = self.memory_candidates.remove(index);
        match ai_workspace::add_memory_item(&cand.content, &cand.category, false) {
            Ok(updated) => {
                self.memory = updated;
                self.status = Some(i18n::text("Saved memory item"));
            }
            Err(error) => self.status = Some(error.to_string()),
        }
        cx.notify();
    }

    fn dismiss_memory_candidate(&mut self, index: usize, cx: &mut Context<Self>) {
        if index < self.memory_candidates.len() {
            self.memory_candidates.remove(index);
            cx.notify();
        }
    }

    fn toggle_pin(&mut self, id: &str, cx: &mut Context<Self>) {
        match self.history.toggle_pin(id) {
            Ok(pinned) => {
                self.persist_history();
                self.status = Some(i18n::text(if pinned {
                    "Conversation pinned"
                } else {
                    "Conversation unpinned"
                }));
            }
            Err(error) => self.status = Some(error.to_string()),
        }
        cx.notify();
    }

    fn toggle_archive(&mut self, id: &str, cx: &mut Context<Self>) {
        let currently_archived = self.history.get(id).is_ok_and(|c| c.archived);
        match self.history.set_archived(id, !currently_archived) {
            Ok(()) => {
                self.persist_history();
                self.status = Some(i18n::text(if currently_archived {
                    "Conversation unarchived"
                } else {
                    "Conversation archived"
                }));
            }
            Err(error) => self.status = Some(error.to_string()),
        }
        cx.notify();
    }

    fn move_to_trash(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.selected_id.as_deref() == Some(id) {
            self.stop_generation(cx);
        }
        match self.history.soft_delete(id, ai_history::unix_now()) {
            Ok(()) => {
                self.persist_history();
                if self.selected_id.as_deref() == Some(id) {
                    self.selected_id = self
                        .history
                        .filtered(self.filter, "")
                        .first()
                        .map(|c| c.id.clone());
                }
                self.status = Some(i18n::text("Moved conversation to Trash (60d recovery)"));
            }
            Err(error) => self.status = Some(error.to_string()),
        }
        cx.notify();
    }

    fn restore_from_trash(&mut self, id: &str, cx: &mut Context<Self>) {
        match self.history.restore(id) {
            Ok(()) => {
                self.persist_history();
                self.filter = ConversationFilter::Active;
                self.selected_id = Some(id.to_owned());
                self.status = Some(i18n::text("Conversation restored"));
            }
            Err(error) => self.status = Some(error.to_string()),
        }
        cx.notify();
    }

    fn purge_permanent(&mut self, id: &str, cx: &mut Context<Self>) {
        match self.history.purge_conversation(id) {
            Ok(()) => {
                self.persist_history();
                if self.selected_id.as_deref() == Some(id) {
                    self.selected_id = self
                        .history
                        .filtered(self.filter, "")
                        .first()
                        .map(|c| c.id.clone());
                }
                self.status = Some(i18n::text("Conversation permanently deleted"));
            }
            Err(error) => self.status = Some(error.to_string()),
        }
        cx.notify();
    }

    fn copy_text(&mut self, text: &str, status_msg: &str, cx: &mut Context<Self>) {
        match clipboard::request(&serde_json::json!({"method": "write", "text": text})) {
            Ok(_) => self.status = Some(i18n::text(status_msg)),
            Err(error) => self.status = Some(error.to_string()),
        }
        cx.notify();
    }

    fn toggle_private_mode(&mut self, cx: &mut Context<Self>) {
        let was_private = self.history.is_private();
        if was_private {
            if let Ok(key) =
                crate::crypto::Key::local_history(&ai_history::path().to_string_lossy(), true)
            {
                self.history.set_key(key);
            }
        }
        match self.history.toggle_private(&ai_history::path()) {
            Ok(()) => {
                self.selected_id = self
                    .history
                    .filtered(self.filter, "")
                    .first()
                    .map(|c| c.id.clone());
                self.revision.fetch_add(1, Ordering::Relaxed);
                self.status = Some(i18n::text(if self.history.is_private() {
                    "Private mode enabled (in-memory only)"
                } else {
                    "Conversation history enabled"
                }));
            }
            Err(error) => self.status = Some(error.to_string()),
        }
        cx.notify();
    }

    fn apply_saved_command(&mut self, cmd: &AiCommand, window: &mut Window, cx: &mut Context<Self>) {
        let expanded = expand_command_snippet(&cmd.prompt, || {
            clipboard::request(&serde_json::json!({"method": "read_text", "respect_privacy": true}))
                .ok()
                .and_then(|v| v["text"].as_str().map(str::to_owned))
        });
        let existing = self.composer_input.read(cx).text().to_owned();
        let next = if existing.trim().is_empty() {
            expanded
        } else {
            format!("{expanded}\n\n{existing}")
        };
        self.reasoning_effort = cmd.reasoning_effort;
        self.pending_tools = cmd.allow_tools;
        self.composer_input
            .update(cx, |input, cx| input.set_text(&next, cx));
        let composer_focus = self.composer_input.read(cx).focus_handle(cx);
        window.focus(&composer_focus);
        self.status = Some(format!("{}: {}", i18n::text("Applied command"), cmd.title));
        cx.notify();
    }

    fn pill_button(
        &self,
        id: impl Into<gpui::ElementId>,
        label: String,
        active: bool,
        colors: theme::Palette,
    ) -> gpui::Stateful<gpui::Div> {
        div()
            .id(id)
            .px_2p5()
            .py(px(4.))
            .rounded(px(7.))
            .text_xs()
            .font_weight(gpui::FontWeight::MEDIUM)
            .cursor_pointer()
            .border_1()
            .border_color(if active { colors.focus } else { colors.divider })
            .bg(if active { colors.selected } else { colors.surface })
            .text_color(colors.text)
            .when(!active, |s| s.hover(|h| h.bg(colors.hover)))
            .child(label)
    }

    fn render_markdown_blocks(&self, source: &str, colors: theme::Palette) -> Vec<gpui::AnyElement> {
        let blocks = markdown::blocks(source);
        let mut out = Vec::with_capacity(blocks.len());
        for block in blocks {
            match block.kind {
                markdown::BlockKind::Code => out.push(
                    div()
                        .p_2()
                        .rounded(px(6.))
                        .bg(colors.code)
                        .border_1()
                        .border_color(colors.border)
                        .text_xs()
                        .text_color(colors.text)
                        .child(block.text)
                        .into_any_element(),
                ),
                markdown::BlockKind::Quote => out.push(
                    div()
                        .pl_3()
                        .py_1()
                        .border_l_1()
                        .border_color(colors.focus)
                        .text_sm()
                        .text_color(colors.secondary)
                        .child(block.text)
                        .into_any_element(),
                ),
                markdown::BlockKind::Heading(level) => {
                    let el = div().font_weight(gpui::FontWeight::BOLD).text_color(colors.text);
                    let sized = match level {
                        1 => el.text_lg(),
                        2 => el.text_base(),
                        _ => el.text_sm(),
                    };
                    out.push(sized.child(block.text).into_any_element());
                }
                markdown::BlockKind::Rule => {
                    out.push(div().my_1().h(px(1.)).bg(colors.border).into_any_element());
                }
                markdown::BlockKind::List => out.push(
                    div()
                        .text_sm()
                        .text_color(colors.text)
                        .child(block.text)
                        .into_any_element(),
                ),
                markdown::BlockKind::TableHeader(_) | markdown::BlockKind::TableRow(_) => {
                    let (is_header, cells) = match block.kind {
                        markdown::BlockKind::TableHeader(cells) => (true, cells),
                        markdown::BlockKind::TableRow(cells) => (false, cells),
                        _ => unreachable!(),
                    };
                    let mut row = div().flex().w_full().border_b_1().border_color(colors.border);
                    for cell in cells {
                        row = row.child(
                            div()
                                .flex_1()
                                .px_2()
                                .py_1()
                                .text_xs()
                                .when(is_header, |d| d.font_weight(gpui::FontWeight::BOLD).bg(colors.surface))
                                .text_color(colors.text)
                                .child(cell),
                        );
                    }
                    out.push(row.into_any_element());
                }
                markdown::BlockKind::Image { source, .. } => {
                    out.push(
                        div()
                            .text_xs()
                            .text_color(colors.muted)
                            .child(format!("[image: {source}]"))
                            .into_any_element(),
                    );
                }
                markdown::BlockKind::Paragraph => {
                    let highlights = block
                        .spans
                        .iter()
                        .map(|span| {
                            (
                                span.start..span.end,
                                gpui::HighlightStyle {
                                    font_weight: span.bold.then_some(gpui::FontWeight::BOLD),
                                    font_style: span.italic.then_some(gpui::FontStyle::Italic),
                                    background_color: span.code.then_some(colors.surface.into()),
                                    strikethrough: span
                                        .strike
                                        .then_some(gpui::StrikethroughStyle::default()),
                                    ..Default::default()
                                },
                            )
                        })
                        .collect::<Vec<_>>();
                    out.push(
                        div()
                            .text_sm()
                            .text_color(colors.text)
                            .child(StyledText::new(block.text).with_highlights(highlights))
                            .into_any_element(),
                    );
                }
            }
        }
        out
    }
}

impl Focusable for AiChatWindow {
    fn focus_handle(&self, _: &App) -> gpui::FocusHandle {
        self.focus.clone()
    }
}

impl Render for AiChatWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme::palette(cx);
        let query = self.search_input.read(cx).text().to_owned();
        let filtered_chats = self
            .history
            .filtered(self.filter, &query)
            .into_iter()
            .cloned()
            .collect::<Vec<_>>();
        let active_chat = self.active_chat().cloned();
        let now = ai_history::unix_now();
        let context_window = self.effective_context_window();
        let est_tokens = active_chat.as_ref().map_or(0, Conversation::estimate_tokens);
        let token_label = format_token_usage(est_tokens, context_window);

        let provider_label = self
            .active_profile
            .as_ref()
            .map(|p| format!("{} · {}", p.name, p.model))
            .unwrap_or_else(|| {
                if self.active_settings.model.is_empty() {
                    i18n::text("No Provider")
                } else {
                    self.active_settings.model.clone()
                }
            });

        let mut sidebar = div().flex().flex_col().gap_1().w_full();
        for (idx, chat) in filtered_chats.iter().enumerate() {
            let id_select = chat.id.clone();
            let id_pin = chat.id.clone();
            let id_del = chat.id.clone();
            let id_restore = chat.id.clone();
            let is_selected = self.selected_id.as_deref() == Some(chat.id.as_str());
            let mut sub = format!("{}m · ~{}t", chat.messages.len(), chat.estimate_tokens());
            if chat.is_trashed() {
                sub.push_str(&format!(" · {}d", chat.days_until_purge(now)));
            }
            sidebar = sidebar.child(
                div()
                    .id(("ai-chat-row", idx as u64))
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .px_2p5()
                    .py(px(7.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(if is_selected { colors.border } else { gpui::rgba(0x00000000) })
                    .cursor_pointer()
                    .when(is_selected, |el| el.bg(colors.selected))
                    .when(!is_selected, |el| el.hover(|s| s.bg(colors.hover)))
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            this.select_chat(&id_select, cx);
                        }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_1()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_sm()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(colors.text)
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .child(if chat.pinned {
                                        format!("★ {}", chat.display_title())
                                    } else {
                                        chat.display_title()
                                    }),
                            )
                            .when(!chat.is_trashed(), |row| {
                                row.child(
                                    div()
                                        .id(("ai-chat-pin", idx as u64))
                                        .px_1()
                                        .text_xs()
                                        .text_color(if chat.pinned { colors.focus } else { colors.muted })
                                        .cursor_pointer()
                                        .on_mouse_down(
                                            gpui::MouseButton::Left,
                                            cx.listener(move |this, _, _, cx| {
                                                this.toggle_pin(&id_pin, cx);
                                            }),
                                        )
                                        .child(if chat.pinned { "★" } else { "☆" }),
                                )
                                .child(
                                    div()
                                        .id(("ai-chat-trash", idx as u64))
                                        .px_1()
                                        .text_xs()
                                        .text_color(colors.muted)
                                        .cursor_pointer()
                                        .on_mouse_down(
                                            gpui::MouseButton::Left,
                                            cx.listener(move |this, _, _, cx| {
                                                this.move_to_trash(&id_del, cx);
                                            }),
                                        )
                                        .child("×"),
                                )
                            })
                            .when(chat.is_trashed(), |row| {
                                row.child(
                                    div()
                                        .id(("ai-chat-restore", idx as u64))
                                        .px_1()
                                        .text_xs()
                                        .text_color(colors.focus)
                                        .cursor_pointer()
                                        .on_mouse_down(
                                            gpui::MouseButton::Left,
                                            cx.listener(move |this, _, _, cx| {
                                                this.restore_from_trash(&id_restore, cx);
                                            }),
                                        )
                                        .child("↺"),
                                )
                            }),
                    )
                    .child(div().text_xs().text_color(colors.muted).child(sub)),
            );
        }
        if filtered_chats.is_empty() {
            sidebar = sidebar.child(
                div()
                    .p_3()
                    .text_xs()
                    .text_color(colors.muted)
                    .child(i18n::text("No conversations in this view")),
            );
        }

        let mut transcript_items = Vec::new();
        if let Some(chat) = &active_chat {
            if !chat.compacted_summary.trim().is_empty() {
                transcript_items.push(
                    div()
                        .p_2()
                        .rounded(px(6.))
                        .bg(colors.surface)
                        .border_1()
                        .border_color(colors.border)
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_xs()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(colors.focus)
                                .child(format!(
                                    "{} ({} turns)",
                                    i18n::text("Compacted Context Summary"),
                                    chat.compacted_turns
                                )),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(colors.secondary)
                                .child(chat.compacted_summary.clone()),
                        )
                        .into_any_element(),
                );
            }
            for (msg_idx, msg) in chat.messages.iter().enumerate() {
                let is_user = msg.role == "user";
                let prompt_clone = msg.content.clone();
                let copy_payload = msg.content.clone();
                let blocks = if msg.content.is_empty() && !is_user && self.running {
                    vec![div()
                        .text_sm()
                        .text_color(colors.muted)
                        .child(i18n::text("Generating AI response…"))
                        .into_any_element()]
                } else {
                    self.render_markdown_blocks(&msg.content, colors)
                };
                transcript_items.push(
                    div()
                        .p_3()
                        .rounded(px(8.))
                        .bg(if is_user { colors.selected } else { colors.surface })
                        .border_1()
                        .border_color(colors.border)
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .text_xs()
                                        .font_weight(gpui::FontWeight::BOLD)
                                        .text_color(if is_user { colors.focus } else { colors.text })
                                        .child(i18n::text(if is_user { "You" } else { "Assistant" })),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .when(is_user && !self.running && !chat.is_trashed(), |bar| {
                                            bar.child(
                                                div()
                                                    .id(("ai-edit-turn", msg_idx as u64))
                                                    .text_xs()
                                                    .text_color(colors.muted)
                                                    .cursor_pointer()
                                                    .on_mouse_down(
                                                        gpui::MouseButton::Left,
                                                        cx.listener(move |this, _, window, cx| {
                                                            this.editing_turn = Some(msg_idx);
                                                            this.composer_input.update(cx, |input, cx| {
                                                                input.set_text(&prompt_clone, cx);
                                                            });
                                                            let composer_focus =
                                                                this.composer_input.read(cx).focus_handle(cx);
                                                            window.focus(&composer_focus);
                                                            this.status = Some(i18n::text(
                                                                "Editing turn · Enter sends branched prompt, Esc cancels",
                                                            ));
                                                            cx.notify();
                                                        }),
                                                    )
                                                    .child(i18n::text("Edit & Resend")),
                                            )
                                        })
                                        .when(!msg.content.is_empty(), |bar| {
                                            bar.child(
                                                div()
                                                    .id(("ai-copy-turn", msg_idx as u64))
                                                    .text_xs()
                                                    .text_color(colors.muted)
                                                    .cursor_pointer()
                                                    .on_mouse_down(
                                                        gpui::MouseButton::Left,
                                                        cx.listener(move |this, _, _, cx| {
                                                            this.copy_text(
                                                                &copy_payload,
                                                                "Copied to clipboard",
                                                                cx,
                                                            );
                                                        }),
                                                    )
                                                    .child(i18n::text("Copy")),
                                            )
                                        }),
                                ),
                        )
                        .children(blocks)
                        .into_any_element(),
                );
            }
        }
        let agent_label = self
            .active_agent()
            .map(|a| format!("{}: {}", i18n::text("Agent"), a.name))
            .unwrap_or_else(|| format!("{}: {}", i18n::text("Agent"), i18n::text("None")));
        let project_label = self
            .active_project()
            .map(|p| format!("{}: {}", i18n::text("Project"), p.name))
            .unwrap_or_else(|| format!("{}: {}", i18n::text("Project"), i18n::text("None")));
        let approved_mcp_count = mcp::build_approved_bindings(
            &self.mcp_servers,
            &self.mcp_approvals,
            self.active_agent().map(|a| a.allowed_mcp_servers.as_slice()),
        )
        .len();
        if let Some(chat) = &active_chat {
            if !chat.tool_calls.is_empty() {
                let mut rows = div().flex().flex_col().gap_1();
                for rec in chat.tool_calls.iter().rev().take(8) {
                    let badge = if rec.is_error { "ERR" } else { "OK" };
                    let target = rec
                        .server_name
                        .as_deref()
                        .map(|s| format!("{s}/{}", rec.tool_name))
                        .unwrap_or_else(|| rec.tool_name.clone());
                    rows = rows.child(
                        div()
                            .text_xs()
                            .text_color(if rec.is_error { colors.danger } else { colors.secondary })
                            .child(format!(
                                "• {target} [{badge} · {}ms] {} → {}",
                                rec.duration_ms, rec.arguments_summary, rec.result_excerpt
                            )),
                    );
                }
                transcript_items.push(
                    div()
                        .p_2()
                        .rounded(px(6.))
                        .bg(colors.surface)
                        .border_1()
                        .border_color(colors.border)
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_xs()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(colors.focus)
                                .child(format!(
                                    "{} ({})",
                                    i18n::text("Tool Calls & Results"),
                                    chat.tool_calls.len()
                                )),
                        )
                        .child(rows)
                        .into_any_element(),
                );
            }
        }
        if !self.last_citations.is_empty() {
            let mut rows = div().flex().flex_col().gap_1();
            for cite in &self.last_citations {
                let status_tag = i18n::text(if cite.verified { "Verified" } else { "Unverified" });
                let text = if cite.excerpt.is_empty() {
                    format!(
                        "• [{}] {} ({}) — {}",
                        cite.source_id, cite.doc_name, cite.line_range, status_tag
                    )
                } else {
                    format!(
                        "• [{}] {} ({}) — {}: “{}”",
                        cite.source_id, cite.doc_name, cite.line_range, status_tag, cite.excerpt
                    )
                };
                rows = rows.child(
                    div()
                        .text_xs()
                        .text_color(if cite.verified { colors.secondary } else { colors.danger })
                        .child(text),
                );
            }
            transcript_items.push(
                div()
                    .p_2()
                    .rounded(px(6.))
                    .bg(colors.surface)
                    .border_1()
                    .border_color(colors.border)
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(colors.focus)
                            .child(format!(
                                "{} ({})",
                                i18n::text("Source Citations"),
                                self.last_citations.len()
                            )),
                    )
                    .child(rows)
                    .into_any_element(),
            );
        }
        if transcript_items.is_empty() {
            transcript_items.push(
                div()
                    .p_4()
                    .text_sm()
                    .text_color(colors.muted)
                    .child(i18n::text(if self.settings_configured {
                        "Start a conversation below or pick a saved AI command."
                    } else {
                        "Configure an AI provider in AI Providers & Models to start chatting."
                    }))
                    .into_any_element(),
            );
        }

        let command_chips = self.commands.iter().take(6).cloned().collect::<Vec<_>>();
        let filter_options = [
            ConversationFilter::Active,
            ConversationFilter::Pinned,
            ConversationFilter::Archived,
            ConversationFilter::Trash,
        ];
        let active_id_for_actions = active_chat.as_ref().map(|c| c.id.clone());
        let active_is_trashed = active_chat.as_ref().is_some_and(Conversation::is_trashed);
        let active_is_archived = active_chat.as_ref().is_some_and(|c| c.archived);
        let queue_count = self.queued_followups.len();
        let composer_focused = self.composer_input.read(cx).focus_handle(cx).is_focused(window);
        let composer_text = self.composer_input.read(cx).text().to_owned();
        let mention_popover = self.active_mention_popover(&composer_text);
        let mention_selected = mention_popover
            .as_ref()
            .map(|(_, _, items)| self.mention_selected.min(items.len().saturating_sub(1)))
            .unwrap_or(0);

        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(colors.window)
            .text_color(colors.text)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                let key = &event.keystroke;
                if key.modifiers.platform && key.modifiers.shift && key.key == "p" {
                    this.toggle_float_on_top(cx);
                    return;
                }
                if key.modifiers.platform && key.key == "n" {
                    this.begin_new_chat(window, cx);
                    return;
                }
                if composer_focused {
                    let current_text = this.composer_input.read(cx).text().to_owned();
                    if let Some((at_offset, prefix, matches)) =
                        this.active_mention_popover(&current_text)
                    {
                        let count = matches.len();
                        match key.key.as_str() {
                            "up" if !key.modifiers.platform
                                && !key.modifiers.control
                                && !key.modifiers.alt =>
                            {
                                this.mention_selected =
                                    (this.mention_selected.min(count - 1) + count - 1) % count;
                                cx.stop_propagation();
                                cx.notify();
                                return;
                            }
                            "down"
                                if !key.modifiers.platform
                                    && !key.modifiers.control
                                    && !key.modifiers.alt =>
                            {
                                this.mention_selected =
                                    (this.mention_selected.min(count - 1) + 1) % count;
                                cx.stop_propagation();
                                cx.notify();
                                return;
                            }
                            "tab" | "enter"
                                if !key.modifiers.shift
                                    && !key.modifiers.platform
                                    && !key.modifiers.control
                                    && !key.modifiers.alt =>
                            {
                                let idx = this.mention_selected.min(count - 1);
                                let slug = matches[idx].slug.clone();
                                this.accept_mention(at_offset, &slug, Some(window), cx);
                                cx.stop_propagation();
                                return;
                            }
                            "escape" => {
                                this.mention_dismissed_query = Some((at_offset, prefix));
                                this.mention_selected = 0;
                                cx.stop_propagation();
                                cx.notify();
                                return;
                            }
                            _ => {}
                        }
                    }
                }
                if key.key == "escape" && this.editing_turn.is_some() {
                    this.editing_turn = None;
                    this.status = Some(i18n::text("Cancelled turn edit"));
                    cx.notify();
                    return;
                }
                if key.key == "enter" && !key.modifiers.platform && !key.modifiers.control && composer_focused {
                    if key.modifiers.shift {
                        this.composer_input
                            .update(cx, |input, cx| input.insert_newline(cx));
                    } else {
                        this.submit_composer(cx);
                    }
                }
            }))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .bg(colors.wash)
                    .border_b_1()
                    .border_color(colors.divider)
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_1()
                            .child(
                                self.pill_button("ai-new", i18n::text("+ New Chat"), false, colors)
                                    .on_mouse_down(
                                        gpui::MouseButton::Left,
                                        cx.listener(|this, _, window, cx| {
                                            this.begin_new_chat(window, cx);
                                        }),
                                    ),
                            )
                            .child(
                                self.pill_button("ai-provider", provider_label, false, colors)
                                    .on_mouse_down(
                                        gpui::MouseButton::Left,
                                        cx.listener(|this, _, window, cx| {
                                            this.cycle_provider(window, cx);
                                        }),
                                    ),
                            )
                            .child(
                                self.pill_button(
                                    "ai-reasoning",
                                    format!(
                                        "{}: {}",
                                        i18n::text("Reason"),
                                        i18n::text(self.reasoning_effort.label())
                                    ),
                                    self.reasoning_effort != ReasoningEffort::Off,
                                    colors,
                                )
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.reasoning_effort = this.reasoning_effort.next();
                                        cx.notify();
                                    }),
                                ),
                            )
                            .child(
                                self.pill_button(
                                    "ai-auto",
                                    i18n::text("Auto"),
                                    self.auto_routing,
                                    colors,
                                )
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.auto_routing = !this.auto_routing;
                                        cx.notify();
                                    }),
                                ),
                            )
                            .child(
                                self.pill_button(
                                    "ai-tools",
                                    format!(
                                        "{}: {}",
                                        i18n::text("Tools"),
                                        i18n::text(if self.pending_tools { "On" } else { "Off" })
                                    ),
                                    self.pending_tools,
                                    colors,
                                )
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.pending_tools = !this.pending_tools;
                                        cx.notify();
                                    }),
                                ),
                            )
                            .child(
                                self.pill_button(
                                    "ai-web-fetch",
                                    i18n::text("Web"),
                                    self.allow_web_fetch,
                                    colors,
                                )
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.allow_web_fetch = !this.allow_web_fetch;
                                        cx.notify();
                                    }),
                                ),
                            )
                            .child(
                                self.pill_button(
                                    "ai-agent",
                                    agent_label,
                                    self.selected_agent_id.is_some(),
                                    colors,
                                )
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.cycle_agent(cx);
                                    }),
                                ),
                            )
                            .child(
                                self.pill_button(
                                    "ai-project",
                                    project_label,
                                    self.selected_project_id.is_some(),
                                    colors,
                                )
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.cycle_project(cx);
                                    }),
                                ),
                            )
                            .child(
                                self.pill_button(
                                    "ai-mcp-count",
                                    format!("MCP: {approved_mcp_count}"),
                                    approved_mcp_count > 0,
                                    colors,
                                )
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        this.reload_state();
                                        this.status = Some(format!(
                                            "{}: {approved_mcp_count}",
                                            i18n::text("Approved MCP tools active")
                                        ));
                                        cx.notify();
                                    }),
                                ),
                            )
                            .child(
                                self.pill_button(
                                    "ai-browser-tools",
                                    i18n::text("Browser"),
                                    self.allow_browser_tools,
                                    colors,
                                )
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.allow_browser_tools = !this.allow_browser_tools;
                                        cx.notify();
                                    }),
                                ),
                            )
                            .child(
                                self.pill_button(
                                    "ai-contacts-tools",
                                    i18n::text("Contacts"),
                                    self.allow_contacts_tools,
                                    colors,
                                )
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.allow_contacts_tools = !this.allow_contacts_tools;
                                        cx.notify();
                                    }),
                                ),
                            )
                            .child(
                                self.pill_button(
                                    "ai-dictation-tools",
                                    i18n::text("Voice Tools"),
                                    self.allow_dictation_tools,
                                    colors,
                                )
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.allow_dictation_tools = !this.allow_dictation_tools;
                                        cx.notify();
                                    }),
                                ),
                            )
                            .child(
                                self.pill_button(
                                    "ai-extension-tools",
                                    i18n::text("Ext Tools"),
                                    self.allow_extension_tools,
                                    colors,
                                )
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.allow_extension_tools = !this.allow_extension_tools;
                                        cx.notify();
                                    }),
                                ),
                            )
                            .child(
                                self.pill_button(
                                    "ai-attach",
                                    if self.pending_documents.is_empty() && self.pending_images.is_empty() {
                                        i18n::text("Attach…")
                                    } else {
                                        format!(
                                            "{} ({})",
                                            i18n::text("Attach…"),
                                            self.pending_documents.len() + self.pending_images.len()
                                        )
                                    },
                                    !self.pending_documents.is_empty() || !self.pending_images.is_empty(),
                                    colors,
                                )
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.attach_files(cx);
                                    }),
                                ),
                            )
                            .child(
                                self.pill_button(
                                    "ai-capture-screen",
                                    i18n::text("Capture Screen"),
                                    !self.pending_images.is_empty(),
                                    colors,
                                )
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.capture_screen(cx);
                                    }),
                                ),
                            )
                            .child(
                                self.pill_button(
                                    "ai-dictate-btn",
                                    i18n::text(if self.dictating { "Listening…" } else { "Dictate" }),
                                    self.dictating,
                                    colors,
                                )
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.run_dictation(cx);
                                    }),
                                ),
                            )
                            .child(
                                self.pill_button(
                                    "ai-compact",
                                    i18n::text("Compact"),
                                    false,
                                    colors,
                                )
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.compact_active(cx);
                                    }),
                                ),
                            )
                            .child(
                                self.pill_button(
                                    "ai-float",
                                    i18n::text(if self.float_on_top { "Pinned on Top" } else { "Pin Window" }),
                                    self.float_on_top,
                                    colors,
                                )
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.toggle_float_on_top(cx);
                                    }),
                                ),
                            ),
                    )
                    .child(div().text_xs().text_color(colors.muted).child(token_label)),
            )
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .w(px(250.))
                            .flex_shrink_0()
                            .h_full()
                            .bg(colors.wash)
                            .border_r_1()
                            .border_color(colors.divider)
                            .child(
                                div()
                                    .p_2()
                                    .border_b_1()
                                    .border_color(colors.subtle_divider)
                                    .flex()
                                    .flex_col()
                                    .gap_2()
                                    .child(self.search_input.clone())
                                    .child(
                                        div().flex().flex_wrap().gap_1().children(
                                            filter_options.into_iter().map(|opt| {
                                                let active = self.filter == opt;
                                                self.pill_button(
                                                    ("ai-filter", opt as u64),
                                                    i18n::text(filter_tab_label(opt)),
                                                    active,
                                                    colors,
                                                )
                                                .on_mouse_down(
                                                    gpui::MouseButton::Left,
                                                    cx.listener(move |this, _, _, cx| {
                                                        this.filter = opt;
                                                        this.selected_id = this
                                                            .history
                                                            .filtered(opt, this.search_input.read(cx).text())
                                                            .first()
                                                            .map(|c| c.id.clone());
                                                        cx.notify();
                                                    }),
                                                )
                                            }),
                                        ),
                                    ),
                            )
                            .child(
                                div()
                                    .id("ai-chat-sidebar-scroll")
                                    .flex_1()
                                    .min_h_0()
                                    .p_2()
                                    .overflow_y_scroll()
                                    .overflow_x_hidden()
                                    .track_scroll(&self.list_scroll)
                                    .child(sidebar),
                            )
                            .child(
                                div()
                                    .px_2()
                                    .py(px(6.))
                                    .border_t_1()
                                    .border_color(colors.subtle_divider)
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        self.pill_button(
                                            "ai-private-toggle",
                                            i18n::text(if self.history.is_private() {
                                                "Private: On"
                                            } else {
                                                "Private: Off"
                                            }),
                                            self.history.is_private(),
                                            colors,
                                        )
                                        .on_mouse_down(
                                            gpui::MouseButton::Left,
                                            cx.listener(|this, _, _, cx| {
                                                this.toggle_private_mode(cx);
                                            }),
                                        ),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .when_some(active_id_for_actions, |col, id| {
                                let id_arch = id.clone();
                                let id_del = id.clone();
                                let id_restore = id.clone();
                                let md = active_chat
                                    .as_ref()
                                    .map(Conversation::to_markdown)
                                    .unwrap_or_default();
                                col.child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap_2()
                                        .px_3()
                                        .py(px(6.))
                                        .border_b_1()
                                        .border_color(colors.subtle_divider)
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .text_xs()
                                                .text_color(colors.muted)
                                                .overflow_hidden()
                                                .whitespace_nowrap()
                                                .child(
                                                    self.last_route_note
                                                        .clone()
                                                        .unwrap_or_else(|| {
                                                            active_chat
                                                                .as_ref()
                                                                .map_or_else(String::new, Conversation::display_title)
                                                        }),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap_1()
                                                .child(
                                                    self.pill_button(
                                                        "ai-export-md",
                                                        i18n::text("Export MD"),
                                                        false,
                                                        colors,
                                                    )
                                                    .on_mouse_down(
                                                        gpui::MouseButton::Left,
                                                        cx.listener(move |this, _, _, cx| {
                                                            this.copy_text(
                                                                &md,
                                                                "Markdown transcript copied to clipboard",
                                                                cx,
                                                            );
                                                        }),
                                                    ),
                                                )
                                                .when(!active_is_trashed, |bar| {
                                                    bar.child(
                                                        self.pill_button(
                                                            "ai-archive-btn",
                                                            i18n::text(if active_is_archived {
                                                                "Unarchive"
                                                            } else {
                                                                "Archive"
                                                            }),
                                                            active_is_archived,
                                                            colors,
                                                        )
                                                        .on_mouse_down(
                                                            gpui::MouseButton::Left,
                                                            cx.listener(move |this, _, _, cx| {
                                                                this.toggle_archive(&id_arch, cx);
                                                            }),
                                                        ),
                                                    )
                                                })
                                                .when(active_is_trashed, |bar| {
                                                    bar.child(
                                                        self.pill_button(
                                                            "ai-restore-btn",
                                                            i18n::text("Restore"),
                                                            true,
                                                            colors,
                                                        )
                                                        .on_mouse_down(
                                                            gpui::MouseButton::Left,
                                                            cx.listener(move |this, _, _, cx| {
                                                                this.restore_from_trash(&id_restore, cx);
                                                            }),
                                                        ),
                                                    )
                                                    .child(
                                                        self.pill_button(
                                                            "ai-purge-btn",
                                                            i18n::text("Delete Permanently"),
                                                            false,
                                                            colors,
                                                        )
                                                        .on_mouse_down(
                                                            gpui::MouseButton::Left,
                                                            cx.listener(move |this, _, _, cx| {
                                                                this.purge_permanent(&id_del, cx);
                                                            }),
                                                        ),
                                                    )
                                                }),
                                        ),
                                )
                            })
                            .child(
                                div()
                                    .id("ai-chat-transcript-scroll")
                                    .flex_1()
                                    .min_h_0()
                                    .p_3()
                                    .overflow_y_scroll()
                                    .overflow_x_hidden()
                                    .track_scroll(&self.chat_scroll)
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap_3()
                                            .children(transcript_items),
                                    ),
                            )
                            .child(
                                div()
                                    .px_3()
                                    .py(px(6.))
                                    .border_t_1()
                                    .border_color(colors.subtle_divider)
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap_1()
                                    .children(command_chips.into_iter().enumerate().map(|(i, cmd)| {
                                        let label = cmd.title.clone();
                                        self.pill_button(("ai-cmd-chip", i as u64), label, false, colors)
                                            .on_mouse_down(
                                                gpui::MouseButton::Left,
                                                cx.listener(move |this, _, window, cx| {
                                                    this.apply_saved_command(&cmd, window, cx);
                                                }),
                                            )
                                    })),
                            )
                            .when(!self.memory_candidates.is_empty(), |col| {
                                let cands = self.memory_candidates.clone();
                                col.child(
                                    div()
                                        .px_3()
                                        .py(px(6.))
                                        .border_t_1()
                                        .border_color(colors.subtle_divider)
                                        .bg(colors.surface)
                                        .flex()
                                        .flex_wrap()
                                        .items_center()
                                        .gap_2()
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                .text_color(colors.focus)
                                                .child(i18n::text("Suggested Memory:")),
                                        )
                                        .children(cands.into_iter().enumerate().map(|(idx, cand)| {
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap_1()
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(colors.secondary)
                                                        .child(format!("[{}] {}", cand.category, cand.content)),
                                                )
                                                .child(
                                                    self.pill_button(
                                                        ("ai-mem-save", idx as u64),
                                                        i18n::text("Save Memory"),
                                                        true,
                                                        colors,
                                                    )
                                                    .on_mouse_down(
                                                        gpui::MouseButton::Left,
                                                        cx.listener(move |this, _, _, cx| {
                                                            this.save_memory_candidate(idx, cx);
                                                        }),
                                                    ),
                                                )
                                                .child(
                                                    self.pill_button(
                                                        ("ai-mem-dismiss", idx as u64),
                                                        i18n::text("Dismiss"),
                                                        false,
                                                        colors,
                                                    )
                                                    .on_mouse_down(
                                                        gpui::MouseButton::Left,
                                                        cx.listener(move |this, _, _, cx| {
                                                            this.dismiss_memory_candidate(idx, cx);
                                                        }),
                                                    ),
                                                )
                                        })),
                                )
                            })
                            .child(
                                div()
                                    .p_3()
                                    .border_t_1()
                                    .border_color(colors.border)
                                    .flex()
                                    .flex_col()
                                    .gap_2()
                                    .when_some(mention_popover, |composer_col, (at_offset, _, items)| {
                                        let mut rows = div().flex().flex_col().gap(px(2.));
                                        for (idx, cand) in items.into_iter().enumerate() {
                                            let is_sel = idx == mention_selected;
                                            let slug = cand.slug.clone();
                                            let badge = match cand.kind {
                                                MentionKind::Skill => i18n::text("Skill"),
                                                MentionKind::Extension => i18n::text("Extension"),
                                                MentionKind::McpServer => "MCP".to_owned(),
                                            };
                                            rows = rows.child(
                                                div()
                                                    .id(("ai-mention-item", idx as u64))
                                                    .flex()
                                                    .items_center()
                                                    .justify_between()
                                                    .gap_2()
                                                    .px_2()
                                                    .py(px(5.))
                                                    .rounded(px(6.))
                                                    .border_1()
                                                    .border_color(if is_sel {
                                                        colors.focus
                                                    } else {
                                                        gpui::rgba(0x00000000)
                                                    })
                                                    .when(is_sel, |r| r.bg(colors.selected))
                                                    .when(!is_sel, |r| r.hover(|h| h.bg(colors.hover)))
                                                    .cursor_pointer()
                                                    .on_mouse_down(
                                                        gpui::MouseButton::Left,
                                                        cx.listener(move |this, _, window, cx| {
                                                            this.accept_mention(
                                                                at_offset,
                                                                &slug,
                                                                Some(window),
                                                                cx,
                                                            );
                                                        }),
                                                    )
                                                    .child(
                                                        div()
                                                            .flex()
                                                            .items_center()
                                                            .gap_2()
                                                            .min_w_0()
                                                            .flex_1()
                                                            .child(
                                                                div()
                                                                    .px_1p5()
                                                                    .py(px(1.))
                                                                    .rounded(px(4.))
                                                                    .bg(colors.wash)
                                                                    .border_1()
                                                                    .border_color(colors.divider)
                                                                    .text_xs()
                                                                    .text_color(colors.focus)
                                                                    .child(badge),
                                                            )
                                                            .child(
                                                                div()
                                                                    .text_xs()
                                                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                                                    .text_color(colors.text)
                                                                    .child(format!("@{}", cand.slug)),
                                                            )
                                                            .child(
                                                                div()
                                                                    .text_xs()
                                                                    .text_color(colors.secondary)
                                                                    .min_w_0()
                                                                    .overflow_hidden()
                                                                    .whitespace_nowrap()
                                                                    .child(cand.title),
                                                            ),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .text_color(colors.muted)
                                                            .min_w_0()
                                                            .overflow_hidden()
                                                            .whitespace_nowrap()
                                                            .child(cand.subtitle),
                                                    ),
                                            );
                                        }
                                        composer_col.child(
                                            div()
                                                .p_2()
                                                .rounded(px(8.))
                                                .bg(colors.surface)
                                                .border_1()
                                                .border_color(colors.border)
                                                .flex()
                                                .flex_col()
                                                .gap_1()
                                                .child(
                                                    div()
                                                        .flex()
                                                        .items_center()
                                                        .justify_between()
                                                        .px_1()
                                                        .child(
                                                            div()
                                                                .text_xs()
                                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                                .text_color(colors.focus)
                                                                .child(i18n::text("@ Mentions")),
                                                        )
                                                        .child(
                                                            div()
                                                                .text_xs()
                                                                .text_color(colors.muted)
                                                                .child(i18n::text("↑↓ Select · Tab/Enter Insert · Esc Dismiss")),
                                                        ),
                                                )
                                                .child(rows),
                                        )
                                    })
                                    .child(
                                        div()
                                            .h(px(78.))
                                            .p_2()
                                            .rounded(px(6.))
                                            .border_1()
                                            .border_color(if self.editing_turn.is_some() {
                                                colors.focus
                                            } else {
                                                colors.border
                                            })
                                            .bg(colors.surface)
                                            .child(self.composer_input.clone()),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .child(
                                                div().text_xs().text_color(colors.muted).child(
                                                    if let Some(turn) = self.editing_turn {
                                                        format!(
                                                            "{} #{}",
                                                            i18n::text("Editing turn"),
                                                            turn + 1
                                                        )
                                                    } else if queue_count > 0 {
                                                        format!(
                                                            "{} ({queue_count})",
                                                            i18n::text("Queued follow-ups")
                                                        )
                                                    } else {
                                                        i18n::text("Enter sends or queues while streaming")
                                                    },
                                                ),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap_2()
                                                    .when(queue_count > 0, |bar| {
                                                        bar.child(
                                                            self.pill_button(
                                                                "ai-clear-queue",
                                                                i18n::text("Clear Queue"),
                                                                false,
                                                                colors,
                                                            )
                                                            .on_mouse_down(
                                                                gpui::MouseButton::Left,
                                                                cx.listener(|this, _, _, cx| {
                                                                    this.queued_followups.clear();
                                                                    cx.notify();
                                                                }),
                                                            ),
                                                        )
                                                    })
                                                    .when(!self.running, |bar| {
                                                        bar.child(
                                                            self.pill_button(
                                                                "ai-retry",
                                                                i18n::text("Retry"),
                                                                false,
                                                                colors,
                                                            )
                                                            .on_mouse_down(
                                                                gpui::MouseButton::Left,
                                                                cx.listener(|this, _, _, cx| {
                                                                    this.retry_last(cx);
                                                                }),
                                                            ),
                                                        )
                                                        .child(
                                                            self.pill_button(
                                                                "ai-send",
                                                                i18n::text("Send"),
                                                                true,
                                                                colors,
                                                            )
                                                            .on_mouse_down(
                                                                gpui::MouseButton::Left,
                                                                cx.listener(|this, _, _, cx| {
                                                                    this.submit_composer(cx);
                                                                }),
                                                            ),
                                                        )
                                                    })
                                                    .when(self.running, |bar| {
                                                        bar.child(
                                                            self.pill_button(
                                                                "ai-queue",
                                                                i18n::text("Queue Follow-up"),
                                                                false,
                                                                colors,
                                                            )
                                                            .on_mouse_down(
                                                                gpui::MouseButton::Left,
                                                                cx.listener(|this, _, _, cx| {
                                                                    this.submit_composer(cx);
                                                                }),
                                                            ),
                                                        )
                                                        .child(
                                                            self.pill_button(
                                                                "ai-stop",
                                                                i18n::text("Stop"),
                                                                true,
                                                                colors,
                                                            )
                                                            .on_mouse_down(
                                                                gpui::MouseButton::Left,
                                                                cx.listener(|this, _, _, cx| {
                                                                    this.stop_generation(cx);
                                                                }),
                                                            ),
                                                        )
                                                    }),
                                            ),
                                    ),
                            ),
                    ),
            )
            .when_some(self.status.as_ref(), |root, message| {
                root.child(
                    div()
                        .px_3()
                        .py_1()
                        .border_t_1()
                        .border_color(colors.border)
                        .text_xs()
                        .text_color(colors.muted)
                        .child(message.clone()),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_usage_formatting_bounds_and_scales_cleanly() {
        assert_eq!(format_token_usage(420, 128_000), "~420 / 128k tok (0%)");
        assert_eq!(format_token_usage(64_000, 128_000), "~64.0k / 128k tok (50%)");
    }

    #[test]
    fn followup_queue_enqueues_dequeues_and_enforces_limit() {
        let mut queue = VecDeque::new();
        assert!(enqueue_followup(&mut queue, "   ").is_err());
        assert_eq!(enqueue_followup(&mut queue, "first follow up").unwrap(), 1);
        assert_eq!(enqueue_followup(&mut queue, "second follow up").unwrap(), 2);
        for i in 2..MAX_QUEUED_FOLLOWUPS {
            enqueue_followup(&mut queue, &format!("msg {i}")).unwrap();
        }
        assert!(enqueue_followup(&mut queue, "overflow").is_err());
        assert_eq!(dequeue_followup(&mut queue).as_deref(), Some("first follow up"));
        assert_eq!(dequeue_followup(&mut queue).as_deref(), Some("second follow up"));
    }

    #[test]
    fn expand_command_snippet_substitutes_clipboard_and_clears_selection_placeholder() {
        let rendered = expand_command_snippet("Summarize {clipboard} :: {selection}", || {
            Some("notes text".into())
        });
        assert_eq!(rendered, "Summarize notes text :: ");
    }

    #[test]
    fn desktop_host_tools_default_off_and_register_explicitly() {
        let (none_specs, none_exec) = build_desktop_host_tools(false, false, false, false);
        assert!(none_specs.is_empty());
        assert!(none_exec.is_none());

        let (browser_specs, browser_exec) = build_desktop_host_tools(true, false, false, false);
        assert!(browser_exec.is_some());
        assert!(browser_specs.iter().any(|s| s.name == "browser_get_tabs"));
        assert!(!browser_specs.iter().any(|s| s.name == "contacts_search"));
        assert!(!browser_specs.iter().any(|s| s.name.starts_with("ext__")));

        let (all_specs, all_exec) = build_desktop_host_tools(true, true, true, false);
        assert!(all_exec.is_some());
        assert!(all_specs.iter().any(|s| s.name == "contacts_search"));
        assert!(all_specs.iter().any(|s| s.name == "dictation_recent_history"));

        let sanitized = sanitize_ext_tool_name("github/search", "search.repos");
        assert_eq!(sanitized, "ext__github_search__search_repos");
        let long = sanitize_ext_tool_name(&"a".repeat(50), &"b".repeat(50));
        assert_eq!(long.len(), 64);
        assert!(long.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'));
    }

    #[test]
    fn collect_and_filter_mention_candidates_unifies_skills_extensions_and_mcp() {
        let skills = vec![
            AiSkill {
                slug: "rust-review".into(),
                name: "Rust Review".into(),
                description: "Strict safety checklist".into(),
                content: "Check unsafe invariants.".into(),
                enabled: true,
                source_path: PathBuf::from("rust-review.md"),
            },
            AiSkill {
                slug: "disabled-skill".into(),
                name: "Disabled Skill".into(),
                description: "Should not appear".into(),
                content: "Ignored.".into(),
                enabled: false,
                source_path: PathBuf::from("disabled-skill.md"),
            },
        ];
        let ext_tools = vec![
            DiscoveredExtensionTool {
                extension_slug: "linear".into(),
                extension_title: "Linear".into(),
                spec: ai::HostToolSpec {
                    name: "ext__linear__list_issues".into(),
                    description: "[Extension linear] List issues".into(),
                    parameters: serde_json::json!({"type": "object"}),
                },
                backend: ExtensionToolBackend::Local {
                    directory: PathBuf::from("/tmp/linear"),
                    tool: "list_issues".into(),
                },
            },
            DiscoveredExtensionTool {
                extension_slug: "linear".into(),
                extension_title: "Linear".into(),
                spec: ai::HostToolSpec {
                    name: "ext__linear__create_issue".into(),
                    description: "[Extension linear] Create issue".into(),
                    parameters: serde_json::json!({"type": "object"}),
                },
                backend: ExtensionToolBackend::Local {
                    directory: PathBuf::from("/tmp/linear"),
                    tool: "create_issue".into(),
                },
            },
            DiscoveredExtensionTool {
                extension_slug: "remote-git".into(),
                extension_title: "Remote Git".into(),
                spec: ai::HostToolSpec {
                    name: "ext__remote-git__status".into(),
                    description: "[Extension remote-git] Status".into(),
                    parameters: serde_json::json!({"type": "object"}),
                },
                backend: ExtensionToolBackend::Remote {
                    runtime_id: "rt-1".into(),
                    extension_id: "remote-git".into(),
                    tool: "status".into(),
                },
            },
        ];
        let mcp_servers = vec![McpServerConfig {
            name: "local-postgres".into(),
            transport: "stdio".into(),
            command: Some("npx".into()),
            args: vec![],
            env: BTreeMap::new(),
            url: None,
            headers: BTreeMap::new(),
            description: Some("Read-only SQL".into()),
            source: None,
        }];
        let mut approvals = McpApprovalStore::default();
        approvals
            .approved
            .insert("local-postgres".into(), vec!["query".into()]);

        let all = collect_mention_candidates(&skills, &ext_tools, &mcp_servers, &approvals);
        assert_eq!(all.len(), 4);
        assert!(!all.iter().any(|c| c.slug == "disabled-skill"));
        assert!(all
            .iter()
            .any(|c| c.slug == "rust-review" && c.kind == MentionKind::Skill));
        assert!(all.iter().any(|c| {
            c.slug == "linear"
                && c.kind == MentionKind::Extension
                && c.subtitle.contains("2 extension tools")
        }));
        assert!(all
            .iter()
            .any(|c| c.slug == "remote-git" && c.kind == MentionKind::Extension));
        assert!(all.iter().any(|c| {
            c.slug == "local-postgres"
                && c.kind == MentionKind::McpServer
                && c.subtitle.contains("1 approved")
        }));

        let lin = filter_mention_candidates(&all, "lin");
        assert_eq!(lin.len(), 1);
        assert_eq!(lin[0].slug, "linear");

        assert_eq!(
            insert_mention_completion("Ask @lin", 4, "linear"),
            "Ask @linear "
        );
        let utf8_text = "请查 @lin";
        let (off, _) = active_at_mention_query(utf8_text).unwrap();
        assert_eq!(
            insert_mention_completion(utf8_text, off, "linear"),
            "请查 @linear "
        );
    }

    #[test]
    fn at_mention_scopes_extension_tools_when_global_toggle_off_and_injects_skills() {
        let discovered = vec![
            DiscoveredExtensionTool {
                extension_slug: "linear".into(),
                extension_title: "Linear".into(),
                spec: ai::HostToolSpec {
                    name: "ext__linear__list_issues".into(),
                    description: "[Extension linear] List issues".into(),
                    parameters: serde_json::json!({"type": "object"}),
                },
                backend: ExtensionToolBackend::Local {
                    directory: PathBuf::from("/tmp/linear"),
                    tool: "list_issues".into(),
                },
            },
            DiscoveredExtensionTool {
                extension_slug: "github".into(),
                extension_title: "GitHub".into(),
                spec: ai::HostToolSpec {
                    name: "ext__github__search_pr".into(),
                    description: "[Extension github] Search PRs".into(),
                    parameters: serde_json::json!({"type": "object"}),
                },
                backend: ExtensionToolBackend::Local {
                    directory: PathBuf::from("/tmp/github"),
                    tool: "search_pr".into(),
                },
            },
        ];

        // Global toggle off + no mentions => zero extension tools.
        let (none_specs, none_exec) = build_desktop_host_tools_with_discovered(
            false,
            false,
            false,
            false,
            "Email user@linear.app about bugs",
            discovered.clone(),
        );
        assert!(none_specs.is_empty());
        assert!(none_exec.is_none());

        // Global toggle off + `@Linear` mention => ONLY linear tools scoped in for that turn.
        let (scoped_specs, scoped_exec) = build_desktop_host_tools_with_discovered(
            false,
            false,
            false,
            false,
            "Check @Linear for open blockers",
            discovered.clone(),
        );
        assert!(scoped_exec.is_some());
        assert_eq!(scoped_specs.len(), 1);
        assert_eq!(scoped_specs[0].name, "ext__linear__list_issues");

        // Global toggle on => all discovered extension tools included.
        let (all_specs, all_exec) = build_desktop_host_tools_with_discovered(
            false,
            false,
            false,
            true,
            "Check everything",
            discovered,
        );
        assert!(all_exec.is_some());
        assert_eq!(all_specs.len(), 2);

        // Case-insensitive `@skill` injection without duplicating existing skill block.
        let skills = vec![
            AiSkill {
                slug: "rust-review".into(),
                name: "Rust Review".into(),
                description: String::new(),
                content: "Audit all unsafe blocks.".into(),
                enabled: true,
                source_path: PathBuf::from("rust-review.md"),
            },
            AiSkill {
                slug: "disabled".into(),
                name: "Disabled".into(),
                description: String::new(),
                content: "Never inject".into(),
                enabled: false,
                source_path: PathBuf::from("disabled.md"),
            },
        ];
        let injected = inject_mentioned_skills(None, "Use @Rust-Review and @disabled", &skills)
            .expect("skill instructions injected");
        assert!(injected.contains("Audit all unsafe blocks."));
        assert!(!injected.contains("Never inject"));
        let deduped = inject_mentioned_skills(Some(injected.clone()), "Use @rust-review", &skills)
            .expect("deduped instructions");
        assert_eq!(deduped, injected);

        // `@mcp` merges only approved MCP tools (never bypassing approvals).
        let servers = vec![McpServerConfig {
            name: "local-git".into(),
            transport: "stdio".into(),
            command: Some("git-mcp".into()),
            args: vec![],
            env: BTreeMap::new(),
            url: None,
            headers: BTreeMap::new(),
            description: None,
            source: None,
        }];
        let mut approvals = McpApprovalStore::default();
        approvals.cached_tools.insert(
            "local-git".into(),
            vec![
                mcp::McpToolInfo {
                    server_name: "local-git".into(),
                    name: "log".into(),
                    description: "Read git log".into(),
                    input_schema: serde_json::json!({"type": "object"}),
                },
                mcp::McpToolInfo {
                    server_name: "local-git".into(),
                    name: "push".into(),
                    description: "Push commits".into(),
                    input_schema: serde_json::json!({"type": "object"}),
                },
            ],
        );
        approvals
            .approved
            .insert("local-git".into(), vec!["log".into()]);
        let merged = merge_mentioned_mcp_tools(Vec::new(), "Inspect @local-git history", &servers, &approvals);
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].tool.name, "log");
    }
}
