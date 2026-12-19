//! Dedicated In-App Agents Workspace window with workspace scoping, fail-closed approval gates,
//! and account-free support for Claude Code CLI, Codex CLI, BYOK profiles, and local Ollama.

use anyhow::{bail, ensure, Context as _, Result};
use gpui::{
    div, prelude::*, px, size, App, Bounds, Context, Entity, FocusHandle, Focusable, KeyDownEvent, Render,
    ScrollHandle, Subscription, Window, WindowBounds, WindowHandle, WindowKind, WindowOptions,
};
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use std::time::{Duration, Instant};
use xcast_core::ai as core_ai;
use xcast_core::ai_cli_providers::{self, CliProviderKind};
use xcast_core::ai_history::Message;
use xcast_core::ai_workspace::{
    self, AgentApprovalRequest, AgentStepKind, AgentTask, AgentTaskStatus, AiAgent,
    ApprovalActionKind,
};

use crate::i18n;
use crate::input::TextInput;
use crate::theme::{self, Palette};

const MAX_SHELL_OUTPUT_BYTES: usize = 16 * 1024;
const SHELL_TIMEOUT: Duration = Duration::from_secs(30);

pub fn execute_approved_file_write(
    workspace_dir: &str,
    relative_path: &str,
    content: &str,
) -> Result<String> {
    let target = ai_workspace::validate_workspace_write_path(Path::new(workspace_dir), relative_path)?;
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent).context("create parent directory inside workspace")?;
    }
    std::fs::write(&target, content.as_bytes()).context("write workspace file")?;
    Ok(format!("Wrote {} bytes to {relative_path}", content.len()))
}

pub fn execute_approved_shell_command(
    workspace_dir: &str,
    command: &str,
    active: &impl Fn() -> bool,
) -> Result<String> {
    ensure!(!command.trim().is_empty(), "Shell command cannot be empty");
    let canonical = ai_workspace::validate_workspace_dir(workspace_dir)?;
    let mut child = Command::new("/bin/sh")
        .args(["-lc", command])
        .current_dir(&canonical)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("spawn approved workspace command")?;
    let mut stdout = child.stdout.take().context("stdout unavailable")?;
    let mut stderr = child.stderr.take().context("stderr unavailable")?;
    let (tx_out, rx_out) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = (&mut stdout)
            .take(MAX_SHELL_OUTPUT_BYTES as u64)
            .read_to_end(&mut buf);
        let _ = tx_out.send(buf);
    });
    let (tx_err, rx_err) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = (&mut stderr)
            .take(MAX_SHELL_OUTPUT_BYTES as u64)
            .read_to_end(&mut buf);
        let _ = tx_err.send(buf);
    });
    let started = Instant::now();
    let status = loop {
        if !active() || started.elapsed() >= SHELL_TIMEOUT {
            let _ = child.kill();
            let _ = child.wait();
            bail!("Command cancelled or timed out after {}s", SHELL_TIMEOUT.as_secs());
        }
        match child.try_wait()? {
            Some(status) => break status,
            None => std::thread::sleep(Duration::from_millis(25)),
        }
    };
    let out = rx_out
        .recv_timeout(Duration::from_secs(1))
        .unwrap_or_default();
    let err = rx_err
        .recv_timeout(Duration::from_secs(1))
        .unwrap_or_default();
    let mut combined = String::new();
    if !out.is_empty() {
        combined.push_str(&String::from_utf8_lossy(&out));
    }
    if !err.is_empty() {
        if !combined.is_empty() {
            combined.push_str("\n--- stderr ---\n");
        }
        combined.push_str(&String::from_utf8_lossy(&err));
    }
    if combined.len() > MAX_SHELL_OUTPUT_BYTES {
        combined.truncate(MAX_SHELL_OUTPUT_BYTES);
        combined.push_str("\n…(truncated)");
    }
    if !status.success() {
        bail!(
            "Exited with status {status}{}",
            if combined.trim().is_empty() {
                String::new()
            } else {
                format!(":\n{}", combined.trim())
            }
        );
    }
    Ok(if combined.trim().is_empty() {
        format!("Exited with status {status} (no output)")
    } else {
        combined.trim().to_owned()
    })
}

