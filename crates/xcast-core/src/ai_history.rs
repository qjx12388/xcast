//! Bounded, local conversation history; only the selected conversation goes to team AI.
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{fs, io::Write, path::Path, time::{SystemTime, UNIX_EPOCH}};
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;

pub const MAX_CONVERSATIONS: usize = 200;
pub const MAX_MESSAGES: usize = 200;
const MAX_FILE: usize = 8 * 1024 * 1024;
const MAX_COMPACTED_SUMMARY_BYTES: usize = 8_000;
pub const TRASH_RETENTION_SECS: i64 = 60 * 86_400;
pub const DEFAULT_CONTEXT_WINDOW: usize = 128_000;

pub fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    let normalized = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if normalized.chars().count() <= max_chars {
        return normalized;
    }
    let truncated: String = normalized.chars().take(max_chars.saturating_sub(1)).collect();
    format!("{truncated}…")
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Message {
    pub role: String,
    pub content: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConversationFilter {
    Active,
    Pinned,
    Archived,
    Trash,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConversationSearchHit {
    pub conversation_id: String,
    pub title: String,
    pub role: String,
    pub snippet: String,
    pub message_index: usize,
}

#[derive(Debug, Clone)]
pub struct ConversationSearchSource {
    pub id: String,
    pub title: String,
    pub messages: Vec<Message>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConversationSummary {
    pub id: String,
    pub title: String,
    pub model: String,
    pub message_count: usize,
    pub pinned: bool,
    pub archived: bool,
    #[serde(default)]
    pub unread: bool,
    pub updated_at_unix: i64,
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Conversation {
    pub id: String,
    pub team: String,
    #[serde(default)]
    pub team_name: String,
    #[serde(default)]
    pub model: String,
    pub server: String,
    pub messages: Vec<Message>,
    #[serde(default)]
    pub protocol: String,
    #[serde(default)]
    pub tools: bool,
    #[serde(default)]
    pub documents: Vec<crate::ai::Document>,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub archived: bool,
    #[serde(default)]
    pub unread: bool,
    #[serde(default)]
    pub deleted_at_unix: Option<i64>,
    #[serde(default)]
    pub updated_at_unix: i64,
    #[serde(default)]
    pub reasoning_effort: String,
    #[serde(default)]
    pub auto_routing: bool,
    #[serde(default)]
    pub auto_selected_model: String,
    #[serde(default)]
    pub compacted_summary: String,
    #[serde(default)]
    pub compacted_turns: u32,
    #[serde(default)]
    pub profile_id: String,
    #[serde(default)]
    pub agent_id: String,
    #[serde(default)]
    pub project_id: String,
    #[serde(default)]
    pub tool_calls: Vec<crate::mcp::ToolCallRecord>,
}

impl Conversation {
    pub fn display_title(&self) -> String {
        let explicit = self.title.trim();
        if !explicit.is_empty() {
            return explicit.to_owned();
        }
        if let Some(first) = self
            .messages
            .iter()
            .find(|m| m.role == "user" && !m.content.trim().is_empty())
            .or_else(|| self.messages.first())
        {
            let compact = truncate_chars(&first.content, 72);
            if !compact.is_empty() {
                return compact;
            }
        }
        "Untitled Conversation".into()
    }

    pub fn is_trashed(&self) -> bool {
        self.deleted_at_unix.is_some()
    }

    pub fn summary(&self) -> ConversationSummary {
        let model = if !self.auto_selected_model.is_empty() {
            self.auto_selected_model.clone()
        } else {
            self.model.clone()
        };
        ConversationSummary {
            id: self.id.clone(),
            title: self.display_title(),
            model,
            message_count: self.messages.len(),
            pinned: self.pinned,
            archived: self.archived,
            unread: self.unread,
            updated_at_unix: self.updated_at_unix,
        }
    }

    pub fn days_until_purge(&self, now_unix: i64) -> u64 {
        let Some(deleted_at) = self.deleted_at_unix else {
            return 0;
        };
        let remaining = (deleted_at.saturating_add(TRASH_RETENTION_SECS)).saturating_sub(now_unix);
        if remaining <= 0 {
            0
        } else {
            (remaining as u64).div_ceil(86_400)
        }
    }

    pub fn estimate_tokens(&self) -> usize {
        let mut tokens = if self.compacted_summary.is_empty() {
            0
        } else {
            self.compacted_summary.len().div_ceil(4) + 8
        };
        for message in &self.messages {
            tokens += message.content.len().div_ceil(4) + 4;
        }
        for doc in &self.documents {
            tokens += doc.text.len().div_ceil(4);
        }
        tokens
    }

    pub fn to_markdown(&self) -> String {
        let mut out = format!("# {}\n\n", self.display_title());
        let model_label = if !self.auto_selected_model.is_empty() {
            format!("{} (Auto)", self.auto_selected_model)
        } else if !self.model.is_empty() {
            self.model.clone()
        } else {
            "Default".into()
        };
        out.push_str(&format!("- Model: {model_label}\n"));
        if !self.reasoning_effort.is_empty() && self.reasoning_effort != "off" {
            out.push_str(&format!("- Reasoning: {}\n", self.reasoning_effort));
        }
        if !self.documents.is_empty() {
            let names = self
                .documents
                .iter()
                .map(|doc| doc.name.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            out.push_str(&format!("- Attachments: {names}\n"));
        }
        if !self.compacted_summary.trim().is_empty() {
            out.push_str(&format!(
                "\n## Compacted Summary ({} turns)\n\n{}\n",
                self.compacted_turns,
                self.compacted_summary.trim()
            ));
        }
        if !self.tool_calls.is_empty() {
            let names = self
                .tool_calls
                .iter()
                .map(|c| {
                    if let Some(srv) = &c.server_name {
                        format!("{srv}/{}", c.tool_name)
                    } else {
                        c.tool_name.clone()
                    }
                })
                .collect::<Vec<_>>()
                .join(", ");
            out.push_str(&format!("\n- Tools Executed: {names}\n"));
        }
        for message in &self.messages {
            let speaker = if message.role == "user" {
                "You"
            } else {
                "Assistant"
            };
            out.push_str(&format!("\n### {speaker}\n\n{}\n", message.content.trim()));
        }
        out
    }
}

#[derive(Default, Serialize, Deserialize)]
pub struct History {
    pub conversations: Vec<Conversation>,
    #[serde(skip)]
    load_error: Option<String>,
    #[serde(skip)]
    key: Option<crate::ai_key::Key>,
    #[serde(skip)]
    private: bool,
}

impl History {
    pub fn load_preserving_errors(path: &Path) -> Self {
        Self::load(path).unwrap_or_else(|error| Self {
            conversations: vec![],
            load_error: Some(error.to_string()),
            ..Self::default()
        })
    }

    pub fn set_key(&mut self, key: crate::ai_key::Key) {
        self.key = Some(key);
    }

    pub fn set_key_error(&mut self, error: String) {
        self.load_error = Some(error);
    }

    pub fn is_private(&self) -> bool {
        self.private
    }

    pub fn load_error(&self) -> Option<&str> {
        self.load_error.as_deref()
    }

    pub fn load(path: &Path) -> Result<Self> {
        if path.with_extension("disabled").exists() {
            return Ok(Self {
                private: true,
                ..Self::default()
            });
        }
        if !path.exists() {
            return Ok(Self::default());
        }
        Self::load_with(path, None)
    }

    pub fn load_with(path: &Path, key: Option<crate::ai_key::Key>) -> Result<Self> {
        if path.with_extension("disabled").exists() {
            return Ok(Self {
                private: true,
                ..Self::default()
            });
        }
        use std::io::Read;
        let mut bytes = Vec::new();
        fs::File::open(path)?
            .take((MAX_FILE * 2) as u64 + 1)
            .read_to_end(&mut bytes)?;
        anyhow::ensure!(bytes.len() <= MAX_FILE * 2, "AI history exceeds size limit");
        let value: Value = serde_json::from_slice(&bytes).context("Invalid AI history format")?;
        let plaintext = value.get("conversations").is_some();
        let key = match key {
            Some(key) => key,
            None => {
                #[cfg(any(target_os = "linux", target_os = "windows"))]
                {
                    crate::ai_key::platform_history_key(&path.to_string_lossy(), plaintext)?
                }
                #[cfg(not(any(target_os = "linux", target_os = "windows")))]
                {
                    bail!("AI history key adapter is required")
                }
            }
        };
        let value = if plaintext {
            value
        } else {
            key.open("local-ai", "history", "conversations", false, &value)?
        };
        let mut history: Self =
            serde_json::from_value(value).context("Invalid AI history format")?;
        history.key = Some(key);
        anyhow::ensure!(
            history.conversations.len() <= MAX_CONVERSATIONS,
            "Too many AI conversations"
        );
        let mut ids = std::collections::HashSet::new();
        for chat in &history.conversations {
            anyhow::ensure!(
                uuid::Uuid::parse_str(&chat.id).is_ok() && ids.insert(&chat.id),
                "Invalid AI conversation ID"
            );
            uuid::Uuid::parse_str(&chat.team).context("Invalid AI conversation team")?;
            anyhow::ensure!(chat.team_name.len() <= 512, "Invalid AI team name");
            anyhow::ensure!(
                chat.model.len() <= 256 && !chat.model.chars().any(char::is_control),
                "Invalid AI model"
            );
            anyhow::ensure!(
                chat.auto_selected_model.len() <= 256
                    && !chat.auto_selected_model.chars().any(char::is_control),
                "Invalid auto-selected AI model"
            );
            anyhow::ensure!(
                chat.title.len() <= 200 && !chat.title.chars().any(char::is_control),
                "Invalid AI conversation title"
            );
            anyhow::ensure!(
                chat.compacted_summary.len() <= 16_000,
                "Invalid compacted conversation summary"
            );
            anyhow::ensure!(
                matches!(
                    chat.reasoning_effort.as_str(),
                    "" | "off" | "low" | "medium" | "high"
                ),
                "Invalid AI reasoning effort"
            );
            validate_messages(&chat.messages)?;
            crate::ai::validate_documents(&chat.documents)?;
            anyhow::ensure!(chat.agent_id.len() <= 64, "Invalid AI agent ID");
            anyhow::ensure!(chat.project_id.len() <= 64, "Invalid AI project ID");
            anyhow::ensure!(chat.tool_calls.len() <= 50, "Too many recorded tool calls");
            anyhow::ensure!(
                chat.protocol.is_empty() || matches!(chat.protocol.as_str(), "openai" | "anthropic"),
                "Invalid AI protocol"
            );
        }
        history.purge_expired_trash(unix_now());
        if plaintext {
            history.save(path)?;
        }
        Ok(history)
    }

    pub fn save(&mut self, path: &Path) -> Result<()> {
        self.check_loaded()?;
        if self.private {
            return Ok(());
        }
        self.purge_expired_trash(unix_now());
        let mut bytes = serde_json::to_vec(self)?;
        while bytes.len() > MAX_FILE && self.conversations.len() > 1 {
            if !self.evict_one() {
                break;
            }
            bytes = serde_json::to_vec(self)?;
        }
        anyhow::ensure!(bytes.len() <= MAX_FILE, "AI history exceeds size limit");
        if self.key.is_none() {
            #[cfg(any(target_os = "linux", target_os = "windows"))]
            {
                self.key = Some(crate::ai_key::platform_history_key(
                    &path.to_string_lossy(),
                    true,
                )?);
            }
            #[cfg(not(any(target_os = "linux", target_os = "windows")))]
            {
                bail!("AI history key adapter is required");
            }
        }
        let encrypted = self.key.as_ref().unwrap().seal(
            "local-ai",
            "history",
            "conversations",
            false,
            &serde_json::from_slice(&bytes)?,
        )?;
        let bytes = serde_json::to_vec(&encrypted)?;
        fs::create_dir_all(path.parent().context("AI history directory missing")?)?;
        let temporary = path.with_extension(format!("{}.tmp", uuid::Uuid::new_v4()));
        let result = (|| -> Result<()> {
            let mut options = fs::OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            options.mode(0o600);
            let mut file = options.open(&temporary)?;
            file.write_all(&bytes)?;
            file.sync_all()?;
            fs::rename(&temporary, path)?;
            Ok(())
        })();
        let _ = fs::remove_file(temporary);
        result
    }

    pub fn clear(&mut self, path: &Path) -> Result<()> {
        match fs::remove_file(path) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
        self.conversations.clear();
        self.load_error = None;
        Ok(())
    }

    pub fn toggle_private(&mut self, path: &Path) -> Result<()> {
        let marker = path.with_extension("disabled");
        if self.private {
            fs::remove_file(&marker)?;
            *self = Self::load_with(path, self.key.clone()).unwrap_or_else(|error| Self {
                conversations: vec![],
                load_error: Some(error.to_string()),
                ..Self::default()
            });
        } else {
            fs::create_dir_all(path.parent().context("AI history directory missing")?)?;
            let mut options = fs::OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            options.mode(0o600);
            options.open(marker)?.sync_all()?;
            self.private = true;
            self.conversations.clear();
            self.load_error = None;
        }
        Ok(())
    }

    fn evict_one(&mut self) -> bool {
        if self.conversations.is_empty() {
            return false;
        }
        let target = self
            .conversations
            .iter()
            .enumerate()
            .min_by_key(|(idx, chat)| {
                let tier = if chat.is_trashed() {
                    0u8
                } else if chat.archived {
                    1
                } else if !chat.pinned {
                    2
                } else {
                    3
                };
                (tier, chat.updated_at_unix, *idx)
            })
            .map(|(idx, _)| idx);
        if let Some(idx) = target {
            self.conversations.remove(idx);
            true
        } else {
            false
        }
    }

    pub fn purge_expired_trash(&mut self, now_unix: i64) -> usize {
        let before = self.conversations.len();
        self.conversations.retain(|chat| {
            chat.deleted_at_unix
                .is_none_or(|deleted_at| now_unix.saturating_sub(deleted_at) < TRASH_RETENTION_SECS)
        });
        before.saturating_sub(self.conversations.len())
    }

    pub fn start(&mut self, team: &str, team_name: &str, server: String) -> Result<String> {
        self.check_loaded()?;
        uuid::Uuid::parse_str(team).context("Select a team")?;
        anyhow::ensure!(team_name.len() <= 512, "Invalid AI team name");
        let now = unix_now();
        self.purge_expired_trash(now);
        while self.conversations.len() >= MAX_CONVERSATIONS {
            if !self.evict_one() {
                break;
            }
        }
        let id = uuid::Uuid::new_v4().to_string();
        self.conversations.push(Conversation {
            id: id.clone(),
            team: team.into(),
            team_name: team_name.into(),
            model: String::new(),
            server,
            updated_at_unix: now,
            ..Conversation::default()
        });
        Ok(id)
    }

    pub fn start_provider(
        &mut self,
        settings: &crate::ai::Settings,
        tools: bool,
        documents: Vec<crate::ai::Document>,
    ) -> Result<String> {
        self.check_loaded()?;
        crate::ai::validate_documents(&documents)?;
        let now = unix_now();
        self.purge_expired_trash(now);
        while self.conversations.len() >= MAX_CONVERSATIONS {
            if !self.evict_one() {
                break;
            }
        }
        let id = uuid::Uuid::new_v4().to_string();
        self.conversations.push(Conversation {
            id: id.clone(),
            team: uuid::Uuid::nil().to_string(),
            team_name: "AI Commands".into(),
            model: settings.model.clone(),
            server: settings.base_url.clone(),
            protocol: settings.protocol.clone(),
            tools,
            documents,
            updated_at_unix: now,
            ..Conversation::default()
        });
        Ok(id)
    }

    pub fn get(&self, id: &str) -> Result<&Conversation> {
        self.conversations
            .iter()
            .find(|chat| chat.id == id)
            .context("Conversation no longer available")
    }

    pub fn get_mut(&mut self, id: &str) -> Result<&mut Conversation> {
        self.conversations
            .iter_mut()
            .find(|chat| chat.id == id)
            .context("Conversation no longer available")
    }

    pub fn send(&mut self, id: &str, prompt: &str) -> Result<Vec<Message>> {
        anyhow::ensure!(
            !prompt.trim().is_empty() && prompt.len() <= 50_000,
            "AI prompt must contain 1–50000 bytes"
        );
        let chat = self.get_mut(id)?;
        anyhow::ensure!(!chat.is_trashed(), "Restore the conversation before sending");
        anyhow::ensure!(
            chat.messages.len() < MAX_MESSAGES,
            "Conversation reached {MAX_MESSAGES} messages; compact context or start a new conversation"
        );
        // A failed or stopped empty reply is not sent back as an assistant turn.
        chat.messages.retain(|m| !m.content.is_empty());
        chat.messages.push(Message {
            role: "user".into(),
            content: prompt.into(),
        });
        chat.unread = false;
        chat.updated_at_unix = unix_now();
        let request = chat.messages.clone();
        chat.messages.push(Message {
            role: "assistant".into(),
            content: String::new(),
        });
        Ok(request)
    }

    pub fn append(&mut self, id: &str, chunk: &str) -> Result<()> {
        let chat = self.get_mut(id)?;
        let message = chat
            .messages
            .last_mut()
            .context("No AI response in progress")?;
        anyhow::ensure!(
            message.role == "assistant" && message.content.len() + chunk.len() <= 50_000,
            "AI response exceeds 50000 bytes"
        );
        message.content.push_str(chunk);
        chat.updated_at_unix = unix_now();
        Ok(())
    }

    pub fn append_tool_calls(
        &mut self,
        id: &str,
        records: Vec<crate::mcp::ToolCallRecord>,
    ) -> Result<()> {
        if records.is_empty() {
            return Ok(());
        }
        let chat = self.get_mut(id)?;
        chat.tool_calls.extend(records);
        if chat.tool_calls.len() > 50 {
            let drain = chat.tool_calls.len() - 50;
            chat.tool_calls.drain(..drain);
        }
        chat.updated_at_unix = unix_now();
        Ok(())
    }

    pub fn retry(&mut self, id: &str) -> Result<String> {
        let chat = self.get_mut(id)?;
        let end = chat.messages.len();
        anyhow::ensure!(
            end >= 2 && chat.messages[end - 1].role == "assistant" && chat.messages[end - 2].role == "user",
            "No AI reply to retry"
        );
        let prompt = chat.messages[end - 2].content.clone();
        chat.messages.truncate(end - 2);
        chat.updated_at_unix = unix_now();
        Ok(prompt)
    }

    pub fn edit_and_truncate(
        &mut self,
        id: &str,
        user_message_index: usize,
        new_prompt: &str,
    ) -> Result<Vec<Message>> {
        anyhow::ensure!(
            !new_prompt.trim().is_empty() && new_prompt.len() <= 50_000,
            "AI prompt must contain 1–50000 bytes"
        );
        let chat = self.get_mut(id)?;
        anyhow::ensure!(!chat.is_trashed(), "Restore the conversation before editing");
        let target = chat
            .messages
            .get(user_message_index)
            .context("Selected message no longer exists")?;
        anyhow::ensure!(target.role == "user", "Only user prompts can be edited and resent");
        chat.messages.truncate(user_message_index);
        chat.messages.push(Message {
            role: "user".into(),
            content: new_prompt.into(),
        });
        chat.unread = false;
        chat.updated_at_unix = unix_now();
        let request = chat.messages.clone();
        chat.messages.push(Message {
            role: "assistant".into(),
            content: String::new(),
        });
        Ok(request)
    }

    pub fn compact_conversation(&mut self, id: &str, keep_recent_messages: usize) -> Result<usize> {
        let keep = keep_recent_messages.max(4);
        let chat = self.get_mut(id)?;
        anyhow::ensure!(
            chat.messages.len() > keep,
            "Conversation needs more than {keep} messages before compacting"
        );
        let mut split_at = chat.messages.len() - keep;
        if chat.messages.get(split_at).is_some_and(|m| m.role != "user") && split_at > 1 {
            split_at -= 1;
        }
        anyhow::ensure!(split_at >= 2, "Conversation is too short to compact");
        let removed: Vec<Message> = chat.messages.drain(..split_at).collect();
        let removed_count = removed.len();
        let turns = removed
            .iter()
            .filter(|m| m.role == "user")
            .count()
            .max(1) as u32;

        let mut summary_lines: Vec<String> = if chat.compacted_summary.trim().is_empty() {
            Vec::new()
        } else {
            chat.compacted_summary
                .lines()
                .map(str::to_owned)
                .collect()
        };
        for message in &removed {
            if message.content.trim().is_empty() {
                continue;
            }
            let speaker = if message.role == "user" {
                "U"
            } else {
                "A"
            };
            summary_lines.push(format!("- {speaker}: {}", truncate_chars(&message.content, 120)));
        }
        let mut joined = summary_lines.join("\n");
        while joined.len() > MAX_COMPACTED_SUMMARY_BYTES && summary_lines.len() > 1 {
            summary_lines.remove(0);
            joined = summary_lines.join("\n");
        }
        if joined.len() > MAX_COMPACTED_SUMMARY_BYTES {
            joined = truncate_chars(&joined, 1500);
        }
        chat.compacted_summary = joined;
        chat.compacted_turns = chat.compacted_turns.saturating_add(turns);
        chat.updated_at_unix = unix_now();
        Ok(removed_count)
    }

    pub fn soft_delete(&mut self, id: &str, now_unix: i64) -> Result<()> {
        let chat = self.get_mut(id)?;
        chat.deleted_at_unix = Some(now_unix);
        chat.pinned = false;
        chat.unread = false;
        chat.updated_at_unix = now_unix;
        Ok(())
    }

    pub fn restore(&mut self, id: &str) -> Result<()> {
        let chat = self.get_mut(id)?;
        chat.deleted_at_unix = None;
        chat.archived = false;
        chat.updated_at_unix = unix_now();
        Ok(())
    }

    pub fn purge_conversation(&mut self, id: &str) -> Result<()> {
        let before = self.conversations.len();
        self.conversations.retain(|chat| chat.id != id);
        anyhow::ensure!(self.conversations.len() < before, "Conversation no longer available");
        Ok(())
    }

    pub fn toggle_pin(&mut self, id: &str) -> Result<bool> {
        let chat = self.get_mut(id)?;
        anyhow::ensure!(!chat.is_trashed(), "Restore the conversation before pinning");
        chat.pinned = !chat.pinned;
        if chat.pinned {
            chat.archived = false;
        }
        chat.updated_at_unix = unix_now();
        Ok(chat.pinned)
    }

    pub fn set_archived(&mut self, id: &str, archived: bool) -> Result<()> {
        let chat = self.get_mut(id)?;
        anyhow::ensure!(!chat.is_trashed(), "Restore the conversation before archiving");
        chat.archived = archived;
        if archived {
            chat.pinned = false;
        }
        chat.updated_at_unix = unix_now();
        Ok(())
    }

    pub fn rename(&mut self, id: &str, title: &str) -> Result<()> {
        let trimmed = title.trim();
        anyhow::ensure!(
            trimmed.len() <= 160 && !trimmed.chars().any(char::is_control),
            "Conversation title must be at most 160 non-control characters"
        );
        let chat = self.get_mut(id)?;
        chat.title = trimmed.to_owned();
        chat.updated_at_unix = unix_now();
        Ok(())
    }

    pub fn mark_unread(&mut self, id: &str) -> Result<()> {
        let chat = self.get_mut(id)?;
        anyhow::ensure!(
            !chat.is_trashed(),
            "Restore the conversation before marking unread"
        );
        chat.unread = true;
        Ok(())
    }

    pub fn mark_read(&mut self, id: &str) -> Result<()> {
        let chat = self.get_mut(id)?;
        chat.unread = false;
        Ok(())
    }

    pub fn set_unread(&mut self, id: &str, unread: bool) -> Result<()> {
        if unread {
            self.mark_unread(id)
        } else {
            self.mark_read(id)
        }
    }

    pub fn unread_count(&self) -> usize {
        self.conversations
            .iter()
            .filter(|chat| !chat.is_trashed() && !chat.archived && chat.unread)
            .count()
    }

    pub fn summaries(&self, filter: ConversationFilter, query: &str) -> Vec<ConversationSummary> {
        self.filtered(filter, query)
            .into_iter()
            .map(Conversation::summary)
            .collect()
    }

    pub fn filtered(&self, filter: ConversationFilter, query: &str) -> Vec<&Conversation> {
        let needle = query.trim().to_lowercase();
        let mut items: Vec<(usize, &Conversation)> = self
            .conversations
            .iter()
            .enumerate()
            .filter(|(_, chat)| match filter {
                ConversationFilter::Active => !chat.is_trashed() && !chat.archived,
                ConversationFilter::Pinned => !chat.is_trashed() && !chat.archived && chat.pinned,
                ConversationFilter::Archived => !chat.is_trashed() && chat.archived,
                ConversationFilter::Trash => chat.is_trashed(),
            })
            .filter(|(_, chat)| {
                if needle.is_empty() {
                    return true;
                }
                chat.title.to_lowercase().contains(&needle)
                    || chat.team_name.to_lowercase().contains(&needle)
                    || chat.model.to_lowercase().contains(&needle)
                    || chat.compacted_summary.to_lowercase().contains(&needle)
                    || chat
                        .messages
                        .iter()
                        .any(|m| m.content.to_lowercase().contains(&needle))
            })
            .collect();
        items.sort_by(|(idx_a, a), (idx_b, b)| {
            b.pinned
                .cmp(&a.pinned)
                .then_with(|| b.updated_at_unix.cmp(&a.updated_at_unix))
                .then_with(|| idx_b.cmp(idx_a))
        });
        items.into_iter().map(|(_, chat)| chat).collect()
    }

    pub fn search_sources(&self, exclude_id: Option<&str>) -> Vec<ConversationSearchSource> {
        if self.private {
            return Vec::new();
        }
        self.conversations
            .iter()
            .filter(|chat| !chat.is_trashed() && exclude_id != Some(chat.id.as_str()))
            .map(|chat| ConversationSearchSource {
                id: chat.id.clone(),
                title: chat.display_title(),
                messages: chat.messages.clone(),
            })
            .collect()
    }

    pub fn search_sources_for_query(
        sources: &[ConversationSearchSource],
        query: &str,
        limit: usize,
    ) -> Vec<ConversationSearchHit> {
        let trimmed = query.trim();
        if trimmed.is_empty() || sources.is_empty() {
            return Vec::new();
        }
        let lower_query = trimmed.to_lowercase();
        let tokens: Vec<&str> = lower_query
            .split(|c: char| !c.is_alphanumeric())
            .filter(|token| token.len() >= 2)
            .collect();
        let max_hits = limit.clamp(1, 8);
        let mut scored: Vec<(usize, ConversationSearchHit)> = Vec::new();

        for source in sources {
            let lower_title = source.title.to_lowercase();
            let title_bonus = usize::from(lower_title.contains(&lower_query)) * 2;
            for (index, message) in source.messages.iter().enumerate() {
                if message.content.trim().is_empty() {
                    continue;
                }
                let lower = message.content.to_lowercase();
                let mut score = title_bonus;
                if lower.contains(&lower_query) {
                    score += 4;
                }
                for token in &tokens {
                    if lower.contains(token) || lower_title.contains(token) {
                        score += 1;
                    }
                }
                if score == 0 {
                    continue;
                }
                scored.push((
                    score,
                    ConversationSearchHit {
                        conversation_id: source.id.clone(),
                        title: source.title.clone(),
                        role: message.role.clone(),
                        snippet: snippet_around(&message.content, &lower_query, &tokens),
                        message_index: index,
                    },
                ));
            }
        }
        scored.sort_by_key(|a| std::cmp::Reverse(a.0));
        scored.into_iter().take(max_hits).map(|(_, hit)| hit).collect()
    }

    pub fn read_source_by_id(
        sources: &[ConversationSearchSource],
        conversation_id: &str,
        max_messages: usize,
    ) -> Option<serde_json::Value> {
        const MAX_READ_CONVERSATION_BYTES: usize = 16_384;
        let id = conversation_id.trim();
        if id.is_empty() {
            return None;
        }
        let source = sources.iter().find(|item| item.id == id)?;
        let limit = max_messages.clamp(1, 40);
        let mut collected = Vec::new();
        let mut total_bytes = 0usize;
        let mut truncated = false;
        for (index, message) in source.messages.iter().enumerate() {
            if collected.len() >= limit {
                truncated = true;
                break;
            }
            let entry_bytes = message.role.len() + message.content.len();
            if total_bytes + entry_bytes > MAX_READ_CONVERSATION_BYTES {
                let remaining = MAX_READ_CONVERSATION_BYTES
                    .saturating_sub(total_bytes)
                    .saturating_sub(message.role.len());
                if remaining >= 64 {
                    let cut = message
                        .content
                        .char_indices()
                        .take_while(|(byte, ch)| byte + ch.len_utf8() <= remaining)
                        .last()
                        .map(|(byte, ch)| byte + ch.len_utf8())
                        .unwrap_or(0);
                    if cut > 0 {
                        collected.push(serde_json::json!({
                            "index": index,
                            "role": message.role,
                            "content": format!("{}…", &message.content[..cut]),
                        }));
                    }
                }
                truncated = true;
                break;
            }
            total_bytes += entry_bytes;
            collected.push(serde_json::json!({
                "index": index,
                "role": message.role,
                "content": message.content,
            }));
        }
        Some(serde_json::json!({
            "id": source.id,
            "title": source.title,
            "total_messages": source.messages.len(),
            "truncated": truncated,
            "messages": collected,
        }))
    }

    fn check_loaded(&self) -> Result<()> {
        anyhow::ensure!(
            self.load_error.is_none(),
            "AI history could not be read; original file preserved"
        );
        Ok(())
    }
}

fn snippet_around(content: &str, lower_query: &str, tokens: &[&str]) -> String {
    let lower = content.to_lowercase();
    let match_pos = lower
        .find(lower_query)
        .or_else(|| tokens.iter().find_map(|token| lower.find(token)))
        .unwrap_or(0);
    let chars: Vec<(usize, char)> = content.char_indices().collect();
    let char_idx = chars
        .iter()
        .position(|(byte, _)| *byte >= match_pos)
        .unwrap_or(0);
    let start_char = char_idx.saturating_sub(60);
    let end_char = (start_char + 240).min(chars.len());
    let start_byte = chars.get(start_char).map(|(b, _)| *b).unwrap_or(0);
    let end_byte = chars.get(end_char).map(|(b, _)| *b).unwrap_or(content.len());
    let slice = content[start_byte..end_byte]
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let prefix = if start_char > 0 { "…" } else { "" };
    let suffix = if end_char < chars.len() { "…" } else { "" };
    format!("{prefix}{slice}{suffix}")
}

pub fn path() -> std::path::PathBuf {
    crate::default_db_path().with_file_name("ai-conversations.json")
}

pub fn validate_messages(messages: &[Message]) -> Result<()> {
    if messages.len() > MAX_MESSAGES
        || messages
            .iter()
            .any(|m| !matches!(m.role.as_str(), "user" | "assistant") || m.content.len() > 50_000)
    {
        bail!("Invalid AI conversation messages");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn conversation_keeps_context_and_bounds_private_history() {
        let mut history = History::default();
        let team = uuid::Uuid::new_v4().to_string();
        let id = uuid::Uuid::new_v4().to_string();
        history.conversations.push(Conversation {
            id: id.clone(),
            team,
            team_name: "Fixture".into(),
            model: String::new(),
            server: "https://example.com/".into(),
            messages: vec![],
            ..Conversation::default()
        });
        assert!(history.send(&id, " ").is_err());
        assert_eq!(history.send(&id, "first").unwrap().len(), 1);
        history.append(&id, "one").unwrap();
        history.append(&id, " two").unwrap();
        let request = history.send(&id, "follow up").unwrap();
        assert_eq!(request.len(), 3);
        assert_eq!(request[1].content, "one two");
        assert!(history.append(&id, &"x".repeat(50_001)).is_err());
        history.append(&id, "partial reply").unwrap();
        let prompt = history.retry(&id).unwrap();
        assert_eq!(prompt, "follow up");
        assert_eq!(history.get(&id).unwrap().messages.len(), 2);
        let request = history.send(&id, &prompt).unwrap();
        assert_eq!(request.len(), 3);
        assert_eq!(request[2].content, "follow up");
        assert!(!request
            .iter()
            .any(|message| message.content == "partial reply"));
        let path = std::env::temp_dir().join(format!("xcast-ai-{}", uuid::Uuid::new_v4()));
        let encoded = crate::ai_key::Key::generate().unwrap().export();
        history.key = Some(crate::ai_key::Key::parse(&encoded).unwrap());
        history.save(&path).unwrap();
        assert!(!fs::read_to_string(&path).unwrap().contains("follow up"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        assert_eq!(
            History::load_with(&path, Some(crate::ai_key::Key::parse(&encoded).unwrap()))
                .unwrap()
                .get(&id)
                .unwrap()
                .messages
                .len(),
            4
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn encrypted_migration_tamper_and_private_mode_preserve_data() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ai.json");
        fs::write(&path, br#"{"conversations":[]}"#).unwrap();
        let key = crate::ai_key::Key::generate().unwrap().export();
        let mut history =
            History::load_with(&path, Some(crate::ai_key::Key::parse(&key).unwrap())).unwrap();
        let encrypted = fs::read(&path).unwrap();
        assert!(!String::from_utf8_lossy(&encrypted).contains("conversations"));
        assert!(
            History::load_with(&path, Some(crate::ai_key::Key::generate().unwrap())).is_err()
        );
        assert_eq!(fs::read(&path).unwrap(), encrypted);
        history.toggle_private(&path).unwrap();
        assert!(History::load(&path).unwrap().private);
        history.save(&path).unwrap();
        assert_eq!(fs::read(&path).unwrap(), encrypted);
        history.clear(&path).unwrap();
        assert!(!path.exists());
        history.save(&path).unwrap();
        assert!(!path.exists());
        history.toggle_private(&path).unwrap();
        assert!(!history.is_private());
        let mut envelope: Value = serde_json::from_slice(&encrypted).unwrap();
        envelope["ciphertext"] = json!("AAAA");
        fs::write(&path, serde_json::to_vec(&envelope).unwrap()).unwrap();
        assert!(History::load_with(&path, Some(crate::ai_key::Key::parse(&key).unwrap())).is_err());
    }

    #[test]
    fn provider_history_keeps_attachments_but_never_credentials() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ai.json");
        let settings = crate::ai::Settings {
            protocol: "anthropic".into(),
            base_url: "http://127.0.0.1:1234/v1".into(),
            model: "fixture".into(),
            api_key: "never-persist-this-key".into(),
        };
        let mut history = History::default();
        let id = history
            .start_provider(
                &settings,
                true,
                vec![crate::ai::Document {
                    name: "reference.txt".into(),
                    text: "private attachment".into(),
                }],
            )
            .unwrap();
        assert!(crate::ai::check_conversation(&settings, history.get(&id).unwrap()).is_ok());
        let mut changed = settings.clone();
        changed.protocol = "openai".into();
        assert!(crate::ai::check_conversation(&changed, history.get(&id).unwrap()).is_err());
        history.send(&id, "question").unwrap();
        history.append(&id, "answer").unwrap();
        let serialized = serde_json::to_string(&history).unwrap();
        assert!(!serialized.contains(&settings.api_key));
        let key = crate::ai_key::Key::generate().unwrap().export();
        history.key = Some(crate::ai_key::Key::parse(&key).unwrap());
        history.save(&path).unwrap();
        assert!(!fs::read_to_string(&path)
            .unwrap()
            .contains("private attachment"));
        let loaded =
            History::load_with(&path, Some(crate::ai_key::Key::parse(&key).unwrap())).unwrap();
        let chat = loaded.get(&id).unwrap();
        assert_eq!(chat.protocol, "anthropic");
        assert!(chat.tools);
        assert_eq!(chat.documents[0].text, "private attachment");
        let legacy: Conversation = serde_json::from_value(
            json!({"id":id,"team":uuid::Uuid::nil(),"server":"http://127.0.0.1:5002","messages":[]}),
        )
        .unwrap();
        assert!(legacy.protocol.is_empty() && !legacy.tools && legacy.documents.is_empty());
    }

    #[test]
    fn private_marker_is_honored_with_an_injected_key() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history.json");
        let key = crate::ai_key::Key::generate().unwrap();
        let mut history = History::default();
        history.set_key(key.clone());
        history
            .start_provider(
                &crate::ai::Settings {
                    protocol: "openai".into(),
                    base_url: "http://127.0.0.1:9/v1".into(),
                    model: "fixture".into(),
                    api_key: String::new(),
                },
                false,
                vec![],
            )
            .unwrap();
        history.save(&path).unwrap();
        history.toggle_private(&path).unwrap();
        let mut loaded = History::load_with(&path, Some(key.clone())).unwrap();
        assert!(loaded.is_private());
        assert!(loaded.conversations.is_empty());
        loaded.set_key(key);
        loaded.toggle_private(&path).unwrap();
        assert!(!loaded.is_private());
        assert!(loaded.load_error().is_none());
        assert_eq!(loaded.conversations.len(), 1);
    }

    #[test]
    fn key_failure_blocks_history_without_replacing_the_loaded_file() {
        let file = tempfile::NamedTempFile::new().unwrap();
        fs::write(file.path(), b"encrypted history").unwrap();
        let mut history = History::default();
        history.set_key_error("key unavailable".into());
        assert_eq!(history.load_error(), Some("key unavailable"));
        assert!(history.save(file.path()).is_err());
        assert!(history
            .start_provider(&crate::ai::Settings::default(), false, vec![])
            .is_err());
        assert_eq!(fs::read(file.path()).unwrap(), b"encrypted history");
    }

    #[test]
    fn corrupt_history_is_preserved_instead_of_overwritten() {
        let file = tempfile::NamedTempFile::new().unwrap();
        fs::write(file.path(), b"broken history").unwrap();
        let mut history = History::load_preserving_errors(file.path());
        assert!(history.save(file.path()).is_err());
        assert!(history
            .start(
                &uuid::Uuid::new_v4().to_string(),
                "Fixture",
                "https://example.test".into()
            )
            .is_err());
        assert_eq!(fs::read(file.path()).unwrap(), b"broken history");
    }

    #[test]
    fn pin_archive_trash_restore_and_60_day_purge_lifecycle() {
        let mut history = History::default();
        let settings = crate::ai::Settings {
            protocol: "openai".into(),
            base_url: "http://127.0.0.1:9/v1".into(),
            model: "fixture".into(),
            api_key: String::new(),
        };
        let id1 = history.start_provider(&settings, false, vec![]).unwrap();
        let id2 = history.start_provider(&settings, false, vec![]).unwrap();
        history.send(&id1, "First active topic").unwrap();
        history.append(&id1, "Answer one").unwrap();
        history.send(&id2, "Pinned topic").unwrap();
        history.append(&id2, "Answer two").unwrap();
        assert!(history.toggle_pin(&id2).unwrap());
        let active = history.filtered(ConversationFilter::Active, "");
        assert_eq!(active[0].id, id2);
        assert_eq!(history.filtered(ConversationFilter::Pinned, "").len(), 1);

        history.set_archived(&id1, true).unwrap();
        assert_eq!(history.filtered(ConversationFilter::Archived, "").len(), 1);
        assert_eq!(history.filtered(ConversationFilter::Active, "").len(), 1);

        let now = 1_700_000_000i64;
        history.soft_delete(&id1, now).unwrap();
        let trash = history.filtered(ConversationFilter::Trash, "");
        assert_eq!(trash.len(), 1);
        assert_eq!(trash[0].days_until_purge(now), 60);
        assert_eq!(history.purge_expired_trash(now + 59 * 86_400), 0);

        history.restore(&id1).unwrap();
        assert!(history.filtered(ConversationFilter::Trash, "").is_empty());
        assert_eq!(history.filtered(ConversationFilter::Active, "").len(), 2);

        history.soft_delete(&id1, now).unwrap();
        assert_eq!(history.purge_expired_trash(now + TRASH_RETENTION_SECS), 1);
        assert!(history.get(&id1).is_err());
    }

    #[test]
    fn full_text_search_edit_rewind_and_compaction_work_cleanly() {
        let mut history = History::default();
        let settings = crate::ai::Settings {
            protocol: "openai".into(),
            base_url: "http://127.0.0.1:9/v1".into(),
            model: "fixture".into(),
            api_key: String::new(),
        };
        let id = history.start_provider(&settings, false, vec![]).unwrap();
        for turn in 1..=5 {
            history
                .send(
                    &id,
                    &format!(
                        "Turn {turn} question about quarterly architecture and latency goals {}",
                        "context details ".repeat(8)
                    ),
                )
                .unwrap();
            history
                .append(
                    &id,
                    &format!(
                        "Turn {turn} detailed analysis reply covering bottlenecks {}",
                        "analysis details ".repeat(8)
                    ),
                )
                .unwrap();
        }
        let filtered = history.filtered(ConversationFilter::Active, "quarterly");
        assert_eq!(filtered.len(), 1);
        let pool = history.search_sources(None);
        let hits = History::search_sources_for_query(&pool, "quarterly architecture", 5);
        assert!(!hits.is_empty());
        assert_eq!(hits[0].conversation_id, id);

        let tokens_before = history.get(&id).unwrap().estimate_tokens();
        let removed = history.compact_conversation(&id, 4).unwrap();
        assert!(removed >= 6);
        let chat = history.get(&id).unwrap();
        assert!(chat.messages.len() <= 5);
        assert!(chat.compacted_turns >= 3);
        assert!(chat.compacted_summary.contains("Turn 1 question"));
        assert!(chat.estimate_tokens() < tokens_before);

        assert!(history.edit_and_truncate(&id, 1, "bad").is_err());
        let rewound = history.edit_and_truncate(&id, 0, "Edited early turn").unwrap();
        assert_eq!(rewound.len(), 1);
        assert_eq!(rewound[0].content, "Edited early turn");
        assert!(history.get(&id).unwrap().to_markdown().contains("Edited early turn"));

        // Private mode suppresses cross-chat search pool.
        let dir = tempfile::tempdir().unwrap();
        history.toggle_private(&dir.path().join("hist.json")).unwrap();
        assert!(history.search_sources(None).is_empty());
    }

    #[test]
    fn eviction_prefers_trashed_and_archived_over_pinned() {
        let mut history = History::default();
        let settings = crate::ai::Settings {
            protocol: "openai".into(),
            base_url: "http://127.0.0.1:9/v1".into(),
            model: "fixture".into(),
            api_key: String::new(),
        };
        let pinned_id = history.start_provider(&settings, false, vec![]).unwrap();
        history.toggle_pin(&pinned_id).unwrap();
        let trashed_id = history.start_provider(&settings, false, vec![]).unwrap();
        history.soft_delete(&trashed_id, 1_700_000_000).unwrap();
        for _ in 0..(MAX_CONVERSATIONS + 5) {
            history.start_provider(&settings, false, vec![]).unwrap();
        }
        assert!(history.get(&pinned_id).is_ok());
        assert!(history.get(&trashed_id).is_err());
        assert_eq!(history.conversations.len(), MAX_CONVERSATIONS);
    }

    #[test]
    fn unread_state_persists_across_restarts_and_respects_lifecycle() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("unread-history.json");
        let key = crate::ai_key::Key::generate().unwrap();
        let settings = crate::ai::Settings {
            protocol: "openai".into(),
            base_url: "http://127.0.0.1:9/v1".into(),
            model: "gpt-4.1".into(),
            api_key: String::new(),
        };

        let mut history = History::default();
        history.set_key(key.clone());
        let id1 = history.start_provider(&settings, false, vec![]).unwrap();
        let id2 = history.start_provider(&settings, false, vec![]).unwrap();
        history.send(&id1, "Background research prompt").unwrap();
        history.append(&id1, "Completed background reply").unwrap();
        let updated_before = history.get(&id1).unwrap().updated_at_unix;

        assert!(!history.get(&id1).unwrap().unread);
        assert_eq!(history.unread_count(), 0);

        history.mark_unread(&id1).unwrap();
        assert!(history.get(&id1).unwrap().unread);
        assert_eq!(history.get(&id1).unwrap().updated_at_unix, updated_before);
        assert_eq!(history.unread_count(), 1);

        let summaries = history.summaries(ConversationFilter::Active, "");
        let summary_1 = summaries.iter().find(|s| s.id == id1).unwrap();
        assert!(summary_1.unread);
        assert_eq!(summary_1.model, "gpt-4.1");
        assert_eq!(summary_1.message_count, 2);

        // Persist encrypted history and reload to simulate app restart.
        history.save(&path).unwrap();
        let mut reloaded = History::load_with(&path, Some(key)).unwrap();
        assert!(reloaded.get(&id1).unwrap().unread);
        assert!(!reloaded.get(&id2).unwrap().unread);
        assert_eq!(reloaded.unread_count(), 1);

        // Archiving removes from active unread count; marking read clears marker without changing timestamp.
        reloaded.set_archived(&id1, true).unwrap();
        assert_eq!(reloaded.unread_count(), 0);
        reloaded.set_archived(&id1, false).unwrap();
        assert_eq!(reloaded.unread_count(), 1);

        reloaded.mark_read(&id1).unwrap();
        assert!(!reloaded.get(&id1).unwrap().unread);
        assert_eq!(reloaded.unread_count(), 0);

        // Active follow-up send clears unread; soft-delete clears unread and blocks mark_unread.
        reloaded.set_unread(&id1, true).unwrap();
        assert!(reloaded.get(&id1).unwrap().unread);
        reloaded.send(&id1, "Follow-up").unwrap();
        assert!(!reloaded.get(&id1).unwrap().unread);

        reloaded.mark_unread(&id2).unwrap();
        reloaded.soft_delete(&id2, 1_700_000_000).unwrap();
        assert!(!reloaded.get(&id2).unwrap().unread);
        assert!(reloaded.mark_unread(&id2).is_err());

        // Legacy serialized conversation without `unread` field defaults to `false`.
        let legacy: Conversation = serde_json::from_value(json!({
            "id": uuid::Uuid::new_v4().to_string(),
            "team": uuid::Uuid::nil().to_string(),
            "server": "http://127.0.0.1:9",
            "messages": []
        }))
        .unwrap();
        assert!(!legacy.unread);
        assert!(!legacy.summary().unread);
    }
}
