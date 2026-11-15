use crate::{Launcher, i18n, input::TextInput, theme};
use anyhow::Result;
use gpui::{AnyElement, Context, Entity, KeyDownEvent, SharedString, div, prelude::*};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
};
use xcast_core::{
    ai, ai_attach,
    ai_history::{self, History, Message},
};

#[derive(Clone)]
pub enum AiMode {
    Setup,
    Chat { id: String },
    History,
}

pub struct AiState {
    pub history: History,
    pub settings: ai::Settings,
    pub mode: AiMode,
    pub prompt: Entity<TextInput>,
    pub documents: Vec<ai::Document>,
    pub tools: bool,
    pub models: Vec<String>,
    pub running: bool,
    pub generation: Arc<AtomicU64>,
    pub receiver: Option<mpsc::Receiver<std::result::Result<Option<String>, String>>>,
    pub model_receiver: Option<mpsc::Receiver<std::result::Result<Vec<String>, String>>>,
    pub status: String,
    history_path: PathBuf,
    failed_send: Option<(String, Vec<Message>)>,
    command: Option<CommandForm>,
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
struct CommandInputs { source: String, selection: String, values: Vec<String> }

struct CommandPreview { inputs: CommandInputs, prompt: String }

fn render_command_preview(
    snapshot: &xcast_core::PreparedSnippet,
    values: &[String],
    selection: &str,
    clock: impl FnOnce() -> Result<xcast_core::SnippetClock>,
) -> Result<String> {
    snapshot.preflight_ai(values)?;
    anyhow::ensure!(snapshot.browser_tabs()?.is_empty(), "Browser tab placeholders require the XCast browser extension on macOS; this launcher does not support browser capture");
    anyhow::ensure!(!snapshot.ai_uses_clipboard()?, "Clipboard placeholders are not supported in this launcher");
    let clock = if snapshot.ai_uses_clock()? { Some(clock()?) } else { None };
    snapshot.render_ai(values, clock.as_ref(), None, Some(selection))
}

fn checked_preview<'a>(preview: &'a CommandPreview, inputs: &CommandInputs) -> Result<&'a str> {
    anyhow::ensure!(&preview.inputs == inputs, "Inputs changed; preview the command again");
    Ok(&preview.prompt)
}

impl CommandForm {
    fn inputs(&self, cx: &Context<Launcher>) -> Result<CommandInputs> {
        let prepared = self.prepared.as_ref().ok_or_else(|| anyhow::anyhow!("Prepare the command first"))?;
        let source = self.template.read(cx).text().to_owned();
        anyhow::ensure!(source == prepared.source, "Template changed; prepare the command again");
        Ok(CommandInputs {
            source,
            selection: self.selection.read(cx).text().to_owned(),
            values: prepared.fields.iter().map(|(_, input)| input.read(cx).text().to_owned()).collect(),
        })
    }
}