fn active_provider_label() -> String {
    match core_ai::resolve_active_settings() {
        Ok((settings, profile)) => profile
            .map(|p| p.name)
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| settings.protocol.clone()),
        Err(_) => "Unconfigured".to_owned(),
    }
}

fn pick_workspace_folder() -> Result<Option<String>> {
    #[cfg(target_os = "macos")]
    {
        let script = r#"try
return POSIX path of (choose folder with prompt "Select Workspace Folder for XCast Agents")
on error number -128
return ""
end try"#;
        let output = Command::new("/usr/bin/osascript")
            .args(["-e", script])
            .output()
            .context("open folder chooser")?;
        if !output.status.success() {
            bail!("{}", String::from_utf8_lossy(&output.stderr).trim());
        }
        let path = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        if path.is_empty() {
            return Ok(None);
        }
        let canonical = ai_workspace::validate_workspace_dir(&path)?;
        Ok(Some(canonical.to_string_lossy().into_owned()))
    }
    #[cfg(not(target_os = "macos"))]
    {
        bail!("Folder picker is currently macOS-only")
    }
}

fn installed_cli_provider() -> Option<CliProviderKind> {
    ai_cli_providers::detect_cli_providers()
        .into_iter()
        .find(|status| status.installed)
        .map(|status| status.kind)
}

fn status_badge_color(status: AgentTaskStatus, colors: Palette) -> gpui::Rgba {
    match status {
        AgentTaskStatus::Running => colors.link,
        AgentTaskStatus::WaitingApproval => gpui::rgb(0xd97706),
        AgentTaskStatus::Completed => gpui::rgb(0x16a34a),
        AgentTaskStatus::Failed => colors.danger,
        AgentTaskStatus::Idle | AgentTaskStatus::Cancelled => colors.muted,
    }
}

pub struct AgentsWindow {
    tasks: Vec<AgentTask>,
    selected_id: String,
    agents: Vec<AiAgent>,
    composer: Entity<TextInput>,
    _subscriptions: Vec<Subscription>,
    running: bool,
    streaming_buffer: Arc<Mutex<String>>,
    cancel_flag: Arc<AtomicBool>,
    cli_available: Option<CliProviderKind>,
    scroll: ScrollHandle,
    status: Option<String>,
    focus: FocusHandle,
}

