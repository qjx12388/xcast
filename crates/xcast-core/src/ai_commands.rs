//! Local library of built-in and user-created reusable AI commands (`ai-commands.json`).
use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};

use crate::ai::ReasoningEffort;

const MAX_COMMANDS_FILE: usize = 512 * 1024;
pub const MAX_USER_AI_COMMANDS: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiCommand {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub subtitle: String,
    pub prompt: String,
    #[serde(default)]
    pub model_override: Option<String>,
    #[serde(default)]
    pub reasoning_effort: ReasoningEffort,
    #[serde(default)]
    pub allow_tools: bool,
    #[serde(default)]
    pub builtin: bool,
    #[serde(default)]
    pub updated_at_unix: i64,
}

impl AiCommand {
    pub fn root_entry(&self) -> crate::Entry {
        crate::Entry {
            id: format!("xcast:ai-cmd:{}", self.id),
            kind: crate::EntryKind::Command,
            title: self.title.clone(),
            subtitle: if self.subtitle.trim().is_empty() {
                "AI Command".into()
            } else {
                format!("AI Command · {}", self.subtitle)
            },
            target: self.id.clone(),
        }
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct StoredCommands {
    #[serde(default)]
    commands: Vec<AiCommand>,
}

pub fn commands_path() -> PathBuf {
    crate::default_db_path().with_file_name("ai-commands.json")
}

pub fn builtin_commands() -> Vec<AiCommand> {
    vec![
        AiCommand {
            id: "builtin:fix-spelling".into(),
            title: "Fix Spelling & Grammar".into(),
            subtitle: "Correct grammar, spelling and punctuation while keeping tone".into(),
            prompt: "Fix spelling, grammar and punctuation mistakes in the following text without changing its meaning or voice. Do not introduce em-dashes (—) that were not in the original text:\n\n{selection}".into(),
            model_override: None,
            reasoning_effort: ReasoningEffort::Off,
            allow_tools: false,
            builtin: true,
            updated_at_unix: 0,
        },
        AiCommand {
            id: "builtin:explain-code".into(),
            title: "Explain Code".into(),
            subtitle: "Break down what selected code does and flag potential edge cases".into(),
            prompt: "Explain what this code does concisely, highlighting control flow, inputs/outputs and any subtle edge cases:\n\n{selection}".into(),
            model_override: None,
            reasoning_effort: ReasoningEffort::Medium,
            allow_tools: false,
            builtin: true,
            updated_at_unix: 0,
        },
        AiCommand {
            id: "builtin:summarize".into(),
            title: "Summarize Key Points".into(),
            subtitle: "Extract crisp bullet-point takeaways from selected text".into(),
            prompt: "Summarize the key points from the following text in clear, scannable bullet points:\n\n{selection}".into(),
            model_override: None,
            reasoning_effort: ReasoningEffort::Off,
            allow_tools: false,
            builtin: true,
            updated_at_unix: 0,
        },
        AiCommand {
            id: "builtin:translate-en".into(),
            title: "Translate to English".into(),
            subtitle: "Translate selected text naturally into English".into(),
            prompt: "Translate the following text into natural, idiomatic English, preserving technical terms and formatting:\n\n{selection}".into(),
            model_override: None,
            reasoning_effort: ReasoningEffort::Off,
            allow_tools: false,
            builtin: true,
            updated_at_unix: 0,
        },
        AiCommand {
            id: "builtin:make-shorter".into(),
            title: "Make Shorter".into(),
            subtitle: "Condense selected text without dropping essential information".into(),
            prompt: "Rewrite the following text so it is shorter, clearer and more direct while preserving all essential details:\n\n{selection}".into(),
            model_override: None,
            reasoning_effort: ReasoningEffort::Off,
            allow_tools: false,
            builtin: true,
            updated_at_unix: 0,
        },
        AiCommand {
            id: "builtin:ask-selection".into(),
            title: "Ask About Selection".into(),
            subtitle: "Ask a custom question grounded in selected text".into(),
            prompt: "{argument name=\"Question\"}\n\nReference text:\n{selection}".into(),
            model_override: None,
            reasoning_effort: ReasoningEffort::Off,
            allow_tools: false,
            builtin: true,
            updated_at_unix: 0,
        },
    ]
}

pub fn validate_command(command: &AiCommand) -> Result<()> {
    ensure!(
        !command.id.trim().is_empty()
            && command.id.len() <= 64
            && command
                .id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ':')),
        "AI command ID must contain 1–64 alphanumeric, '-', '_' or ':' characters"
    );
    ensure!(
        !command.title.trim().is_empty()
            && command.title.len() <= 80
            && !command.title.chars().any(char::is_control),
        "AI command title must be 1–80 non-control characters"
    );
    ensure!(
        command.subtitle.len() <= 160 && !command.subtitle.chars().any(char::is_control),
        "AI command subtitle must be at most 160 non-control characters"
    );
    ensure!(
        !command.prompt.trim().is_empty()
            && command.prompt.len() <= 16_000
            && !command.prompt.contains('\0'),
        "AI command prompt must contain 1–16000 valid UTF-8 bytes"
    );
    if let Some(model) = &command.model_override {
        ensure!(
            !model.trim().is_empty() && model.len() <= 256 && !model.chars().any(char::is_control),
            "Invalid AI command model override"
        );
    }
    Ok(())
}

