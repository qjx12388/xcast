use crate::{i18n, input::TextInput, theme, Launcher};
use anyhow::Result;
use gpui::{
    div, prelude::*, px, AnyElement, ClipboardItem, Context, Entity, FocusHandle, Focusable,
    KeyDownEvent, SharedString, Window,
};
use std::{
    collections::VecDeque,
    path::PathBuf,
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc, Arc, Mutex,
    },
};
use xcast_core::{
    ai::{self, ImageAttachment, ProviderCatalog, ProviderProfile, ReasoningEffort},
    ai_attach,
    ai_commands::{self, AiCommand},
    ai_history::{self, ConversationFilter, History, Message},
    ai_workspace::{
        self, AiAgent, AiAutomation, AiProject, AiSkill, AutomationRunRecord, MemoryCandidate,
        MemoryStore,
    },
    default_db_path,
    mcp::{self, McpApprovalStore, McpServerConfig, McpToolInfo, ToolCallRecord},
};

pub const MAX_QUEUED_FOLLOWUPS: usize = 8;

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

pub(crate) fn update_unread_on_completion(
    history: &mut History,
    completed_chat_id: &str,
    is_actively_viewing: bool,
) {
    if is_actively_viewing {
        let _ = history.mark_read(completed_chat_id);
    } else {
        let _ = history.mark_unread(completed_chat_id);
    }
}

pub(crate) fn clear_unread_on_open(history: &mut History, chat_id: &str) -> bool {
    if history.get(chat_id).is_ok_and(|c| c.unread) {
        let _ = history.mark_read(chat_id);
        true
    } else {
        false
    }
}

#[derive(Clone)]
pub enum AiMode {
    Setup,
    Chat { id: String },
    History,
    Workspace,
}

pub type McpDiscoveryRx = mpsc::Receiver<(String, std::result::Result<Vec<McpToolInfo>, String>)>;

pub struct AiState {
    pub history: History,
    pub settings: ai::Settings,
    pub profile: Option<ProviderProfile>,
    pub catalog: ProviderCatalog,
    pub mode: AiMode,
    pub focus_handle: FocusHandle,
    pub prompt: Entity<TextInput>,
    pub history_filter_input: Entity<TextInput>,
    pub history_filter: ConversationFilter,
    pub documents: Vec<ai::Document>,
    pub tools: bool,
    pub reasoning_effort: ReasoningEffort,
    pub auto_routing: bool,
    pub allow_web_fetch: bool,
    pub models: Vec<String>,
    pub agents: Vec<AiAgent>,
    pub selected_agent_id: Option<String>,
    pub projects: Vec<AiProject>,
    pub selected_project_id: Option<String>,
    pub memory: MemoryStore,
    pub skills: Vec<AiSkill>,
    pub mcp_servers: Vec<McpServerConfig>,
    pub mcp_approvals: McpApprovalStore,
    pub selected_mcp_server: Option<String>,
    pub automations: Vec<AiAutomation>,
    pub commands: Vec<AiCommand>,
    pub running: bool,
    running_chat_id: Option<String>,
    pub generation: Arc<AtomicU64>,
    pub receiver: Option<mpsc::Receiver<std::result::Result<Option<String>, String>>>,
    pub model_receiver: Option<mpsc::Receiver<std::result::Result<Vec<String>, String>>>,
    pub mcp_receiver: Option<McpDiscoveryRx>,
    pub tool_log: Arc<Mutex<Vec<ToolCallRecord>>>,
    pub status: String,
    history_path: PathBuf,
    failed_send: Option<(String, Vec<Message>)>,
    command: Option<CommandForm>,
    pub queued_prompts: VecDeque<String>,
    pub editing_message_index: Option<usize>,
    pub pending_images: Vec<ImageAttachment>,
    pub last_citations: Vec<ai::CitationRef>,
    pub memory_candidates: Vec<MemoryCandidate>,
    last_docs: Vec<ai::Document>,
    last_prompt: String,
}

struct CommandForm {
    template: Entity<TextInput>,
    selection: Entity<TextInput>,
    prepared: Option<CommandPrepared>,
    preview: Option<CommandPreview>,
}

struct CommandPrepared {
    source: String,
    snapshot: xcast_core::PreparedSnippet,
    fields: Vec<(xcast_core::Argument, Entity<TextInput>)>,
}

#[derive(PartialEq, Eq)]
struct CommandInputs {
    source: String,
    selection: String,
    values: Vec<String>,
}

struct CommandPreview {
    inputs: CommandInputs,
    prompt: String,
}

fn render_command_preview(
    snapshot: &xcast_core::PreparedSnippet,
    values: &[String],
    selection: &str,
    clock: impl FnOnce() -> Result<xcast_core::SnippetClock>,
    clipboard: impl FnOnce() -> Result<Option<String>>,
) -> Result<String> {
    snapshot.preflight_ai(values)?;
    anyhow::ensure!(
        snapshot.browser_tabs()?.is_empty(),
        "Browser tab placeholders require the XCast browser extension on macOS; this launcher does not support browser capture"
    );
    let clipboard = if snapshot.ai_uses_clipboard()? {
        Some(crate::snippet::read_checked_clipboard(clipboard)?)
    } else {
        None
    };
    let clock = if snapshot.ai_uses_clock()? {
        Some(clock()?)
    } else {
        None
    };
    snapshot.render_ai(values, clock.as_ref(), clipboard.as_deref(), Some(selection))
}

fn checked_preview<'a>(preview: &'a CommandPreview, inputs: &CommandInputs) -> Result<&'a str> {
    anyhow::ensure!(
        &preview.inputs == inputs,
        "Inputs changed; preview the command again"
    );
    Ok(&preview.prompt)
}

impl CommandForm {
    fn inputs(&self, cx: &Context<Launcher>) -> Result<CommandInputs> {
        let prepared = self
            .prepared
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("Prepare the command first"))?;
        let source = self.template.read(cx).text().to_owned();
        anyhow::ensure!(
            source == prepared.source,
            "Template changed; prepare the command again"
        );
        Ok(CommandInputs {
            source,
            selection: self.selection.read(cx).text().to_owned(),
            values: prepared
                .fields
                .iter()
                .map(|(_, input)| input.read(cx).text().to_owned())
                .collect(),
        })
    }
}

pub(crate) fn restore_failed_send(history: &mut History, id: &str, messages: Vec<Message>) {
    if let Ok(chat) = history.get_mut(id) {
        chat.messages = messages;
    }
}

fn picker_matches(mode: &AiMode, id: &str) -> bool {
    matches!(mode, AiMode::Chat { id: current } if current == id)
}

fn ensure_not_running(running: bool) -> Result<()> {
    anyhow::ensure!(!running, "AI generation is already running");
    Ok(())
}

pub(crate) fn resolve_launcher_settings() -> Result<(ai::Settings, Option<ProviderProfile>, ProviderCatalog)>
{
    let catalog = ai::load_profiles().unwrap_or_default();
    match ai::resolve_active_settings() {
        Ok((settings, profile)) => Ok((settings, profile, catalog)),
        Err(profile_err) => match ai::load() {
            Ok(legacy) => Ok((legacy, None, catalog)),
            Err(_) => Err(profile_err),
        },
    }
}

pub(crate) fn next_effort(effort: ReasoningEffort) -> ReasoningEffort {
    match effort {
        ReasoningEffort::Off => ReasoningEffort::Low,
        ReasoningEffort::Low => ReasoningEffort::Medium,
        ReasoningEffort::Medium => ReasoningEffort::High,
        ReasoningEffort::High => ReasoningEffort::Off,
    }
}

fn filter_tab_label(filter: ConversationFilter) -> &'static str {
    match filter {
        ConversationFilter::Active => "Active",
        ConversationFilter::Pinned => "Pinned",
        ConversationFilter::Archived => "Archived",
        ConversationFilter::Trash => "Trash",
    }
}

