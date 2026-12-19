//! Account-free AI workspace stores: Agents, Projects, Memory/Personalization, Local Skills,
//! and sleep-coalescing AI Automations.
use anyhow::{ensure, Result};
use chrono::{DateTime, Local, LocalResult, NaiveTime, TimeZone, Utc};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs,
    io::Read,
    path::{Path, PathBuf},
};

use crate::{
    ai::{self, Document, ReasoningEffort},
    ai_history::unix_now,
    mcp::{self, BoundMcpTool, McpApprovalStore, McpServerConfig},
};

const MAX_STORE_BYTES: usize = 2 * 1024 * 1024;
const MAX_AGENTS: usize = 64;
const MAX_PROJECTS: usize = 64;
const MAX_MEMORY_ITEMS: usize = 200;
const MAX_SKILLS: usize = 100;
const MAX_SKILL_BYTES: usize = 32 * 1024;
const MAX_AUTOMATIONS: usize = 64;
const MAX_AUTOMATION_RUNS: usize = 100;

fn validate_id(id: &str, label: &str) -> Result<()> {
    ensure!(
        !id.trim().is_empty()
            && id.len() <= 64
            && id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ':')),
        "{label} ID must contain 1–64 alphanumeric, '-', '_' or ':' characters"
    );
    Ok(())
}

fn validate_short_text(value: &str, max_len: usize, allow_empty: bool, label: &str) -> Result<()> {
    if !allow_empty {
        ensure!(!value.trim().is_empty(), "{label} is required");
    }
    ensure!(
        value.len() <= max_len && !value.chars().any(char::is_control),
        "{label} must be at most {max_len} non-control characters"
    );
    Ok(())
}

fn validate_body_text(value: &str, max_len: usize, allow_empty: bool, label: &str) -> Result<()> {
    if !allow_empty {
        ensure!(!value.trim().is_empty(), "{label} is required");
    }
    ensure!(
        value.len() <= max_len && !value.contains('\0'),
        "{label} exceeds {max_len} bytes or contains NUL"
    );
    Ok(())
}