pub fn load_commands_at(path: &Path) -> Result<Vec<AiCommand>> {
    if !path.exists() {
        return Ok(Vec::new());
    }
    let metadata = fs::symlink_metadata(path)?;
    ensure!(metadata.is_file(), "AI commands must be a regular file");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        ensure!(
            metadata.permissions().mode() & 0o077 == 0,
            "AI commands must be a private regular file (chmod 600)"
        );
    }
    #[cfg(windows)]
    crate::ai::secure_config(path)?;
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take((MAX_COMMANDS_FILE + 1) as u64)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= MAX_COMMANDS_FILE, "AI commands file exceeds 512 KiB");
    let stored: StoredCommands =
        serde_json::from_slice(&bytes).context("Invalid AI commands format")?;
    ensure!(
        stored.commands.len() <= MAX_USER_AI_COMMANDS,
        "Too many custom AI commands (max {MAX_USER_AI_COMMANDS})"
    );
    let mut ids = std::collections::HashSet::new();
    for command in &stored.commands {
        validate_command(command)?;
        ensure!(ids.insert(command.id.as_str()), "Duplicate AI command ID");
    }
    Ok(stored.commands)
}

pub fn save_commands_at(path: &Path, commands: &[AiCommand]) -> Result<()> {
    ensure!(
        commands.len() <= MAX_USER_AI_COMMANDS,
        "Too many custom AI commands (max {MAX_USER_AI_COMMANDS})"
    );
    let mut ids = std::collections::HashSet::new();
    for command in commands {
        validate_command(command)?;
        ensure!(ids.insert(command.id.as_str()), "Duplicate AI command ID");
    }
    let bytes = serde_json::to_vec_pretty(&StoredCommands {
        commands: commands.to_vec(),
    })?;
    ensure!(bytes.len() <= MAX_COMMANDS_FILE, "AI commands file exceeds 512 KiB");
    fs::create_dir_all(path.parent().context("AI commands directory missing")?)?;
    let temporary = path.with_extension(format!("{}.tmp", uuid::Uuid::new_v4()));
    let result = (|| -> Result<()> {
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&temporary)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        fs::rename(&temporary, path)?;
        #[cfg(windows)]
        crate::ai::secure_config(path)?;
        Ok(())
    })();
    let _ = fs::remove_file(&temporary);
    result
}

pub fn all_commands(user: &[AiCommand]) -> Vec<AiCommand> {
    let mut custom: Vec<AiCommand> = user
        .iter()
        .cloned()
        .map(|mut cmd| {
            cmd.builtin = false;
            cmd
        })
        .collect();
    custom.sort_by_key(|a| std::cmp::Reverse(a.updated_at_unix));
    let mut out = custom;
    for builtin in builtin_commands() {
        if !out.iter().any(|existing| existing.id == builtin.id) {
            out.push(builtin);
        }
    }
    out
}