impl AgentsWindow {
    pub fn open(cx: &mut App, handoff_task: Option<AgentTask>) -> Result<WindowHandle<Self>> {
        let handle = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    size(px(960.), px(640.)),
                    cx,
                ))),
                window_min_size: Some(size(px(720.), px(480.))),
                window_background: gpui::WindowBackgroundAppearance::Blurred,
                titlebar: Some(gpui::TitlebarOptions {
                    title: Some("XCast Agents Workspace".into()),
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
                    window.set_window_title("XCast Agents Workspace");
                    Self::new(handoff_task, window, cx)
                })
            },
        )?;
        Ok(handle)
    }

    fn new(
        handoff_task: Option<AgentTask>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut tasks = ai_workspace::load_agent_tasks().unwrap_or_default();
        let selected_id = if let Some(task) = handoff_task {
            let id = task.id.clone();
            tasks.insert(0, task.clone());
            let _ = ai_workspace::upsert_agent_task(task);
            id
        } else if let Some(first) = tasks.first() {
            first.id.clone()
        } else {
            let fresh = AgentTask::new("New Agent Task", "", None, &active_provider_label());
            let id = fresh.id.clone();
            tasks.push(fresh);
            id
        };
        let agents = ai_workspace::load_all_agents().unwrap_or_else(|_| ai_workspace::builtin_agents());
        let composer = cx.new(|cx| {
            let mut input = TextInput::new(cx);
            input.set_multiline(true, cx);
            input.set_placeholder(
                &i18n::text("Describe the task goal… (Enter to run, Shift+Enter for newline)"),
                cx,
            );
            input
        });
        let focus = cx.focus_handle();
        let composer_focus = composer.read(cx).focus_handle(cx);
        composer_focus.focus(window);
        let cli_available = None;
        let win = Self {
            tasks,
            selected_id,
            agents,
            composer,
            _subscriptions: Vec::new(),
            running: false,
            streaming_buffer: Arc::new(Mutex::new(String::new())),
            cancel_flag: Arc::new(AtomicBool::new(false)),
            cli_available,
            scroll: ScrollHandle::new(),
            status: None,
            focus,
        };
        cx.spawn(async move |this, cx| {
            let found = cx
                .background_executor()
                .spawn(async move { installed_cli_provider() })
                .await;
            if let Some(this) = this.upgrade() {
                let _ = this.update(cx, |w, cx| {
                    w.cli_available = found;
                    cx.notify();
                });
            }
        })
        .detach();
        win
    }

    pub fn accept_handoff(
        &mut self,
        task: AgentTask,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selected_id = task.id.clone();
        self.tasks.retain(|existing| existing.id != task.id);
        self.tasks.insert(0, task.clone());
        let _ = ai_workspace::upsert_agent_task(task);
        self.status = Some(i18n::text("Loaded conversation from AI Chat"));
        let composer_focus = self.composer.read(cx).focus_handle(cx);
        composer_focus.focus(window);
        cx.notify();
    }

    fn active_task(&self) -> Option<&AgentTask> {
        self.tasks.iter().find(|t| t.id == self.selected_id)
    }

    fn active_task_mut(&mut self) -> Option<&mut AgentTask> {
        let id = self.selected_id.clone();
        self.tasks.iter_mut().find(|t| t.id == id)
    }

    fn persist_active(&self) {
        if let Some(task) = self.active_task().cloned() {
            let _ = ai_workspace::upsert_agent_task(task);
        }
    }

    fn new_task(&mut self, cx: &mut Context<Self>) {
        if self.running {
            return;
        }
        let fresh = AgentTask::new("New Agent Task", "", None, &active_provider_label());
        self.selected_id = fresh.id.clone();
        self.tasks.insert(0, fresh);
        self.status = None;
        cx.notify();
    }

    fn delete_task(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.running && self.selected_id == id {
            return;
        }
        self.tasks.retain(|t| t.id != id);
        let _ = ai_workspace::delete_agent_task(id);
        if self.selected_id == id {
            if let Some(first) = self.tasks.first() {
                self.selected_id = first.id.clone();
            } else {
                let fresh = AgentTask::new("New Agent Task", "", None, &active_provider_label());
                self.selected_id = fresh.id.clone();
                self.tasks.push(fresh);
            }
        }
        cx.notify();
    }

    fn cycle_agent(&mut self, cx: &mut Context<Self>) {
        if self.agents.is_empty() {
            return;
        }
        let agents = self.agents.clone();
        if let Some(task) = self.active_task_mut() {
            let next_idx = task
                .agent_id
                .as_deref()
                .and_then(|id| agents.iter().position(|a| a.id == id))
                .map(|i| (i + 1) % agents.len())
                .unwrap_or(0);
            task.agent_id = Some(agents[next_idx].id.clone());
            self.persist_active();
        }
        cx.notify();
    }

    fn select_workspace(&mut self, cx: &mut Context<Self>) {
        let task_id = self.selected_id.clone();
        cx.spawn(async move |this, cx| {
            let picked = cx
                .background_executor()
                .spawn(async move { pick_workspace_folder() })
                .await;
            if let Some(this) = this.upgrade() {
                let _ = this.update(cx, |win, cx| {
                    match picked {
                        Ok(Some(dir)) => {
                            if let Some(task) = win.tasks.iter_mut().find(|t| t.id == task_id) {
                                task.workspace_dir = Some(dir.clone());
                                let _ = ai_workspace::upsert_agent_task(task.clone());
                            }
                            win.status = Some(format!("Workspace set: {dir}"));
                        }
                        Ok(None) => {}
                        Err(err) => {
                            win.status = Some(format!("Workspace rejected: {err}"));
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn clear_workspace(&mut self, cx: &mut Context<Self>) {
        if let Some(task) = self.active_task_mut() {
            task.workspace_dir = None;
            self.persist_active();
        }
        self.status = Some(i18n::text("Workspace cleared"));
        cx.notify();
    }

    fn stage_cli_approval(&mut self, cx: &mut Context<Self>) {
        let Some(kind) = self.cli_available else {
            return;
        };
        let prompt_text = self.composer.read(cx).text().trim().to_owned();
        let Some(task) = self.active_task_mut() else {
            return;
        };
        let Some(ws) = task.workspace_dir.clone() else {
            self.status = Some(i18n::text("Select a workspace folder first"));
            cx.notify();
            return;
        };
        let goal = if !prompt_text.is_empty() {
            prompt_text
        } else if !task.goal.trim().is_empty() {
            task.goal.clone()
        } else {
            self.status = Some(i18n::text("Enter a task goal first"));
            cx.notify();
            return;
        };
        let req = AgentApprovalRequest {
            id: format!("appr-{}", uuid::Uuid::new_v4()),
            kind: ApprovalActionKind::RunCliInWorkspace,
            summary: format!("Run {} inside {}", kind.display_name(), ws),
            command_or_path: kind.binary_name().to_owned(),
            content_preview: Some(goal),
            requested_at: xcast_core::ai_history::unix_now(),
        };
        task.push_step(
            AgentStepKind::ApprovalRequested,
            &req.summary,
            req.content_preview.as_deref().unwrap_or(""),
        );
        task.pending_approval = Some(req);
        task.status = AgentTaskStatus::WaitingApproval;
        self.persist_active();
        self.composer.update(cx, |input, cx| input.set_text("", cx));
        cx.notify();
    }

    fn submit_goal(&mut self, cx: &mut Context<Self>) {
        if self.running {
            return;
        }
        let goal = self.composer.read(cx).text().trim().to_owned();
        if goal.is_empty() {
            return;
        }
        let provider_label = active_provider_label();
        let agent_instructions = self
            .active_task()
            .and_then(|t| t.agent_id.as_deref())
            .and_then(|id| self.agents.iter().find(|a| a.id == id))
            .map(|a| a.instructions.clone())
            .unwrap_or_default();

        let (task_id, workspace_dir, prior_context) = {
            let Some(task) = self.active_task_mut() else {
                return;
            };
            if task.title == "New Agent Task" || task.title.trim().is_empty() {
                task.title = goal.chars().take(60).collect();
            }
            task.goal = goal.clone();
            task.provider_label = provider_label.clone();
            task.pending_approval = None;
            task.status = AgentTaskStatus::Running;
            task.push_step(AgentStepKind::Prompt, "Goal", &goal);
            let ctx_text = task
                .steps
                .iter()
                .rev()
                .take(8)
                .rev()
                .map(|s| format!("[{}] {}: {}", s.kind.label(), s.title, s.detail))
                .collect::<Vec<_>>()
                .join("\n\n");
            let id = task.id.clone();
            let ws = task.workspace_dir.clone();
            self.persist_active();
            (id, ws, ctx_text)
        };

        self.composer.update(cx, |input, cx| input.set_text("", cx));
        self.running = true;
        self.status = Some(i18n::text("Agent running…"));
        if let Ok(mut buf) = self.streaming_buffer.lock() {
            buf.clear();
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel_flag = cancel.clone();
        let stream_buf = self.streaming_buffer.clone();

        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let (settings, _) = core_ai::resolve_active_settings()
                        .context("Configure an AI provider (Claude CLI, Codex CLI, BYOK, or Ollama) first")?;
                    let mut sys_parts = vec![
                        "You are XCast Agents Workspace. Work step by step and keep answers concise.".to_owned(),
                        "Never assume commands or edits ran automatically. To propose a shell command requiring user approval, wrap it in a fenced ```xcast-command block. To propose writing a file relative to the workspace requiring user approval, wrap it in ```xcast-write path=\"relative/file\" ... ```.".to_owned(),
                    ];
                    if !agent_instructions.trim().is_empty() {
                        sys_parts.push(agent_instructions);
                    }
                    if let Some(ws) = workspace_dir.as_deref() {
                        if let Ok(snap) = ai_workspace::collect_workspace_snapshot(Path::new(ws)) {
                            sys_parts.push(snap);
                        }
                    }
                    let options = core_ai::RunOptions {
                        system_instructions: Some(sys_parts.join("\n\n")),
                        ..Default::default()
                    };
                    let messages = vec![Message {
                        role: "user".to_owned(),
                        content: format!("{prior_context}\n\nLatest instruction:\n{goal}"),
                    }];
                    let mut full_reply = String::new();
                    let active = || !cancel.load(Ordering::Relaxed);
                    let labels = core_ai::RunLabels {
                        shared_sources: "Workspace context",
                        read_only_tool: "Read-only",
                    };
                    core_ai::run_with_options(
                        &settings,
                        &messages,
                        &[],
                        false,
                        &options,
                        &labels,
                        active,
                        |chunk| {
                            full_reply.push_str(chunk);
                            if let Ok(mut buf) = stream_buf.lock() {
                                buf.push_str(chunk);
                            }
                            Ok(())
                        },
                    )?;
                    Ok::<String, anyhow::Error>(full_reply)
                })
                .await;

            if let Some(this) = this.upgrade() {
                let _ = this.update(cx, |win, cx| {
                    win.running = false;
                    let cancelled = win.cancel_flag.load(Ordering::Relaxed);
                    if let Some(task) = win.tasks.iter_mut().find(|t| t.id == task_id) {
                        match result {
                            Ok(reply) => {
                                task.push_step(AgentStepKind::Output, "Agent Reply", &reply);
                                if let Some(req) = ai_workspace::parse_agent_approval_proposal(&reply) {
                                    task.push_step(
                                        AgentStepKind::ApprovalRequested,
                                        &req.summary,
                                        &req.command_or_path,
                                    );
                                    task.pending_approval = Some(req);
                                    task.status = AgentTaskStatus::WaitingApproval;
                                    win.status = Some(i18n::text("Approval required before executing proposed action"));
                                } else {
                                    task.status = AgentTaskStatus::Completed;
                                    win.status = Some(i18n::text("Agent finished"));
                                }
                            }
                            Err(err) => {
                                if cancelled {
                                    task.status = AgentTaskStatus::Cancelled;
                                    task.push_step(AgentStepKind::Error, "Cancelled", "Run cancelled by user");
                                    win.status = Some(i18n::text("Cancelled"));
                                } else {
                                    task.status = AgentTaskStatus::Failed;
                                    task.push_step(AgentStepKind::Error, "Error", &err.to_string());
                                    win.status = Some(err.to_string());
                                }
                            }
                        }
                        let _ = ai_workspace::upsert_agent_task(task.clone());
                    }
                    if let Ok(mut buf) = win.streaming_buffer.lock() {
                        buf.clear();
                    }
                    cx.notify();
                });
            }
        })
        .detach();
        cx.notify();
    }

    fn cancel_run(&mut self, cx: &mut Context<Self>) {
        self.cancel_flag.store(true, Ordering::Relaxed);
        self.status = Some(i18n::text("Cancelling…"));
        cx.notify();
    }

    fn deny_approval(&mut self, cx: &mut Context<Self>) {
        if let Some(task) = self.active_task_mut() {
            if let Some(req) = task.pending_approval.take() {
                task.push_step(AgentStepKind::ApprovalDenied, &req.summary, "Denied by user");
            }
            task.status = AgentTaskStatus::Idle;
            self.persist_active();
        }
        self.status = Some(i18n::text("Proposed action denied"));
        cx.notify();
    }

    fn approve_and_execute(&mut self, cx: &mut Context<Self>) {
        if self.running {
            return;
        }
        let (task_id, workspace_dir, req) = {
            let Some(task) = self.active_task_mut() else {
                return;
            };
            let Some(req) = task.pending_approval.take() else {
                return;
            };
            let Some(ws) = task.workspace_dir.clone() else {
                task.push_step(AgentStepKind::Error, "No Workspace", "Select a workspace folder before approving execution");
                task.status = AgentTaskStatus::Failed;
                self.persist_active();
                self.status = Some(i18n::text("Select a workspace folder first"));
                cx.notify();
                return;
            };
            task.push_step(AgentStepKind::ApprovalGranted, &req.summary, &req.command_or_path);
            task.status = AgentTaskStatus::Running;
            let id = task.id.clone();
            self.persist_active();
            (id, ws, req)
        };

        self.running = true;
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel_flag = cancel.clone();
        let cli_kind = self.cli_available;

        cx.spawn(async move |this, cx| {
            let outcome = cx
                .background_executor()
                .spawn(async move {
                    let active = || !cancel.load(Ordering::Relaxed);
                    match req.kind {
                        ApprovalActionKind::WriteFile => {
                            execute_approved_file_write(
                                &workspace_dir,
                                &req.command_or_path,
                                req.content_preview.as_deref().unwrap_or(""),
                            )
                        }
                        ApprovalActionKind::RunShellCommand => {
                            execute_approved_shell_command(&workspace_dir, &req.command_or_path, &active)
                        }
                        ApprovalActionKind::RunCliInWorkspace => {
                            let kind = cli_kind.context("CLI provider not installed")?;
                            let prompt = req.content_preview.unwrap_or_default();
                            ai_cli_providers::run_cli_prompt_in_dir(
                                kind,
                                &prompt,
                                None,
                                None,
                                Some(Path::new(&workspace_dir)),
                                &active,
                            )
                        }
                    }
                })
                .await;

            if let Some(this) = this.upgrade() {
                let _ = this.update(cx, |win, cx| {
                    win.running = false;
                    if let Some(task) = win.tasks.iter_mut().find(|t| t.id == task_id) {
                        match outcome {
                            Ok(output) => {
                                task.push_step(AgentStepKind::ToolResult, "Executed", &output);
                                task.status = AgentTaskStatus::Completed;
                                win.status = Some(i18n::text("Approved action completed"));
                            }
                            Err(err) => {
                                task.push_step(AgentStepKind::Error, "Execution Failed", &err.to_string());
                                task.status = AgentTaskStatus::Failed;
                                win.status = Some(err.to_string());
                            }
                        }
                        let _ = ai_workspace::upsert_agent_task(task.clone());
                    }
                    cx.notify();
                });
            }
        })
        .detach();
        cx.notify();
    }

    fn pill(&self, id: impl Into<gpui::ElementId>, label: impl Into<String>, active: bool, colors: Palette) -> gpui::Stateful<gpui::Div> {
        div()
            .id(id)
            .px_2p5()
            .py_1()
            .rounded(px(6.))
            .cursor_pointer()
            .border_1()
            .border_color(if active { colors.focus } else { colors.border })
            .bg(if active { colors.selected } else { colors.surface })
            .hover(|d| d.bg(colors.hover))
            .text_xs()
            .text_color(colors.text)
            .child(label.into())
    }
}

impl Render for AgentsWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme::palette(cx);
        let active = self.active_task().cloned();
        let streaming = self
            .streaming_buffer
            .lock()
            .map(|b| b.clone())
            .unwrap_or_default();
        let active_agent_name = active
            .as_ref()
            .and_then(|t| t.agent_id.as_deref())
            .and_then(|id| self.agents.iter().find(|a| a.id == id))
            .map(|a| a.name.clone())
            .unwrap_or_else(|| i18n::text("Default Agent"));
        let workspace_label = active
            .as_ref()
            .and_then(|t| t.workspace_dir.as_deref())
            .map(|p| {
                Path::new(p)
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| p.to_owned())
            })
            .unwrap_or_else(|| i18n::text("Select Workspace…"));
        let has_workspace = active
            .as_ref()
            .is_some_and(|t| t.workspace_dir.is_some());

        let mut sidebar = div()
            .w(px(240.))
            .h_full()
            .border_r_1()
            .border_color(colors.divider)
            .bg(colors.surface)
            .flex()
            .flex_col()
            .p_3()
            .gap_2()
            .child(
                self.pill("agents-new", i18n::text("+ New Task"), false, colors)
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, _, _, cx| this.new_task(cx)),
                    ),
            );
        for (idx, task) in self.tasks.iter().enumerate() {
            let selected = task.id == self.selected_id;
            let id = task.id.clone();
            let del_id = task.id.clone();
            sidebar = sidebar.child(
                div()
                    .id(("agents-task", idx))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_1()
                    .px_2()
                    .py_1p5()
                    .rounded(px(6.))
                    .cursor_pointer()
                    .when(selected, |d| d.bg(colors.selected))
                    .when(!selected, |d| d.hover(|h| h.bg(colors.hover)))
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            if !this.running {
                                this.selected_id = id.clone();
                                cx.notify();
                            }
                        }),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .child(
                                div()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(colors.text)
                                    .child(task.title.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(10.))
                                    .text_color(status_badge_color(task.status, colors))
                                    .child(task.status.label()),
                            ),
                    )
                    .child(
                        div()
                            .id(("agents-del", idx))
                            .px_1()
                            .rounded(px(4.))
                            .text_xs()
                            .text_color(colors.muted)
                            .hover(|d| d.text_color(colors.danger))
                            .child("×")
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.delete_task(&del_id, cx);
                                }),
                            ),
                    ),
            );
        }

        let mut header = div()
            .flex()
            .items_center()
            .justify_between()
            .flex_wrap()
            .gap_2()
            .px_4()
            .py_2p5()
            .border_b_1()
            .border_color(colors.divider)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(colors.text)
                            .child(
                                active
                                    .as_ref()
                                    .map(|t| t.title.clone())
                                    .unwrap_or_else(|| i18n::text("Agents Workspace")),
                            ),
                    )
                    .when_some(active.as_ref().map(|t| t.status), |d, st| {
                        d.child(
                            div()
                                .px_1p5()
                                .py_0p5()
                                .rounded(px(4.))
                                .bg(colors.badge)
                                .text_size(px(10.))
                                .text_color(status_badge_color(st, colors))
                                .child(st.label()),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .child(
                        self.pill("agents-persona", active_agent_name, false, colors)
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(|this, _, _, cx| this.cycle_agent(cx)),
                            ),
                    )
                    .child(
                        self.pill("agents-workspace", workspace_label, has_workspace, colors)
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(|this, _, _, cx| this.select_workspace(cx)),
                            ),
                    )
                    .when(has_workspace, |d| {
                        d.child(
                            self.pill("agents-ws-clear", i18n::text("Clear"), false, colors)
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(|this, _, _, cx| this.clear_workspace(cx)),
                                ),
                        )
                    })
                    .when(has_workspace && self.cli_available.is_some(), |d| {
                        let label = self
                            .cli_available
                            .map(|k| format!("Run {}…", k.display_name()))
                            .unwrap_or_default();
                        d.child(
                            self.pill("agents-run-cli", label, false, colors)
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(|this, _, _, cx| this.stage_cli_approval(cx)),
                                ),
                        )
                    })
                    .when(self.running, |d| {
                        d.child(
                            self.pill("agents-cancel", i18n::text("Cancel"), false, colors)
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(|this, _, _, cx| this.cancel_run(cx)),
                                ),
                        )
                    }),
            );

        if let Some(status) = &self.status {
            header = header.child(
                div()
                    .w_full()
                    .text_size(px(11.))
                    .text_color(colors.muted)
                    .child(status.clone()),
            );
        }

        let mut timeline = div()
            .id("agents-timeline")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .p_4()
            .flex()
            .flex_col()
            .gap_3();

        if let Some(task) = &active {
            if task.steps.is_empty() && !self.running {
                timeline = timeline.child(
                    div()
                        .p_4()
                        .rounded(px(8.))
                        .bg(colors.surface)
                        .border_1()
                        .border_color(colors.subtle_divider)
                        .text_xs()
                        .text_color(colors.muted)
                        .child(i18n::text("Account-free local Agents Workspace. Select a workspace folder (optional), enter a goal below, and review every proposed write, shell command, or CLI execution before it runs.")),
                );
            }
            for step in &task.steps {
                timeline = timeline.child(
                    div()
                        .p_3()
                        .rounded(px(8.))
                        .bg(colors.surface)
                        .border_1()
                        .border_color(colors.subtle_divider)
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .px_1p5()
                                        .py_0p5()
                                        .rounded(px(4.))
                                        .bg(colors.badge)
                                        .text_size(px(10.))
                                        .text_color(colors.focus)
                                        .child(step.kind.label()),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(colors.text)
                                        .child(step.title.clone()),
                                ),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(colors.secondary)
                                .child(step.detail.clone()),
                        ),
                );
            }
        }
        if self.running && !streaming.is_empty() {
            timeline = timeline.child(
                div()
                    .p_3()
                    .rounded(px(8.))
                    .bg(colors.surface)
                    .border_1()
                    .border_color(colors.focus)
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_size(px(10.))
                            .text_color(colors.focus)
                            .child(i18n::text("Streaming…")),
                    )
                    .child(div().text_xs().text_color(colors.text).child(streaming)),
            );
        }

        let approval_banner = active.as_ref().and_then(|t| t.pending_approval.clone()).map(|req| {
            div()
                .mx_4()
                .mb_2()
                .p_3()
                .rounded(px(8.))
                .bg(colors.surface)
                .border_1()
                .border_color(gpui::rgb(0xd97706))
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .text_xs()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(gpui::rgb(0xd97706))
                        .child(format!("Approval Required · {}", req.kind.label())),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(colors.text)
                        .child(req.command_or_path.clone()),
                )
                .when_some(req.content_preview.clone(), |d, preview| {
                    d.child(
                        div()
                            .p_2()
                            .rounded(px(4.))
                            .bg(colors.badge)
                            .text_size(px(11.))
                            .text_color(colors.secondary)
                            .child(preview.chars().take(600).collect::<String>()),
                    )
                })
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .child(
                            self.pill("agents-approve", i18n::text("Approve & Execute"), true, colors)
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(|this, _, _, cx| this.approve_and_execute(cx)),
                                ),
                        )
                        .child(
                            self.pill("agents-deny", i18n::text("Deny"), false, colors)
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(|this, _, _, cx| this.deny_approval(cx)),
                                ),
                        ),
                )
        });

        let composer_row = div()
            .p_3()
            .border_t_1()
            .border_color(colors.divider)
            .flex()
            .items_end()
            .gap_2()
            .child(div().flex_1().min_w_0().child(self.composer.clone()))
            .child(
                self.pill(
                    "agents-submit",
                    i18n::text(if self.running { "Running…" } else { "Run Agent" }),
                    !self.running,
                    colors,
                )
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(|this, _, _, cx| this.submit_goal(cx)),
                ),
            );

        div()
            .id("agents-window")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "enter"
                    && !event.keystroke.modifiers.shift
                    && !event.keystroke.modifiers.platform
                    && !event.keystroke.modifiers.control
                {
                    this.submit_goal(cx);
                }
            }))
            .flex()
            .size_full()
            .bg(colors.background)
            .text_color(colors.text)
            .child(sidebar)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .child(header)
                    .child(timeline)
                    .when_some(approval_banner, |d, b| d.child(b))
                    .child(composer_row),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn approved_file_write_allows_valid_relative_and_blocks_escape_and_secrets() {
        let dir = tempfile::tempdir().unwrap();
        let ws = dir.path().to_string_lossy().into_owned();
        let msg = execute_approved_file_write(&ws, "notes/out.txt", "hello world").unwrap();
        assert!(msg.contains("11 bytes"));
        assert_eq!(
            std::fs::read_to_string(dir.path().join("notes/out.txt")).unwrap(),
            "hello world"
        );
        assert!(execute_approved_file_write(&ws, "../escape.txt", "bad").is_err());
        assert!(execute_approved_file_write(&ws, ".env", "SECRET=1").is_err());
    }

    #[test]
    fn approved_shell_command_runs_inside_workspace_and_respects_cancel() {
        let dir = tempfile::tempdir().unwrap();
        let ws = dir.path().to_string_lossy().into_owned();
        let out = execute_approved_shell_command(&ws, "pwd && echo ok", &|| true).unwrap();
        assert!(out.contains("ok"));
        assert!(execute_approved_shell_command("relative/path", "echo nope", &|| true).is_err());
        assert!(execute_approved_shell_command(&ws, "sleep 5", &|| false).is_err());
    }
}