// ---------------------------------------------------------------------------
// 1. AI Agents
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiAgent {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub instructions: String,
    #[serde(default)]
    pub model_override: Option<String>,
    #[serde(default)]
    pub reasoning_effort: ReasoningEffort,
    #[serde(default)]
    pub allow_builtin_tools: bool,
    #[serde(default)]
    pub allow_web_fetch: bool,
    #[serde(default)]
    pub allowed_mcp_servers: Vec<String>,
    #[serde(default = "default_true")]
    pub memory_enabled: bool,
    #[serde(default)]
    pub builtin: bool,
    #[serde(default)]
    pub updated_at_unix: i64,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct StoredAgents {
    #[serde(default)]
    agents: Vec<AiAgent>,
}

pub fn agents_path() -> PathBuf {
    crate::default_db_path().with_file_name("ai-agents.json")
}

pub fn builtin_agents() -> Vec<AiAgent> {
    vec![
        AiAgent {
            id: "builtin:research-analyst".into(),
            name: "Research Analyst".into(),
            description: "Synthesize notes, attached docs and optional verified sources concisely".into(),
            instructions: "Structure answers with clear key findings, evidence citations [D#] when files are attached, and explicit gaps when information is missing.".into(),
            model_override: None,
            reasoning_effort: ReasoningEffort::Medium,
            allow_builtin_tools: true,
            allow_web_fetch: false,
            allowed_mcp_servers: Vec::new(),
            memory_enabled: true,
            builtin: true,
            updated_at_unix: 0,
        },
        AiAgent {
            id: "builtin:code-reviewer".into(),
            name: "Code Reviewer".into(),
            description: "Review diffs and code snippets for bugs, security risks and edge cases".into(),
            instructions: "Prioritize correctness, security boundaries, edge cases, and minimal targeted fixes over cosmetic style nitpicks.".into(),
            model_override: None,
            reasoning_effort: ReasoningEffort::High,
            allow_builtin_tools: true,
            allow_web_fetch: false,
            allowed_mcp_servers: Vec::new(),
            memory_enabled: false,
            builtin: true,
            updated_at_unix: 0,
        },
        AiAgent {
            id: "builtin:writing-editor".into(),
            name: "Writing Editor".into(),
            description: "Refine prose for clarity, brevity and accurate tone".into(),
            instructions: "Improve clarity, flow and grammar while preserving original meaning, formatting and voice.".into(),
            model_override: None,
            reasoning_effort: ReasoningEffort::Off,
            allow_builtin_tools: false,
            allow_web_fetch: false,
            allowed_mcp_servers: Vec::new(),
            memory_enabled: true,
            builtin: true,
            updated_at_unix: 0,
        },
    ]
}

pub fn validate_agent(agent: &AiAgent) -> Result<()> {
    validate_id(&agent.id, "AI agent")?;
    validate_short_text(&agent.name, 80, false, "Agent name")?;
    validate_short_text(&agent.description, 200, true, "Agent description")?;
    validate_body_text(&agent.instructions, 16_000, false, "Agent instructions")?;
    if let Some(m) = &agent.model_override {
        validate_short_text(m, 256, false, "Agent model")?;
    }
    ensure!(agent.allowed_mcp_servers.len() <= 32, "Too many allowed MCP servers");
    for s in &agent.allowed_mcp_servers {
        validate_short_text(s, 128, false, "MCP server name")?;
    }
    Ok(())
}

pub fn load_agents_at(path: &Path) -> Result<Vec<AiAgent>> {
    let Some(stored) = ai::read_private_json_at::<StoredAgents>(path, MAX_STORE_BYTES, "AI agents")?
    else {
        return Ok(Vec::new());
    };
    ensure!(stored.agents.len() <= MAX_AGENTS, "Too many custom AI agents");
    let mut ids = HashSet::new();
    for agent in &stored.agents {
        validate_agent(agent)?;
        ensure!(ids.insert(agent.id.as_str()), "Duplicate AI agent ID");
    }
    Ok(stored.agents)
}

pub fn all_agents(user: &[AiAgent]) -> Vec<AiAgent> {
    let mut out: Vec<AiAgent> = user
        .iter()
        .cloned()
        .map(|mut a| {
            a.builtin = false;
            a
        })
        .collect();
    out.sort_by_key(|a| std::cmp::Reverse(a.updated_at_unix));
    for builtin in builtin_agents() {
        if !out.iter().any(|a| a.id == builtin.id) {
            out.push(builtin);
        }
    }
    out
}

pub fn load_all_agents() -> Result<Vec<AiAgent>> {
    Ok(all_agents(&load_agents_at(&agents_path())?))
}

pub fn upsert_agent_at(path: &Path, mut agent: AiAgent) -> Result<Vec<AiAgent>> {
    agent.builtin = false;
    agent.updated_at_unix = unix_now();
    validate_agent(&agent)?;
    let mut user = load_agents_at(path)?;
    if let Some(existing) = user.iter_mut().find(|a| a.id == agent.id) {
        *existing = agent;
    } else {
        ensure!(user.len() < MAX_AGENTS, "Maximum {MAX_AGENTS} custom agents reached");
        user.push(agent);
    }
    ai::write_private_json_at(path, &StoredAgents { agents: user.clone() }, MAX_STORE_BYTES, "AI agents")?;
    Ok(all_agents(&user))
}

pub fn delete_agent_at(path: &Path, id: &str) -> Result<Vec<AiAgent>> {
    ensure!(!id.starts_with("builtin:"), "Built-in AI agents cannot be deleted");
    let mut user = load_agents_at(path)?;
    let before = user.len();
    user.retain(|a| a.id != id);
    ensure!(user.len() < before, "Custom AI agent not found");
    ai::write_private_json_at(path, &StoredAgents { agents: user.clone() }, MAX_STORE_BYTES, "AI agents")?;
    Ok(all_agents(&user))
}

pub fn upsert_agent(agent: AiAgent) -> Result<Vec<AiAgent>> {
    upsert_agent_at(&agents_path(), agent)
}

pub fn delete_agent(id: &str) -> Result<Vec<AiAgent>> {
    delete_agent_at(&agents_path(), id)
}

// ---------------------------------------------------------------------------
// 2. AI Projects
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiProject {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub instructions: String,
    #[serde(default)]
    pub model_override: Option<String>,
    #[serde(default)]
    pub agent_id: Option<String>,
    #[serde(default)]
    pub files: Vec<Document>,
    #[serde(default)]
    pub updated_at_unix: i64,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct StoredProjects {
    #[serde(default)]
    projects: Vec<AiProject>,
}

pub fn projects_path() -> PathBuf {
    crate::default_db_path().with_file_name("ai-projects.json")
}

pub fn validate_project(project: &AiProject) -> Result<()> {
    validate_id(&project.id, "AI project")?;
    validate_short_text(&project.name, 80, false, "Project name")?;
    validate_short_text(&project.description, 200, true, "Project description")?;
    validate_body_text(&project.instructions, 16_000, true, "Project instructions")?;
    if let Some(m) = &project.model_override {
        validate_short_text(m, 256, false, "Project model")?;
    }
    if let Some(aid) = &project.agent_id {
        validate_id(aid, "Project agent")?;
    }
    ai::validate_documents(&project.files)?;
    Ok(())
}

pub fn load_projects_at(path: &Path) -> Result<Vec<AiProject>> {
    let Some(mut stored) =
        ai::read_private_json_at::<StoredProjects>(path, MAX_STORE_BYTES, "AI projects")?
    else {
        return Ok(Vec::new());
    };
    ensure!(stored.projects.len() <= MAX_PROJECTS, "Too many AI projects");
    let mut ids = HashSet::new();
    for project in &stored.projects {
        validate_project(project)?;
        ensure!(ids.insert(project.id.as_str()), "Duplicate AI project ID");
    }
    stored
        .projects
        .sort_by_key(|a| std::cmp::Reverse(a.updated_at_unix));
    Ok(stored.projects)
}

pub fn upsert_project_at(path: &Path, mut project: AiProject) -> Result<Vec<AiProject>> {
    project.updated_at_unix = unix_now();
    validate_project(&project)?;
    let mut projects = load_projects_at(path)?;
    if let Some(existing) = projects.iter_mut().find(|p| p.id == project.id) {
        *existing = project;
    } else {
        ensure!(projects.len() < MAX_PROJECTS, "Maximum {MAX_PROJECTS} projects reached");
        projects.push(project);
    }
    projects.sort_by_key(|a| std::cmp::Reverse(a.updated_at_unix));
    ai::write_private_json_at(
        path,
        &StoredProjects { projects: projects.clone() },
        MAX_STORE_BYTES,
        "AI projects",
    )?;
    Ok(projects)
}

pub fn delete_project_at(path: &Path, id: &str) -> Result<Vec<AiProject>> {
    let mut projects = load_projects_at(path)?;
    let before = projects.len();
    projects.retain(|p| p.id != id);
    ensure!(projects.len() < before, "AI project not found");
    ai::write_private_json_at(
        path,
        &StoredProjects { projects: projects.clone() },
        MAX_STORE_BYTES,
        "AI projects",
    )?;
    Ok(projects)
}

pub fn set_project_files_at(path: &Path, id: &str, files: Vec<Document>) -> Result<Vec<AiProject>> {
    ai::validate_documents(&files)?;
    let mut projects = load_projects_at(path)?;
    let target = projects
        .iter_mut()
        .find(|p| p.id == id)
        .ok_or_else(|| anyhow::anyhow!("AI project not found"))?;
    target.files = files;
    target.updated_at_unix = unix_now();
    ai::write_private_json_at(
        path,
        &StoredProjects { projects: projects.clone() },
        MAX_STORE_BYTES,
        "AI projects",
    )?;
    Ok(projects)
}

pub fn load_projects() -> Result<Vec<AiProject>> {
    load_projects_at(&projects_path())
}

pub fn upsert_project(project: AiProject) -> Result<Vec<AiProject>> {
    upsert_project_at(&projects_path(), project)
}

pub fn delete_project(id: &str) -> Result<Vec<AiProject>> {
    delete_project_at(&projects_path(), id)
}

pub fn set_project_files(id: &str, files: Vec<Document>) -> Result<Vec<AiProject>> {
    set_project_files_at(&projects_path(), id, files)
}

// ---------------------------------------------------------------------------
// 3. Controllable AI Memory & Personalization
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryItem {
    pub id: String,
    pub content: String,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub created_at_unix: i64,
    #[serde(default)]
    pub updated_at_unix: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryStore {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub personalization: String,
    #[serde(default)]
    pub items: Vec<MemoryItem>,
}

impl Default for MemoryStore {
    fn default() -> Self {
        Self {
            enabled: true,
            personalization: String::new(),
            items: Vec::new(),
        }
    }
}

pub fn memory_path() -> PathBuf {
    crate::default_db_path().with_file_name("ai-memory.json")
}

pub fn validate_memory_store(store: &MemoryStore) -> Result<()> {
    validate_body_text(&store.personalization, 4_000, true, "Personalization instructions")?;
    ensure!(store.items.len() <= MAX_MEMORY_ITEMS, "Too many memory entries (max {MAX_MEMORY_ITEMS})");
    let mut ids = HashSet::new();
    for item in &store.items {
        validate_id(&item.id, "Memory item")?;
        validate_body_text(&item.content, 500, false, "Memory item")?;
        validate_short_text(&item.category, 64, true, "Memory category")?;
        ensure!(ids.insert(item.id.as_str()), "Duplicate memory item ID");
    }
    Ok(())
}

pub fn load_memory_at(path: &Path) -> Result<MemoryStore> {
    let Some(store) = ai::read_private_json_at::<MemoryStore>(path, MAX_STORE_BYTES, "AI memory")?
    else {
        return Ok(MemoryStore::default());
    };
    validate_memory_store(&store)?;
    Ok(store)
}

pub fn save_memory_at(path: &Path, store: &MemoryStore) -> Result<()> {
    validate_memory_store(store)?;
    ai::write_private_json_at(path, store, MAX_STORE_BYTES, "AI memory")
}

pub fn set_memory_enabled_at(path: &Path, enabled: bool) -> Result<MemoryStore> {
    let mut store = load_memory_at(path)?;
    store.enabled = enabled;
    save_memory_at(path, &store)?;
    Ok(store)
}

pub fn set_personalization_at(path: &Path, text: &str) -> Result<MemoryStore> {
    let trimmed = text.trim().to_owned();
    validate_body_text(&trimmed, 4_000, true, "Personalization instructions")?;
    let mut store = load_memory_at(path)?;
    store.personalization = trimmed;
    save_memory_at(path, &store)?;
    Ok(store)
}

pub fn add_memory_item_at(
    path: &Path,
    content: &str,
    category: &str,
    pinned: bool,
) -> Result<MemoryStore> {
    let trimmed = content.trim().to_owned();
    validate_body_text(&trimmed, 500, false, "Memory item")?;
    let cat = category.trim().to_owned();
    validate_short_text(&cat, 64, true, "Memory category")?;
    let mut store = load_memory_at(path)?;
    let now = unix_now();
    if store.items.len() >= MAX_MEMORY_ITEMS {
        if let Some(evict_idx) = store
            .items
            .iter()
            .enumerate()
            .min_by_key(|(idx, item)| (item.pinned, item.updated_at_unix, *idx))
            .map(|(idx, _)| idx)
        {
            store.items.remove(evict_idx);
        }
    }
    store.items.insert(
        0,
        MemoryItem {
            id: format!("mem-{}", uuid::Uuid::new_v4()),
            content: trimmed,
            category: cat,
            pinned,
            created_at_unix: now,
            updated_at_unix: now,
        },
    );
    save_memory_at(path, &store)?;
    Ok(store)
}

pub fn delete_memory_item_at(path: &Path, id: &str) -> Result<MemoryStore> {
    let mut store = load_memory_at(path)?;
    let before = store.items.len();
    store.items.retain(|i| i.id != id);
    ensure!(store.items.len() < before, "Memory item not found");
    save_memory_at(path, &store)?;
    Ok(store)
}

pub fn clear_memory_at(path: &Path) -> Result<MemoryStore> {
    let mut store = load_memory_at(path)?;
    store.items.clear();
    save_memory_at(path, &store)?;
    Ok(store)
}

pub fn format_memory_context(store: &MemoryStore, is_private: bool) -> Option<String> {
    if !store.enabled || is_private {
        return None;
    }
    let mut parts = Vec::new();
    if !store.personalization.trim().is_empty() {
        parts.push(format!(
            "User personalization instructions:\n{}",
            store.personalization.trim()
        ));
    }
    if !store.items.is_empty() {
        let mut sorted: Vec<&MemoryItem> = store.items.iter().collect();
        sorted.sort_by(|a, b| b.pinned.cmp(&a.pinned).then_with(|| b.updated_at_unix.cmp(&a.updated_at_unix)));
        let mut lines = Vec::new();
        let mut total_bytes = 0usize;
        for item in sorted {
            let line = if item.category.is_empty() {
                format!("- {}", item.content)
            } else {
                format!("- [{}] {}", item.category, item.content)
            };
            if total_bytes + line.len() > 3500 {
                break;
            }
            total_bytes += line.len() + 1;
            lines.push(line);
        }
        if !lines.is_empty() {
            parts.push(format!("User-saved memory facts:\n{}", lines.join("\n")));
        }
    }
    (!parts.is_empty()).then(|| parts.join("\n\n"))
}

pub fn load_memory() -> Result<MemoryStore> {
    load_memory_at(&memory_path())
}

pub fn set_memory_enabled(enabled: bool) -> Result<MemoryStore> {
    set_memory_enabled_at(&memory_path(), enabled)
}

pub fn set_personalization(text: &str) -> Result<MemoryStore> {
    set_personalization_at(&memory_path(), text)
}

pub fn add_memory_item(content: &str, category: &str, pinned: bool) -> Result<MemoryStore> {
    add_memory_item_at(&memory_path(), content, category, pinned)
}

pub fn delete_memory_item(id: &str) -> Result<MemoryStore> {
    delete_memory_item_at(&memory_path(), id)
}

pub fn clear_memory() -> Result<MemoryStore> {
    clear_memory_at(&memory_path())
}

// ---------------------------------------------------------------------------
// 4. Local Read-Only AI Skills (<data_dir>/skills/*.md + ai-skills-state.json)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiSkill {
    pub slug: String,
    pub name: String,
    pub description: String,
    pub content: String,
    pub enabled: bool,
    pub source_path: PathBuf,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct SkillsState {
    #[serde(default)]
    disabled_slugs: Vec<String>,
}

pub fn skills_dir() -> PathBuf {
    crate::default_db_path().with_file_name("skills")
}

pub fn skills_state_path() -> PathBuf {
    crate::default_db_path().with_file_name("ai-skills-state.json")
}

fn slugify(raw: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for c in raw.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if out.is_empty() {
        "skill".into()
    } else {
        out.chars().take(48).collect()
    }
}

fn parse_skill_markdown(slug: &str, raw: &str) -> (String, String, String) {
    let mut name = slug.replace('-', " ");
    let mut description = String::new();
    let mut body = raw.trim().to_owned();

    if let Some(after_start) = raw.strip_prefix("---\n").or_else(|| raw.strip_prefix("---\r\n")) {
        if let Some(end_pos) = after_start.find("\n---") {
            let frontmatter = &after_start[..end_pos];
            let remainder = &after_start[end_pos + 4..];
            body = remainder.trim_start_matches(['\r', '\n']).trim().to_owned();
            for line in frontmatter.lines() {
                if let Some(val) = line.trim().strip_prefix("name:") {
                    let clean = val.trim().trim_matches('"').trim_matches('\'').trim();
                    if !clean.is_empty() {
                        name = clean.chars().take(80).collect();
                    }
                } else if let Some(val) = line.trim().strip_prefix("description:") {
                    let clean = val.trim().trim_matches('"').trim_matches('\'').trim();
                    description = clean.chars().take(200).collect();
                }
            }
        }
    }
    (name, description, body)
}

pub fn discover_skills_at(dir: &Path, state_path: &Path) -> Result<Vec<AiSkill>> {
    if !dir.is_dir() {
        return Ok(Vec::new());
    }
    let state: SkillsState =
        ai::read_private_json_at::<SkillsState>(state_path, 65_536, "AI skills state")?
            .unwrap_or_default();
    let mut entries: Vec<PathBuf> = fs::read_dir(dir)?
        .filter_map(|e| e.ok().map(|entry| entry.path()))
        .collect();
    entries.sort();

    let mut out = Vec::new();
    let mut seen_slugs = HashSet::new();
    for path in entries {
        if out.len() >= MAX_SKILLS {
            break;
        }
        if path.extension().and_then(|e| e.to_str()) != Some("md") {
            continue;
        }
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if !meta.file_type().is_file() || meta.len() > MAX_SKILL_BYTES as u64 {
            continue;
        }
        let mut buf = Vec::new();
        if fs::File::open(&path)
            .and_then(|mut f| f.by_ref().take((MAX_SKILL_BYTES + 1) as u64).read_to_end(&mut buf))
            .is_err()
        {
            continue;
        }
        if buf.len() > MAX_SKILL_BYTES {
            continue;
        }
        let Ok(raw) = String::from_utf8(buf) else {
            continue;
        };
        if raw.contains('\0') {
            continue;
        }
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("skill");
        let slug = slugify(stem);
        if !seen_slugs.insert(slug.clone()) {
            continue;
        }
        let (name, description, content) = parse_skill_markdown(&slug, &raw);
        if content.trim().is_empty() {
            continue;
        }
        let enabled = !state.disabled_slugs.iter().any(|s| s == &slug);
        out.push(AiSkill {
            slug,
            name,
            description,
            content,
            enabled,
            source_path: path,
        });
    }
    Ok(out)
}

pub fn set_skill_enabled_at(state_path: &Path, slug: &str, enabled: bool) -> Result<()> {
    let mut state: SkillsState =
        ai::read_private_json_at::<SkillsState>(state_path, 65_536, "AI skills state")?
            .unwrap_or_default();
    if enabled {
        state.disabled_slugs.retain(|s| s != slug);
    } else if !state.disabled_slugs.iter().any(|s| s == slug) {
        state.disabled_slugs.push(slug.to_owned());
    }
    ai::write_private_json_at(state_path, &state, 65_536, "AI skills state")
}

pub fn discover_skills() -> Result<Vec<AiSkill>> {
    discover_skills_at(&skills_dir(), &skills_state_path())
}

pub fn set_skill_enabled(slug: &str, enabled: bool) -> Result<()> {
    set_skill_enabled_at(&skills_state_path(), slug, enabled)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MentionKind {
    Skill,
    Extension,
    McpServer,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MentionCandidate {
    pub slug: String,
    pub title: String,
    pub subtitle: String,
    pub kind: MentionKind,
}

fn is_mention_prefix_boundary(prev: Option<char>) -> bool {
    match prev {
        None => true,
        Some(c) => {
            c.is_whitespace()
                || (c.is_ascii_punctuation() && !matches!(c, '_' | '-' | '.' | '+' | '@'))
                || matches!(c, '（' | '【' | '「' | '『' | '、' | '，' | '。' | '：' | '；')
        }
    }
}

fn is_mention_slug_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '-' | '_')
}

/// Extracts unique lowercase `@<slug>` tokens (without the leading `@`) in first-seen order.
/// Only matches `@` at the start of input or preceded by whitespace/punctuation—never inside
/// email addresses such as `user@example.com`.
pub fn parse_at_mentions(text: &str) -> Vec<String> {
    let mut mentions = Vec::new();
    let mut seen = HashSet::new();
    let mut prev: Option<char> = None;
    let mut iter = text.char_indices().peekable();

    while let Some((idx, ch)) = iter.next() {
        if ch == '@' && is_mention_prefix_boundary(prev) {
            let slug_start = idx + 1;
            let mut slug_end = slug_start;
            while let Some(&(next_idx, next_ch)) = iter.peek() {
                if is_mention_slug_char(next_ch) {
                    slug_end = next_idx + next_ch.len_utf8();
                    prev = Some(next_ch);
                    iter.next();
                } else {
                    break;
                }
            }
            if slug_end > slug_start {
                let next_ch = iter.peek().map(|&(_, c)| c);
                let followed_by_domain_dot = next_ch == Some('.')
                    && text[slug_end + 1..]
                        .chars()
                        .next()
                        .is_some_and(|c| c.is_ascii_alphanumeric());
                let valid_after = next_ch != Some('@') && !followed_by_domain_dot;
                let raw_slug = &text[slug_start..slug_end];
                if valid_after && raw_slug.chars().any(|c| c.is_ascii_alphanumeric()) {
                    let slug = raw_slug.to_ascii_lowercase();
                    if seen.insert(slug.clone()) {
                        mentions.push(slug);
                    }
                }
                continue;
            }
        }
        prev = Some(ch);
    }
    mentions
}

/// Detects an active trailing `@<prefix>` token at the end of `text` for live autocomplete.
/// Returns `(byte_start_offset_of_at, lowercase_prefix)` or `None` when no active mention
/// query is present (including inside emails or after trailing whitespace/punctuation).
pub fn active_at_mention_query(text: &str) -> Option<(usize, String)> {
    let mut rev = text.char_indices().rev();
    let mut at_offset = None;
    for (idx, ch) in rev.by_ref() {
        if ch == '@' {
            at_offset = Some(idx);
            break;
        }
        if !is_mention_slug_char(ch) {
            return None;
        }
    }
    let start = at_offset?;
    let prev = rev.next().map(|(_, ch)| ch);
    if !is_mention_prefix_boundary(prev) {
        return None;
    }
    let prefix = text[start + 1..].to_ascii_lowercase();
    Some((start, prefix))
}

pub fn resolve_mentioned_skills(prompt: &str, skills: &[AiSkill]) -> Vec<AiSkill> {
    let mentions: HashSet<String> = parse_at_mentions(prompt).into_iter().collect();
    skills
        .iter()
        .filter(|s| s.enabled && mentions.contains(&s.slug.to_ascii_lowercase()))
        .cloned()
        .collect()
}

// ---------------------------------------------------------------------------
// 5. Sleep-Coalescing AI Automations
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AutomationSchedule {
    Once { run_at_unix: i64 },
    Hourly { minute: u8 },
    Daily { hour: u8, minute: u8 },
}

impl AutomationSchedule {
    pub fn describe(&self) -> String {
        match self {
            Self::Once { run_at_unix } => {
                DateTime::<Utc>::from_timestamp(*run_at_unix, 0)
                    .map(|dt| dt.with_timezone(&Local).format("Once · %Y-%m-%d %H:%M").to_string())
                    .unwrap_or_else(|| format!("Once · {run_at_unix}"))
            }
            Self::Hourly { minute } => format!("Hourly · :{minute:02}"),
            Self::Daily { hour, minute } => format!("Daily · {hour:02}:{minute:02}"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AutomationDelivery {
    NewConversation,
    ExistingConversation { conversation_id: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiAutomation {
    pub id: String,
    pub name: String,
    pub prompt: String,
    #[serde(default)]
    pub agent_id: Option<String>,
    #[serde(default)]
    pub project_id: Option<String>,
    pub schedule: AutomationSchedule,
    #[serde(default = "default_delivery")]
    pub delivery: AutomationDelivery,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub allow_tools: bool,
    #[serde(default)]
    pub allow_web_fetch: bool,
    #[serde(default)]
    pub last_run_unix: Option<i64>,
    #[serde(default)]
    pub next_run_unix: Option<i64>,
    #[serde(default)]
    pub last_status: String,
    #[serde(default)]
    pub updated_at_unix: i64,
}

fn default_delivery() -> AutomationDelivery {
    AutomationDelivery::NewConversation
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutomationRunRecord {
    pub id: String,
    pub automation_id: String,
    pub automation_name: String,
    pub started_at_unix: i64,
    pub finished_at_unix: i64,
    pub success: bool,
    #[serde(default)]
    pub conversation_id: Option<String>,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct StoredAutomations {
    #[serde(default)]
    automations: Vec<AiAutomation>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct StoredAutomationRuns {
    #[serde(default)]
    runs: Vec<AutomationRunRecord>,
}

pub fn automations_path() -> PathBuf {
    crate::default_db_path().with_file_name("ai-automations.json")
}

pub fn automation_runs_path() -> PathBuf {
    crate::default_db_path().with_file_name("ai-automation-runs.json")
}

pub fn validate_automation(item: &AiAutomation) -> Result<()> {
    validate_id(&item.id, "Automation")?;
    validate_short_text(&item.name, 80, false, "Automation name")?;
    validate_body_text(&item.prompt, 16_000, false, "Automation prompt")?;
    match &item.schedule {
        AutomationSchedule::Once { .. } => {}
        AutomationSchedule::Hourly { minute } => {
            ensure!(*minute <= 59, "Hourly minute must be 0..=59");
        }
        AutomationSchedule::Daily { hour, minute } => {
            ensure!(*hour <= 23 && *minute <= 59, "Daily time must be 00:00..=23:59");
        }
    }
    if let AutomationDelivery::ExistingConversation { conversation_id } = &item.delivery {
        uuid::Uuid::parse_str(conversation_id).map_err(|_| anyhow::anyhow!("Invalid target conversation UUID"))?;
    }
    Ok(())
}

pub fn compute_next_run_unix(schedule: &AutomationSchedule, after_unix: i64) -> Option<i64> {
    match schedule {
        AutomationSchedule::Once { run_at_unix } => (*run_at_unix > after_unix).then_some(*run_at_unix),
        AutomationSchedule::Hourly { minute } => {
            let min = (*minute).min(59) as i64;
            let current = ((after_unix - min * 60).div_euclid(3600)) * 3600 + min * 60;
            let candidate = if current > after_unix { current } else { current + 3600 };
            Some(candidate)
        }
        AutomationSchedule::Daily { hour, minute } => {
            let now_utc = DateTime::<Utc>::from_timestamp(after_unix, 0)?;
            let local_now = now_utc.with_timezone(&Local);
            let time = NaiveTime::from_hms_opt((*hour).min(23) as u32, (*minute).min(59) as u32, 0)?;
            for day_offset in 0..=2 {
                let date = local_now.date_naive() + chrono::Duration::days(day_offset);
                let naive = date.and_time(time);
                let resolved = match Local.from_local_datetime(&naive) {
                    LocalResult::Single(dt) => Some(dt.timestamp()),
                    LocalResult::Ambiguous(early, _) => Some(early.timestamp()),
                    LocalResult::None => {
                        // DST spring-forward skipped this local minute; step forward 1 hour.
                        let shifted = naive + chrono::Duration::hours(1);
                        match Local.from_local_datetime(&shifted) {
                            LocalResult::Single(dt) => Some(dt.timestamp()),
                            LocalResult::Ambiguous(early, _) => Some(early.timestamp()),
                            LocalResult::None => None,
                        }
                    }
                };
                if let Some(ts) = resolved {
                    if ts > after_unix {
                        return Some(ts);
                    }
                }
            }
            None
        }
    }
}

pub fn load_automations_at(path: &Path) -> Result<Vec<AiAutomation>> {
    let Some(mut stored) = ai::read_private_json_at::<StoredAutomations>(
        path,
        MAX_STORE_BYTES,
        "AI automations",
    )?
    else {
        return Ok(Vec::new());
    };
    ensure!(
        stored.automations.len() <= MAX_AUTOMATIONS,
        "Too many AI automations"
    );
    let mut ids = HashSet::new();
    for item in &stored.automations {
        validate_automation(item)?;
        ensure!(ids.insert(item.id.as_str()), "Duplicate AI automation ID");
    }
    stored
        .automations
        .sort_by_key(|a| std::cmp::Reverse(a.updated_at_unix));
    Ok(stored.automations)
}

pub fn save_automations_at(path: &Path, items: &[AiAutomation]) -> Result<()> {
    ensure!(items.len() <= MAX_AUTOMATIONS, "Maximum {MAX_AUTOMATIONS} automations reached");
    for item in items {
        validate_automation(item)?;
    }
    ai::write_private_json_at(
        path,
        &StoredAutomations {
            automations: items.to_vec(),
        },
        MAX_STORE_BYTES,
        "AI automations",
    )
}

pub fn upsert_automation_at(
    path: &Path,
    mut item: AiAutomation,
    now_unix: i64,
) -> Result<Vec<AiAutomation>> {
    item.updated_at_unix = now_unix;
    if item.enabled && item.next_run_unix.is_none() {
        item.next_run_unix = match &item.schedule {
            AutomationSchedule::Once { run_at_unix } => Some(*run_at_unix),
            other => compute_next_run_unix(other, now_unix),
        };
    } else if !item.enabled {
        item.next_run_unix = None;
    }
    validate_automation(&item)?;
    let mut items = load_automations_at(path)?;
    if let Some(existing) = items.iter_mut().find(|a| a.id == item.id) {
        *existing = item;
    } else {
        ensure!(items.len() < MAX_AUTOMATIONS, "Maximum {MAX_AUTOMATIONS} automations reached");
        items.push(item);
    }
    items.sort_by_key(|a| std::cmp::Reverse(a.updated_at_unix));
    save_automations_at(path, &items)?;
    Ok(items)
}

pub fn delete_automation_at(path: &Path, id: &str) -> Result<Vec<AiAutomation>> {
    let mut items = load_automations_at(path)?;
    let before = items.len();
    items.retain(|a| a.id != id);
    ensure!(items.len() < before, "AI automation not found");
    save_automations_at(path, &items)?;
    Ok(items)
}

/// Coalesces any missed runs during sleep/app downtime to at most 1 execution, advancing
/// `next_run_unix` and saving atomically BEFORE returning claimed automations to prevent duplicates.
pub fn claim_due_automations_at(path: &Path, now_unix: i64) -> Result<Vec<AiAutomation>> {
    let mut items = load_automations_at(path)?;
    let mut claimed = Vec::new();
    for item in &mut items {
        if !item.enabled {
            continue;
        }
        let Some(due) = item.next_run_unix else {
            continue;
        };
        if due <= now_unix {
            let snapshot = item.clone();
            item.last_run_unix = Some(now_unix);
            item.last_status = "Running".into();
            match &item.schedule {
                AutomationSchedule::Once { .. } => {
                    item.enabled = false;
                    item.next_run_unix = None;
                }
                sched => {
                    item.next_run_unix = compute_next_run_unix(sched, now_unix);
                }
            }
            claimed.push(snapshot);
        }
    }
    if !claimed.is_empty() {
        save_automations_at(path, &items)?;
    }
    Ok(claimed)
}

pub fn load_automation_runs_at(path: &Path) -> Result<Vec<AutomationRunRecord>> {
    Ok(
        ai::read_private_json_at::<StoredAutomationRuns>(
            path,
            MAX_STORE_BYTES,
            "AI automation runs",
        )?
        .map(|s| s.runs)
        .unwrap_or_default(),
    )
}

pub fn record_automation_run_at(
    automations_path: &Path,
    runs_path: &Path,
    record: AutomationRunRecord,
) -> Result<()> {
    let mut items = load_automations_at(automations_path)?;
    if let Some(target) = items.iter_mut().find(|a| a.id == record.automation_id) {
        target.last_run_unix = Some(record.finished_at_unix);
        target.last_status = if record.success {
            "Completed".into()
        } else {
            record
                .error
                .clone()
                .unwrap_or_else(|| "Failed".into())
        };
        save_automations_at(automations_path, &items)?;
    }
    let mut runs = load_automation_runs_at(runs_path)?;
    runs.insert(0, record);
    runs.truncate(MAX_AUTOMATION_RUNS);
    ai::write_private_json_at(
        runs_path,
        &StoredAutomationRuns { runs },
        MAX_STORE_BYTES,
        "AI automation runs",
    )
}

pub fn load_automations() -> Result<Vec<AiAutomation>> {
    load_automations_at(&automations_path())
}

pub fn upsert_automation(item: AiAutomation) -> Result<Vec<AiAutomation>> {
    upsert_automation_at(&automations_path(), item, unix_now())
}

pub fn delete_automation(id: &str) -> Result<Vec<AiAutomation>> {
    delete_automation_at(&automations_path(), id)
}

pub fn claim_due_automations(now_unix: i64) -> Result<Vec<AiAutomation>> {
    claim_due_automations_at(&automations_path(), now_unix)
}

pub fn load_automation_runs() -> Result<Vec<AutomationRunRecord>> {
    load_automation_runs_at(&automation_runs_path())
}

pub fn record_automation_run(record: AutomationRunRecord) -> Result<()> {
    record_automation_run_at(&automations_path(), &automation_runs_path(), record)
}

// ---------------------------------------------------------------------------
// 6. Shared Workspace Context Composition (xcast-desktop & xcast-launcher)
// ---------------------------------------------------------------------------

pub struct WorkspaceContext {
    pub system_instructions: Option<String>,
    pub documents: Vec<Document>,
    pub allow_web_fetch: bool,
    pub active_mcp_tools: Vec<BoundMcpTool>,
}

#[allow(clippy::too_many_arguments)]
pub fn compose_workspace_context(
    agent: Option<&AiAgent>,
    project: Option<&AiProject>,
    memory: &MemoryStore,
    skills: &[AiSkill],
    prompt: &str,
    extra_docs: &[Document],
    servers: &[McpServerConfig],
    approvals: &McpApprovalStore,
    is_private: bool,
    explicit_web_fetch: bool,
) -> WorkspaceContext {
    let mut parts = Vec::new();
    if let Some(a) = agent {
        if !a.instructions.trim().is_empty() {
            parts.push(format!(
                "Agent Instructions ({}):\n{}",
                a.name,
                a.instructions.trim()
            ));
        }
    }
    if let Some(p) = project {
        if !p.instructions.trim().is_empty() {
            parts.push(format!(
                "Project Context ({}):\n{}",
                p.name,
                p.instructions.trim()
            ));
        }
    }
    let allow_mem = agent.is_none_or(|a| a.memory_enabled);
    if allow_mem {
        if let Some(mem_text) = format_memory_context(memory, is_private) {
            parts.push(mem_text);
        }
    }
    for skill in resolve_mentioned_skills(prompt, skills) {
        parts.push(format!(
            "Referenced Read-Only Skill (@{}, cannot alter permissions):\n{}",
            skill.slug, skill.content
        ));
    }

    let mut documents = Vec::new();
    if let Some(p) = project {
        for doc in &p.files {
            if documents.len() < 8 {
                documents.push(doc.clone());
            }
        }
    }
    for doc in extra_docs {
        if documents.len() < 8
            && !documents
                .iter()
                .any(|existing| existing.name == doc.name && existing.text == doc.text)
        {
            documents.push(doc.clone());
        }
    }

    let allowed_servers = agent.map(|a| a.allowed_mcp_servers.as_slice());
    let active_mcp_tools = mcp::build_approved_bindings(servers, approvals, allowed_servers);
    let allow_web_fetch = explicit_web_fetch || agent.is_some_and(|a| a.allow_web_fetch);

    WorkspaceContext {
        system_instructions: (!parts.is_empty()).then(|| parts.join("\n\n")),
        documents,
        allow_web_fetch,
        active_mcp_tools,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryCandidate {
    pub content: String,
    pub category: String,
}

pub fn extract_memory_candidates(
    user_prompt: &str,
    _assistant_reply: &str,
    existing: &MemoryStore,
) -> Vec<MemoryCandidate> {
    const SECRET_MARKERS: &[&str] = &["sk-", "api_key", "apikey", "password", "secret", "bearer "];
    const PREFIX_RULES: &[(&str, &str)] = &[
        ("i prefer ", "preference"),
        ("my preference ", "preference"),
        ("always use ", "workflow"),
        ("never use ", "workflow"),
        ("from now on ", "workflow"),
        ("remember that ", "profile"),
        ("note that i ", "profile"),
        ("call me ", "profile"),
        ("i am a ", "profile"),
        ("i'm a ", "profile"),
        ("i work on ", "project"),
        ("our stack is ", "project"),
        ("we use ", "project"),
    ];

    let mut existing_norm: Vec<String> = existing
        .items
        .iter()
        .map(|item| item.content.trim().to_ascii_lowercase())
        .collect();
    let mut out = Vec::new();

    for raw_sentence in user_prompt.split(['\n', '.', '!', '?']) {
        if out.len() >= 3 {
            break;
        }
        let cleaned = raw_sentence
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if cleaned.len() < 8 || cleaned.len() > 280 {
            continue;
        }
        let lower = cleaned.to_ascii_lowercase();
        if SECRET_MARKERS.iter().any(|m| lower.contains(m)) {
            continue;
        }
        let matched_category = PREFIX_RULES
            .iter()
            .find(|(prefix, _)| lower.contains(prefix))
            .map(|(_, category)| *category);
        let Some(category) = matched_category else {
            continue;
        };
        if existing_norm
            .iter()
            .any(|item| item == &lower || item.contains(&lower) || lower.contains(item))
        {
            continue;
        }
        existing_norm.push(lower);
        out.push(MemoryCandidate {
            content: cleaned,
            category: category.to_owned(),
        });
    }
    out
}

// ---------------------------------------------------------------------------
// 7. In-App Agents Workspace Tasks & Fail-Closed Security Boundaries
// ---------------------------------------------------------------------------

pub const MAX_AGENT_TASKS: usize = 100;
pub const MAX_AGENT_STEPS_PER_TASK: usize = 200;
pub const MAX_AGENT_TASKS_BYTES: u64 = 2 * 1024 * 1024;
const MAX_WORKSPACE_SNAPSHOT_ENTRIES: usize = 40;
const MAX_WORKSPACE_SNAPSHOT_BYTES: usize = 8 * 1024;
const MAX_HANDOFF_BYTES: usize = 8 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentTaskStatus {
    Idle,
    Running,
    WaitingApproval,
    Completed,
    Failed,
    Cancelled,
}

impl AgentTaskStatus {
    pub fn label(self) -> &'static str {
        match self {
            Self::Idle => "Idle",
            Self::Running => "Running",
            Self::WaitingApproval => "Approval",
            Self::Completed => "Done",
            Self::Failed => "Failed",
            Self::Cancelled => "Cancelled",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentStepKind {
    Prompt,
    Plan,
    Thought,
    Output,
    ApprovalRequested,
    ApprovalGranted,
    ApprovalDenied,
    ToolResult,
    Error,
}

impl AgentStepKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Prompt => "Prompt",
            Self::Plan => "Plan",
            Self::Thought => "Thought",
            Self::Output => "Output",
            Self::ApprovalRequested => "Approval Requested",
            Self::ApprovalGranted => "Approved",
            Self::ApprovalDenied => "Denied",
            Self::ToolResult => "Result",
            Self::Error => "Error",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentTaskStep {
    pub id: String,
    pub kind: AgentStepKind,
    pub title: String,
    pub detail: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalActionKind {
    RunShellCommand,
    WriteFile,
    RunCliInWorkspace,
}

impl ApprovalActionKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::RunShellCommand => "Run Shell Command",
            Self::WriteFile => "Write Workspace File",
            Self::RunCliInWorkspace => "Run CLI in Workspace",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentApprovalRequest {
    pub id: String,
    pub kind: ApprovalActionKind,
    pub summary: String,
    pub command_or_path: String,
    #[serde(default)]
    pub content_preview: Option<String>,
    pub requested_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentTask {
    pub id: String,
    pub title: String,
    pub goal: String,
    #[serde(default)]
    pub agent_id: Option<String>,
    #[serde(default)]
    pub workspace_dir: Option<String>,
    #[serde(default)]
    pub provider_label: String,
    pub status: AgentTaskStatus,
    #[serde(default)]
    pub steps: Vec<AgentTaskStep>,
    #[serde(default)]
    pub pending_approval: Option<AgentApprovalRequest>,
    #[serde(default)]
    pub source_chat_id: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

impl AgentTask {
    pub fn new(title: &str, goal: &str, workspace_dir: Option<String>, provider_label: &str) -> Self {
        let now = unix_now();
        Self {
            id: format!("task-{}", uuid::Uuid::new_v4()),
            title: title.trim().chars().take(120).collect(),
            goal: goal.to_owned(),
            agent_id: None,
            workspace_dir,
            provider_label: provider_label.to_owned(),
            status: AgentTaskStatus::Idle,
            steps: Vec::new(),
            pending_approval: None,
            source_chat_id: None,
            created_at: now,
            updated_at: now,
        }
    }

    pub fn push_step(&mut self, kind: AgentStepKind, title: &str, detail: &str) {
        if self.steps.len() >= MAX_AGENT_STEPS_PER_TASK {
            let drop_count = self.steps.len() + 1 - MAX_AGENT_STEPS_PER_TASK;
            self.steps.drain(0..drop_count);
        }
        let now = unix_now();
        self.steps.push(AgentTaskStep {
            id: format!("step-{}", uuid::Uuid::new_v4()),
            kind,
            title: title.chars().take(160).collect(),
            detail: detail.chars().take(32_000).collect(),
            created_at: now,
        });
        self.updated_at = now;
    }
}

fn is_secret_filename(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower == ".env"
        || lower.starts_with(".env.")
        || lower.ends_with(".pem")
        || lower.ends_with(".key")
        || lower.starts_with("id_rsa")
        || lower.starts_with("id_ed25519")
}

pub fn validate_workspace_dir(raw: &str) -> Result<PathBuf> {
    let trimmed = raw.trim();
    ensure!(
        !trimmed.is_empty() && !trimmed.contains('\0'),
        "Workspace folder path is required"
    );
    let path = Path::new(trimmed);
    ensure!(path.is_absolute(), "Workspace folder path must be absolute");
    let canonical = path
        .canonicalize()
        .map_err(|err| anyhow::anyhow!("Workspace folder unavailable: {err}"))?;
    ensure!(canonical.is_dir(), "Workspace path is not a directory");

    let forbidden_roots: Vec<PathBuf> = [
        "/etc",
        "/private/etc",
        "/System",
        "/Library/Keychains",
    ]
    .into_iter()
    .map(PathBuf::from)
    .collect();
    for root in forbidden_roots {
        if canonical == root || canonical.starts_with(&root) {
            anyhow::bail!("Refusing sensitive system directory: {}", canonical.display());
        }
    }

    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        let home_canon = home.canonicalize().unwrap_or(home);
        for suffix in [".ssh", ".aws", ".gnupg", "Library/Keychains"] {
            let blocked = home_canon.join(suffix);
            if canonical == blocked || canonical.starts_with(&blocked) {
                anyhow::bail!("Refusing sensitive user directory: {}", canonical.display());
            }
        }
    }

    if let Some(xcast_dir) = crate::default_db_path().parent() {
        let xcast_canon = xcast_dir.canonicalize().unwrap_or_else(|_| xcast_dir.to_path_buf());
        if canonical == xcast_canon || canonical.starts_with(&xcast_canon) {
            anyhow::bail!("Refusing XCast application data directory");
        }
    }
    Ok(canonical)
}

pub fn validate_workspace_write_path(workspace_dir: &Path, relative_path: &str) -> Result<PathBuf> {
    let root = validate_workspace_dir(&workspace_dir.to_string_lossy())?;
    let rel_raw = relative_path.trim();
    ensure!(
        !rel_raw.is_empty() && !rel_raw.contains('\0'),
        "Relative file path is required"
    );
    let rel = Path::new(rel_raw);
    ensure!(!rel.is_absolute(), "Write path must be relative to workspace");
    let mut cursor = root.clone();
    let mut saw_normal = false;
    for comp in rel.components() {
        match comp {
            std::path::Component::Normal(part) => {
                let name = part.to_string_lossy();
                ensure!(
                    !is_secret_filename(&name),
                    "Refusing to write secret file `{name}`"
                );
                cursor.push(part);
                if let Ok(meta) = fs::symlink_metadata(&cursor) {
                    ensure!(
                        !meta.file_type().is_symlink(),
                        "Refusing to follow symlink `{}`",
                        cursor.display()
                    );
                }
                saw_normal = true;
            }
            std::path::Component::CurDir => {}
            _ => anyhow::bail!("Write path must not escape workspace"),
        }
    }
    ensure!(saw_normal, "Relative file path is empty");
    ensure!(cursor.starts_with(&root) && cursor != root, "Write path escapes workspace");
    Ok(cursor)
}

pub fn collect_workspace_snapshot(workspace_dir: &Path) -> Result<String> {
    let root = validate_workspace_dir(&workspace_dir.to_string_lossy())?;
    let mut entries = Vec::new();
    let mut total_bytes = 0usize;
    let skip_dirs = [".git", "node_modules", "target", ".next", "dist"];

    fn walk(
        dir: &Path,
        root: &Path,
        depth: usize,
        skip_dirs: &[&str],
        out: &mut Vec<String>,
        bytes: &mut usize,
    ) {
        if depth > 2 || out.len() >= MAX_WORKSPACE_SNAPSHOT_ENTRIES || *bytes >= MAX_WORKSPACE_SNAPSHOT_BYTES {
            return;
        }
        let Ok(rd) = fs::read_dir(dir) else { return };
        let mut children: Vec<_> = rd.flatten().collect();
        children.sort_by_key(|entry| entry.file_name());
        for entry in children {
            if out.len() >= MAX_WORKSPACE_SNAPSHOT_ENTRIES || *bytes >= MAX_WORKSPACE_SNAPSHOT_BYTES {
                break;
            }
            let Ok(ft) = entry.file_type() else { continue };
            if ft.is_symlink() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if is_secret_filename(&name) {
                continue;
            }
            if ft.is_dir() && skip_dirs.contains(&name.as_str()) {
                continue;
            }
            let path = entry.path();
            let rel = path.strip_prefix(root).unwrap_or(&path).to_string_lossy();
            let line = if ft.is_dir() {
                format!("{rel}/")
            } else {
                rel.into_owned()
            };
            *bytes += line.len() + 1;
            out.push(line);
            if ft.is_dir() {
                walk(&path, root, depth + 1, skip_dirs, out, bytes);
            }
        }
    }

    walk(&root, &root, 0, &skip_dirs, &mut entries, &mut total_bytes);
    if entries.is_empty() {
        Ok(format!("Workspace: {} (empty)", root.display()))
    } else {
        Ok(format!("Workspace: {}\n{}", root.display(), entries.join("\n")))
    }
}

pub fn parse_agent_approval_proposal(reply: &str) -> Option<AgentApprovalRequest> {
    let mut lines = reply.lines();
    while let Some(line) = lines.next() {
        let trimmed = line.trim();
        if trimmed == "```xcast-command" {
            let mut body = Vec::new();
            let mut closed = false;
            for next in lines.by_ref() {
                if next.trim() == "```" {
                    closed = true;
                    break;
                }
                body.push(next);
            }
            let cmd = body.join("\n").trim().to_owned();
            if closed && !cmd.is_empty() {
                return Some(AgentApprovalRequest {
                    id: format!("appr-{}", uuid::Uuid::new_v4()),
                    kind: ApprovalActionKind::RunShellCommand,
                    summary: "Proposed workspace shell command".to_owned(),
                    command_or_path: cmd,
                    content_preview: None,
                    requested_at: unix_now(),
                });
            }
        } else if let Some(rest) = trimmed.strip_prefix("```xcast-write ") {
            let path_part = rest.trim().strip_prefix("path=")?;
            let rel_path = path_part.trim().trim_matches('"').trim_matches('\'').trim();
            let mut body = Vec::new();
            let mut closed = false;
            for next in lines.by_ref() {
                if next.trim() == "```" {
                    closed = true;
                    break;
                }
                body.push(next);
            }
            if closed && !rel_path.is_empty() {
                return Some(AgentApprovalRequest {
                    id: format!("appr-{}", uuid::Uuid::new_v4()),
                    kind: ApprovalActionKind::WriteFile,
                    summary: format!("Proposed write to {rel_path}"),
                    command_or_path: rel_path.to_owned(),
                    content_preview: Some(body.join("\n")),
                    requested_at: unix_now(),
                });
            }
        }
    }
    None
}

pub fn agent_tasks_path() -> PathBuf {
    crate::default_db_path().with_file_name("agent-tasks.json")
}

pub fn load_agent_tasks_at(path: &Path) -> Result<Vec<AgentTask>> {
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(err.into()),
    };
    ensure!(!meta.file_type().is_symlink(), "Refusing symlinked agent tasks store");
    ensure!(meta.file_type().is_file(), "Agent tasks store must be a regular file");
    ensure!(meta.len() <= MAX_AGENT_TASKS_BYTES, "Agent tasks store exceeds size limit");
    let bytes = fs::read(path)?;
    let mut tasks: Vec<AgentTask> = serde_json::from_slice(&bytes)?;
    tasks.truncate(MAX_AGENT_TASKS);
    Ok(tasks)
}

pub fn save_agent_tasks_at(path: &Path, tasks: &[AgentTask]) -> Result<()> {
    let parent = path.parent().ok_or_else(|| anyhow::anyhow!("Missing parent dir"))?;
    fs::create_dir_all(parent)?;
    let capped = if tasks.len() > MAX_AGENT_TASKS {
        &tasks[..MAX_AGENT_TASKS]
    } else {
        tasks
    };
    let payload = serde_json::to_vec_pretty(capped)?;
    ensure!(payload.len() as u64 <= MAX_AGENT_TASKS_BYTES, "Agent tasks store exceeds size limit");
    let tmp = parent.join(format!("agent-tasks-{}.tmp", std::process::id()));
    fs::write(&tmp, payload)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600))?;
    }
    fs::rename(&tmp, path)?;
    Ok(())
}

pub fn load_agent_tasks() -> Result<Vec<AgentTask>> {
    load_agent_tasks_at(&agent_tasks_path())
}

pub fn upsert_agent_task_at(path: &Path, mut task: AgentTask) -> Result<Vec<AgentTask>> {
    let mut tasks = load_agent_tasks_at(path)?;
    task.updated_at = unix_now();
    if let Some(pos) = tasks.iter().position(|existing| existing.id == task.id) {
        tasks.remove(pos);
    }
    tasks.insert(0, task);
    tasks.truncate(MAX_AGENT_TASKS);
    save_agent_tasks_at(path, &tasks)?;
    Ok(tasks)
}

pub fn upsert_agent_task(task: AgentTask) -> Result<Vec<AgentTask>> {
    upsert_agent_task_at(&agent_tasks_path(), task)
}

pub fn delete_agent_task_at(path: &Path, id: &str) -> Result<Vec<AgentTask>> {
    let mut tasks = load_agent_tasks_at(path)?;
    tasks.retain(|task| task.id != id);
    save_agent_tasks_at(path, &tasks)?;
    Ok(tasks)
}

pub fn delete_agent_task(id: &str) -> Result<Vec<AgentTask>> {
    delete_agent_task_at(&agent_tasks_path(), id)
}

pub fn task_from_chat_handoff(
    chat: &crate::ai_history::Conversation,
    workspace_dir: Option<String>,
    provider_label: &str,
) -> AgentTask {
    let title = chat.display_title();
    let mut transcript = String::new();
    for msg in chat.messages.iter().rev().take(12).rev() {
        let role = match msg.role.as_str() {
            "user" => "User",
            "assistant" => "Assistant",
            _ => "System",
        };
        let chunk = format!("{role}: {}\n\n", msg.content.trim());
        if transcript.len() + chunk.len() > MAX_HANDOFF_BYTES {
            break;
        }
        transcript.push_str(&chunk);
    }
    let goal = chat
        .messages
        .iter()
        .rev()
        .find(|m| m.role == "user")
        .map(|m| m.content.trim().to_owned())
        .unwrap_or_else(|| title.clone());
    let mut task = AgentTask::new(&title, &goal, workspace_dir, provider_label);
    task.source_chat_id = Some(chat.id.clone());
    if !transcript.trim().is_empty() {
        task.push_step(AgentStepKind::Prompt, "Context from AI Chat", transcript.trim());
    }
    task
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agents_and_projects_preserve_bounds_and_builtin_protection() {
        let dir = tempfile::tempdir().unwrap();
        let agents_file = dir.path().join("ai-agents.json");
        let defaults = all_agents(&load_agents_at(&agents_file).unwrap());
        assert!(defaults.len() >= 3);
        assert!(delete_agent_at(&agents_file, "builtin:research-analyst").is_err());

        let custom = AiAgent {
            id: "agent-sec".into(),
            name: "Security Auditor".into(),
            description: "Finds trust-boundary flaws".into(),
            instructions: "Verify all trust boundaries strictly.".into(),
            model_override: None,
            reasoning_effort: ReasoningEffort::High,
            allow_builtin_tools: true,
            allow_web_fetch: false,
            allowed_mcp_servers: vec!["local-git".into()],
            memory_enabled: false,
            builtin: false,
            updated_at_unix: 0,
        };
        let list = upsert_agent_at(&agents_file, custom).unwrap();
        assert_eq!(list[0].id, "agent-sec");
        assert_eq!(list[0].allowed_mcp_servers, vec!["local-git"]);
        let after = delete_agent_at(&agents_file, "agent-sec").unwrap();
        assert!(!after.iter().any(|a| a.id == "agent-sec"));

        let projects_file = dir.path().join("ai-projects.json");
        let project = AiProject {
            id: "proj-xcast".into(),
            name: "XCast Refactor".into(),
            description: "Desktop & core modules".into(),
            instructions: "Keep accounts optional.".into(),
            model_override: None,
            agent_id: Some("builtin:code-reviewer".into()),
            files: vec![Document {
                name: "NOTES.md".into(),
                text: "Checklist item".into(),
            }],
            updated_at_unix: 0,
        };
        let projects = upsert_project_at(&projects_file, project).unwrap();
        assert_eq!(projects.len(), 1);
        assert_eq!(projects[0].files[0].name, "NOTES.md");
    }

    #[test]
    fn memory_respects_disable_toggle_and_private_mode() {
        let dir = tempfile::tempdir().unwrap();
        let mem_file = dir.path().join("ai-memory.json");
        set_personalization_at(&mem_file, "Prefer concise Rust examples.").unwrap();
        let store = add_memory_item_at(&mem_file, "Primary OS is macOS 15", "environment", true).unwrap();
        let ctx = format_memory_context(&store, false).unwrap();
        assert!(ctx.contains("concise Rust examples"));
        assert!(ctx.contains("macOS 15"));
        assert!(format_memory_context(&store, true).is_none());

        let disabled = set_memory_enabled_at(&mem_file, false).unwrap();
        assert!(format_memory_context(&disabled, false).is_none());

        let item_id = disabled.items[0].id.clone();
        let deleted = delete_memory_item_at(&mem_file, &item_id).unwrap();
        assert!(deleted.items.is_empty());
    }

    #[test]
    fn skills_discovery_matches_mentions_safely_and_rejects_oversized_or_symlinks() {
        let dir = tempfile::tempdir().unwrap();
        let skills_root = dir.path().join("skills");
        let state_file = dir.path().join("skills-state.json");
        fs::create_dir_all(&skills_root).unwrap();

        fs::write(
            skills_root.join("rust-review.md"),
            "---\nname: Rust Review\ndescription: Strict checklist\n---\nCheck unsafe blocks carefully.",
        )
        .unwrap();
        fs::write(skills_root.join("too-big.md"), "x".repeat(MAX_SKILL_BYTES + 10)).unwrap();

        #[cfg(unix)]
        std::os::unix::fs::symlink(skills_root.join("rust-review.md"), skills_root.join("linked.md")).unwrap();

        let discovered = discover_skills_at(&skills_root, &state_file).unwrap();
        assert_eq!(discovered.len(), 1);
        assert_eq!(discovered[0].slug, "rust-review");
        assert_eq!(discovered[0].name, "Rust Review");
        assert!(discovered[0].content.starts_with("Check unsafe blocks"));

        assert_eq!(resolve_mentioned_skills("Please use @rust-review here", &discovered).len(), 1);
        assert!(resolve_mentioned_skills("Email user@rust-review.org", &discovered).is_empty());

        set_skill_enabled_at(&state_file, "rust-review", false).unwrap();
        let refreshed = discover_skills_at(&skills_root, &state_file).unwrap();
        assert!(!refreshed[0].enabled);
        assert!(resolve_mentioned_skills("Please use @rust-review here", &refreshed).is_empty());
    }

    #[test]
    fn automations_coalesce_missed_runs_prevent_duplicates_and_cap_history() {
        let dir = tempfile::tempdir().unwrap();
        let auto_file = dir.path().join("ai-automations.json");
        let runs_file = dir.path().join("ai-automation-runs.json");

        let base_ts = 1_700_000_000i64;
        let hourly = AiAutomation {
            id: "auto-digest".into(),
            name: "Hourly Digest".into(),
            prompt: "Summarize key tasks".into(),
            agent_id: None,
            project_id: None,
            schedule: AutomationSchedule::Hourly { minute: 15 },
            delivery: AutomationDelivery::NewConversation,
            enabled: true,
            allow_tools: false,
            allow_web_fetch: false,
            last_run_unix: None,
            next_run_unix: Some(base_ts),
            last_status: "Scheduled".into(),
            updated_at_unix: base_ts,
        };
        let once = AiAutomation {
            id: "auto-once".into(),
            name: "One-off Check".into(),
            prompt: "Run once".into(),
            schedule: AutomationSchedule::Once { run_at_unix: base_ts },
            delivery: AutomationDelivery::NewConversation,
            last_status: "Scheduled".into(),
            ..hourly.clone()
        };
        upsert_automation_at(&auto_file, hourly, base_ts).unwrap();
        upsert_automation_at(&auto_file, once, base_ts).unwrap();

        // Simulate waking up 5 hours after scheduled time -> coalesces to 1 claim per automation!
        let wake_ts = base_ts + 5 * 3600 + 10;
        let claimed = claim_due_automations_at(&auto_file, wake_ts).unwrap();
        assert_eq!(claimed.len(), 2);

        // Immediate second poll must claim ZERO (duplicate prevention).
        let second_claim = claim_due_automations_at(&auto_file, wake_ts + 1).unwrap();
        assert!(second_claim.is_empty());

        let reloaded = load_automations_at(&auto_file).unwrap();
        let once_after = reloaded.iter().find(|a| a.id == "auto-once").unwrap();
        assert!(!once_after.enabled);
        assert!(once_after.next_run_unix.is_none());
        let hourly_after = reloaded.iter().find(|a| a.id == "auto-digest").unwrap();
        assert!(hourly_after.next_run_unix.unwrap() > wake_ts);

        for idx in 0..(MAX_AUTOMATION_RUNS + 5) {
            record_automation_run_at(
                &auto_file,
                &runs_file,
                AutomationRunRecord {
                    id: format!("run-{idx}"),
                    automation_id: "auto-digest".into(),
                    automation_name: "Hourly Digest".into(),
                    started_at_unix: wake_ts,
                    finished_at_unix: wake_ts + 2,
                    success: true,
                    conversation_id: None,
                    summary: "ok".into(),
                    error: None,
                },
            )
            .unwrap();
        }
        assert_eq!(load_automation_runs_at(&runs_file).unwrap().len(), MAX_AUTOMATION_RUNS);
    }

    #[test]
    fn compose_workspace_context_enforces_caps_and_private_isolation() {
        let project_files = (0..10)
            .map(|i| Document {
                name: format!("doc-{i}.txt"),
                text: format!("body {i}"),
            })
            .collect();
        let project = AiProject {
            id: "proj".into(),
            name: "Proj".into(),
            description: String::new(),
            instructions: "Stay focused".into(),
            model_override: None,
            agent_id: None,
            files: project_files,
            updated_at_unix: 0,
        };
        let memory = MemoryStore {
            enabled: true,
            personalization: "Secret personal pref".into(),
            items: vec![],
        };
        let ctx = compose_workspace_context(
            None,
            Some(&project),
            &memory,
            &[],
            "hello",
            &[],
            &[],
            &McpApprovalStore::default(),
            true,
            false,
        );
        assert_eq!(ctx.documents.len(), 8);
        assert!(!ctx.system_instructions.unwrap_or_default().contains("Secret personal pref"));
    }

    #[test]
    fn memory_candidates_filter_secrets_duplicates_and_capture_preferences() {
        let existing = MemoryStore {
            enabled: true,
            personalization: String::new(),
            items: vec![MemoryItem {
                id: "m1".into(),
                content: "I prefer Rust over Python".into(),
                category: "preference".into(),
                pinned: false,
                created_at_unix: 1,
                updated_at_unix: 1,
            }],
        };
        let prompt = "I prefer Rust over Python. Always use tabs when formatting config. My api_key is sk-secret123456. I work on XCast desktop.";
        let candidates = extract_memory_candidates(prompt, "Noted.", &existing);
        assert_eq!(candidates.len(), 2);
        assert_eq!(candidates[0].category, "workflow");
        assert!(candidates[0].content.contains("Always use tabs"));
        assert_eq!(candidates[1].category, "project");
        assert!(candidates[1].content.contains("I work on XCast desktop"));
        assert!(!candidates.iter().any(|c| c.content.contains("sk-secret")));
    }

    #[test]
    fn parse_at_mentions_extracts_lowercase_tokens_and_ignores_emails() {
        assert_eq!(
            parse_at_mentions("@GitHub please run @rust-review and @local_git, then @github again."),
            vec!["github", "rust-review", "local_git"]
        );
        assert_eq!(
            parse_at_mentions("Use (@Linear) and [@1password]! Finish with @notes."),
            vec!["linear", "1password", "notes"]
        );
        assert_eq!(
            parse_at_mentions("Line 1\n@alpha\t@beta. Next sentence."),
            vec!["alpha", "beta"]
        );
        assert_eq!(
            parse_at_mentions("你好 @rust-review 和（@mcp-git）"),
            vec!["rust-review", "mcp-git"]
        );

        // Must NEVER match inside emails, handles with domains, or non-alphanumeric stubs.
        assert!(parse_at_mentions("Contact user@example.com or first.last+tag@sub.example.org").is_empty());
        assert!(parse_at_mentions("foo_@bar.com foo-@baz.com foo+@qux.com foo.@err.com").is_empty());
        assert!(parse_at_mentions("Not a mention: @example.com or @@double or @foo@bar.com").is_empty());
        assert!(parse_at_mentions("Meet @ 5pm or @- or @_ or @").is_empty());
    }

    #[test]
    fn active_at_mention_query_detects_trailing_prefix_with_byte_offset() {
        assert_eq!(active_at_mention_query(""), None);
        assert_eq!(active_at_mention_query("hello world"), None);
        assert_eq!(active_at_mention_query("@"), Some((0, String::new())));
        assert_eq!(active_at_mention_query("@Git"), Some((0, "git".into())));
        assert_eq!(active_at_mention_query("Ask @"), Some((4, String::new())));
        assert_eq!(
            active_at_mention_query("Ask @Rust-Rev"),
            Some((4, "rust-rev".into()))
        );
        assert_eq!(
            active_at_mention_query("Use (@lin"),
            Some((5, "lin".into()))
        );
        assert_eq!(
            active_at_mention_query("Use @skill1 and @ext_2"),
            Some((16, "ext_2".into()))
        );
        // UTF-8 byte offset verification ("你好 " = 7 bytes)
        let utf8_input = "你好 @Git";
        let (offset, prefix) = active_at_mention_query(utf8_input).unwrap();
        assert_eq!(offset, "你好 ".len());
        assert_eq!(&utf8_input[offset..], "@Git");
        assert_eq!(prefix, "git");

        // Trailing space/punctuation, emails, and double-@ must not trigger autocomplete.
        assert_eq!(active_at_mention_query("Ask @github "), None);
        assert_eq!(active_at_mention_query("Ask @github."), None);
        assert_eq!(active_at_mention_query("Email user@ex"), None);
        assert_eq!(active_at_mention_query("Email user@"), None);
        assert_eq!(active_at_mention_query("@@git"), None);

        // Smoke-check MentionCandidate & MentionKind construction and equality.
        let candidate = MentionCandidate {
            slug: "github".into(),
            title: "GitHub".into(),
            subtitle: "Extension tools".into(),
            kind: MentionKind::Extension,
        };
        assert_eq!(candidate.kind, MentionKind::Extension);
        assert_ne!(MentionKind::Skill, MentionKind::McpServer);
    }

    #[test]
    fn agent_tasks_persist_with_0600_and_enforce_cap_and_symlink_rejection() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("agent-tasks.json");
        let mut task = AgentTask::new("Refactor parser", "Clean up parsing", None, "Ollama");
        task.push_step(AgentStepKind::Prompt, "Goal", "Clean up parsing");
        let list = upsert_agent_task_at(&path, task.clone()).unwrap();
        assert_eq!(list.len(), 1);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        }
        assert_eq!(load_agent_tasks_at(&path).unwrap()[0].title, "Refactor parser");
        assert!(delete_agent_task_at(&path, &task.id).unwrap().is_empty());

        let many: Vec<AgentTask> = (0..110)
            .map(|i| AgentTask::new(&format!("Task {i}"), "g", None, "Local"))
            .collect();
        save_agent_tasks_at(&path, &many).unwrap();
        assert_eq!(load_agent_tasks_at(&path).unwrap().len(), MAX_AGENT_TASKS);

        #[cfg(unix)]
        {
            let link = dir.path().join("agent-tasks-link.json");
            std::os::unix::fs::symlink(&path, &link).unwrap();
            assert!(load_agent_tasks_at(&link).is_err());
        }
    }

    #[test]
    fn workspace_security_boundaries_block_secrets_system_dirs_and_traversal() {
        let ws = tempfile::tempdir().unwrap();
        let ws_path = ws.path();
        assert!(validate_workspace_dir(&ws_path.to_string_lossy()).is_ok());
        assert!(validate_workspace_dir("relative/path").is_err());
        assert!(validate_workspace_dir("/etc").is_err());
        if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
            let ssh = home.join(".ssh");
            if ssh.exists() {
                assert!(validate_workspace_dir(&ssh.to_string_lossy()).is_err());
            }
        }
        if let Some(xcast_dir) = crate::default_db_path().parent() {
            if xcast_dir.exists() {
                assert!(validate_workspace_dir(&xcast_dir.to_string_lossy()).is_err());
            }
        }

        assert!(validate_workspace_write_path(ws_path, "src/lib.rs").is_ok());
        assert!(validate_workspace_write_path(ws_path, "../escape.txt").is_err());
        assert!(validate_workspace_write_path(ws_path, "/tmp/abs.txt").is_err());
        assert!(validate_workspace_write_path(ws_path, ".env").is_err());
        assert!(validate_workspace_write_path(ws_path, ".env.local").is_err());
        assert!(validate_workspace_write_path(ws_path, "certs/server.key").is_err());

        #[cfg(unix)]
        {
            let outside = tempfile::tempdir().unwrap();
            let link = ws_path.join("link-out");
            std::os::unix::fs::symlink(outside.path(), &link).unwrap();
            assert!(validate_workspace_write_path(ws_path, "link-out/pwn.txt").is_err());
        }

        fs::write(ws_path.join("README.md"), "ok").unwrap();
        fs::write(ws_path.join(".env"), "SECRET=1").unwrap();
        fs::create_dir_all(ws_path.join(".git")).unwrap();
        fs::create_dir_all(ws_path.join("target")).unwrap();
        let snap = collect_workspace_snapshot(ws_path).unwrap();
        assert!(snap.contains("README.md"));
        assert!(!snap.contains(".env"));
        assert!(!snap.contains(".git"));
        assert!(!snap.contains("target"));
    }

    #[test]
    fn parse_approval_proposal_and_chat_handoff_work() {
        assert!(parse_agent_approval_proposal("Normal reply\n```rust\nfn main() {}\n```").is_none());
        let cmd = parse_agent_approval_proposal("Run:\n```xcast-command\ncargo test\n```").unwrap();
        assert_eq!(cmd.kind, ApprovalActionKind::RunShellCommand);
        assert_eq!(cmd.command_or_path, "cargo test");

        let wr = parse_agent_approval_proposal("Write:\n```xcast-write path=\"notes.md\"\nhello\n```").unwrap();
        assert_eq!(wr.kind, ApprovalActionKind::WriteFile);
        assert_eq!(wr.command_or_path, "notes.md");
        assert_eq!(wr.content_preview.as_deref(), Some("hello"));

        let chat = crate::ai_history::Conversation {
            id: "chat-1".into(),
            title: "Debug build".into(),
            messages: vec![crate::ai_history::Message {
                role: "user".into(),
                content: "Fix clippy warnings".into(),
            }],
            ..Default::default()
        };
        let handed = task_from_chat_handoff(&chat, None, "Claude Code CLI");
        assert_eq!(handed.source_chat_id.as_deref(), Some("chat-1"));
        assert_eq!(handed.title, "Debug build");
        assert_eq!(handed.goal, "Fix clippy warnings");
        assert_eq!(handed.steps.len(), 1);
    }
}