pub fn load_all_commands() -> Result<Vec<AiCommand>> {
    Ok(all_commands(&load_commands_at(&commands_path())?))
}

pub fn upsert_command_at(path: &Path, mut command: AiCommand) -> Result<Vec<AiCommand>> {
    command.builtin = false;
    command.updated_at_unix = crate::ai_history::unix_now();
    validate_command(&command)?;
    let mut commands = load_commands_at(path)?;
    if let Some(existing) = commands.iter_mut().find(|c| c.id == command.id) {
        *existing = command;
    } else {
        commands.push(command);
    }
    save_commands_at(path, &commands)?;
    Ok(all_commands(&commands))
}

pub fn delete_command_at(path: &Path, id: &str) -> Result<Vec<AiCommand>> {
    if id.starts_with("builtin:") {
        bail!("Built-in AI commands cannot be deleted");
    }
    let mut commands = load_commands_at(path)?;
    let before = commands.len();
    commands.retain(|c| c.id != id);
    ensure!(commands.len() < before, "Custom AI command not found");
    save_commands_at(path, &commands)?;
    Ok(all_commands(&commands))
}

pub fn upsert_command(command: AiCommand) -> Result<Vec<AiCommand>> {
    upsert_command_at(&commands_path(), command)
}

pub fn delete_command(id: &str) -> Result<Vec<AiCommand>> {
    delete_command_at(&commands_path(), id)
}

pub fn search_commands(commands: &[AiCommand], query: &str) -> Vec<AiCommand> {
    let needle = query.trim().to_lowercase();
    if needle.is_empty() {
        return commands.to_vec();
    }
    commands
        .iter()
        .filter(|cmd| {
            cmd.title.to_lowercase().contains(&needle)
                || cmd.subtitle.to_lowercase().contains(&needle)
                || cmd.prompt.to_lowercase().contains(&needle)
                || cmd.id.to_lowercase().contains(&needle)
        })
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_presets_and_user_command_crud_work_atomically() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ai-commands.json");
        let defaults = all_commands(&load_commands_at(&path).unwrap());
        assert!(defaults.len() >= 6);
        assert!(defaults.iter().all(|c| c.builtin));

        let custom = AiCommand {
            id: "commit-message".into(),
            title: "Draft Commit Message".into(),
            subtitle: "Write conventional commit summary from diff".into(),
            prompt: "Write a concise conventional commit message for:\n\n{selection}".into(),
            model_override: None,
            reasoning_effort: ReasoningEffort::Low,
            allow_tools: false,
            builtin: false,
            updated_at_unix: 0,
        };
        let combined = upsert_command_at(&path, custom.clone()).unwrap();
        assert_eq!(combined[0].id, "commit-message");
        assert!(!combined[0].builtin);

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        }

        let matches = search_commands(&combined, "conventional");
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].id, "commit-message");

        assert!(delete_command_at(&path, "builtin:summarize").is_err());
        let root_entry = custom.root_entry();
        assert_eq!(root_entry.id, "xcast:ai-cmd:commit-message");
        assert_eq!(root_entry.kind, crate::EntryKind::Command);
        assert_eq!(root_entry.title, "Draft Commit Message");
        assert!(root_entry.subtitle.starts_with("AI Command · "));
        let blank_sub = AiCommand {
            subtitle: "   ".into(),
            ..custom.clone()
        };
        assert_eq!(blank_sub.root_entry().subtitle, "AI Command");

        let remaining = delete_command_at(&path, "commit-message").unwrap();
        assert!(!remaining.iter().any(|c| c.id == "commit-message"));
    }

    #[test]
    fn command_validation_rejects_invalid_inputs() {
        let bad = AiCommand {
            id: "bad id!".into(),
            title: "Test".into(),
            subtitle: String::new(),
            prompt: "hello".into(),
            model_override: None,
            reasoning_effort: ReasoningEffort::Off,
            allow_tools: false,
            builtin: false,
            updated_at_unix: 0,
        };
        assert!(validate_command(&bad).is_err());
        let empty_prompt = AiCommand {
            id: "good-id".into(),
            prompt: "   ".into(),
            ..bad
        };
        assert!(validate_command(&empty_prompt).is_err());
    }
}