fn restore_failed_send(history: &mut History, id: &str, messages: Vec<Message>) {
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

impl AiState {
    pub fn new(cx: &mut Context<Launcher>) -> Self {
        let prompt = cx.new(TextInput::new);
        prompt.update(cx, |input, cx| {
            input.set_multiline(true, cx);
            input.set_placeholder(&i18n::text("Message"), cx);
        });
        let history = load_history();
        let (settings, status) = match ai::load() {
            Ok(settings) => (settings, String::new()),
            Err(error) => (ai::Settings::default(), error.to_string()),
        };
        let mut state = Self {
            history,
            settings,
            mode: AiMode::Setup,
            prompt,
            documents: vec![],
            tools: false,
            models: vec![],
            running: false,
            generation: Arc::new(AtomicU64::new(1)),
            receiver: None,
            model_receiver: None,
            status,
            history_path: ai_history::path(),
            failed_send: None,
            command: None,
        };
        if ai::validate(&state.settings).is_ok() {
            if let Err(error) = state.new_chat() {
                state.status = error.to_string();
            }
        }
        state
    }

    pub fn new_chat(&mut self) -> Result<String> {
        ai::validate(&self.settings)?;
        self.tools = false;
        self.documents.clear();
        let id = self
            .history
            .start_provider(&self.settings, self.tools, self.documents.clone())?;
        self.mode = AiMode::Chat { id: id.clone() };
        Ok(id)
    }

    fn chat(&self) -> Result<&xcast_core::ai_history::Conversation> {
        let AiMode::Chat { id } = &self.mode else {
            anyhow::bail!("No active AI conversation")
        };
        self.history.get(id)
    }

    fn start_prompt(&mut self, prompt: String, cx: &mut Context<Launcher>) -> Result<()> {
        ensure_not_running(self.running)?;
        let chat = self.chat()?;
        ai::validate(&self.settings)?;
        ai::check_conversation(&self.settings, chat)?;
        let id = chat.id.clone();
        let documents = chat.documents.clone();
        let tools = chat.tools;
        let previous_messages = chat.messages.clone();
        let messages = self.history.send(&id, &prompt)?;
        self.failed_send = Some((id.clone(), previous_messages));
        let generation = self.generation.fetch_add(1, Ordering::AcqRel) + 1;
        let active_generation = Arc::clone(&self.generation);
        let (sender, receiver) = mpsc::sync_channel(32);
        self.receiver = Some(receiver);
        self.running = true;
        self.status.clear();
        let settings = self.settings.clone();
        cx.background_executor()
            .spawn(async move {
                let result = ai::run(
                    &settings,
                    &messages,
                    &documents,
                    tools,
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
        let prompt = self.prompt.read(cx).text();
        self.start_prompt(prompt.to_owned(), cx)?;
        self.prompt.update(cx, |input, cx| input.set_text("", cx));
        Ok(())
    }

    pub fn retry(&mut self, cx: &mut Context<Launcher>) -> Result<()> {
        ensure_not_running(self.running)?;
        let id = self.chat()?.id.clone();
        let prompt = self.history.retry(&id)?;
        self.start_prompt(prompt, cx)
    }

    pub fn stop(&mut self) -> Result<()> {
        self.generation.fetch_add(1, Ordering::AcqRel);
        self.running = false;
        self.receiver = None;
        self.failed_send = None;
        self.history.save(&self.history_path)
    }

    pub fn drain(&mut self) -> bool {
        let Some(receiver) = &self.receiver else {
            return false;
        };
        let mut changed = false;
        let mut finished = false;
        while let Ok(result) = receiver.try_recv() {
            changed = true;
            match result {
                Ok(Some(chunk)) => {
                    if let AiMode::Chat { id } = &self.mode {
                        let id = id.clone();
                        if let Err(error) = self.history.append(&id, &chunk) {
                            self.status = error.to_string();
                        }
                    }
                }
                Ok(None) => {
                    finished = true;
                    self.running = false;
                    self.failed_send = None;
                    if let Err(error) = self.history.save(&self.history_path) {
                        self.status = error.to_string();
                    }
                }
                Err(error) => {
                    finished = true;
                    self.running = false;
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
        }
        changed
    }

    pub fn drain_models(&mut self) -> bool {
        let Some(receiver) = &self.model_receiver else {
            return false;
        };
        if let Ok(result) = receiver.try_recv() {
            self.model_receiver = None;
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
            true
        } else {
            false
        }
    }
}

fn load_history() -> History {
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
    CheckModels,
    Send,
    Stop,
    Retry,
    NewChat,
    History,
    Back,
    Attach,
    RemoveAttachments,
    ToggleTools,
    OpenChat(String),
    DeleteChat(String),
    TogglePrivate,
    ClearHistory,
    CommandOpen,
    CommandPrepare,
    CommandPreview,
    CommandSend,
    CommandCancel,
    CommandOption(usize, String),
}

fn button(label: &str, action: AiAction, cx: &mut Context<Launcher>) -> AnyElement {
    let colors = theme::palette(cx);
    let element_id = match &action {
        AiAction::OpenChat(id) | AiAction::DeleteChat(id) => format!("{label}:{id}"),
        AiAction::CommandOption(index, value) => format!("option:{index}:{value}"),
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
        .on_click(
            cx.listener(move |launcher, _, _, cx| crate::ai::action(launcher, action.clone(), cx)),
        )
        .into_any()
}

fn action(launcher: &mut Launcher, action: AiAction, cx: &mut Context<Launcher>) {
    let mut leave = false;
    let Some(state) = launcher.ai.as_mut() else {
        return;
    };
    let result = (|| -> Result<()> {
        match action {
            AiAction::CommandOpen => {
                ensure_not_running(state.running)?;
                state.chat()?;
                let template = cx.new(TextInput::new);
                template.update(cx, |input, cx| { input.set_multiline(true, cx); input.set_placeholder(&i18n::text("Command template"), cx); });
                let selection = cx.new(TextInput::new);
                selection.update(cx, |input, cx| { input.set_multiline(true, cx); input.set_placeholder(&i18n::text("Selection Preview"), cx); });
                state.command = Some(CommandForm { template, selection, prepared: None, preview: None });
                state.status.clear();
            }
            AiAction::CommandPrepare => {
                let form = state.command.as_mut().ok_or_else(|| anyhow::anyhow!("No AI Command"))?;
                form.prepared = None;
                form.preview = None;
                let source = form.template.read(cx).text().to_owned();
                let snapshot = launcher.store.prepare_ai_template(&source)?;
                let arguments = snapshot.ai_arguments()?;
                let fields = arguments.into_iter().map(|argument| {
                    let input = cx.new(TextInput::new);
                    input.update(cx, |input, cx| {
                        input.set_placeholder(if argument.placeholder.is_empty() { &argument.name } else { &argument.placeholder }, cx);
                        if !argument.options.is_empty() { input.set_editable(false, cx); }
                    });
                    (argument, input)
                }).collect();
                form.prepared = Some(CommandPrepared { source, snapshot, fields });
                state.status.clear();
            }
            AiAction::CommandPreview => {
                let form = state.command.as_mut().ok_or_else(|| anyhow::anyhow!("No AI Command"))?;
                form.preview = None;
                let inputs = form.inputs(cx)?;
                let snapshot = &form.prepared.as_ref().expect("inputs requires preparation").snapshot;
                let prompt = render_command_preview(snapshot, &inputs.values, &inputs.selection, xcast_core::SnippetClock::capture)?;
                form.preview = Some(CommandPreview { inputs, prompt });
                state.status.clear();
            }
            AiAction::CommandSend => {
                let form = state.command.as_ref().ok_or_else(|| anyhow::anyhow!("No AI Command"))?;
                let inputs = form.inputs(cx)?;
                let preview = form.preview.as_ref().ok_or_else(|| anyhow::anyhow!("Preview the command first"))?;
                let prompt = checked_preview(preview, &inputs)?.to_owned();
                state.start_prompt(prompt, cx)?;
                state.command = None;
            }
            AiAction::CommandCancel => { state.command = None; state.status.clear(); }
            AiAction::CommandOption(index, value) => {
                let form = state.command.as_mut().ok_or_else(|| anyhow::anyhow!("No AI Command"))?;
                let (argument, input) = form.prepared.as_ref().and_then(|prepared| prepared.fields.get(index)).ok_or_else(|| anyhow::anyhow!("Unknown command argument"))?;
                anyhow::ensure!(argument.options.contains(&value), "Unknown argument option");
                input.update(cx, |input, cx| input.set_text(&value, cx));
                form.preview = None;
            }
            AiAction::OpenConfiguration => {
                xcast_launcher::open_ai_configuration()?;
            }
            AiAction::CheckModels => {
                state.settings = ai::load()?;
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
            AiAction::Back => {
                if state.command.take().is_some() { return Ok(()); }
                if state.running {
                    state.stop()?;
                }
                match &state.mode {
                    AiMode::Chat { .. } => state.mode = AiMode::History,
                    AiMode::History | AiMode::Setup => leave = true,
                }
            }
            AiAction::Attach => {
                let conversation = state.chat()?.id.clone();
                let task = cx.prompt_for_paths(gpui::PathPromptOptions {
                    files: true,
                    directories: false,
                    multiple: true,
                    prompt: Some(i18n::text("Choose Text Attachments…").into()),
                });
                cx.spawn(async move |launcher, cx| {
                    let result = match task.await {
                        Ok(Ok(Some(paths))) => {
                            cx.background_executor()
                                .spawn(async move { ai_attach::documents(&paths) })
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
                            Ok(documents) => {
                                if let Ok(id) = state.chat().map(|chat| chat.id.clone()) {
                                    if let Ok(chat) = state.history.get_mut(&id) {
                                        chat.documents = documents.clone();
                                    }
                                }
                                state.documents = documents;
                                state.status = i18n::text(&format!(
                                    "{} attachments selected",
                                    state.documents.len()
                                ));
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
            AiAction::OpenChat(id) => {
                let chat = state.history.get(&id)?;
                state.tools = chat.tools;
                state.documents = chat.documents.clone();
                state.mode = AiMode::Chat { id };
            }
            AiAction::DeleteChat(id) => {
                state.history.conversations.retain(|chat| chat.id != id);
                let path = state.history_path.clone();
                state.history.save(&path)?;
            }
            AiAction::TogglePrivate => {
                let path = state.history_path.clone();
                state.history.toggle_private(&path)?;
            }
            AiAction::ClearHistory => {
                let path = state.history_path.clone();
                state.history.clear(&path)?;
            }
        }
        Ok(())
    })();
    if let Err(error) = result {
        if let Some(state) = launcher.ai.as_mut() {
            state.status = error.to_string();
        }
    }
    if leave {
        launcher.ai = None;
    }
    cx.notify();
}

pub fn drain(launcher: &mut Launcher) -> bool {
    let Some(state) = launcher.ai.as_mut() else {
        return false;
    };
    let chunks = state.drain();
    let models = state.drain_models();
    chunks || models
}

pub fn key(launcher: &mut Launcher, event: &KeyDownEvent, cx: &mut Context<Launcher>) {
    let Some(state) = launcher.ai.as_ref() else {
        return;
    };
    if state.prompt.read(cx).is_composing() {
        return;
    }
    let key = &event.keystroke;
    if key.key == "escape" {
        action(launcher, AiAction::Back, cx);
        cx.stop_propagation();
    } else if state.command.is_none() && (key.modifiers.control || key.modifiers.platform) && key.key == "enter" {
        action(launcher, AiAction::Send, cx);
        cx.stop_propagation();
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

fn render_command(form: &CommandForm, chat: Option<&xcast_core::ai_history::Conversation>, cx: &mut Context<Launcher>) -> AnyElement {
    let mut view = div().id("ai-command").flex_1().min_h_0().overflow_y_scroll().p_4().flex().flex_col().gap_3()
        .child(i18n::text("Conversation context sent with this prompt"))
        .child(format!("{}: {}", i18n::text("Model"), chat.map(|chat| chat.model.as_str()).unwrap_or("")))
        .child(format!("{}: {}", i18n::text("Tools"), i18n::text(if chat.is_some_and(|chat| chat.tools) { "Enabled" } else { "Disabled" })))
        .child(format!("{}: {}", i18n::text("Previous messages"), chat.map_or(0, |chat| chat.messages.len())))
        .child(i18n::text("Shared attachments"))
        .child(chat.map(|chat| attachment_preview(&chat.documents)).unwrap_or_default())
        .child(i18n::text("AI Command template"))
        .child(form.template.clone())
        .child(button("Prepare Command", AiAction::CommandPrepare, cx));
    if let Some(prepared) = &form.prepared {
        for (index, (argument, input)) in prepared.fields.iter().enumerate() {
            view = view.child(argument.name.clone()).child(input.clone());
            if !argument.options.is_empty() {
                let mut choices = div().flex().flex_wrap().gap_2();
                for option in &argument.options {
                    choices = choices.child(button(option, AiAction::CommandOption(index, option.clone()), cx));
                }
                view = view.child(choices);
            }
        }
        view = view.child(i18n::text("Selection Preview (provided explicitly; no system selection is read)"))
            .child(form.selection.clone())
            .child(button("Preview Command", AiAction::CommandPreview, cx));
    }
    if let Some(preview) = &form.preview {
        if form.inputs(cx).is_ok_and(|inputs| inputs == preview.inputs) {
            view = view.child(i18n::text("Exact prompt to send")).child(div().id("ai-command-preview").child(preview.prompt.clone()))
                .child(button("Send Command", AiAction::CommandSend, cx));
        } else {
            view = view.child(i18n::text("Inputs changed; preview the command again."));
        }
    }
    view.child(button("Cancel Command", AiAction::CommandCancel, cx)).into_any()
}

pub fn render(launcher: &mut Launcher, cx: &mut Context<Launcher>) -> gpui::Div {
    let colors = theme::palette(cx);
    let state = launcher.ai.as_ref().expect("AI state");
    let status = state.status.clone();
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
            .child(ai::settings_path().to_string_lossy().into_owned())
            .child(if state.models.is_empty() {
                i18n::text("Configure protocol, base_url, model and api_key locally.")
            } else {
                i18n::text(&format!("Models: {}", state.models.join(", ")))
            })
            .child(button(
                "Open AI Configuration",
                AiAction::OpenConfiguration,
                cx,
            ))
            .child(button("Check Models", AiAction::CheckModels, cx))
            .into_any(),
        AiMode::History => {
            let mut list = div()
                .id("ai-history")
                .flex_1()
                .overflow_y_scroll()
                .p_4()
                .flex()
                .flex_col()
                .gap_3();
            for chat in state.history.conversations.iter().rev() {
                let title = chat
                    .messages
                    .first()
                    .map(|message| message.content.chars().take(80).collect::<String>())
                    .unwrap_or_else(|| i18n::text("New conversation"));
                list = list.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(div().flex_1().child(title))
                        .child(button(
                            "Open Conversation",
                            AiAction::OpenChat(chat.id.clone()),
                            cx,
                        ))
                        .child(button(
                            "Delete Conversation",
                            AiAction::DeleteChat(chat.id.clone()),
                            cx,
                        )),
                );
            }
            list.child(button("New Conversation…", AiAction::NewChat, cx))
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
                .into_any()
        }
        AiMode::Chat { id } => {
            if let Some(command) = &state.command {
                render_command(command, state.history.get(id).ok(), cx)
            } else {
            let chat = state.history.get(id).cloned();
            let transcript = chat
                .as_ref()
                .map(|chat| {
                    chat.messages
                        .iter()
                        .map(|message| format!("{}\n{}", message.role, message.content))
                        .collect::<Vec<_>>()
                        .join("\n\n")
                })
                .unwrap_or_default();
            let attachments = attachment_preview(&state.documents);
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .child(
                    div()
                        .id("ai-transcript")
                        .flex_1()
                        .overflow_y_scroll()
                        .p_4()
                        .child(transcript),
                )
                .child(
                    div()
                        .px_4()
                        .py_2()
                        .text_sm()
                        .text_color(colors.muted)
                        .child(attachments),
                )
                .child(state.prompt.clone())
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_2()
                        .px_4()
                        .py_2()
                        .child(button("Choose Text Attachments…", AiAction::Attach, cx))
                        .child(button(
                            "Remove Attachments",
                            AiAction::RemoveAttachments,
                            cx,
                        ))
                        .child(button(
                            if state.tools {
                                "Disable Tools"
                            } else {
                                "Allow calculator and search within shared attachments"
                            },
                            AiAction::ToggleTools,
                            cx,
                        )),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_2()
                        .px_4()
                        .py_2()
                        .child(if state.running {
                            button("Stop Generating", AiAction::Stop, cx)
                        } else {
                            button("Send to AI", AiAction::Send, cx)
                        })
                        .child(button("Retry Last Reply", AiAction::Retry, cx))
                        .child(button("AI Command…", AiAction::CommandOpen, cx))
                        .child(button("Conversations", AiAction::History, cx))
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
        let mut child = xcast_core::Entry { id: "child".into(), kind: xcast_core::EntryKind::Snippet, title: "Child".into(), subtitle: String::new(), target: r#"{argument name="x"} {selection}"#.into() };
        store.upsert(&child).unwrap();
        let snapshot = store.prepare_ai_template(r#"Use {snippet name="Child"}"#).unwrap();
        assert_eq!(snapshot.ai_arguments().unwrap().len(), 1);
        child.target = "changed".into();
        store.upsert(&child).unwrap();
        let preview = render_command_preview(&snapshot, &["{date}".into()], "selection & text", || panic!("no clock needed")).unwrap();
        assert!(preview.contains("{date}"));
        assert!(preview.contains("selection & text"));
        assert!(!preview.contains("changed"));
    }

    #[test]
    fn browser_context_fails_closed_after_argument_validation() {
        let store = xcast_core::Store::open(std::path::Path::new(":memory:")).unwrap();
        let snapshot = store.prepare_ai_template("{argument} {browser-tab} {date}").unwrap();
        let invalid = render_command_preview(&snapshot, &[String::new()], "", || panic!("clock must remain unread")).unwrap_err().to_string();
        assert!(!invalid.contains("Browser tab placeholders"));
        let unavailable = render_command_preview(&snapshot, &["valid".into()], "", || panic!("clock must remain unread")).unwrap_err().to_string();
        assert!(unavailable.contains("this launcher does not support browser capture"));
        let selector = store.prepare_ai_template(r#"{browser-tab selector="{argument}"}"#).unwrap();
        assert!(selector.ai_arguments().unwrap().is_empty());
        assert!(render_command_preview(&selector, &[], "", || panic!("clock must remain unread")).unwrap_err().to_string().contains("this launcher does not support browser capture"));
        let ordinary = store.prepare_ai_template("Input: {argument}").unwrap();
        assert_eq!(render_command_preview(&ordinary, &["{browser-tab}".into()], "", || panic!("clock must remain unread")).unwrap(), r#"Input: """{browser-tab}""""#);
    }

    #[test]
    fn command_preflight_and_preview_identity_prevent_unreviewed_send() {
        let store = xcast_core::Store::open(std::path::Path::new(":memory:")).unwrap();
        for template in [r#"{date} {argument}"#, "{date} {clipboard}"] {
            let snapshot = store.prepare_ai_template(template).unwrap();
            let values = if template.contains("argument") { vec![String::new()] } else { vec![] };
            assert!(render_command_preview(&snapshot, &values, "", || panic!("must fail before clock")).is_err());
        }
        let inputs = CommandInputs { source: "template".into(), selection: "selection".into(), values: vec!["value".into()] };
        let preview = CommandPreview { inputs, prompt: "exact prompt".into() };
        assert_eq!(checked_preview(&preview, &preview.inputs).unwrap(), "exact prompt");
        for changed in [CommandInputs { source: "other".into(), selection: "selection".into(), values: vec!["value".into()] }, CommandInputs { source: "template".into(), selection: "other".into(), values: vec!["value".into()] }, CommandInputs { source: "template".into(), selection: "selection".into(), values: vec!["other".into()] }] {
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
        assert_eq!(serde_json::to_value(&history.get(&id).unwrap().messages).unwrap(), serde_json::to_value(snapshot).unwrap());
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
}