fn expand_command_snippet(template: &str, existing: &str, clipboard: Option<&str>) -> String {
    let mut out = template
        .replace("{selection}", existing)
        .replace("{argument}", existing)
        .replace("{clipboard}", clipboard.unwrap_or(""));
    let had_placeholder = template.contains("{selection}") || template.contains("{argument}");
    let trimmed = existing.trim();
    if !had_placeholder && !trimmed.is_empty() {
        if !out.ends_with('\n') && !out.is_empty() {
            out.push_str("\n\n");
        }
        out.push_str(trimmed);
    }
    out
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn build_chat_run_options(
    history: &History,
    chat_id: &str,
    prompt: &str,
    documents: &[ai::Document],
    images: Vec<ImageAttachment>,
    tools: bool,
    reasoning: ReasoningEffort,
    allow_web_fetch: bool,
    agent: Option<&AiAgent>,
    project: Option<&AiProject>,
    memory: &MemoryStore,
    skills: &[AiSkill],
    servers: &[McpServerConfig],
    approvals: &McpApprovalStore,
    tool_log: Arc<Mutex<Vec<ToolCallRecord>>>,
) -> (ai::RunOptions, Vec<ai::Document>) {
    let workspace = ai_workspace::compose_workspace_context(
        agent,
        project,
        memory,
        skills,
        prompt,
        documents,
        servers,
        approvals,
        history.is_private(),
        allow_web_fetch,
    );
    let compacted_summary = history
        .get(chat_id)
        .ok()
        .map(|chat| chat.compacted_summary.trim().to_owned())
        .filter(|s| !s.is_empty());
    let search_pool = if tools && !history.is_private() {
        history.search_sources(Some(chat_id))
    } else {
        Vec::new()
    };
    let options = ai::RunOptions {
        reasoning_effort: reasoning,
        compacted_summary,
        search_pool,
        system_instructions: workspace.system_instructions,
        allow_web_fetch: tools && workspace.allow_web_fetch,
        mcp_tools: if tools {
            workspace.active_mcp_tools
        } else {
            Vec::new()
        },
        tool_log: Some(tool_log),
        images,
        ..ai::RunOptions::default()
    };
    (options, workspace.documents)
}

impl AiState {
    pub fn new(cx: &mut Context<Launcher>) -> Self {
        let prompt = cx.new(TextInput::new);
        prompt.update(cx, |input, cx| {
            input.set_multiline(true, cx);
            input.set_placeholder(&i18n::text("Message"), cx);
        });
        let history_filter_input = cx.new(TextInput::new);
        history_filter_input.update(cx, |input, cx| {
            input.set_placeholder(&i18n::text("Search conversations…"), cx);
        });
        let history = load_history();
        let (settings, profile, catalog, status) = match resolve_launcher_settings() {
            Ok((settings, profile, catalog)) => (settings, profile, catalog, String::new()),
            Err(error) => (
                ai::Settings::default(),
                None,
                ai::load_profiles().unwrap_or_default(),
                error.to_string(),
            ),
        };
        let reasoning_effort = profile
            .as_ref()
            .map(|p| p.default_reasoning)
            .unwrap_or(ReasoningEffort::Off);
        let mut state = Self {
            history,
            settings,
            profile,
            catalog,
            mode: AiMode::Setup,
            focus_handle: cx.focus_handle(),
            prompt,
            history_filter_input,
            history_filter: ConversationFilter::Active,
            documents: vec![],
            tools: false,
            reasoning_effort,
            auto_routing: false,
            allow_web_fetch: false,
            models: vec![],
            agents: ai_workspace::load_all_agents().unwrap_or_else(|_| ai_workspace::builtin_agents()),
            selected_agent_id: None,
            projects: ai_workspace::load_projects().unwrap_or_default(),
            selected_project_id: None,
            memory: ai_workspace::load_memory().unwrap_or_default(),
            skills: ai_workspace::discover_skills().unwrap_or_default(),
            mcp_servers: default_db_path()
                .parent()
                .and_then(|d| mcp::load_all_servers(d).ok())
                .unwrap_or_default(),
            mcp_approvals: mcp::load_approvals().unwrap_or_default(),
            selected_mcp_server: None,
            automations: ai_workspace::load_automations().unwrap_or_default(),
            commands: ai_commands::load_all_commands()
                .unwrap_or_else(|_| ai_commands::builtin_commands()),
            running: false,
            running_chat_id: None,
            generation: Arc::new(AtomicU64::new(1)),
            receiver: None,
            model_receiver: None,
            mcp_receiver: None,
            tool_log: Arc::new(Mutex::new(Vec::new())),
            status,
            history_path: ai_history::path(),
            failed_send: None,
            command: None,
            queued_prompts: VecDeque::new(),
            editing_message_index: None,
            pending_images: Vec::new(),
            last_citations: Vec::new(),
            memory_candidates: Vec::new(),
            last_docs: Vec::new(),
            last_prompt: String::new(),
        };
        if ai::validate(&state.settings).is_ok() {
            if let Err(error) = state.new_chat() {
                state.status = error.to_string();
            }
        }
        state
    }

    pub fn reload_workspace(&mut self) {
        if let Ok((settings, profile, catalog)) = resolve_launcher_settings() {
            self.settings = settings;
            self.profile = profile;
            self.catalog = catalog;
        }
        self.agents =
            ai_workspace::load_all_agents().unwrap_or_else(|_| ai_workspace::builtin_agents());
        self.projects = ai_workspace::load_projects().unwrap_or_default();
        self.memory = ai_workspace::load_memory().unwrap_or_default();
        self.skills = ai_workspace::discover_skills().unwrap_or_default();
        self.mcp_servers = default_db_path()
            .parent()
            .and_then(|d| mcp::load_all_servers(d).ok())
            .unwrap_or_default();
        self.mcp_approvals = mcp::load_approvals().unwrap_or_default();
        self.automations = ai_workspace::load_automations().unwrap_or_default();
        self.commands =
            ai_commands::load_all_commands().unwrap_or_else(|_| ai_commands::builtin_commands());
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

    pub fn new_chat(&mut self) -> Result<String> {
        ai::validate(&self.settings)?;
        self.queued_prompts.clear();
        self.editing_message_index = None;
        if let Some(agent) = self.active_agent().cloned() {
            self.tools = agent.allow_builtin_tools;
            self.allow_web_fetch = agent.allow_web_fetch;
            self.reasoning_effort = agent.reasoning_effort;
        } else {
            self.tools = false;
            self.allow_web_fetch = false;
        }
        self.documents.clear();
        let id = self
            .history
            .start_provider(&self.settings, self.tools, self.documents.clone())?;
        if let Ok(chat) = self.history.get_mut(&id) {
            chat.agent_id = self.selected_agent_id.clone().unwrap_or_default();
            chat.project_id = self.selected_project_id.clone().unwrap_or_default();
            chat.reasoning_effort = self.reasoning_effort.as_str().to_owned();
            chat.auto_routing = self.auto_routing;
            if let Some(p) = &self.profile {
                chat.profile_id = p.id.clone();
            }
        }
        self.mode = AiMode::Chat { id: id.clone() };
        Ok(id)
    }

    fn chat(&self) -> Result<&ai_history::Conversation> {
        let AiMode::Chat { id } = &self.mode else {
            anyhow::bail!("No active AI conversation")
        };
        self.history.get(id)
    }

    fn start_prompt(&mut self, prompt: String, cx: &mut Context<Launcher>) -> Result<()> {
        self.start_prompt_inner(prompt, None, cx)
    }

    fn start_prompt_inner(
        &mut self,
        prompt: String,
        edit_index: Option<usize>,
        cx: &mut Context<Launcher>,
    ) -> Result<()> {
        ensure_not_running(self.running)?;
        self.reload_workspace();
        let chat = self.chat()?.clone();
        let mut run_settings = self.settings.clone();
        let mut requested_effort = self.reasoning_effort;
        let mut auto_route_note = String::new();
        if self.auto_routing {
            let fast = self
                .profile
                .as_ref()
                .map(|p| p.fast_model.as_str())
                .unwrap_or("");
            let reasoning = self
                .profile
                .as_ref()
                .map(|p| p.reasoning_model.as_str())
                .unwrap_or("");
            let decision = ai::route_model(
                &run_settings.model,
                fast,
                reasoning,
                &prompt,
                !self.documents.is_empty(),
                requested_effort,
            );
            run_settings.model = decision.model;
            requested_effort = decision.reasoning;
            auto_route_note = format!("Auto · {} ({})", run_settings.model, decision.reason);
        }
        ai::validate(&run_settings)?;
        if let Ok(mut_chat) = self.history.get_mut(&chat.id) {
            mut_chat.model = run_settings.model.clone();
            mut_chat.agent_id = self.selected_agent_id.clone().unwrap_or_default();
            mut_chat.project_id = self.selected_project_id.clone().unwrap_or_default();
            mut_chat.reasoning_effort = requested_effort.as_str().to_owned();
            mut_chat.auto_routing = self.auto_routing;
            mut_chat.tools = self.tools;
        }
        let chat_updated = self.history.get(&chat.id)?.clone();
        if edit_index.is_none() {
            ai::check_conversation(&run_settings, &chat_updated)?;
        }
        let id = chat_updated.id.clone();
        let documents = chat_updated.documents.clone();
        let tools = chat_updated.tools;
        let previous_messages = chat_updated.messages.clone();
        let messages = if let Some(idx) = edit_index {
            self.history.edit_and_truncate(&id, idx, &prompt)?
        } else {
            self.history.send(&id, &prompt)?
        };
        self.failed_send = Some((id.clone(), previous_messages));
        if let Ok(mut guard) = self.tool_log.lock() {
            guard.clear();
        }
        let agent = self.active_agent();
        let project = self.active_project();
        let (options, merged_docs) = build_chat_run_options(
            &self.history,
            &id,
            &prompt,
            &documents,
            self.pending_images.clone(),
            tools,
            requested_effort,
            self.allow_web_fetch,
            agent,
            project,
            &self.memory,
            &self.skills,
            &self.mcp_servers,
            &self.mcp_approvals,
            Arc::clone(&self.tool_log),
        );
        self.last_docs = merged_docs.clone();
        self.last_prompt = prompt;
        self.last_citations.clear();
        self.memory_candidates.clear();
        let generation = self.generation.fetch_add(1, Ordering::AcqRel) + 1;
        let active_generation = Arc::clone(&self.generation);
        let (sender, receiver) = mpsc::sync_channel(32);
        self.receiver = Some(receiver);
        self.running = true;
        self.running_chat_id = Some(id);
        self.status = if auto_route_note.is_empty() {
            i18n::text("Generating AI response…")
        } else {
            auto_route_note
        };
        cx.background_executor()
            .spawn(async move {
                let result = ai::run_with_options(
                    &run_settings,
                    &messages,
                    &merged_docs,
                    tools,
                    &options,
                    &ai::RunLabels {
                        shared_sources: "Shared Sources",
                        read_only_tool: "Read-only Tool",
                    },
                    || active_generation.load(Ordering::Acquire) == generation,
                    |chunk| {
                        sender
                            .send(Ok(Some(chunk.to_owned())))
                            .map_err(|_| anyhow::anyhow!("AI output channel closed"))
                    },
                );
                let _ = sender.send(result.map(|_| None).map_err(|error| error.to_string()));
            })
            .detach();
        Ok(())
    }

    pub fn send(&mut self, cx: &mut Context<Launcher>) -> Result<()> {
        let prompt = self.prompt.read(cx).text().to_owned();
        if self.running {
            enqueue_followup(&mut self.queued_prompts, &prompt)?;
            self.prompt.update(cx, |input, cx| input.set_text("", cx));
            self.status = format!(
                "{} ({})",
                i18n::text("Queued follow-up"),
                self.queued_prompts.len()
            );
            return Ok(());
        }
        if let Some(edit_idx) = self.editing_message_index.take() {
            if let Err(err) = self.start_prompt_inner(prompt, Some(edit_idx), cx) {
                self.editing_message_index = Some(edit_idx);
                return Err(err);
            }
            self.prompt.update(cx, |input, cx| input.set_text("", cx));
            return Ok(());
        }
        self.start_prompt_inner(prompt, None, cx)?;
        self.prompt.update(cx, |input, cx| input.set_text("", cx));
        Ok(())
    }

    pub fn retry(&mut self, cx: &mut Context<Launcher>) -> Result<()> {
        ensure_not_running(self.running)?;
        self.editing_message_index = None;
        let id = self.chat()?.id.clone();
        let prompt = self.history.retry(&id)?;
        self.start_prompt_inner(prompt, None, cx)
    }

    pub fn stop(&mut self) -> Result<()> {
        self.generation.fetch_add(1, Ordering::AcqRel);
        self.running = false;
        self.running_chat_id = None;
        self.receiver = None;
        self.failed_send = None;
        self.queued_prompts.clear();
        self.editing_message_index = None;
        self.history.save(&self.history_path)
    }

    pub fn drain(&mut self, window_active: bool, cx: &mut Context<Launcher>) -> bool {
        let mut changed = false;
        if window_active {
            if let AiMode::Chat { id } = &self.mode {
                let id = id.clone();
                if clear_unread_on_open(&mut self.history, &id) {
                    let _ = self.history.save(&self.history_path);
                    changed = true;
                }
            }
        }
        let Some(receiver) = &self.receiver else {
            return changed;
        };
        let target_id = self.running_chat_id.clone().or_else(|| {
            if let AiMode::Chat { id } = &self.mode {
                Some(id.clone())
            } else {
                None
            }
        });
        let mut finished = false;
        let mut completed_cleanly = false;
        while let Ok(result) = receiver.try_recv() {
            changed = true;
            match result {
                Ok(Some(chunk)) => {
                    if let Some(id) = &target_id {
                        if let Err(error) = self.history.append(id, &chunk) {
                            self.status = error.to_string();
                        }
                    }
                }
                Ok(None) => {
                    finished = true;
                    completed_cleanly = true;
                    self.running = false;
                    self.running_chat_id = None;
                    self.failed_send = None;
                    self.pending_images.clear();
                    if let Some(id) = &target_id {
                        let records = self
                            .tool_log
                            .lock()
                            .map(|mut guard| std::mem::take(&mut *guard))
                            .unwrap_or_default();
                        if !records.is_empty() {
                            let _ = self.history.append_tool_calls(id, records);
                        }
                        if let Ok(chat) = self.history.get(id) {
                            let reply_text = chat
                                .messages
                                .iter()
                                .rev()
                                .find(|m| m.role == "assistant")
                                .map(|m| m.content.as_str())
                                .unwrap_or("");
                            self.last_citations =
                                ai::extract_verified_citations(reply_text, &self.last_docs);
                            if !self.history.is_private() && self.memory.enabled {
                                self.memory_candidates = ai_workspace::extract_memory_candidates(
                                    &self.last_prompt,
                                    reply_text,
                                    &self.memory,
                                );
                            }
                        }
                        let is_viewing = window_active
                            && matches!(&self.mode, AiMode::Chat { id: active } if active == id);
                        update_unread_on_completion(&mut self.history, id, is_viewing);
                    }
                    if let Err(error) = self.history.save(&self.history_path) {
                        self.status = error.to_string();
                    } else if self.status.is_empty()
                        || self.status == i18n::text("Generating AI response…")
                        || self.status.starts_with(&i18n::text("Queued follow-up"))
                    {
                        self.status = i18n::text("AI reply ready");
                    }
                }
                Err(error) => {
                    finished = true;
                    self.running = false;
                    self.running_chat_id = None;
                    self.status = error;
                    if let Some((id, messages)) = self.failed_send.take() {
                        restore_failed_send(&mut self.history, &id, messages);
                    }
                    let _ = self.history.save(&self.history_path);
                }
            }
        }
        if finished {
            self.receiver = None;
            if completed_cleanly {
                if let Some(next_prompt) = dequeue_followup(&mut self.queued_prompts) {
                    if let Err(error) = self.start_prompt(next_prompt, cx) {
                        self.status = error.to_string();
                    }
                }
            }
        }
        changed
    }

    pub fn drain_models(&mut self) -> bool {
        let mut changed = false;
        if let Some(receiver) = &self.model_receiver {
            if let Ok(result) = receiver.try_recv() {
                self.model_receiver = None;
                changed = true;
                match result {
                    Ok(models) => {
                        self.status = i18n::text(&format!("{} models available", models.len()));
                        self.models = models;
                        if ai::validate(&self.settings).is_ok() {
                            let _ = self.new_chat();
                        }
                    }
                    Err(error) => self.status = error,
                }
            }
        }
        if let Some(receiver) = &self.mcp_receiver {
            if let Ok((server_name, result)) = receiver.try_recv() {
                self.mcp_receiver = None;
                changed = true;
                match result {
                    Ok(tools) => {
                        self.mcp_approvals = mcp::cache_discovered_tools(&server_name, tools.clone())
                            .unwrap_or_else(|_| self.mcp_approvals.clone());
                        self.selected_mcp_server = Some(server_name.clone());
                        self.status = format!(
                            "{server_name}: {} {}",
                            tools.len(),
                            i18n::text("tools discovered")
                        );
                    }
                    Err(error) => {
                        self.status = format!("{server_name}: {error}");
                    }
                }
            }
        }
        changed
    }
}

pub(crate) fn load_history() -> History {
    let path = ai_history::path();
    #[allow(unused_mut)]
    let mut history = History::load_preserving_errors(&path);
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    match xcast_core::ai_key::platform_history_key(&path.to_string_lossy(), true) {
        Ok(key) => history.set_key(key),
        Err(error) => {
            let mut failed = History::load_preserving_errors(PathBuf::from("/invalid").as_path());
            failed.set_key_error(error.to_string());
            return failed;
        }
    }
    history
}

#[derive(Clone)]
enum AiAction {
    OpenConfiguration,
    AddOllamaPreset,
    AddLmStudioPreset,
    AddClaudeCliPreset,
    AddCodexCliPreset,
    CycleProfile,
    CheckModels,
    SaveMemoryCandidate(usize),
    DismissMemoryCandidate(usize),
    Send,
    Stop,
    Retry,
    NewChat,
    History,
    OpenWorkspace,
    Back,
    Attach,
    RemoveAttachments,
    ToggleTools,
    CycleReasoning,
    ToggleAutoRouting,
    ToggleWebFetch,
    CycleAgent,
    CycleProject,
    CompactChat,
    ExportMarkdown,
    ApplySavedCommand(String),
    HistoryFilterTab(ConversationFilter),
    OpenChat(String),
    PinChat(String),
    ArchiveChat(String),
    DeleteChat(String),
    RestoreChat(String),
    PurgeChat(String),
    TogglePrivate,
    ClearHistory,
    ToggleMemoryEnabled,
    ClearAllMemory,
    ToggleSkillEnabled(String),
    DiscoverMcp(String),
    SelectMcpServer(String),
    ToggleMcpTool(String, String),
    ToggleAutomation(String),
    RunAutomationNow(String),
    CommandOpen,
    CommandPrepare,
    CommandPreview,
    CommandSend,
    CommandCancel,
    CommandOption(usize, String),
    EditUserMessage(usize),
    CancelEdit,
    ClearFollowupQueue,
    PopOutChat,
}

fn button(label: &str, action: AiAction, cx: &mut Context<Launcher>) -> AnyElement {
    let colors = theme::palette(cx);
    let element_id = match &action {
        AiAction::OpenChat(id)
        | AiAction::PinChat(id)
        | AiAction::ArchiveChat(id)
        | AiAction::DeleteChat(id)
        | AiAction::RestoreChat(id)
        | AiAction::PurgeChat(id)
        | AiAction::ToggleSkillEnabled(id)
        | AiAction::DiscoverMcp(id)
        | AiAction::SelectMcpServer(id)
        | AiAction::ToggleAutomation(id)
        | AiAction::RunAutomationNow(id)
        | AiAction::ApplySavedCommand(id) => format!("{label}:{id}"),
        AiAction::ToggleMcpTool(srv, tool) => format!("{label}:{srv}:{tool}"),
        AiAction::HistoryFilterTab(f) => format!("filter-tab:{}", filter_tab_label(*f)),
        AiAction::CommandOption(index, value) => format!("option:{index}:{value}"),
        AiAction::EditUserMessage(index) => format!("{label}:{index}"),
        AiAction::SaveMemoryCandidate(index) => format!("mem-save:{index}"),
        AiAction::DismissMemoryCandidate(index) => format!("mem-dismiss:{index}"),
        _ => label.to_owned(),
    };
    div()
        .id(SharedString::from(element_id))
        .px_3()
        .py_2()
        .rounded_md()
        .cursor_pointer()
        .bg(colors.surface)
        .hover(move |style| style.bg(colors.selected))
        .child(i18n::text(label))
        .on_click(cx.listener(move |launcher, _, window, cx| {
            crate::ai::action(launcher, action.clone(), window, cx)
        }))
        .into_any()
}

pub fn focus_active(state: &AiState, window: &mut Window, cx: &Context<Launcher>) {
    match state.mode {
        AiMode::Chat { .. } if state.command.is_none() => {
            window.focus(&state.prompt.focus_handle(cx));
        }
        _ => {
            window.focus(&state.focus_handle);
        }
    }
}

fn select_history_chat_id(
    history: &History,
    filter: ConversationFilter,
    query: &str,
) -> Option<String> {
    let filtered = history.filtered(filter, query);
    filtered
        .iter()
        .find(|chat| !chat.messages.is_empty())
        .or_else(|| filtered.first())
        .map(|chat| chat.id.clone())
}

fn action(
    launcher: &mut Launcher,
    action: AiAction,
    window: &mut Window,
    cx: &mut Context<Launcher>,
) {
    let mut leave = false;
    let mut pop_out = false;
    let dialog_guard = matches!(action, AiAction::Attach).then(|| launcher.enter_native_dialog());
    let Some(state) = launcher.ai.as_mut() else {
        return;
    };
    let prev_mode = std::mem::discriminant(&state.mode);
    let prev_has_command = state.command.is_some();
    let result = (|| -> Result<()> {
        match action {
            AiAction::CommandOpen => {
                ensure_not_running(state.running)?;
                state.chat()?;
                let template = cx.new(TextInput::new);
                template.update(cx, |input, cx| {
                    input.set_multiline(true, cx);
                    input.set_placeholder(&i18n::text("Command template"), cx);
                });
                let selection = cx.new(TextInput::new);
                selection.update(cx, |input, cx| {
                    input.set_multiline(true, cx);
                    input.set_placeholder(&i18n::text("Selection Preview"), cx);
                });
                state.command = Some(CommandForm {
                    template,
                    selection,
                    prepared: None,
                    preview: None,
                });
                state.status.clear();
            }
            AiAction::CommandPrepare => {
                let form = state
                    .command
                    .as_mut()
                    .ok_or_else(|| anyhow::anyhow!("No AI Command"))?;
                form.prepared = None;
                form.preview = None;
                let source = form.template.read(cx).text().to_owned();
                let snapshot = launcher.store.prepare_ai_template(&source)?;
                let arguments = snapshot.ai_arguments()?;
                let fields = arguments
                    .into_iter()
                    .map(|argument| {
                        let input = cx.new(TextInput::new);
                        input.update(cx, |input, cx| {
                            input.set_placeholder(
                                if argument.placeholder.is_empty() {
                                    &argument.name
                                } else {
                                    &argument.placeholder
                                },
                                cx,
                            );
                            if !argument.options.is_empty() {
                                input.set_editable(false, cx);
                            }
                        });
                        (argument, input)
                    })
                    .collect();
                form.prepared = Some(CommandPrepared {
                    source,
                    snapshot,
                    fields,
                });
                state.status.clear();
            }
            AiAction::CommandPreview => {
                let form = state
                    .command
                    .as_mut()
                    .ok_or_else(|| anyhow::anyhow!("No AI Command"))?;
                form.preview = None;
                let inputs = form.inputs(cx)?;
                let snapshot = &form
                    .prepared
                    .as_ref()
                    .expect("inputs requires preparation")
                    .snapshot;
                let prompt = render_command_preview(
                    snapshot,
                    &inputs.values,
                    &inputs.selection,
                    xcast_core::SnippetClock::capture,
                    || Ok(cx.read_from_clipboard().and_then(|item| item.text())),
                )?;
                form.preview = Some(CommandPreview { inputs, prompt });
                state.status.clear();
            }
            AiAction::CommandSend => {
                let form = state
                    .command
                    .as_ref()
                    .ok_or_else(|| anyhow::anyhow!("No AI Command"))?;
                let inputs = form.inputs(cx)?;
                let preview = form
                    .preview
                    .as_ref()
                    .ok_or_else(|| anyhow::anyhow!("Preview the command first"))?;
                let prompt = checked_preview(preview, &inputs)?.to_owned();
                state.start_prompt(prompt, cx)?;
                state.command = None;
            }
            AiAction::CommandCancel => {
                state.command = None;
                state.status.clear();
            }
            AiAction::CommandOption(index, value) => {
                let form = state
                    .command
                    .as_mut()
                    .ok_or_else(|| anyhow::anyhow!("No AI Command"))?;
                let (argument, input) = form
                    .prepared
                    .as_ref()
                    .and_then(|prepared| prepared.fields.get(index))
                    .ok_or_else(|| anyhow::anyhow!("Unknown command argument"))?;
                anyhow::ensure!(argument.options.contains(&value), "Unknown argument option");
                input.update(cx, |input, cx| input.set_text(&value, cx));
                form.preview = None;
            }
            AiAction::OpenConfiguration => {
                xcast_launcher::open_ai_configuration()?;
            }
            AiAction::AddOllamaPreset
            | AiAction::AddLmStudioPreset
            | AiAction::AddClaudeCliPreset
            | AiAction::AddCodexCliPreset => {
                let preset_id = match action {
                    AiAction::AddOllamaPreset => "ollama-local",
                    AiAction::AddLmStudioPreset => "lmstudio-local",
                    AiAction::AddClaudeCliPreset => "claude-cli",
                    _ => "codex-cli",
                };
                let preset = ai::starter_presets()
                    .into_iter()
                    .find(|p| p.id == preset_id)
                    .ok_or_else(|| anyhow::anyhow!("Preset unavailable"))?;
                let preset_name = preset.name.clone();
                ai::upsert_profile(preset, true)?;
                state.reload_workspace();
                state.status = format!("{}: {preset_name}", i18n::text("Activated AI profile"));
                if ai::validate(&state.settings).is_ok() && matches!(state.mode, AiMode::Setup) {
                    let _ = state.new_chat();
                }
            }
            AiAction::SaveMemoryCandidate(idx) => {
                if idx < state.memory_candidates.len() {
                    let cand = state.memory_candidates.remove(idx);
                    state.memory =
                        ai_workspace::add_memory_item(&cand.content, &cand.category, false)?;
                    state.status = i18n::text("Saved memory item");
                }
            }
            AiAction::DismissMemoryCandidate(idx) => {
                if idx < state.memory_candidates.len() {
                    state.memory_candidates.remove(idx);
                }
            }
            AiAction::CycleProfile => {
                state.reload_workspace();
                if state.catalog.profiles.is_empty() {
                    state.status =
                        i18n::text("Add profiles via Ollama/LM Studio presets or Configuration");
                } else {
                    let next_idx = state
                        .catalog
                        .active_id
                        .as_deref()
                        .and_then(|aid| state.catalog.profiles.iter().position(|p| p.id == aid))
                        .map(|idx| (idx + 1) % state.catalog.profiles.len())
                        .unwrap_or(0);
                    let next_id = state.catalog.profiles[next_idx].id.clone();
                    ai::activate_profile(&next_id)?;
                    state.reload_workspace();
                    if let Some(p) = &state.profile {
                        state.status = format!("{} · {} ({})", p.name, p.model, p.protocol);
                    }
                }
            }
            AiAction::CheckModels => {
                let (settings, _, _) = resolve_launcher_settings()?;
                state.settings = settings;
                ai::validate(&state.settings)?;
                let settings = state.settings.clone();
                let (sender, receiver) = mpsc::channel();
                state.model_receiver = Some(receiver);
                state.status = i18n::text("Checking AI models…");
                cx.background_executor()
                    .spawn(async move {
                        let _ =
                            sender.send(ai::models(&settings).map_err(|error| error.to_string()));
                    })
                    .detach();
            }
            AiAction::Send => state.send(cx)?,
            AiAction::Stop => state.stop()?,
            AiAction::Retry => state.retry(cx)?,
            AiAction::NewChat => {
                if state.running {
                    state.stop()?;
                }
                state.new_chat()?;
            }
            AiAction::History => {
                if state.running {
                    state.stop()?;
                }
                state.mode = AiMode::History;
            }
            AiAction::OpenWorkspace => {
                state.reload_workspace();
                state.mode = AiMode::Workspace;
            }
            AiAction::Back => {
                if state.command.take().is_some() {
                    return Ok(());
                }
                if state.running {
                    state.stop()?;
                }
                match &state.mode {
                    AiMode::Workspace => {
                        if let Some(chat) = state.history.conversations.last() {
                            state.mode = AiMode::Chat {
                                id: chat.id.clone(),
                            };
                        } else {
                            state.mode = AiMode::Setup;
                        }
                    }
                    AiMode::Chat { .. } => {
                        state.editing_message_index = None;
                        state.queued_prompts.clear();
                        state.mode = AiMode::History;
                    }
                    AiMode::History | AiMode::Setup => leave = true,
                }
            }
            AiAction::Attach => {
                let conversation = state.chat()?.id.clone();
                let task = cx.prompt_for_paths(gpui::PathPromptOptions {
                    files: true,
                    directories: false,
                    multiple: true,
                    prompt: Some(i18n::text("Choose Text, PDF, or Image Attachments…").into()),
                });
                cx.spawn(async move |launcher, cx| {
                    let dialog_result = task.await;
                    drop(dialog_guard);
                    let result = match dialog_result {
                        Ok(Ok(Some(paths))) => {
                            cx.background_executor()
                                .spawn(async move { ai_attach::read_attachments(&paths) })
                                .await
                        }
                        Ok(Ok(None)) => return,
                        Ok(Err(error)) => Err(error),
                        Err(error) => Err(error.into()),
                    };
                    let _ = launcher.update(cx, |launcher, cx| {
                        let Some(state) = launcher.ai.as_mut() else {
                            return;
                        };
                        if !picker_matches(&state.mode, &conversation) {
                            return;
                        }
                        match result {
                            Ok((documents, images)) => {
                                if let Ok(id) = state.chat().map(|chat| chat.id.clone()) {
                                    if let Ok(chat) = state.history.get_mut(&id) {
                                        chat.documents = documents.clone();
                                    }
                                }
                                state.documents = documents;
                                state.pending_images = images;
                                state.status = format!(
                                    "{} docs, {} images — {}",
                                    state.documents.len(),
                                    state.pending_images.len(),
                                    i18n::text("attachments ready")
                                );
                            }
                            Err(error) => state.status = error.to_string(),
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
            AiAction::RemoveAttachments => {
                state.documents.clear();
                state.pending_images.clear();
                if let Ok(id) = state.chat().map(|chat| chat.id.clone()) {
                    state.history.get_mut(&id)?.documents.clear();
                }
            }
            AiAction::ToggleTools => {
                state.tools = !state.tools;
                if let Ok(id) = state.chat().map(|chat| chat.id.clone()) {
                    state.history.get_mut(&id)?.tools = state.tools;
                }
            }
            AiAction::CycleReasoning => {
                state.reasoning_effort = next_effort(state.reasoning_effort);
                if let Ok(id) = state.chat().map(|chat| chat.id.clone()) {
                    state.history.get_mut(&id)?.reasoning_effort =
                        state.reasoning_effort.as_str().to_owned();
                }
                state.status = format!(
                    "{}: {}",
                    i18n::text("Reasoning Effort"),
                    state.reasoning_effort.label()
                );
            }
            AiAction::ToggleAutoRouting => {
                state.auto_routing = !state.auto_routing;
                if let Ok(id) = state.chat().map(|chat| chat.id.clone()) {
                    state.history.get_mut(&id)?.auto_routing = state.auto_routing;
                }
            }
            AiAction::ToggleWebFetch => {
                state.allow_web_fetch = !state.allow_web_fetch;
                state.status = i18n::text(if state.allow_web_fetch {
                    "Safe Web Fetch enabled for this session (requires Tools On)"
                } else {
                    "Safe Web Fetch disabled"
                });
            }
            AiAction::CycleAgent => {
                state.reload_workspace();
                if state.agents.is_empty() {
                    state.selected_agent_id = None;
                } else {
                    let next_idx = state
                        .selected_agent_id
                        .as_deref()
                        .and_then(|id| state.agents.iter().position(|a| a.id == id))
                        .map(|idx| idx + 1)
                        .unwrap_or(0);
                    if next_idx >= state.agents.len() {
                        state.selected_agent_id = None;
                        state.allow_web_fetch = false;
                    } else {
                        let agent = state.agents[next_idx].clone();
                        state.selected_agent_id = Some(agent.id);
                        state.reasoning_effort = agent.reasoning_effort;
                        state.tools = agent.allow_builtin_tools;
                        state.allow_web_fetch = agent.allow_web_fetch;
                    }
                    if let Ok(id) = state.chat().map(|chat| chat.id.clone()) {
                        if let Ok(chat) = state.history.get_mut(&id) {
                            chat.agent_id = state.selected_agent_id.clone().unwrap_or_default();
                            chat.tools = state.tools;
                        }
                    }
                }
            }
            AiAction::CycleProject => {
                state.reload_workspace();
                if state.projects.is_empty() {
                    state.selected_project_id = None;
                    state.status = i18n::text("No AI projects yet");
                } else {
                    let next_idx = state
                        .selected_project_id
                        .as_deref()
                        .and_then(|id| state.projects.iter().position(|p| p.id == id))
                        .map(|idx| idx + 1)
                        .unwrap_or(0);
                    if next_idx >= state.projects.len() {
                        state.selected_project_id = None;
                    } else {
                        let project = state.projects[next_idx].clone();
                        state.selected_project_id = Some(project.id);
                        if let Some(aid) = project
                            .agent_id
                            .filter(|id| state.agents.iter().any(|a| &a.id == id))
                        {
                            state.selected_agent_id = Some(aid);
                        }
                    }
                    if let Ok(id) = state.chat().map(|chat| chat.id.clone()) {
                        if let Ok(chat) = state.history.get_mut(&id) {
                            chat.project_id = state.selected_project_id.clone().unwrap_or_default();
                            chat.agent_id = state.selected_agent_id.clone().unwrap_or_default();
                        }
                    }
                }
            }
            AiAction::CompactChat => {
                let id = state.chat()?.id.clone();
                let removed = state.history.compact_conversation(&id, 4)?;
                let _ = state.history.save(&state.history_path);
                state.status = format!(
                    "{}: -{removed} msg",
                    i18n::text("Context compacted")
                );
            }
            AiAction::ExportMarkdown => {
                let md = state.chat()?.to_markdown();
                cx.write_to_clipboard(ClipboardItem::new_string(md));
                state.status = i18n::text("Markdown transcript copied to clipboard");
            }
            AiAction::ApplySavedCommand(cmd_id) => {
                let cmd = state
                    .commands
                    .iter()
                    .find(|c| c.id == cmd_id)
                    .ok_or_else(|| anyhow::anyhow!("Saved command not found"))?
                    .clone();
                state.tools = cmd.allow_tools;
                state.reasoning_effort = cmd.reasoning_effort;
                let existing_text = state.prompt.read(cx).text().to_owned();
                let clipboard_text = if cmd.prompt.contains("{clipboard}") {
                    cx.read_from_clipboard().and_then(|item| item.text())
                } else {
                    None
                };
                let filled = expand_command_snippet(
                    &cmd.prompt,
                    &existing_text,
                    clipboard_text.as_deref(),
                );
                state
                    .prompt
                    .update(cx, |input, cx| input.set_text(&filled, cx));
                state.status = format!("{}: {}", i18n::text("Applied command"), cmd.title);
            }
            AiAction::HistoryFilterTab(filter) => {
                state.history_filter = filter;
            }
            AiAction::OpenChat(id) => {
                if clear_unread_on_open(&mut state.history, &id) {
                    let _ = state.history.save(&state.history_path);
                }
                let chat = state.history.get(&id)?.clone();
                state.tools = chat.tools;
                state.documents = chat.documents;
                state.auto_routing = chat.auto_routing;
                state.reasoning_effort = ReasoningEffort::parse_str(&chat.reasoning_effort);
                state.selected_agent_id = (!chat.agent_id.is_empty()).then_some(chat.agent_id);
                state.selected_project_id =
                    (!chat.project_id.is_empty()).then_some(chat.project_id);
                state.editing_message_index = None;
                state.queued_prompts.clear();
                state.mode = AiMode::Chat { id };
            }
            AiAction::PinChat(id) => {
                let pinned = state.history.toggle_pin(&id)?;
                let _ = state.history.save(&state.history_path);
                state.status = i18n::text(if pinned {
                    "Conversation pinned"
                } else {
                    "Conversation unpinned"
                });
            }
            AiAction::ArchiveChat(id) => {
                let next = !state.history.get(&id)?.archived;
                state.history.set_archived(&id, next)?;
                let _ = state.history.save(&state.history_path);
                state.status = i18n::text(if next {
                    "Conversation archived"
                } else {
                    "Conversation unarchived"
                });
            }
            AiAction::DeleteChat(id) => {
                if state.history.get(&id)?.is_trashed() {
                    state.history.purge_conversation(&id)?;
                    state.status = i18n::text("Conversation permanently deleted");
                } else {
                    state.history.soft_delete(&id, ai_history::unix_now())?;
                    state.status = i18n::text("Moved conversation to Trash (60d recovery)");
                }
                let _ = state.history.save(&state.history_path);
            }
            AiAction::RestoreChat(id) => {
                state.history.restore(&id)?;
                let _ = state.history.save(&state.history_path);
                state.history_filter = ConversationFilter::Active;
                state.status = i18n::text("Conversation restored");
            }
            AiAction::PurgeChat(id) => {
                state.history.purge_conversation(&id)?;
                let _ = state.history.save(&state.history_path);
                state.status = i18n::text("Conversation permanently deleted");
            }
            AiAction::TogglePrivate => {
                let path = state.history_path.clone();
                state.history.toggle_private(&path)?;
            }
            AiAction::ClearHistory => {
                let path = state.history_path.clone();
                state.history.clear(&path)?;
            }
            AiAction::ToggleMemoryEnabled => {
                state.memory = ai_workspace::set_memory_enabled(!state.memory.enabled)?;
                state.status = i18n::text(if state.memory.enabled {
                    "AI Memory enabled"
                } else {
                    "AI Memory disabled"
                });
            }
            AiAction::ClearAllMemory => {
                state.memory = ai_workspace::clear_memory()?;
                state.status = i18n::text("Cleared all AI memories");
            }
            AiAction::ToggleSkillEnabled(slug) => {
                let current = state
                    .skills
                    .iter()
                    .find(|s| s.slug == slug)
                    .map(|s| s.enabled)
                    .unwrap_or(true);
                ai_workspace::set_skill_enabled(&slug, !current)?;
                state.skills = ai_workspace::discover_skills()?;
                state.status = i18n::text(if current {
                    "AI skill disabled"
                } else {
                    "AI skill enabled"
                });
            }
            AiAction::DiscoverMcp(name) => {
                let srv = state
                    .mcp_servers
                    .iter()
                    .find(|s| s.name == name)
                    .cloned()
                    .ok_or_else(|| anyhow::anyhow!("MCP server not found"))?;
                let (tx, rx) = mpsc::channel();
                state.mcp_receiver = Some(rx);
                state.selected_mcp_server = Some(name.clone());
                state.status = format!("{}: {name}", i18n::text("Discovering MCP tools…"));
                cx.background_executor()
                    .spawn(async move {
                        let res = mcp::list_tools(&srv, std::time::Duration::from_secs(15))
                            .map_err(|e| e.to_string());
                        let _ = tx.send((name, res));
                    })
                    .detach();
            }
            AiAction::SelectMcpServer(name) => {
                state.selected_mcp_server = Some(name);
            }
            AiAction::ToggleMcpTool(server_name, tool_name) => {
                let updated = if mcp::is_tool_approved(&state.mcp_approvals, &server_name, &tool_name)
                {
                    state.status =
                        format!("{}: {server_name}.{tool_name}", i18n::text("Tool approval revoked"));
                    mcp::revoke_tool(&server_name, &tool_name)?
                } else {
                    state.status =
                        format!("{}: {server_name}.{tool_name}", i18n::text("Tool approved for AI"));
                    mcp::approve_tool(&server_name, &tool_name)?
                };
                state.mcp_approvals = updated;
            }
            AiAction::ToggleAutomation(id) => {
                let mut item = state
                    .automations
                    .iter()
                    .find(|a| a.id == id)
                    .cloned()
                    .ok_or_else(|| anyhow::anyhow!("AI automation not found"))?;
                item.enabled = !item.enabled;
                item.next_run_unix = None;
                let enabled = item.enabled;
                state.automations = ai_workspace::upsert_automation(item)?;
                state.status = i18n::text(if enabled {
                    "AI automation enabled"
                } else {
                    "AI automation disabled"
                });
            }
            AiAction::RunAutomationNow(id) => {
                ensure_not_running(state.running)?;
                let item = state
                    .automations
                    .iter()
                    .find(|a| a.id == id)
                    .cloned()
                    .ok_or_else(|| anyhow::anyhow!("AI automation not found"))?;
                state.selected_agent_id = item.agent_id.clone();
                state.selected_project_id = item.project_id.clone();
                state.new_chat()?;
                state.tools = item.allow_tools;
                state.allow_web_fetch = item.allow_tools && item.allow_web_fetch;
                let started_unix = ai_history::unix_now();
                let run_res = state.start_prompt(item.prompt.clone(), cx);
                let finished_unix = ai_history::unix_now();
                let cid = if let AiMode::Chat { id } = &state.mode {
                    Some(id.clone())
                } else {
                    None
                };
                let _ = ai_workspace::record_automation_run(AutomationRunRecord {
                    id: uuid::Uuid::new_v4().to_string(),
                    automation_id: item.id,
                    automation_name: item.name,
                    started_at_unix: started_unix,
                    finished_at_unix: finished_unix,
                    success: run_res.is_ok(),
                    conversation_id: cid,
                    summary: String::new(),
                    error: run_res.as_ref().err().map(ToString::to_string),
                });
                run_res?;
            }
            AiAction::EditUserMessage(idx) => {
                ensure_not_running(state.running)?;
                let content = state
                    .chat()?
                    .messages
                    .get(idx)
                    .filter(|m| m.role == "user")
                    .map(|m| m.content.clone())
                    .ok_or_else(|| anyhow::anyhow!("Selected user prompt no longer exists"))?;
                state.editing_message_index = Some(idx);
                state
                    .prompt
                    .update(cx, |input, cx| input.set_text(&content, cx));
                state.status = i18n::text("Editing prompt — submit to branch and resend");
            }
            AiAction::CancelEdit => {
                state.editing_message_index = None;
                state.prompt.update(cx, |input, cx| input.set_text("", cx));
                state.status.clear();
            }
            AiAction::ClearFollowupQueue => {
                state.queued_prompts.clear();
                state.status = i18n::text("Cleared queued follow-ups");
            }
            AiAction::PopOutChat => {
                pop_out = true;
            }
        }
        Ok(())
    })();
    if let Err(error) = result {
        if let Some(state) = launcher.ai.as_mut() {
            state.status = error.to_string();
        }
    }
    if pop_out {
        launcher.open_popout_ai_window(cx);
    }
    if leave {
        launcher.ai = None;
        launcher.ai_commands_cache = ai_commands::load_all_commands()
            .unwrap_or_else(|_| ai_commands::builtin_commands());
        launcher.refresh(cx);
        window.focus(&launcher.input.focus_handle(cx));
    } else if let Some(state) = launcher.ai.as_ref() {
        if std::mem::discriminant(&state.mode) != prev_mode
            || state.command.is_some() != prev_has_command
        {
            focus_active(state, window, cx);
        }
    }
    cx.notify();
}

pub fn drain(launcher: &mut Launcher, window: &mut Window, cx: &mut Context<Launcher>) -> bool {
    let Some(state) = launcher.ai.as_mut() else {
        return false;
    };
    let prev_mode = std::mem::discriminant(&state.mode);
    let chunks = state.drain(window.is_window_active(), cx);
    let models = state.drain_models();
    if std::mem::discriminant(&state.mode) != prev_mode {
        focus_active(state, window, cx);
    }
    chunks || models
}

pub fn key(
    launcher: &mut Launcher,
    event: &KeyDownEvent,
    window: &mut Window,
    cx: &mut Context<Launcher>,
) {
    let Some(state) = launcher.ai.as_ref() else {
        return;
    };
    if state.prompt.read(cx).is_composing() || state.history_filter_input.read(cx).is_composing() {
        return;
    }
    let key = &event.keystroke;
    let primary = key.modifiers.control || key.modifiers.platform;
    if key.key == "escape" {
        action(launcher, AiAction::Back, window, cx);
        cx.stop_propagation();
    } else if state.command.is_none()
        && matches!(state.mode, AiMode::Chat { .. })
        && primary
        && !key.modifiers.alt
        && !key.modifiers.shift
        && key.key == "enter"
    {
        action(launcher, AiAction::Send, window, cx);
        cx.stop_propagation();
    } else if state.command.is_none() && primary && key.modifiers.shift && !key.modifiers.alt {
        let lower = key.key.to_ascii_lowercase();
        let mapped = match (&state.mode, lower.as_str()) {
            (AiMode::Setup, "m") => Some(AiAction::CheckModels),
            (AiMode::Chat { .. }, "a") => Some(AiAction::Attach),
            (AiMode::Chat { .. }, "t") => Some(AiAction::ToggleTools),
            (AiMode::Chat { .. }, "r") => Some(AiAction::Retry),
            (AiMode::Chat { .. }, "x") if state.running => Some(AiAction::Stop),
            (AiMode::Chat { .. }, "h") => Some(AiAction::History),
            (AiMode::Chat { .. } | AiMode::History, "n") => Some(AiAction::NewChat),
            (AiMode::History, "o") => {
                let query = state.history_filter_input.read(cx).text().to_owned();
                select_history_chat_id(&state.history, state.history_filter, &query)
                    .map(AiAction::OpenChat)
            }
            (AiMode::History, "p") => Some(AiAction::TogglePrivate),
            _ => None,
        };
        if let Some(ai_action) = mapped {
            action(launcher, ai_action, window, cx);
            cx.stop_propagation();
        }
    }
}

fn attachment_preview(documents: &[ai::Document]) -> String {
    documents
        .iter()
        .enumerate()
        .map(|(index, document)| {
            format!(
                "D{}: {} ({} bytes)\n{}",
                index + 1,
                document.name,
                document.text.len(),
                document.text.chars().take(240).collect::<String>(),
            )
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

fn render_command(
    form: &CommandForm,
    chat: Option<&ai_history::Conversation>,
    cx: &mut Context<Launcher>,
) -> AnyElement {
    let mut view = div()
        .id("ai-command")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .p_4()
        .flex()
        .flex_col()
        .gap_3()
        .child(i18n::text("Conversation context sent with this prompt"))
        .child(format!(
            "{}: {}",
            i18n::text("Model"),
            chat.map(|chat| chat.model.as_str()).unwrap_or("")
        ))
        .child(format!(
            "{}: {}",
            i18n::text("Tools"),
            i18n::text(if chat.is_some_and(|chat| chat.tools) {
                "Enabled"
            } else {
                "Disabled"
            })
        ))
        .child(format!(
            "{}: {}",
            i18n::text("Previous messages"),
            chat.map_or(0, |chat| chat.messages.len())
        ))
        .child(i18n::text("Shared attachments"))
        .child(
            chat.map(|chat| attachment_preview(&chat.documents))
                .unwrap_or_default(),
        )
        .child(i18n::text("AI Command template"))
        .child(form.template.clone())
        .child(button("Prepare Command", AiAction::CommandPrepare, cx));
    if let Some(prepared) = &form.prepared {
        for (index, (argument, input)) in prepared.fields.iter().enumerate() {
            view = view.child(argument.name.clone()).child(input.clone());
            if !argument.options.is_empty() {
                let mut choices = div().flex().flex_wrap().gap_2();
                for option in &argument.options {
                    choices = choices.child(button(
                        option,
                        AiAction::CommandOption(index, option.clone()),
                        cx,
                    ));
                }
                view = view.child(choices);
            }
        }
        view = view
            .child(i18n::text(
                "Selection Preview (provided explicitly; no system selection is read)",
            ))
            .child(form.selection.clone())
            .child(button("Preview Command", AiAction::CommandPreview, cx));
    }
    if let Some(preview) = &form.preview {
        if form.inputs(cx).is_ok_and(|inputs| inputs == preview.inputs) {
            view = view
                .child(i18n::text("Exact prompt to send"))
                .child(div().id("ai-command-preview").child(preview.prompt.clone()))
                .child(button("Send Command", AiAction::CommandSend, cx));
        } else {
            view = view.child(i18n::text("Inputs changed; preview the command again."));
        }
    }
    view.child(button("Cancel Command", AiAction::CommandCancel, cx))
        .into_any()
}

pub fn render(launcher: &mut Launcher, cx: &mut Context<Launcher>) -> gpui::Div {
    let colors = theme::palette(cx);
    let state = launcher.ai.as_ref().expect("AI state");
    let status = state.status.clone();
    let history_query = state.history_filter_input.read(cx).text().to_owned();
    let body = match &state.mode {
        AiMode::Setup => div()
            .id("ai-setup")
            .flex_1()
            .overflow_y_scroll()
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .child(i18n::text("AI Configuration"))
            .child(format!(
                "{}: {} ({})",
                i18n::text("Active Provider"),
                state
                    .profile
                    .as_ref()
                    .map(|p| p.name.as_str())
                    .unwrap_or("Legacy / Unconfigured"),
                state.settings.model
            ))
            .child(ai::profiles_path().to_string_lossy().into_owned())
            .child(if state.models.is_empty() {
                i18n::text("Configure protocol, base_url, model and api_key locally.")
            } else {
                i18n::text(&format!("Models: {}", state.models.join(", ")))
            })
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .child(button("Open AI Configuration", AiAction::OpenConfiguration, cx))
                    .child(button("Cycle AI Profile", AiAction::CycleProfile, cx))
                    .child(button("Add Ollama Local", AiAction::AddOllamaPreset, cx))
                    .child(button("Add LM Studio Local", AiAction::AddLmStudioPreset, cx))
                    .child(button("Add Claude Code CLI", AiAction::AddClaudeCliPreset, cx))
                    .child(button("Add Codex CLI", AiAction::AddCodexCliPreset, cx))
                    .child(button("Check Models", AiAction::CheckModels, cx))
                    .child(button("Workspace / MCP", AiAction::OpenWorkspace, cx)),
            )
            .into_any(),
        AiMode::Workspace => {
            let mut panel = div()
                .id("ai-workspace")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .p_4()
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child(i18n::text("AI Memory & Personalization")),
                )
                .child(format!(
                    "{}: {} ({} items)",
                    i18n::text("Status"),
                    i18n::text(if state.memory.enabled {
                        "Enabled"
                    } else {
                        "Disabled"
                    }),
                    state.memory.items.len()
                ))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_2()
                        .child(button(
                            if state.memory.enabled {
                                "Disable AI Memory"
                            } else {
                                "Enable AI Memory"
                            },
                            AiAction::ToggleMemoryEnabled,
                            cx,
                        ))
                        .child(button("Clear All Memories", AiAction::ClearAllMemory, cx)),
                )
                .child(
                    div()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child(i18n::text("AI Skills")),
                );
            if state.skills.is_empty() {
                panel = panel.child(format!(
                    "{} ({})",
                    i18n::text("No .md skill files found in folder"),
                    ai_workspace::skills_dir().display()
                ));
            } else {
                for skill in &state.skills {
                    panel = panel.child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(div().flex_1().child(format!(
                                "@{} · {} ({})",
                                skill.slug,
                                skill.name,
                                i18n::text(if skill.enabled { "Enabled" } else { "Disabled" })
                            )))
                            .child(button(
                                if skill.enabled {
                                    "Disable Skill"
                                } else {
                                    "Enable Skill"
                                },
                                AiAction::ToggleSkillEnabled(skill.slug.clone()),
                                cx,
                            )),
                    );
                }
            }
            panel = panel.child(
                div()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(i18n::text("MCP Servers")),
            );
            if state.mcp_servers.is_empty() {
                panel = panel.child(i18n::text("No MCP servers installed"));
            } else {
                for srv in &state.mcp_servers {
                    let cached_tools = state
                        .mcp_approvals
                        .cached_tools
                        .get(&srv.name)
                        .cloned()
                        .unwrap_or_default();
                    let approved_count = state
                        .mcp_approvals
                        .approved
                        .get(&srv.name)
                        .map_or(0, Vec::len);
                    panel = panel.child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(div().flex_1().child(format!(
                                "{} ({}) · {} cached · {} approved",
                                srv.name,
                                srv.transport,
                                cached_tools.len(),
                                approved_count
                            )))
                            .child(button(
                                "Discover Tools",
                                AiAction::DiscoverMcp(srv.name.clone()),
                                cx,
                            ))
                            .child(button(
                                "Inspect Tools",
                                AiAction::SelectMcpServer(srv.name.clone()),
                                cx,
                            )),
                    );
                    if state.selected_mcp_server.as_deref() == Some(srv.name.as_str()) {
                        for tool in &cached_tools {
                            let ok = mcp::is_tool_approved(
                                &state.mcp_approvals,
                                &srv.name,
                                &tool.name,
                            );
                            panel = panel.child(
                                div()
                                    .pl_4()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(div().flex_1().child(format!(
                                        "{} {}",
                                        if ok { "✓" } else { "○" },
                                        tool.name
                                    )))
                                    .child(button(
                                        if ok {
                                            "Revoke Tool Approval"
                                        } else {
                                            "Approve Tool Execution"
                                        },
                                        AiAction::ToggleMcpTool(
                                            srv.name.clone(),
                                            tool.name.clone(),
                                        ),
                                        cx,
                                    )),
                            );
                        }
                    }
                }
            }
            panel = panel.child(
                div()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(i18n::text("AI Automations")),
            );
            if state.automations.is_empty() {
                panel = panel.child(i18n::text("No AI automations scheduled"));
            } else {
                for auto in &state.automations {
                    panel = panel.child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(div().flex_1().child(format!(
                                "{} · {} · {}",
                                auto.name,
                                auto.schedule.describe(),
                                auto.last_status
                            )))
                            .child(button(
                                "Run Automation Now",
                                AiAction::RunAutomationNow(auto.id.clone()),
                                cx,
                            ))
                            .child(button(
                                if auto.enabled {
                                    "Disable Automation"
                                } else {
                                    "Enable Automation"
                                },
                                AiAction::ToggleAutomation(auto.id.clone()),
                                cx,
                            )),
                    );
                }
            }
            panel.into_any()
        }
        AiMode::History => {
            let unread_total = state.history.unread_count();
            let mut list = div()
                .id("ai-history")
                .flex_1()
                .overflow_y_scroll()
                .p_4()
                .flex()
                .flex_col()
                .gap_3()
                .child(state.history_filter_input.clone())
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(button(
                            "Active",
                            AiAction::HistoryFilterTab(ConversationFilter::Active),
                            cx,
                        ))
                        .child(button(
                            "Pinned",
                            AiAction::HistoryFilterTab(ConversationFilter::Pinned),
                            cx,
                        ))
                        .child(button(
                            "Archived",
                            AiAction::HistoryFilterTab(ConversationFilter::Archived),
                            cx,
                        ))
                        .child(button(
                            "Trash",
                            AiAction::HistoryFilterTab(ConversationFilter::Trash),
                            cx,
                        ))
                        .when(unread_total > 0, |bar| {
                            bar.child(
                                div()
                                    .ml_auto()
                                    .px_2()
                                    .py_1()
                                    .rounded_md()
                                    .bg(colors.badge)
                                    .text_xs()
                                    .text_color(colors.focus)
                                    .child(format!("{unread_total} {}", i18n::text("unread"))),
                            )
                        }),
                );
            let filtered = state.history.filtered(state.history_filter, &history_query);
            for chat in filtered {
                let title = chat.display_title();
                let is_unread = chat.unread;
                let mut row = div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .items_center()
                            .gap_2()
                            .when(is_unread, |el| {
                                el.child(
                                    div()
                                        .w(px(7.))
                                        .h(px(7.))
                                        .rounded_full()
                                        .bg(colors.focus),
                                )
                            })
                            .child(
                                div()
                                    .when(is_unread, |el| el.font_weight(gpui::FontWeight::SEMIBOLD))
                                    .child(format!(
                                        "{}{} ({})",
                                        if chat.pinned { "★ " } else { "" },
                                        title,
                                        chat.model
                                    )),
                            ),
                    )
                    .child(button(
                        "Open Conversation",
                        AiAction::OpenChat(chat.id.clone()),
                        cx,
                    ));
                if chat.is_trashed() {
                    row = row
                        .child(button("Restore", AiAction::RestoreChat(chat.id.clone()), cx))
                        .child(button(
                            "Delete Permanently",
                            AiAction::PurgeChat(chat.id.clone()),
                            cx,
                        ));
                } else {
                    row = row
                        .child(button(
                            if chat.pinned { "Unpin" } else { "Pin" },
                            AiAction::PinChat(chat.id.clone()),
                            cx,
                        ))
                        .child(button(
                            if chat.archived { "Unarchive" } else { "Archive" },
                            AiAction::ArchiveChat(chat.id.clone()),
                            cx,
                        ))
                        .child(button(
                            "Delete Conversation",
                            AiAction::DeleteChat(chat.id.clone()),
                            cx,
                        ));
                }
                list = list.child(row);
            }
            list.child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .child(button("New Conversation…", AiAction::NewChat, cx))
                    .child(button(
                        if state.history.is_private() {
                            "Enable Conversation History"
                        } else {
                            "Use AI Without Saving History"
                        },
                        AiAction::TogglePrivate,
                        cx,
                    ))
                    .child(button("Clear All AI History", AiAction::ClearHistory, cx))
                    .child(button("Workspace / MCP", AiAction::OpenWorkspace, cx)),
            )
            .into_any()
        }
        AiMode::Chat { id } => {
            if let Some(command) = &state.command {
                render_command(command, state.history.get(id).ok(), cx)
            } else {
                let chat = state.history.get(id).ok().cloned();
                let mut transcript = div().flex().flex_col().gap_3();
                if let Some(chat_ref) = chat.as_ref() {
                    for (idx, message) in chat_ref.messages.iter().enumerate() {
                        let is_user = message.role == "user";
                        let mut header = div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(colors.muted)
                                    .child(message.role.clone()),
                            );
                        if is_user && !state.running {
                            header = header.child(button("Edit", AiAction::EditUserMessage(idx), cx));
                        }
                        transcript = transcript.child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .p_2()
                                .rounded_md()
                                .bg(if is_user { colors.surface } else { colors.card })
                                .child(header)
                                .child(div().text_sm().child(message.content.clone())),
                        );
                    }
                }
                let tool_calls_summary = chat
                    .as_ref()
                    .filter(|c| !c.tool_calls.is_empty())
                    .map(|c| {
                        c.tool_calls
                            .iter()
                            .map(|tc| {
                                format!(
                                    "[{}] {} ({}ms): {}",
                                    if tc.is_error { "ERR" } else { "OK" },
                                    tc.tool_name,
                                    tc.duration_ms,
                                    tc.result_excerpt
                                        .chars()
                                        .take(120)
                                        .collect::<String>()
                                )
                            })
                            .collect::<Vec<_>>()
                            .join("\n")
                    })
                    .unwrap_or_default();
                let tokens_note = chat
                    .as_ref()
                    .map(|c| {
                        let used = c.estimate_tokens();
                        let ctx = state
                            .profile
                            .as_ref()
                            .and_then(|p| p.context_window)
                            .unwrap_or_else(|| ai::infer_capabilities(&c.model).context_window);
                        format!("~{used}/{ctx} tok")
                    })
                    .unwrap_or_default();
                let agent_label = state
                    .active_agent()
                    .map(|a| format!("{}: {}", i18n::text("Agent"), a.name))
                    .unwrap_or_else(|| format!("{}: {}", i18n::text("Agent"), i18n::text("None")));
                let project_label = state
                    .active_project()
                    .map(|p| format!("{}: {}", i18n::text("Project"), p.name))
                    .unwrap_or_else(|| {
                        format!("{}: {}", i18n::text("Project"), i18n::text("None"))
                    });
                let allowed_servers = state.active_agent().map(|a| a.allowed_mcp_servers.as_slice());
                let active_mcp_count = mcp::build_approved_bindings(
                    &state.mcp_servers,
                    &state.mcp_approvals,
                    allowed_servers,
                )
                .len();
                let attachments = if state.pending_images.is_empty() {
                    attachment_preview(&state.documents)
                } else {
                    format!(
                        "{} · {} {}",
                        attachment_preview(&state.documents),
                        state.pending_images.len(),
                        i18n::text("images")
                    )
                };
                let mut command_bar = div().flex().flex_wrap().gap_2().px_4().py_1().text_xs();
                for cmd in state.commands.iter().take(4) {
                    command_bar = command_bar.child(button(
                        &cmd.title,
                        AiAction::ApplySavedCommand(cmd.id.clone()),
                        cx,
                    ));
                }
                let mut chat_div = div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .id("ai-transcript")
                            .flex_1()
                            .min_h(px(220.))
                            .overflow_y_scroll()
                            .p_4()
                            .child(transcript),
                    );
                if !tool_calls_summary.is_empty() {
                    chat_div = chat_div.child(
                        div()
                            .id("ai-tool-calls")
                            .max_h(px(72.))
                            .overflow_y_scroll()
                            .px_4()
                            .py_2()
                            .text_xs()
                            .bg(colors.card)
                            .child(format!(
                                "{}\n{}",
                                i18n::text("Tool Calls & Results"),
                                tool_calls_summary
                            )),
                    );
                }
                if !state.last_citations.is_empty() {
                    let cite_lines = state
                        .last_citations
                        .iter()
                        .map(|c| {
                            let tag = i18n::text(if c.verified { "Verified" } else { "Unverified" });
                            format!("[{}] {} ({}) — {tag}", c.source_id, c.doc_name, c.line_range)
                        })
                        .collect::<Vec<_>>()
                        .join("\n");
                    chat_div = chat_div.child(
                        div()
                            .px_4()
                            .py_1()
                            .text_xs()
                            .bg(colors.surface)
                            .child(format!("{}\n{cite_lines}", i18n::text("Source Citations"))),
                    );
                }
                if !state.memory_candidates.is_empty() {
                    let mut row = div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .px_4()
                        .py_1()
                        .text_xs()
                        .bg(colors.surface)
                        .child(i18n::text("Suggested Memory:"));
                    for (idx, cand) in state.memory_candidates.iter().enumerate() {
                        row = row
                            .child(format!("[{}] {}", cand.category, cand.content))
                            .child(button("Save Memory", AiAction::SaveMemoryCandidate(idx), cx))
                            .child(button("Dismiss", AiAction::DismissMemoryCandidate(idx), cx));
                    }
                    chat_div = chat_div.child(row);
                }
                chat_div
                    .child(
                        div()
                            .px_4()
                            .py_1()
                            .text_xs()
                            .text_color(colors.muted)
                            .child(format!(
                                "{agent_label} · {project_label} · {} · MCP: {active_mcp_count} · {tokens_note}",
                                state.settings.model
                            )),
                    )
                    .child(
                        div()
                            .px_4()
                            .py_1()
                            .text_sm()
                            .text_color(colors.muted)
                            .child(attachments),
                    )
                    .when_some(state.editing_message_index, |el, idx| {
                        el.child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .px_4()
                                .py_1()
                                .text_xs()
                                .bg(colors.surface)
                                .child(format!(
                                    "{} #{}",
                                    i18n::text("Editing message"),
                                    idx + 1
                                ))
                                .child(button("Cancel Edit", AiAction::CancelEdit, cx)),
                        )
                    })
                    .when(!state.queued_prompts.is_empty(), |el| {
                        el.child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .px_4()
                                .py_1()
                                .text_xs()
                                .bg(colors.surface)
                                .child(format!(
                                    "{}: {}",
                                    i18n::text("Queued follow-ups"),
                                    state.queued_prompts.len()
                                ))
                                .child(button("Clear Queue", AiAction::ClearFollowupQueue, cx)),
                        )
                    })
                    .child(state.prompt.clone())
                    .child(command_bar)
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_2()
                            .px_4()
                            .py_1()
                            .text_xs()
                            .child(button("Choose Text, PDF, or Image Attachments…", AiAction::Attach, cx))
                            .child(button(
                                "Remove Attachments",
                                AiAction::RemoveAttachments,
                                cx,
                            ))
                            .child(button(
                                if state.tools {
                                    "Disable Tools"
                                } else {
                                    "Enable Tools"
                                },
                                AiAction::ToggleTools,
                                cx,
                            ))
                            .child(button(
                                if state.allow_web_fetch {
                                    "Web: On"
                                } else {
                                    "Web: Off"
                                },
                                AiAction::ToggleWebFetch,
                                cx,
                            ))
                            .child(button(
                                &format!("Reason: {}", state.reasoning_effort.label()),
                                AiAction::CycleReasoning,
                                cx,
                            ))
                            .child(button(
                                if state.auto_routing {
                                    "Auto: On"
                                } else {
                                    "Auto: Off"
                                },
                                AiAction::ToggleAutoRouting,
                                cx,
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_2()
                            .px_4()
                            .py_1()
                            .text_xs()
                            .when(state.running, |el| {
                                el.child(button("Stop Generating", AiAction::Stop, cx))
                                    .child(button("Queue Follow-up", AiAction::Send, cx))
                            })
                            .when(!state.running, |el| {
                                el.child(button(
                                    if state.editing_message_index.is_some() {
                                        "Save & Resend"
                                    } else {
                                        "Send to AI"
                                    },
                                    AiAction::Send,
                                    cx,
                                ))
                            })
                            .child(button("Retry Last Reply", AiAction::Retry, cx))
                            .child(button("Cycle Agent", AiAction::CycleAgent, cx))
                            .child(button("Cycle Project", AiAction::CycleProject, cx))
                            .child(button("Cycle AI Profile", AiAction::CycleProfile, cx))
                            .child(button("Compact", AiAction::CompactChat, cx))
                            .child(button("Export MD", AiAction::ExportMarkdown, cx))
                            .child(button("Pop Out", AiAction::PopOutChat, cx))
                            .child(button("AI Command…", AiAction::CommandOpen, cx))
                            .child(button("Conversations", AiAction::History, cx))
                            .child(button("Workspace / MCP", AiAction::OpenWorkspace, cx))
                            .child(button("New Conversation…", AiAction::NewChat, cx)),
                    )
                    .into_any()
            }
        }
    };
    div()
        .size_full()
        .flex()
        .flex_col()
        .bg(colors.background)
        .text_color(colors.text)
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .px_4()
                .py_3()
                .border_b_1()
                .border_color(colors.divider)
                .child(div().text_lg().child("XCast · AI Commands"))
                .child(button("Back", AiAction::Back, cx)),
        )
        .child(body)
        .child(
            div()
                .px_4()
                .py_2()
                .text_sm()
                .text_color(colors.muted)
                .child(status),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn command_preview_uses_snapshot_explicit_selection_and_literal_inputs() {
        let store = xcast_core::Store::open(std::path::Path::new(":memory:")).unwrap();
        let mut child = xcast_core::Entry {
            id: "child".into(),
            kind: xcast_core::EntryKind::Snippet,
            title: "Child".into(),
            subtitle: String::new(),
            target: r#"{argument name="x"} {selection}"#.into(),
        };
        store.upsert(&child).unwrap();
        let snapshot = store
            .prepare_ai_template(r#"Use {snippet name="Child"}"#)
            .unwrap();
        assert_eq!(snapshot.ai_arguments().unwrap().len(), 1);
        child.target = "changed".into();
        store.upsert(&child).unwrap();
        let preview = render_command_preview(
            &snapshot,
            &["{date}".into()],
            "selection & text",
            || panic!("no clock needed"),
            || panic!("no clipboard needed"),
        )
        .unwrap();
        assert!(preview.contains("{date}"));
        assert!(preview.contains("selection & text"));
        assert!(!preview.contains("changed"));
    }

    #[test]
    fn browser_context_fails_closed_after_argument_validation() {
        let store = xcast_core::Store::open(std::path::Path::new(":memory:")).unwrap();
        let snapshot = store
            .prepare_ai_template("{argument} {browser-tab} {date}")
            .unwrap();
        let invalid = render_command_preview(&snapshot, &[String::new()], "", || {
            panic!("clock must remain unread")
        }, || panic!("clipboard must remain unread"))
        .unwrap_err()
        .to_string();
        assert!(!invalid.contains("Browser tab placeholders"));
        let unavailable = render_command_preview(&snapshot, &["valid".into()], "", || {
            panic!("clock must remain unread")
        }, || panic!("clipboard must remain unread"))
        .unwrap_err()
        .to_string();
        assert!(unavailable.contains("this launcher does not support browser capture"));
        let selector = store
            .prepare_ai_template(r#"{browser-tab selector="{argument}"}"#)
            .unwrap();
        assert!(selector.ai_arguments().unwrap().is_empty());
        assert!(
            render_command_preview(&selector, &[], "", || panic!("clock must remain unread"), || panic!("clipboard must remain unread"))
                .unwrap_err()
                .to_string()
                .contains("this launcher does not support browser capture")
        );
        let ordinary = store.prepare_ai_template("Input: {argument}").unwrap();
        assert_eq!(
            render_command_preview(&ordinary, &["{browser-tab}".into()], "", || {
                panic!("clock must remain unread")
            }, || panic!("clipboard must remain unread"))
            .unwrap(),
            r#"Input: """{browser-tab}""""#
        );
    }

    #[test]
    fn command_preflight_and_preview_identity_prevent_unreviewed_send() {
        let store = xcast_core::Store::open(std::path::Path::new(":memory:")).unwrap();
        for template in [r#"{date} {argument}"#, "{date} {clipboard}"] {
            let snapshot = store.prepare_ai_template(template).unwrap();
            let values = if template.contains("argument") {
                vec![String::new()]
            } else {
                vec![]
            };
            assert!(render_command_preview(&snapshot, &values, "", || {
                panic!("must fail before clock")
            }, || Ok(None))
            .is_err());
        }
        let clip_snap = store.prepare_ai_template("Summarize: {clipboard}").unwrap();
        let clip_out = render_command_preview(
            &clip_snap,
            &[],
            "",
            || panic!("clock must remain unread"),
            || Ok(Some("copied text".into())),
        )
        .unwrap();
        assert!(clip_out.contains("copied text"));
        assert_eq!(
            expand_command_snippet("Prompt {clipboard}", "extra", Some("clip-val")),
            "Prompt clip-val\n\nextra"
        );
        let inputs = CommandInputs {
            source: "template".into(),
            selection: "selection".into(),
            values: vec!["value".into()],
        };
        let preview = CommandPreview {
            inputs,
            prompt: "exact prompt".into(),
        };
        assert_eq!(
            checked_preview(&preview, &preview.inputs).unwrap(),
            "exact prompt"
        );
        for changed in [
            CommandInputs {
                source: "other".into(),
                selection: "selection".into(),
                values: vec!["value".into()],
            },
            CommandInputs {
                source: "template".into(),
                selection: "other".into(),
                values: vec!["value".into()],
            },
            CommandInputs {
                source: "template".into(),
                selection: "selection".into(),
                values: vec!["other".into()],
            },
        ] {
            assert!(checked_preview(&preview, &changed).is_err());
        }
    }

    #[test]
    fn generation_rejects_late_stream_after_stop() {
        let generation = Arc::new(AtomicU64::new(1));
        let current = generation.fetch_add(1, Ordering::AcqRel) + 1;
        generation.fetch_add(1, Ordering::AcqRel);
        assert_ne!(generation.load(Ordering::Acquire), current);
    }

    #[test]
    fn running_state_rejects_duplicate_send() {
        assert!(ensure_not_running(false).is_ok());
        assert!(ensure_not_running(true).is_err());
    }

    #[test]
    fn failed_send_restores_the_pre_request_messages() {
        let settings = ai::Settings {
            protocol: "openai".into(),
            base_url: "http://127.0.0.1:9/v1".into(),
            model: "fixture".into(),
            api_key: String::new(),
        };
        let mut history = History::default();
        let id = history.start_provider(&settings, false, vec![]).unwrap();
        history.send(&id, "saved question").unwrap();
        history.append(&id, "saved answer").unwrap();
        let snapshot = history.get(&id).unwrap().messages.clone();
        history.send(&id, "failed question").unwrap();
        restore_failed_send(&mut history, &id, snapshot.clone());
        assert_eq!(
            serde_json::to_value(&history.get(&id).unwrap().messages).unwrap(),
            serde_json::to_value(snapshot).unwrap()
        );
    }

    #[test]
    fn picker_result_only_applies_to_its_originating_conversation() {
        assert!(picker_matches(&AiMode::Chat { id: "one".into() }, "one"));
        assert!(!picker_matches(&AiMode::Chat { id: "two".into() }, "one"));
        assert!(!picker_matches(&AiMode::History, "one"));
    }

    #[test]
    fn attachment_preview_is_bounded_and_plain_text() {
        let documents = vec![ai::Document {
            name: "fixture.txt".into(),
            text: "x".repeat(300),
        }];
        let preview = attachment_preview(&documents);
        assert!(preview.starts_with("D1: fixture.txt (300 bytes)\n"));
        assert_eq!(preview.lines().nth(1).unwrap().chars().count(), 240);
        assert!(!preview.contains('`'));
    }

    #[test]
    fn build_chat_run_options_enforces_tools_gate_and_private_isolation() {
        let settings = ai::Settings {
            protocol: "openai".into(),
            base_url: "http://127.0.0.1:9/v1".into(),
            model: "fixture".into(),
            api_key: String::new(),
        };
        let mut history = History::default();
        let prior_id = history.start_provider(&settings, false, vec![]).unwrap();
        history.send(&prior_id, "prior topic alpha").unwrap();
        history.append(&prior_id, "prior answer").unwrap();
        let id = history.start_provider(&settings, true, vec![]).unwrap();
        history.send(&id, "current question").unwrap();

        let memory = MemoryStore {
            enabled: true,
            personalization: "Keep replies brief".into(),
            items: vec![],
        };
        let (gated_off, _) = build_chat_run_options(
            &history,
            &id,
            "current question",
            &[],
            Vec::new(),
            false,
            ReasoningEffort::High,
            true,
            None,
            None,
            &memory,
            &[],
            &[],
            &McpApprovalStore::default(),
            Arc::new(Mutex::new(Vec::new())),
        );
        assert!(!gated_off.allow_web_fetch);
        assert!(gated_off.search_pool.is_empty());

        let (enabled, _) = build_chat_run_options(
            &history,
            &id,
            "current question",
            &[],
            Vec::new(),
            true,
            ReasoningEffort::Medium,
            true,
            None,
            None,
            &memory,
            &[],
            &[],
            &McpApprovalStore::default(),
            Arc::new(Mutex::new(Vec::new())),
        );
        assert!(enabled.allow_web_fetch);
        assert_eq!(enabled.search_pool.len(), 1);
    }

    #[test]
    fn followup_queue_enforces_bounds_and_fifo_order() {
        let mut queue = VecDeque::new();
        assert!(enqueue_followup(&mut queue, "   ").is_err());
        let oversized = "x".repeat(50_001);
        assert!(enqueue_followup(&mut queue, &oversized).is_err());
        for idx in 0..MAX_QUEUED_FOLLOWUPS {
            assert_eq!(
                enqueue_followup(&mut queue, &format!("follow-up {idx}")).unwrap(),
                idx + 1
            );
        }
        assert!(enqueue_followup(&mut queue, "overflow").is_err());
        assert_eq!(dequeue_followup(&mut queue).as_deref(), Some("follow-up 0"));
        assert_eq!(dequeue_followup(&mut queue).as_deref(), Some("follow-up 1"));
    }

    #[test]
    fn select_history_chat_prefers_non_empty_saved_conversation_over_empty_draft() {
        let settings = ai::Settings {
            protocol: "openai".into(),
            base_url: "http://127.0.0.1:9/v1".into(),
            model: "fixture".into(),
            api_key: String::new(),
        };
        let mut history = History::default();
        let saved_id = history.start_provider(&settings, false, vec![]).unwrap();
        history.send(&saved_id, "saved question").unwrap();
        let draft_id = history.start_provider(&settings, false, vec![]).unwrap();
        assert_eq!(
            select_history_chat_id(&history, ConversationFilter::Active, "").as_deref(),
            Some(saved_id.as_str())
        );
        let mut empty_only = History::default();
        let only_draft = empty_only.start_provider(&settings, false, vec![]).unwrap();
        assert_eq!(
            select_history_chat_id(&empty_only, ConversationFilter::Active, "").as_deref(),
            Some(only_draft.as_str())
        );
        assert_ne!(saved_id, draft_id);
    }

    #[test]
    fn ai_unread_marks_background_completion_and_clears_on_open() {
        let settings = ai::Settings {
            protocol: "openai".into(),
            base_url: "http://127.0.0.1:9/v1".into(),
            model: "fixture".into(),
            api_key: String::new(),
        };
        let mut history = History::default();
        let bg_id = history.start_provider(&settings, false, vec![]).unwrap();
        let fg_id = history.start_provider(&settings, false, vec![]).unwrap();

        update_unread_on_completion(&mut history, &bg_id, false);
        update_unread_on_completion(&mut history, &fg_id, true);
        assert!(history.get(&bg_id).unwrap().unread);
        assert!(!history.get(&fg_id).unwrap().unread);
        assert_eq!(history.unread_count(), 1);

        assert!(clear_unread_on_open(&mut history, &bg_id));
        assert!(!history.get(&bg_id).unwrap().unread);
        assert_eq!(history.unread_count(), 0);
        assert!(!clear_unread_on_open(&mut history, &bg_id));
    }
}
