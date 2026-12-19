//! Hardened Model Context Protocol (MCP) client for stdio and HTTP/Streamable HTTP servers
//! with explicit per-(server, tool) approval storage (`mcp-approvals.json`).
use anyhow::{bail, ensure, Context, Result};
use reqwest::{blocking::Client, header::CONTENT_TYPE};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashSet},
    fs,
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::mpsc,
    time::{Duration, Instant},
};

const MAX_STORE_BYTES: usize = 512 * 1024;
const MAX_RPC_FRAME_BYTES: usize = 512 * 1024;
pub const MAX_TOOL_OUTPUT_BYTES: usize = 32_000;
const MAX_DISCOVERED_TOOLS_PER_SERVER: usize = 128;

pub const MAX_ELICITATION_FIELDS: usize = 16;
pub const MAX_ELICITATION_MESSAGE_CHARS: usize = 1024;
pub const MAX_ELICITATION_FIELD_NAME_CHARS: usize = 64;
pub const MAX_ELICITATION_LABEL_CHARS: usize = 128;
pub const MAX_ELICITATION_DESCRIPTION_CHARS: usize = 512;
pub const MAX_ELICITATION_ENUM_OPTIONS: usize = 32;
pub const MAX_ELICITATION_ENUM_VALUE_CHARS: usize = 128;
pub const MAX_ELICITATION_STRING_RESPONSE_CHARS: usize = 4096;
pub const MAX_ELICITATION_ROUNDS_PER_CALL: usize = 4;

const FORBIDDEN_ENV_KEYS: &[&str] = &[
    "LD_PRELOAD",
    "LD_LIBRARY_PATH",
    "DYLD_INSERT_LIBRARIES",
    "DYLD_LIBRARY_PATH",
    "DYLD_FRAMEWORK_PATH",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpServerConfig {
    pub name: String,
    pub transport: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing)]
    pub source: Option<String>,
}

impl McpServerConfig {
    pub fn from_registry_value(source: Option<&Path>, value: &Value) -> Result<Self> {
        let mut config: Self =
            serde_json::from_value(value.clone()).context("Invalid MCP server registry entry")?;
        config.source = source.map(|p| p.to_string_lossy().into_owned());
        validate_server(&config)?;
        Ok(config)
    }

    pub fn to_registry_value(&self) -> Result<Value> {
        validate_server(self)?;
        match self.transport.as_str() {
            "stdio" => Ok(json!({
                "name": self.name,
                "transport": "stdio",
                "command": self.command.clone().unwrap_or_default(),
                "args": self.args,
                "env": self.env,
                "description": self.description,
            })),
            "http" | "streamable_http" | "sse" => Ok(json!({
                "name": self.name,
                "transport": self.transport,
                "url": self.url.clone().unwrap_or_default(),
                "headers": self.headers,
                "description": self.description,
            })),
            other => bail!("Unsupported MCP transport: {other}"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct McpToolInfo {
    pub server_name: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub input_schema: Value,
}

#[derive(Debug, Clone)]
pub struct BoundMcpTool {
    pub function_name: String,
    pub server: McpServerConfig,
    pub tool: McpToolInfo,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolCallRecord {
    pub tool_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server_name: Option<String>,
    #[serde(default)]
    pub arguments_summary: String,
    #[serde(default)]
    pub result_excerpt: String,
    #[serde(default)]
    pub is_error: bool,
    #[serde(default)]
    pub duration_ms: u64,
    #[serde(default)]
    pub timestamp_unix: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct McpApprovalStore {
    #[serde(default)]
    pub approved: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    pub cached_tools: BTreeMap<String, Vec<McpToolInfo>>,
}

pub fn user_servers_path() -> PathBuf {
    crate::default_db_path().with_file_name("mcp-servers.json")
}

pub fn approvals_path() -> PathBuf {
    crate::default_db_path().with_file_name("mcp-approvals.json")
}

pub fn validate_server(server: &McpServerConfig) -> Result<()> {
    let name = server.name.trim();
    ensure!(
        !name.is_empty() && name.len() <= 128 && !name.chars().any(char::is_control),
        "MCP server name must be 1–128 non-control characters"
    );
    if let Some(desc) = &server.description {
        ensure!(
            desc.len() <= 512 && !desc.chars().any(char::is_control),
            "Invalid MCP server description"
        );
    }
    match server.transport.as_str() {
        "stdio" => {
            let cmd = server
                .command
                .as_deref()
                .map(str::trim)
                .context("stdio MCP server command is required")?;
            ensure!(
                !cmd.is_empty() && cmd.len() <= 1024 && !cmd.chars().any(char::is_control),
                "Invalid stdio MCP command"
            );
            ensure!(server.args.len() <= 32, "Too many MCP arguments (max 32)");
            for arg in &server.args {
                ensure!(
                    arg.len() <= 4096 && !arg.contains('\0'),
                    "Invalid MCP stdio argument"
                );
            }
            ensure!(
                server.env.len() <= 32,
                "Too many MCP environment variables (max 32)"
            );
            for (k, v) in &server.env {
                ensure!(
                    !k.is_empty()
                        && k.len() <= 128
                        && !k.contains('=')
                        && !k.chars().any(char::is_control),
                    "Invalid MCP environment variable name"
                );
                ensure!(
                    !FORBIDDEN_ENV_KEYS
                        .iter()
                        .any(|blocked| k.eq_ignore_ascii_case(blocked)),
                    "Forbidden loader override environment variable: {k}"
                );
                ensure!(
                    v.len() <= 4096 && !v.contains('\0'),
                    "Invalid MCP environment variable value"
                );
            }
        }
        "http" | "streamable_http" | "sse" => {
            let raw_url = server
                .url
                .as_deref()
                .map(str::trim)
                .context("HTTP MCP server URL is required")?;
            crate::ai::origin(raw_url).context("MCP URL must use HTTPS or loopback HTTP without credentials, query, or fragment")?;
            ensure!(server.headers.len() <= 16, "Too many MCP headers (max 16)");
            for (k, v) in &server.headers {
                ensure!(
                    !k.is_empty()
                        && k.len() <= 128
                        && !k.chars().any(char::is_control)
                        && !k.eq_ignore_ascii_case("host")
                        && !k.eq_ignore_ascii_case("content-length"),
                    "Invalid MCP header name"
                );
                ensure!(
                    v.len() <= 4096 && !v.chars().any(|c| matches!(c, '\r' | '\n' | '\0')),
                    "Invalid MCP header value"
                );
            }
        }
        other => bail!("Unsupported MCP transport: {other}"),
    }
    Ok(())
}

pub fn load_user_servers_at(path: &Path) -> Result<Vec<McpServerConfig>> {
    let Some(values) =
        crate::ai::read_private_json_at::<Vec<Value>>(path, MAX_STORE_BYTES, "MCP servers")?
    else {
        return Ok(Vec::new());
    };
    ensure!(values.len() <= 64, "Too many user MCP servers (max 64)");
    values
        .iter()
        .map(|val| McpServerConfig::from_registry_value(Some(path), val))
        .collect()
}

pub fn save_user_servers_at(path: &Path, servers: &[McpServerConfig]) -> Result<()> {
    ensure!(servers.len() <= 64, "Too many user MCP servers (max 64)");
    let mut seen = HashSet::new();
    let mut raw = Vec::with_capacity(servers.len());
    for server in servers {
        ensure!(seen.insert(server.name.as_str()), "Duplicate MCP server name");
        raw.push(server.to_registry_value()?);
    }
    crate::ai::write_private_json_at(path, &raw, MAX_STORE_BYTES, "MCP servers")
}

pub fn upsert_user_server_at(path: &Path, server: McpServerConfig) -> Result<Vec<McpServerConfig>> {
    validate_server(&server)?;
    let mut servers = load_user_servers_at(path)?;
    if let Some(existing) = servers.iter_mut().find(|s| s.name == server.name) {
        *existing = server;
    } else {
        servers.push(server);
    }
    save_user_servers_at(path, &servers)?;
    Ok(servers)
}

pub fn remove_user_server_at(path: &Path, name: &str) -> Result<usize> {
    if !path.exists() {
        return Ok(0);
    }
    let mut servers = load_user_servers_at(path)?;
    let before = servers.len();
    servers.retain(|s| s.name != name);
    let removed = before.saturating_sub(servers.len());
    if removed > 0 {
        save_user_servers_at(path, &servers)?;
    }
    Ok(removed)
}

pub fn load_all_servers(data_dir: &Path) -> Result<Vec<McpServerConfig>> {
    let mut servers = load_user_servers_at(&data_dir.join("mcp-servers.json"))?;
    let ext_root = data_dir.join("extensions");
    if ext_root.is_dir() {
        let mut dirs = std::fs::read_dir(&ext_root)?
            .filter_map(|e| e.ok().map(|entry| entry.path()))
            .collect::<Vec<_>>();
        dirs.sort();
        for dir in dirs {
            let reg_path = dir.join("mcp-servers.json");
            if !reg_path.is_file() {
                continue;
            }
            let bytes = std::fs::read(&reg_path)?;
            if bytes.len() > MAX_STORE_BYTES {
                continue;
            }
            if let Ok(items) = serde_json::from_slice::<Vec<Value>>(&bytes) {
                for val in items {
                    if let Ok(cfg) = McpServerConfig::from_registry_value(Some(&reg_path), &val) {
                        servers.push(cfg);
                    }
                }
            }
        }
    }
    Ok(servers)
}

pub fn load_approvals_at(path: &Path) -> Result<McpApprovalStore> {
    Ok(
        crate::ai::read_private_json_at::<McpApprovalStore>(path, MAX_STORE_BYTES, "MCP approvals")?
            .unwrap_or_default(),
    )
}

pub fn save_approvals_at(path: &Path, store: &McpApprovalStore) -> Result<()> {
    crate::ai::write_private_json_at(path, store, MAX_STORE_BYTES, "MCP approvals")
}

pub fn load_approvals() -> Result<McpApprovalStore> {
    load_approvals_at(&approvals_path())
}

pub fn is_tool_approved(store: &McpApprovalStore, server_name: &str, tool_name: &str) -> bool {
    store
        .approved
        .get(server_name)
        .is_some_and(|list| list.iter().any(|item| item == tool_name))
}

pub fn approve_tool_at(path: &Path, server_name: &str, tool_name: &str) -> Result<McpApprovalStore> {
    let mut store = load_approvals_at(path)?;
    let list = store.approved.entry(server_name.to_owned()).or_default();
    if !list.iter().any(|t| t == tool_name) {
        list.push(tool_name.to_owned());
        list.sort();
    }
    save_approvals_at(path, &store)?;
    Ok(store)
}

pub fn revoke_tool_at(path: &Path, server_name: &str, tool_name: &str) -> Result<McpApprovalStore> {
    let mut store = load_approvals_at(path)?;
    if let Some(list) = store.approved.get_mut(server_name) {
        list.retain(|t| t != tool_name);
        if list.is_empty() {
            store.approved.remove(server_name);
        }
    }
    save_approvals_at(path, &store)?;
    Ok(store)
}

pub fn revoke_server_at(path: &Path, server_name: &str) -> Result<McpApprovalStore> {
    let mut store = load_approvals_at(path)?;
    store.approved.remove(server_name);
    save_approvals_at(path, &store)?;
    Ok(store)
}

pub fn cache_discovered_tools_at(
    path: &Path,
    server_name: &str,
    tools: Vec<McpToolInfo>,
) -> Result<McpApprovalStore> {
    let mut store = load_approvals_at(path)?;
    store.cached_tools.insert(
        server_name.to_owned(),
        tools.into_iter().take(MAX_DISCOVERED_TOOLS_PER_SERVER).collect(),
    );
    save_approvals_at(path, &store)?;
    Ok(store)
}

pub fn approve_tool(server_name: &str, tool_name: &str) -> Result<McpApprovalStore> {
    approve_tool_at(&approvals_path(), server_name, tool_name)
}

pub fn revoke_tool(server_name: &str, tool_name: &str) -> Result<McpApprovalStore> {
    revoke_tool_at(&approvals_path(), server_name, tool_name)
}

pub fn revoke_server(server_name: &str) -> Result<McpApprovalStore> {
    revoke_server_at(&approvals_path(), server_name)
}

pub fn cache_discovered_tools(
    server_name: &str,
    tools: Vec<McpToolInfo>,
) -> Result<McpApprovalStore> {
    cache_discovered_tools_at(&approvals_path(), server_name, tools)
}

fn sanitize_slug(raw: &str, max_len: usize) -> String {
    let mut slug = raw
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' })
        .take(max_len)
        .collect::<String>();
    if slug.is_empty() {
        slug.push_str("tool");
    }
    slug
}

pub fn build_approved_bindings(
    servers: &[McpServerConfig],
    approvals: &McpApprovalStore,
    allowed_servers: Option<&[String]>,
) -> Vec<BoundMcpTool> {
    let mut out = Vec::new();
    let mut used_names = HashSet::new();
    for server in servers {
        if let Some(allowed) = allowed_servers {
            if !allowed.iter().any(|s| s == &server.name) {
                continue;
            }
        }
        let Some(cached) = approvals.cached_tools.get(&server.name) else {
            continue;
        };
        for tool in cached {
            if !is_tool_approved(approvals, &server.name, &tool.name) {
                continue;
            }
            let base = format!(
                "mcp__{}__{}",
                sanitize_slug(&server.name, 20),
                sanitize_slug(&tool.name, 30)
            );
            let mut fn_name = base.chars().take(64).collect::<String>();
            let mut suffix = 2usize;
            while !used_names.insert(fn_name.clone()) {
                let tail = format!("_{suffix}");
                let keep = 64usize.saturating_sub(tail.len());
                fn_name = format!("{}{tail}", base.chars().take(keep).collect::<String>());
                suffix += 1;
            }
            out.push(BoundMcpTool {
                function_name: fn_name,
                server: server.clone(),
                tool: tool.clone(),
            });
        }
    }
    out
}

pub fn normalize_input_schema(schema: Value) -> Value {
    let mut obj = match schema {
        Value::Object(map) => map,
        _ => serde_json::Map::new(),
    };
    obj.entry("type".to_owned())
        .or_insert_with(|| json!("object"));
    if !obj.contains_key("properties") {
        obj.insert("properties".to_owned(), json!({}));
    }
    Value::Object(obj)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ElicitationEnumOption {
    pub value: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ElicitationFieldKind {
    String {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        min_length: Option<usize>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_length: Option<usize>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        format: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        default: Option<String>,
    },
    Number {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        minimum: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        maximum: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        default: Option<f64>,
    },
    Integer {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        minimum: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        maximum: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        default: Option<i64>,
    },
    Boolean {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        default: Option<bool>,
    },
    Enum {
        options: Vec<ElicitationEnumOption>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        default: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ElicitationSensitivityWarning {
    pub matched_category: String,
    pub warning_message: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ElicitationField {
    pub name: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub required: bool,
    pub kind: ElicitationFieldKind,
    #[serde(default)]
    pub sensitive: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sensitivity_warning: Option<ElicitationSensitivityWarning>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ElicitationRequest {
    pub server_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_name: Option<String>,
    pub message: String,
    pub fields: Vec<ElicitationField>,
    #[serde(default)]
    pub has_sensitive_fields: bool,
    pub untrusted_source_warning: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ElicitationAction {
    Accept,
    Decline,
    Cancel,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ElicitationResponse {
    pub action: ElicitationAction,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<BTreeMap<String, Value>>,
}

impl ElicitationResponse {
    pub fn accept(content: BTreeMap<String, Value>) -> Self {
        Self {
            action: ElicitationAction::Accept,
            content: Some(content),
        }
    }

    pub fn decline() -> Self {
        Self {
            action: ElicitationAction::Decline,
            content: None,
        }
    }

    pub fn cancel() -> Self {
        Self {
            action: ElicitationAction::Cancel,
            content: None,
        }
    }
}

pub type ElicitationHandler<'a> = &'a dyn Fn(&ElicitationRequest) -> Result<ElicitationResponse>;

fn contains_forbidden_schema_reference(value: &Value, depth: usize) -> bool {
    if depth > 8 {
        return true;
    }
    match value {
        Value::Object(map) => {
            for (k, v) in map {
                if matches!(
                    k.as_str(),
                    "$ref" | "$dynamicRef" | "$recursiveRef" | "$defs" | "definitions"
                ) {
                    return true;
                }
                if contains_forbidden_schema_reference(v, depth + 1) {
                    return true;
                }
            }
            false
        }
        Value::Array(items) => items
            .iter()
            .any(|item| contains_forbidden_schema_reference(item, depth + 1)),
        _ => false,
    }
}

fn split_identifier_tokens(input: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut cur = String::new();
    let chars: Vec<char> = input.chars().collect();
    for (idx, &ch) in chars.iter().enumerate() {
        if !ch.is_ascii_alphanumeric() {
            if !cur.is_empty() {
                tokens.push(std::mem::take(&mut cur).to_ascii_lowercase());
            }
            continue;
        }
        if ch.is_ascii_uppercase() && !cur.is_empty() {
            let prev = chars[idx - 1];
            let next_is_lower = chars
                .get(idx + 1)
                .is_some_and(|next| next.is_ascii_lowercase());
            if prev.is_ascii_lowercase()
                || prev.is_ascii_digit()
                || (prev.is_ascii_uppercase() && next_is_lower)
            {
                tokens.push(std::mem::take(&mut cur).to_ascii_lowercase());
            }
        }
        cur.push(ch);
    }
    if !cur.is_empty() {
        tokens.push(cur.to_ascii_lowercase());
    }
    tokens
}

pub fn detect_sensitive_elicitation_field(
    field_name: &str,
    label: &str,
) -> Option<ElicitationSensitivityWarning> {
    for source in [field_name, label] {
        let tokens = split_identifier_tokens(source);
        if tokens.is_empty() {
            continue;
        }
        let bigrams: Vec<String> = tokens
            .windows(2)
            .map(|w| format!("{}_{}", w[0], w[1]))
            .collect();

        let category = if tokens.iter().any(|t| {
            matches!(t.as_str(), "password" | "passwd" | "passphrase" | "pwd")
                || t.contains("password")
                || t.contains("passwd")
                || t.contains("passphrase")
        }) {
            Some("password")
        } else if bigrams
            .iter()
            .any(|b| matches!(b.as_str(), "api_key" | "access_key" | "auth_key"))
            || tokens
                .iter()
                .any(|t| t == "apikey" || t.contains("apikey"))
        {
            Some("api_key")
        } else if tokens.iter().any(|t| {
            matches!(t.as_str(), "secret" | "secrets") || t.contains("secret")
        }) || bigrams
            .iter()
            .any(|b| matches!(b.as_str(), "private_key" | "seed_phrase" | "recovery_phrase"))
        {
            Some("secret")
        } else if tokens.iter().any(|t| {
            matches!(t.as_str(), "token" | "tokens" | "jwt" | "bearer")
                || t.ends_with("token")
                || t.ends_with("tokens")
        }) {
            Some("token")
        } else if bigrams
            .iter()
            .any(|b| matches!(b.as_str(), "credit_card" | "debit_card" | "card_number"))
            || tokens.iter().any(|t| {
                matches!(t.as_str(), "creditcard" | "cvv" | "cvc" | "ccv")
                    || t.contains("creditcard")
            })
        {
            Some("credit_card")
        } else if tokens.iter().any(|t| t == "ssn")
            || bigrams
                .iter()
                .any(|b| matches!(b.as_str(), "social_security" | "tax_id"))
        {
            Some("ssn")
        } else {
            None
        };

        if let Some(cat) = category {
            return Some(ElicitationSensitivityWarning {
                matched_category: cat.to_owned(),
                warning_message: format!(
                    "Warning: Untrusted MCP field '{field_name}' looks like a sensitive credential or personal identifier ({cat}). Do not enter secrets, passwords, tokens, API keys, payment cards, or SSNs unless you fully trust this server."
                ),
            });
        }
    }
    None
}

fn ensure_safe_elicitation_text(
    text: &str,
    max_chars: usize,
    allow_newlines: bool,
    what: &str,
) -> Result<()> {
    ensure!(
        text.chars().count() <= max_chars,
        "{what} exceeds {max_chars} characters"
    );
    let has_forbidden_ctrl = text.chars().any(|c| {
        if allow_newlines {
            c.is_control() && !matches!(c, '\n' | '\t')
        } else {
            c.is_control()
        }
    });
    ensure!(!has_forbidden_ctrl, "{what} contains forbidden control characters");
    Ok(())
}

/// Parses and strictly validates an untrusted MCP server's `elicitation/create` params.
/// Only flat primitive field schemas (`string`, `number`, `integer`, `boolean`, `enum`)
/// are accepted; nested objects, arrays, and `$ref` references are rejected.
pub fn parse_and_validate_elicitation_request(
    server_name: &str,
    tool_name: Option<&str>,
    params: &Value,
) -> Result<ElicitationRequest> {
    let params_obj = params
        .as_object()
        .context("MCP elicitation/create params must be a JSON object")?;
    let message = params_obj
        .get("message")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .context("MCP elicitation/create requires a non-empty message")?;
    ensure_safe_elicitation_text(message, MAX_ELICITATION_MESSAGE_CHARS, true, "Elicitation message")?;

    let schema = params_obj
        .get("requestedSchema")
        .context("MCP elicitation/create requires requestedSchema")?;
    ensure!(
        !contains_forbidden_schema_reference(schema, 0),
        "MCP elicitation schema must not contain $ref, $defs, definitions, or excessive nesting"
    );
    let schema_obj = schema
        .as_object()
        .context("MCP elicitation requestedSchema must be a JSON object")?;
    ensure!(
        schema_obj.get("type").and_then(Value::as_str) == Some("object"),
        "MCP elicitation requestedSchema.type must be \"object\""
    );
    for forbidden_root_key in [
        "allOf",
        "anyOf",
        "oneOf",
        "not",
        "patternProperties",
        "dependentSchemas",
        "if",
        "then",
        "else",
        "items",
    ] {
        ensure!(
            !schema_obj.contains_key(forbidden_root_key),
            "MCP elicitation requestedSchema forbids '{forbidden_root_key}'"
        );
    }
    if let Some(addl) = schema_obj.get("additionalProperties") {
        ensure!(
            addl.is_boolean(),
            "MCP elicitation additionalProperties must be a boolean if present"
        );
    }

    let props = schema_obj
        .get("properties")
        .and_then(Value::as_object)
        .context("MCP elicitation requestedSchema.properties must be an object")?;
    ensure!(
        props.len() <= MAX_ELICITATION_FIELDS,
        "MCP elicitation schema exceeds maximum of {MAX_ELICITATION_FIELDS} fields"
    );

    let mut required_set = HashSet::new();
    if let Some(req_val) = schema_obj.get("required") {
        let req_arr = req_val
            .as_array()
            .context("MCP elicitation required must be an array of field names")?;
        ensure!(
            req_arr.len() <= MAX_ELICITATION_FIELDS,
            "MCP elicitation required list exceeds maximum field count"
        );
        for item in req_arr {
            let name = item
                .as_str()
                .context("MCP elicitation required entries must be strings")?;
            ensure!(
                props.contains_key(name),
                "MCP elicitation required field '{name}' is missing from properties"
            );
            required_set.insert(name.to_owned());
        }
    }

    let mut fields = Vec::with_capacity(props.len());
    let mut has_sensitive_fields = false;

    for (field_name, prop_val) in props {
        ensure!(
            !field_name.is_empty()
                && field_name.chars().count() <= MAX_ELICITATION_FIELD_NAME_CHARS
                && !field_name.chars().any(|c| c.is_control() || c.is_whitespace()),
            "Invalid MCP elicitation field name '{field_name}'"
        );
        let prop = prop_val
            .as_object()
            .with_context(|| format!("Elicitation field '{field_name}' schema must be an object"))?;

        for forbidden_prop_key in [
            "properties",
            "items",
            "prefixItems",
            "additionalProperties",
            "patternProperties",
            "allOf",
            "anyOf",
            "oneOf",
            "not",
            "if",
            "then",
            "else",
            "dependentSchemas",
        ] {
            ensure!(
                !prop.contains_key(forbidden_prop_key),
                "Elicitation field '{field_name}' forbids nested/composite keyword '{forbidden_prop_key}'"
            );
        }

        let label = match prop.get("title") {
            None | Some(Value::Null) => field_name.clone(),
            Some(Value::String(s)) => {
                let t = s.trim();
                ensure!(!t.is_empty(), "Elicitation field '{field_name}' title must not be empty");
                ensure_safe_elicitation_text(t, MAX_ELICITATION_LABEL_CHARS, false, "Elicitation field title")?;
                t.to_owned()
            }
            Some(_) => bail!("Elicitation field '{field_name}' title must be a string"),
        };

        let description = match prop.get("description") {
            None | Some(Value::Null) => None,
            Some(Value::String(s)) => {
                let t = s.trim();
                ensure_safe_elicitation_text(
                    t,
                    MAX_ELICITATION_DESCRIPTION_CHARS,
                    true,
                    "Elicitation field description",
                )?;
                (!t.is_empty()).then(|| t.to_owned())
            }
            Some(_) => bail!("Elicitation field '{field_name}' description must be a string"),
        };

        let raw_type = match prop.get("type") {
            Some(Value::String(s)) => Some(s.as_str()),
            None => None,
            Some(_) => bail!("Elicitation field '{field_name}' type must be a primitive string"),
        };

        let has_enum = prop.contains_key("enum");
        let kind = if has_enum {
            ensure!(
                matches!(raw_type, None | Some("string") | Some("enum")),
                "Elicitation enum field '{field_name}' must use string or enum type"
            );
            let enum_arr = prop
                .get("enum")
                .and_then(Value::as_array)
                .with_context(|| format!("Elicitation field '{field_name}' enum must be an array"))?;
            ensure!(
                !enum_arr.is_empty() && enum_arr.len() <= MAX_ELICITATION_ENUM_OPTIONS,
                "Elicitation field '{field_name}' enum must have 1–{MAX_ELICITATION_ENUM_OPTIONS} options"
            );
            let enum_names = match prop.get("enumNames") {
                None | Some(Value::Null) => None,
                Some(Value::Array(arr)) => {
                    ensure!(
                        arr.len() == enum_arr.len(),
                        "Elicitation field '{field_name}' enumNames length must match enum"
                    );
                    let mut labels = Vec::with_capacity(arr.len());
                    for item in arr {
                        let s = item
                            .as_str()
                            .context("Elicitation enumNames entries must be strings")?;
                        ensure_safe_elicitation_text(
                            s,
                            MAX_ELICITATION_LABEL_CHARS,
                            false,
                            "Elicitation enum label",
                        )?;
                        labels.push(s.to_owned());
                    }
                    Some(labels)
                }
                Some(_) => bail!("Elicitation field '{field_name}' enumNames must be an array"),
            };

            let mut options = Vec::with_capacity(enum_arr.len());
            let mut seen_vals = HashSet::new();
            for (idx, item) in enum_arr.iter().enumerate() {
                let val = item
                    .as_str()
                    .with_context(|| format!("Elicitation field '{field_name}' enum options must be strings"))?;
                ensure!(
                    !val.is_empty(),
                    "Elicitation field '{field_name}' enum option must not be empty"
                );
                ensure_safe_elicitation_text(
                    val,
                    MAX_ELICITATION_ENUM_VALUE_CHARS,
                    false,
                    "Elicitation enum option",
                )?;
                ensure!(
                    seen_vals.insert(val.to_owned()),
                    "Duplicate enum option '{val}' in elicitation field '{field_name}'"
                );
                options.push(ElicitationEnumOption {
                    value: val.to_owned(),
                    label: enum_names.as_ref().map(|names| names[idx].clone()),
                });
            }

            let default = match prop.get("default") {
                None | Some(Value::Null) => None,
                Some(Value::String(s)) => {
                    ensure!(
                        seen_vals.contains(s.as_str()),
                        "Elicitation enum field '{field_name}' default must be in enum options"
                    );
                    Some(s.clone())
                }
                Some(_) => bail!("Elicitation enum field '{field_name}' default must be a string"),
            };

            ElicitationFieldKind::Enum { options, default }
        } else {
            match raw_type {
                Some("string") => {
                    let min_length = match prop.get("minLength") {
                        None | Some(Value::Null) => None,
                        Some(v) => {
                            let n = v.as_u64().context("minLength must be a non-negative integer")? as usize;
                            ensure!(n <= MAX_ELICITATION_STRING_RESPONSE_CHARS, "minLength exceeds max response length");
                            Some(n)
                        }
                    };
                    let max_length = match prop.get("maxLength") {
                        None | Some(Value::Null) => None,
                        Some(v) => {
                            let n = v.as_u64().context("maxLength must be a non-negative integer")? as usize;
                            ensure!(n <= MAX_ELICITATION_STRING_RESPONSE_CHARS, "maxLength exceeds max response length");
                            Some(n)
                        }
                    };
                    if let (Some(lo), Some(hi)) = (min_length, max_length) {
                        ensure!(lo <= hi, "minLength must be <= maxLength");
                    }
                    let format = match prop.get("format") {
                        None | Some(Value::Null) => None,
                        Some(Value::String(f)) => {
                            ensure!(
                                matches!(f.as_str(), "email" | "uri" | "date" | "date-time"),
                                "Unsupported string format '{f}' in elicitation field '{field_name}'"
                            );
                            Some(f.clone())
                        }
                        Some(_) => bail!("Elicitation string format must be a string"),
                    };
                    let default = match prop.get("default") {
                        None | Some(Value::Null) => None,
                        Some(Value::String(s)) => {
                            ensure_safe_elicitation_text(
                                s,
                                max_length.unwrap_or(MAX_ELICITATION_STRING_RESPONSE_CHARS),
                                true,
                                "Elicitation string default",
                            )?;
                            Some(s.clone())
                        }
                        Some(_) => bail!("Elicitation string default must be a string"),
                    };
                    ElicitationFieldKind::String {
                        min_length,
                        max_length,
                        format,
                        default,
                    }
                }
                Some("number") => {
                    let minimum = match prop.get("minimum") {
                        None | Some(Value::Null) => None,
                        Some(v) => {
                            let n = v.as_f64().filter(|n| n.is_finite()).context("minimum must be a finite number")?;
                            Some(n)
                        }
                    };
                    let maximum = match prop.get("maximum") {
                        None | Some(Value::Null) => None,
                        Some(v) => {
                            let n = v.as_f64().filter(|n| n.is_finite()).context("maximum must be a finite number")?;
                            Some(n)
                        }
                    };
                    if let (Some(lo), Some(hi)) = (minimum, maximum) {
                        ensure!(lo <= hi, "minimum must be <= maximum");
                    }
                    let default = match prop.get("default") {
                        None | Some(Value::Null) => None,
                        Some(v) => {
                            let n = v.as_f64().filter(|n| n.is_finite()).context("number default must be finite")?;
                            if let Some(lo) = minimum {
                                ensure!(n >= lo, "number default below minimum");
                            }
                            if let Some(hi) = maximum {
                                ensure!(n <= hi, "number default above maximum");
                            }
                            Some(n)
                        }
                    };
                    ElicitationFieldKind::Number {
                        minimum,
                        maximum,
                        default,
                    }
                }
                Some("integer") => {
                    let minimum = match prop.get("minimum") {
                        None | Some(Value::Null) => None,
                        Some(v) => Some(v.as_i64().context("integer minimum must be an i64")?),
                    };
                    let maximum = match prop.get("maximum") {
                        None | Some(Value::Null) => None,
                        Some(v) => Some(v.as_i64().context("integer maximum must be an i64")?),
                    };
                    if let (Some(lo), Some(hi)) = (minimum, maximum) {
                        ensure!(lo <= hi, "integer minimum must be <= maximum");
                    }
                    let default = match prop.get("default") {
                        None | Some(Value::Null) => None,
                        Some(v) => {
                            let n = v.as_i64().context("integer default must be an i64")?;
                            if let Some(lo) = minimum {
                                ensure!(n >= lo, "integer default below minimum");
                            }
                            if let Some(hi) = maximum {
                                ensure!(n <= hi, "integer default above maximum");
                            }
                            Some(n)
                        }
                    };
                    ElicitationFieldKind::Integer {
                        minimum,
                        maximum,
                        default,
                    }
                }
                Some("boolean") => {
                    let default = match prop.get("default") {
                        None | Some(Value::Null) => None,
                        Some(Value::Bool(b)) => Some(*b),
                        Some(_) => bail!("boolean default must be a boolean"),
                    };
                    ElicitationFieldKind::Boolean { default }
                }
                Some(other) => {
                    bail!(
                        "Unsupported elicitation field type '{other}' for '{field_name}'; only flat primitive types (string, number, integer, boolean, enum) are allowed"
                    );
                }
                None => bail!("Elicitation field '{field_name}' is missing primitive type"),
            }
        };

        let sensitivity_warning = detect_sensitive_elicitation_field(field_name, &label);
        let sensitive = sensitivity_warning.is_some();
        if sensitive {
            has_sensitive_fields = true;
        }

        fields.push(ElicitationField {
            name: field_name.clone(),
            label,
            description,
            required: required_set.contains(field_name),
            kind,
            sensitive,
            sensitivity_warning,
        });
    }

    let untrusted_source_warning = if has_sensitive_fields {
        format!(
            "CAUTION — Untrusted MCP server '{server_name}' is requesting potentially sensitive credentials or personal data. Never enter passwords, API keys, tokens, payment cards, or SSNs unless you explicitly trust this server."
        )
    } else {
        format!(
            "Untrusted MCP server '{server_name}' is requesting user input. Review the prompt carefully before submitting."
        )
    };

    Ok(ElicitationRequest {
        server_name: server_name.to_owned(),
        tool_name: tool_name.map(str::to_owned),
        message: message.to_owned(),
        fields,
        has_sensitive_fields,
        untrusted_source_warning,
    })
}

/// Validates a user/host `ElicitationResponse` against the validated `ElicitationRequest`
/// and produces the wire JSON-RPC `result` object.
pub fn validate_elicitation_response(
    request: &ElicitationRequest,
    response: &ElicitationResponse,
) -> Result<Value> {
    match response.action {
        ElicitationAction::Decline => Ok(json!({ "action": "decline" })),
        ElicitationAction::Cancel => Ok(json!({ "action": "cancel" })),
        ElicitationAction::Accept => {
            let content = response.content.as_ref().cloned().unwrap_or_default();
            let field_map: BTreeMap<&str, &ElicitationField> = request
                .fields
                .iter()
                .map(|f| (f.name.as_str(), f))
                .collect();

            for key in content.keys() {
                ensure!(
                    field_map.contains_key(key.as_str()),
                    "Elicitation response contains unknown field '{key}'"
                );
            }
            for field in &request.fields {
                if field.required {
                    ensure!(
                        content.contains_key(&field.name),
                        "Elicitation response missing required field '{}'",
                        field.name
                    );
                }
            }

            let mut out = serde_json::Map::new();
            for (key, val) in &content {
                let field = field_map[key.as_str()];
                match &field.kind {
                    ElicitationFieldKind::String {
                        min_length,
                        max_length,
                        ..
                    } => {
                        let s = val
                            .as_str()
                            .with_context(|| format!("Field '{key}' must be a string"))?;
                        let char_len = s.chars().count();
                        let max_allowed = max_length
                            .unwrap_or(MAX_ELICITATION_STRING_RESPONSE_CHARS)
                            .min(MAX_ELICITATION_STRING_RESPONSE_CHARS);
                        ensure!(
                            char_len <= max_allowed,
                            "Field '{key}' exceeds max length {max_allowed}"
                        );
                        if let Some(lo) = min_length {
                            ensure!(char_len >= *lo, "Field '{key}' shorter than min length {lo}");
                        }
                        ensure!(!s.contains('\0'), "Field '{key}' contains NUL byte");
                    }
                    ElicitationFieldKind::Number {
                        minimum, maximum, ..
                    } => {
                        let n = val
                            .as_f64()
                            .filter(|n| n.is_finite())
                            .with_context(|| format!("Field '{key}' must be a finite number"))?;
                        if let Some(lo) = minimum {
                            ensure!(n >= *lo, "Field '{key}' below minimum {lo}");
                        }
                        if let Some(hi) = maximum {
                            ensure!(n <= *hi, "Field '{key}' above maximum {hi}");
                        }
                    }
                    ElicitationFieldKind::Integer {
                        minimum, maximum, ..
                    } => {
                        let n = val
                            .as_i64()
                            .with_context(|| format!("Field '{key}' must be an integer"))?;
                        if let Some(lo) = minimum {
                            ensure!(n >= *lo, "Field '{key}' below minimum {lo}");
                        }
                        if let Some(hi) = maximum {
                            ensure!(n <= *hi, "Field '{key}' above maximum {hi}");
                        }
                    }
                    ElicitationFieldKind::Boolean { .. } => {
                        ensure!(val.is_boolean(), "Field '{key}' must be a boolean");
                    }
                    ElicitationFieldKind::Enum { options, .. } => {
                        let s = val
                            .as_str()
                            .with_context(|| format!("Enum field '{key}' must be a string"))?;
                        ensure!(
                            options.iter().any(|opt| opt.value == s),
                            "Enum field '{key}' value '{s}' is not an allowed option"
                        );
                    }
                }
                out.insert(key.clone(), val.clone());
            }

            Ok(json!({
                "action": "accept",
                "content": Value::Object(out),
            }))
        }
    }
}

fn build_elicitation_reply_frame(
    server_name: &str,
    tool_name: &str,
    req_id: &Value,
    params: Option<&Value>,
    on_elicitation: Option<ElicitationHandler<'_>>,
) -> (Value, Option<anyhow::Error>) {
    let raw_params = params.cloned().unwrap_or(Value::Null);
    let parsed_req = match parse_and_validate_elicitation_request(server_name, Some(tool_name), &raw_params) {
        Ok(req) => req,
        Err(err) => {
            let reply = json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "error": {
                    "code": -32602,
                    "message": format!("Rejected invalid MCP elicitation schema: {err}"),
                }
            });
            return (reply, Some(err));
        }
    };

    let Some(handler) = on_elicitation else {
        let reply = json!({
            "jsonrpc": "2.0",
            "id": req_id,
            "error": {
                "code": -32601,
                "message": "Client does not support elicitation",
            }
        });
        return (reply, None);
    };

    match handler(&parsed_req) {
        Ok(resp) => match validate_elicitation_response(&parsed_req, &resp) {
            Ok(result_val) => (
                json!({
                    "jsonrpc": "2.0",
                    "id": req_id,
                    "result": result_val,
                }),
                None,
            ),
            Err(err) => (
                json!({
                    "jsonrpc": "2.0",
                    "id": req_id,
                    "result": { "action": "cancel" },
                }),
                Some(err),
            ),
        },
        Err(err) => (
            json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "result": { "action": "cancel" },
            }),
            Some(err),
        ),
    }
}

fn initialize_payload_with_capabilities(enable_elicitation: bool) -> Value {
    let capabilities = if enable_elicitation {
        json!({ "elicitation": {} })
    } else {
        json!({})
    };
    json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": {
            "protocolVersion": "2024-11-05",
            "capabilities": capabilities,
            "clientInfo": { "name": "XCast", "version": env!("CARGO_PKG_VERSION") }
        }
    })
}

fn initialized_notification() -> Value {
    json!({
        "jsonrpc": "2.0",
        "method": "notifications/initialized",
        "params": {}
    })
}

fn parse_tools_from_result(server_name: &str, result: &Value) -> Result<(Vec<McpToolInfo>, Option<String>)> {
    let arr = result["tools"]
        .as_array()
        .context("MCP tools/list missing tools array")?;
    let mut out = Vec::new();
    for item in arr.iter().take(MAX_DISCOVERED_TOOLS_PER_SERVER) {
        let Some(name) = item["name"].as_str().filter(|s| !s.trim().is_empty()) else {
            continue;
        };
        let description = item["description"].as_str().unwrap_or("").chars().take(512).collect();
        let schema = normalize_input_schema(
            item.get("inputSchema")
                .cloned()
                .unwrap_or_else(|| json!({"type": "object", "properties": {}})),
        );
        out.push(McpToolInfo {
            server_name: server_name.to_owned(),
            name: name.to_owned(),
            description,
            input_schema: schema,
        });
    }
    let next = result["nextCursor"].as_str().map(str::to_owned);
    Ok((out, next))
}

fn format_tool_call_result(result: &Value) -> (String, bool) {
    let is_error = result["isError"].as_bool().unwrap_or(false);
    let mut parts = Vec::new();
    if let Some(items) = result["content"].as_array() {
        for item in items {
            if let Some(text) = item["text"].as_str() {
                parts.push(text.to_owned());
            } else {
                parts.push(item.to_string());
            }
        }
    } else if !result.is_null() {
        parts.push(result.to_string());
    }
    let mut combined = parts.join("\n");
    if combined.len() > MAX_TOOL_OUTPUT_BYTES {
        let mut end = MAX_TOOL_OUTPUT_BYTES;
        while !combined.is_char_boundary(end) {
            end -= 1;
        }
        combined.truncate(end);
        combined.push_str("\n…[truncated]");
    }
    (combined, is_error)
}

fn extract_jsonrpc_result(frame: &Value) -> Result<&Value> {
    if let Some(err) = frame.get("error").filter(|v| !v.is_null()) {
        let msg = err["message"]
            .as_str()
            .unwrap_or("MCP server returned JSON-RPC error");
        bail!("MCP error: {msg}");
    }
    frame
        .get("result")
        .context("MCP JSON-RPC response missing result")
}

struct ChildReaper(Option<Child>);
impl Drop for ChildReaper {
    fn drop(&mut self) {
        if let Some(mut child) = self.0.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn read_bounded_line_bytes(reader: &mut impl BufRead, max_bytes: usize) -> Result<Option<String>> {
    let mut out = Vec::new();
    loop {
        let chunk = reader.fill_buf()?;
        if chunk.is_empty() {
            if out.is_empty() {
                return Ok(None);
            }
            break;
        }
        if let Some(pos) = chunk.iter().position(|&b| b == b'\n') {
            let take = pos + 1;
            ensure!(out.len() + take <= max_bytes, "MCP stdio frame exceeds 512 KiB");
            out.extend_from_slice(&chunk[..pos]);
            reader.consume(take);
            break;
        }
        ensure!(
            out.len() + chunk.len() <= max_bytes,
            "MCP stdio frame exceeds 512 KiB"
        );
        let len = chunk.len();
        out.extend_from_slice(chunk);
        reader.consume(len);
    }
    Ok(Some(String::from_utf8(out).context("MCP stdout is not valid UTF-8")?))
}

fn wait_for_rpc_id(rx: &mpsc::Receiver<Result<Value>>, expected_id: u64, deadline: Instant) -> Result<Value> {
    loop {
        let now = Instant::now();
        ensure!(now < deadline, "MCP server timed out waiting for response");
        let remaining = deadline.saturating_duration_since(now);
        match rx.recv_timeout(remaining) {
            Ok(Ok(frame)) => {
                if frame.get("method").is_none()
                    && frame.get("id").and_then(|v| v.as_u64()) == Some(expected_id)
                {
                    return Ok(frame);
                }
            }
            Ok(Err(err)) => return Err(err),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                bail!("MCP server timed out waiting for response")
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                bail!("MCP server closed stdout unexpectedly")
            }
        }
    }
}

fn wait_for_rpc_id_with_elicitation(
    stdin: &mut std::process::ChildStdin,
    rx: &mpsc::Receiver<Result<Value>>,
    expected_id: u64,
    deadline: Instant,
    server_name: &str,
    tool_name: &str,
    on_elicitation: Option<ElicitationHandler<'_>>,
) -> Result<Value> {
    let mut elicitation_rounds = 0usize;
    loop {
        let now = Instant::now();
        ensure!(now < deadline, "MCP server timed out waiting for response");
        let remaining = deadline.saturating_duration_since(now);
        match rx.recv_timeout(remaining) {
            Ok(Ok(frame)) => {
                if let Some(method) = frame.get("method").and_then(Value::as_str) {
                    if let Some(req_id) = frame
                        .get("id")
                        .filter(|v| v.is_string() || v.is_number())
                    {
                        if method == "elicitation/create" {
                            if elicitation_rounds >= MAX_ELICITATION_ROUNDS_PER_CALL {
                                let err_reply = json!({
                                    "jsonrpc": "2.0",
                                    "id": req_id,
                                    "error": {
                                        "code": -32603,
                                        "message": "Exceeded maximum elicitation requests per tool call",
                                    }
                                });
                                let _ = stdin.write_all(format!("{err_reply}\n").as_bytes());
                                let _ = stdin.flush();
                                bail!("MCP server exceeded maximum elicitation requests per tool call");
                            }
                            elicitation_rounds += 1;
                            let (reply, fatal_err) = build_elicitation_reply_frame(
                                server_name,
                                tool_name,
                                req_id,
                                frame.get("params"),
                                on_elicitation,
                            );
                            stdin.write_all(format!("{reply}\n").as_bytes())?;
                            stdin.flush()?;
                            if let Some(err) = fatal_err {
                                return Err(err);
                            }
                        } else {
                            let reply = json!({
                                "jsonrpc": "2.0",
                                "id": req_id,
                                "error": {
                                    "code": -32601,
                                    "message": format!("Unsupported server request method: {method}"),
                                }
                            });
                            stdin.write_all(format!("{reply}\n").as_bytes())?;
                            stdin.flush()?;
                        }
                    }
                    continue;
                }
                if frame.get("id").and_then(|v| v.as_u64()) == Some(expected_id) {
                    return Ok(frame);
                }
            }
            Ok(Err(err)) => return Err(err),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                bail!("MCP server timed out waiting for response")
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                bail!("MCP server closed stdout unexpectedly")
            }
        }
    }
}

fn with_stdio_session<T>(
    server: &McpServerConfig,
    timeout: Duration,
    enable_elicitation: bool,
    f: impl FnOnce(&mut std::process::ChildStdin, &mpsc::Receiver<Result<Value>>, Instant) -> Result<T>,
) -> Result<T> {
    validate_server(server)?;
    let cmd = server
        .command
        .as_deref()
        .context("stdio MCP command missing")?;
    let mut command = Command::new(cmd);
    command
        .args(&server.args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    for blocked in FORBIDDEN_ENV_KEYS {
        command.env_remove(blocked);
    }
    for (k, v) in &server.env {
        command.env(k, v);
    }
    let mut child = command.spawn().with_context(|| format!("Failed to spawn MCP server '{}'", server.name))?;
    let mut stdin = child.stdin.take().context("MCP stdin unavailable")?;
    let stdout = child.stdout.take().context("MCP stdout unavailable")?;
    let _reaper = ChildReaper(Some(child));

    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut reader = BufReader::new(stdout);
        loop {
            match read_bounded_line_bytes(&mut reader, MAX_RPC_FRAME_BYTES) {
                Ok(Some(line)) => {
                    let trimmed = line.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    if let Ok(val) = serde_json::from_str::<Value>(trimmed) {
                        if tx.send(Ok(val)).is_err() {
                            break;
                        }
                    }
                }
                Ok(None) => break,
                Err(err) => {
                    let _ = tx.send(Err(err));
                    break;
                }
            }
        }
    });

    let deadline = Instant::now() + timeout;
    let init_line = format!("{}\n", initialize_payload_with_capabilities(enable_elicitation));
    stdin.write_all(init_line.as_bytes())?;
    stdin.flush()?;
    let init_resp = wait_for_rpc_id(&rx, 1, deadline)?;
    extract_jsonrpc_result(&init_resp)?;

    let notify_line = format!("{}\n", initialized_notification());
    stdin.write_all(notify_line.as_bytes())?;
    stdin.flush()?;

    f(&mut stdin, &rx, deadline)
}

fn http_rpc_post(
    client: &Client,
    server: &McpServerConfig,
    session_id: Option<&str>,
    payload: &Value,
    expected_id: Option<u64>,
) -> Result<(Option<Value>, Option<String>)> {
    http_rpc_post_with_elicitation(client, server, session_id, payload, expected_id, None, None)
}

fn http_rpc_post_with_elicitation(
    client: &Client,
    server: &McpServerConfig,
    session_id: Option<&str>,
    payload: &Value,
    expected_id: Option<u64>,
    tool_name: Option<&str>,
    on_elicitation: Option<ElicitationHandler<'_>>,
) -> Result<(Option<Value>, Option<String>)> {
    let url = server.url.as_deref().context("MCP URL missing")?;
    let mut req = client
        .post(url)
        .header(CONTENT_TYPE, "application/json")
        .header("Accept", "application/json, text/event-stream")
        .json(payload);
    for (k, v) in &server.headers {
        req = req.header(k.as_str(), v.as_str());
    }
    let has_auth_header = server
        .headers
        .keys()
        .any(|k| k.eq_ignore_ascii_case("authorization"));
    if !has_auth_header {
        if let Some(token) = oauth_bearer_for_default_path(&server.name) {
            req = req.bearer_auth(token);
        }
    }
    if let Some(sid) = session_id {
        req = req.header("Mcp-Session-Id", sid);
    }
    let mut resp = req.send().context("MCP HTTP connection failed")?;
    ensure!(
        resp.status().is_success(),
        "MCP server returned HTTP {}",
        resp.status().as_u16()
    );
    let new_sid = resp
        .headers()
        .get("mcp-session-id")
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let content_type = resp
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();

    if content_type.starts_with("text/event-stream") {
        let effective_sid = new_sid.as_deref().or(session_id);
        let mut reader = BufReader::new(resp);
        let mut total_bytes = 0usize;
        let mut data_buf = String::new();
        let mut last_obj = None;
        let mut elicitation_rounds = 0usize;
        let tool_label = tool_name.unwrap_or("");

        loop {
            let line_opt = read_bounded_line_bytes(
                &mut reader,
                MAX_RPC_FRAME_BYTES.saturating_sub(total_bytes).max(1),
            )?;
            let is_eof = line_opt.is_none();
            let line = line_opt.unwrap_or_default();
            if !is_eof {
                total_bytes = total_bytes.saturating_add(line.len() + 1);
                ensure!(
                    total_bytes <= MAX_RPC_FRAME_BYTES,
                    "MCP HTTP SSE response exceeds 512 KiB"
                );
            }
            let trimmed = line.trim_end_matches('\r');
            if trimmed.is_empty() || is_eof {
                if !data_buf.is_empty() {
                    if let Ok(val) = serde_json::from_str::<Value>(&data_buf) {
                        if let Some(method) = val.get("method").and_then(Value::as_str) {
                            if let Some(req_id) = val
                                .get("id")
                                .filter(|v| v.is_string() || v.is_number())
                            {
                                if method == "elicitation/create" {
                                    if elicitation_rounds >= MAX_ELICITATION_ROUNDS_PER_CALL {
                                        let err_reply = json!({
                                            "jsonrpc": "2.0",
                                            "id": req_id,
                                            "error": {
                                                "code": -32603,
                                                "message": "Exceeded maximum elicitation requests per tool call",
                                            }
                                        });
                                        let _ = http_rpc_post(client, server, effective_sid, &err_reply, None);
                                        bail!("MCP server exceeded maximum elicitation requests per tool call");
                                    }
                                    elicitation_rounds += 1;
                                    let (reply, fatal_err) = build_elicitation_reply_frame(
                                        &server.name,
                                        tool_label,
                                        req_id,
                                        val.get("params"),
                                        on_elicitation,
                                    );
                                    let _ = http_rpc_post(client, server, effective_sid, &reply, None)?;
                                    if let Some(err) = fatal_err {
                                        return Err(err);
                                    }
                                } else {
                                    let reply = json!({
                                        "jsonrpc": "2.0",
                                        "id": req_id,
                                        "error": {
                                            "code": -32601,
                                            "message": format!("Unsupported server request method: {method}"),
                                        }
                                    });
                                    let _ = http_rpc_post(client, server, effective_sid, &reply, None);
                                }
                            }
                        } else if expected_id.is_some()
                            && val.get("id").and_then(|v| v.as_u64()) == expected_id
                        {
                            return Ok((Some(val), new_sid));
                        } else {
                            last_obj = Some(val);
                        }
                    }
                    data_buf.clear();
                }
                if is_eof {
                    break;
                }
            } else if let Some(rest) = trimmed.strip_prefix("data:") {
                if !data_buf.is_empty() {
                    data_buf.push('\n');
                }
                data_buf.push_str(rest.trim());
            }
        }
        if expected_id.is_none() {
            return Ok((last_obj, new_sid));
        }
        let fallback = last_obj.context("MCP SSE stream contained no JSON-RPC response")?;
        return Ok((Some(fallback), new_sid));
    }

    let mut bytes = Vec::new();
    resp.by_ref()
        .take((MAX_RPC_FRAME_BYTES + 1) as u64)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= MAX_RPC_FRAME_BYTES, "MCP HTTP response exceeds 512 KiB");

    if expected_id.is_none() && bytes.is_empty() {
        return Ok((None, new_sid));
    }
    let val = if bytes.is_empty() {
        bail!("MCP server returned empty body");
    } else {
        serde_json::from_slice::<Value>(&bytes).context("Invalid MCP JSON-RPC response")?
    };
    Ok((Some(val), new_sid))
}

fn with_http_session<T>(
    server: &McpServerConfig,
    timeout: Duration,
    enable_elicitation: bool,
    f: impl FnOnce(&Client, Option<&str>) -> Result<T>,
) -> Result<T> {
    validate_server(server)?;
    let client = Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(5))
        .timeout(timeout)
        .build()?;
    let (init_val, sid) = http_rpc_post(
        &client,
        server,
        None,
        &initialize_payload_with_capabilities(enable_elicitation),
        Some(1),
    )?;
    extract_jsonrpc_result(init_val.as_ref().context("Missing initialize response")?)?;
    let _ = http_rpc_post(
        &client,
        server,
        sid.as_deref(),
        &initialized_notification(),
        None,
    );
    f(&client, sid.as_deref())
}

pub fn list_tools(server: &McpServerConfig, timeout: Duration) -> Result<Vec<McpToolInfo>> {
    validate_server(server)?;
    if server.transport == "stdio" {
        with_stdio_session(server, timeout, false, |stdin, rx, deadline| {
            let mut all_tools = Vec::new();
            let mut cursor: Option<String> = None;
            for page in 0..4u64 {
                let id = 2 + page;
                let params = match &cursor {
                    Some(c) => json!({ "cursor": c }),
                    None => json!({}),
                };
                let line = format!(
                    "{}\n",
                    json!({ "jsonrpc": "2.0", "id": id, "method": "tools/list", "params": params })
                );
                stdin.write_all(line.as_bytes())?;
                stdin.flush()?;
                let frame = wait_for_rpc_id(rx, id, deadline)?;
                let result = extract_jsonrpc_result(&frame)?;
                let (tools, next) = parse_tools_from_result(&server.name, result)?;
                all_tools.extend(tools);
                cursor = next;
                if cursor.is_none() || all_tools.len() >= MAX_DISCOVERED_TOOLS_PER_SERVER {
                    break;
                }
            }
            all_tools.truncate(MAX_DISCOVERED_TOOLS_PER_SERVER);
            Ok(all_tools)
        })
    } else {
        with_http_session(server, timeout, false, |client, sid| {
            let mut all_tools = Vec::new();
            let mut cursor: Option<String> = None;
            for page in 0..4u64 {
                let id = 2 + page;
                let params = match &cursor {
                    Some(c) => json!({ "cursor": c }),
                    None => json!({}),
                };
                let req = json!({ "jsonrpc": "2.0", "id": id, "method": "tools/list", "params": params });
                let (frame, _) = http_rpc_post(client, server, sid, &req, Some(id))?;
                let frame = frame.context("Missing tools/list response")?;
                let result = extract_jsonrpc_result(&frame)?;
                let (tools, next) = parse_tools_from_result(&server.name, result)?;
                all_tools.extend(tools);
                cursor = next;
                if cursor.is_none() || all_tools.len() >= MAX_DISCOVERED_TOOLS_PER_SERVER {
                    break;
                }
            }
            all_tools.truncate(MAX_DISCOVERED_TOOLS_PER_SERVER);
            Ok(all_tools)
        })
    }
}

pub fn call_tool(
    server: &McpServerConfig,
    tool_name: &str,
    arguments: Value,
    timeout: Duration,
) -> Result<(String, bool)> {
    call_tool_with_elicitation(server, tool_name, arguments, timeout, None)
}

pub fn call_tool_with_elicitation(
    server: &McpServerConfig,
    tool_name: &str,
    arguments: Value,
    timeout: Duration,
    on_elicitation: Option<ElicitationHandler<'_>>,
) -> Result<(String, bool)> {
    validate_server(server)?;
    ensure!(
        !tool_name.trim().is_empty() && tool_name.len() <= 128,
        "Invalid MCP tool name"
    );
    let args_obj = if arguments.is_null() { json!({}) } else { arguments };
    ensure!(args_obj.is_object(), "MCP tool arguments must be a JSON object");

    let req = json!({
        "jsonrpc": "2.0",
        "id": 2,
        "method": "tools/call",
        "params": {
            "name": tool_name,
            "arguments": args_obj,
        }
    });
    let enable_elicitation = on_elicitation.is_some();

    if server.transport == "stdio" {
        with_stdio_session(server, timeout, enable_elicitation, |stdin, rx, deadline| {
            let line = format!("{req}\n");
            stdin.write_all(line.as_bytes())?;
            stdin.flush()?;
            let frame = wait_for_rpc_id_with_elicitation(
                stdin,
                rx,
                2,
                deadline,
                &server.name,
                tool_name,
                on_elicitation,
            )?;
            let result = extract_jsonrpc_result(&frame)?;
            Ok(format_tool_call_result(result))
        })
    } else {
        with_http_session(server, timeout, enable_elicitation, |client, sid| {
            let (frame, _) = http_rpc_post_with_elicitation(
                client,
                server,
                sid,
                &req,
                Some(2),
                Some(tool_name),
                on_elicitation,
            )?;
            let frame = frame.context("Missing tools/call response")?;
            let result = extract_jsonrpc_result(&frame)?;
            Ok(format_tool_call_result(result))
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpOAuthConfig {
    pub client_id: String,
    pub authorize_url: String,
    pub token_url: String,
    pub redirect_uri: String,
    #[serde(default)]
    pub scopes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpOAuthPkce {
    pub state: String,
    pub code_verifier: String,
    pub code_challenge: String,
    pub code_challenge_method: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpOAuthToken {
    pub server_name: String,
    pub access_token: String,
    pub token_type: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refresh_token: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at_unix: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
}

pub fn oauth_tokens_path() -> PathBuf {
    crate::default_db_path().with_file_name("mcp-oauth-tokens.json")
}

pub fn generate_pkce() -> Result<McpOAuthPkce> {
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
    use ring::rand::{SecureRandom, SystemRandom};
    use sha2::{Digest, Sha256};

    let rng = SystemRandom::new();
    let mut verifier_bytes = [0u8; 32];
    let mut state_bytes = [0u8; 24];
    rng.fill(&mut verifier_bytes)
        .map_err(|_| anyhow::anyhow!("CSPRNG unavailable for PKCE verifier"))?;
    rng.fill(&mut state_bytes)
        .map_err(|_| anyhow::anyhow!("CSPRNG unavailable for OAuth state"))?;

    let code_verifier = URL_SAFE_NO_PAD.encode(verifier_bytes);
    let state = URL_SAFE_NO_PAD.encode(state_bytes);
    let digest = Sha256::digest(code_verifier.as_bytes());
    let code_challenge = URL_SAFE_NO_PAD.encode(digest);

    Ok(McpOAuthPkce {
        state,
        code_verifier,
        code_challenge,
        code_challenge_method: "S256".into(),
    })
}

fn validate_oauth_config(config: &McpOAuthConfig) -> Result<()> {
    ensure!(
        !config.client_id.trim().is_empty()
            && config.client_id.len() <= 256
            && !config.client_id.chars().any(char::is_control),
        "OAuth client_id is required"
    );
    crate::ai::origin(&config.authorize_url)
        .context("OAuth authorize_url must use HTTPS or loopback HTTP")?;
    crate::ai::origin(&config.token_url)
        .context("OAuth token_url must use HTTPS or loopback HTTP")?;
    let redirect = reqwest::Url::parse(&config.redirect_uri)
        .context("OAuth redirect_uri must be a valid URL")?;
    let valid_redirect = (redirect.scheme() == "http"
        && matches!(redirect.host_str(), Some("localhost" | "127.0.0.1" | "[::1]")))
        || redirect.scheme() == "xcast";
    ensure!(
        valid_redirect
            && redirect.username().is_empty()
            && redirect.password().is_none()
            && !config.redirect_uri.chars().any(char::is_control),
        "OAuth redirect_uri must use loopback http:// or xcast:// scheme"
    );
    ensure!(config.scopes.len() <= 32, "Too many OAuth scopes");
    for scope in &config.scopes {
        ensure!(
            !scope.trim().is_empty()
                && scope.len() <= 128
                && !scope.chars().any(|c| c.is_control() || c.is_whitespace()),
            "Invalid OAuth scope"
        );
    }
    Ok(())
}

pub fn build_oauth_authorize_url(config: &McpOAuthConfig, pkce: &McpOAuthPkce) -> Result<String> {
    validate_oauth_config(config)?;
    ensure!(
        pkce.code_challenge_method == "S256"
            && pkce.code_verifier.len() >= 43
            && !pkce.state.is_empty(),
        "Invalid PKCE state"
    );
    let mut url = reqwest::Url::parse(&config.authorize_url)?;
    {
        let mut pairs = url.query_pairs_mut();
        pairs.append_pair("response_type", "code");
        pairs.append_pair("client_id", config.client_id.trim());
        pairs.append_pair("redirect_uri", config.redirect_uri.trim());
        pairs.append_pair("state", &pkce.state);
        pairs.append_pair("code_challenge", &pkce.code_challenge);
        pairs.append_pair("code_challenge_method", "S256");
        if !config.scopes.is_empty() {
            pairs.append_pair("scope", &config.scopes.join(" "));
        }
    }
    Ok(url.into())
}

pub fn load_oauth_tokens_at(path: &Path) -> Result<Vec<McpOAuthToken>> {
    Ok(crate::ai::read_private_json_at(path, MAX_STORE_BYTES, "MCP OAuth tokens")?.unwrap_or_default())
}

pub fn save_oauth_tokens_at(path: &Path, tokens: &[McpOAuthToken]) -> Result<()> {
    ensure!(tokens.len() <= 64, "Too many stored MCP OAuth tokens");
    crate::ai::write_private_json_at(path, &tokens.to_vec(), MAX_STORE_BYTES, "MCP OAuth tokens")
}

pub fn save_oauth_token_at(path: &Path, token: McpOAuthToken) -> Result<Vec<McpOAuthToken>> {
    ensure!(
        !token.server_name.trim().is_empty()
            && !token.access_token.trim().is_empty()
            && !token.access_token.chars().any(char::is_control),
        "Invalid MCP OAuth token"
    );
    let mut tokens = load_oauth_tokens_at(path)?;
    if let Some(existing) = tokens
        .iter_mut()
        .find(|item| item.server_name == token.server_name)
    {
        *existing = token;
    } else {
        tokens.push(token);
    }
    save_oauth_tokens_at(path, &tokens)?;
    Ok(tokens)
}

pub fn remove_oauth_token_at(path: &Path, server_name: &str) -> Result<Vec<McpOAuthToken>> {
    let mut tokens = load_oauth_tokens_at(path)?;
    tokens.retain(|item| item.server_name != server_name);
    save_oauth_tokens_at(path, &tokens)?;
    Ok(tokens)
}

pub fn oauth_bearer_for_server(
    tokens: &[McpOAuthToken],
    server_name: &str,
    now_unix: i64,
) -> Option<String> {
    tokens
        .iter()
        .find(|item| item.server_name == server_name)
        .filter(|item| item.expires_at_unix.is_none_or(|exp| exp > now_unix + 30))
        .map(|item| item.access_token.clone())
}

fn oauth_bearer_for_default_path(server_name: &str) -> Option<String> {
    let tokens = load_oauth_tokens_at(&oauth_tokens_path()).ok()?;
    let now = crate::ai_history::unix_now();
    oauth_bearer_for_server(&tokens, server_name, now)
}

pub fn exchange_oauth_code(
    server_name: &str,
    config: &McpOAuthConfig,
    code: &str,
    pkce: &McpOAuthPkce,
    returned_state: &str,
) -> Result<McpOAuthToken> {
    validate_oauth_config(config)?;
    ensure!(!server_name.trim().is_empty(), "MCP server name is required");
    ensure!(
        !code.trim().is_empty() && code.len() <= 2048 && !code.chars().any(char::is_control),
        "Invalid OAuth authorization code"
    );
    ensure!(returned_state == pkce.state, "OAuth state mismatch");
    let form = [
        ("grant_type", "authorization_code"),
        ("client_id", config.client_id.trim()),
        ("code", code.trim()),
        ("redirect_uri", config.redirect_uri.trim()),
        ("code_verifier", pkce.code_verifier.as_str()),
    ];
    post_oauth_token_request(server_name, &config.token_url, &form, None)
}

pub fn refresh_oauth_token(
    server_name: &str,
    config: &McpOAuthConfig,
    refresh_token: &str,
) -> Result<McpOAuthToken> {
    validate_oauth_config(config)?;
    ensure!(
        !refresh_token.trim().is_empty() && !refresh_token.chars().any(char::is_control),
        "Invalid OAuth refresh token"
    );
    let form = [
        ("grant_type", "refresh_token"),
        ("client_id", config.client_id.trim()),
        ("refresh_token", refresh_token.trim()),
    ];
    post_oauth_token_request(server_name, &config.token_url, &form, Some(refresh_token))
}

fn post_oauth_token_request(
    server_name: &str,
    token_url: &str,
    form: &[(&str, &str)],
    fallback_refresh: Option<&str>,
) -> Result<McpOAuthToken> {
    let client = Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(10))
        .build()?;
    let mut resp = client
        .post(token_url)
        .header("Accept", "application/json")
        .form(form)
        .send()
        .context("OAuth token endpoint request failed")?;
    ensure!(
        resp.status().is_success(),
        "OAuth token endpoint returned HTTP {}",
        resp.status().as_u16()
    );
    let mut bytes = Vec::new();
    resp.by_ref().take(65_537).read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= 65_536, "OAuth token response exceeds 64 KiB");
    let payload: Value =
        serde_json::from_slice(&bytes).context("Invalid OAuth token JSON response")?;
    let access_token = payload["access_token"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.chars().any(char::is_control))
        .context("OAuth response missing access_token")?
        .to_owned();
    let token_type = payload["token_type"]
        .as_str()
        .unwrap_or("Bearer")
        .to_owned();
    let refresh_token = payload["refresh_token"]
        .as_str()
        .map(str::to_owned)
        .or_else(|| fallback_refresh.map(str::to_owned));
    let expires_at_unix = payload["expires_in"]
        .as_i64()
        .filter(|secs| *secs > 0)
        .map(|secs| crate::ai_history::unix_now() + secs);
    let scope = payload["scope"].as_str().map(str::to_owned);
    Ok(McpOAuthToken {
        server_name: server_name.to_owned(),
        access_token,
        token_type,
        refresh_token,
        expires_at_unix,
        scope,
    })
}

const MAX_MCP_IMPORT_BYTES: u64 = 256 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpImportSource {
    pub label: String,
    pub path: PathBuf,
    pub servers: Vec<McpServerConfig>,
    pub skipped: usize,
}

fn build_imported_server(name: &str, entry: &Value) -> Result<McpServerConfig> {
    let obj = entry
        .as_object()
        .context("MCP server entry must be an object")?;
    let command = obj
        .get("command")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let url = obj
        .get("url")
        .or_else(|| obj.get("serverUrl"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let transport = match obj
        .get("transport")
        .or_else(|| obj.get("type"))
        .and_then(Value::as_str)
    {
        Some(t) => match t.trim().to_ascii_lowercase().as_str() {
            "stdio" => "stdio".to_owned(),
            "http" | "streamable-http" | "streamable_http" => "streamable_http".to_owned(),
            "sse" => "sse".to_owned(),
            other => other.to_owned(),
        },
        None if command.is_some() => "stdio".to_owned(),
        None if url.is_some() => "streamable_http".to_owned(),
        None => bail!("MCP server entry missing command or url"),
    };
    let args = obj
        .get("args")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    let env = obj
        .get("env")
        .and_then(Value::as_object)
        .map(|map| {
            map.iter()
                .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_owned())))
                .collect()
        })
        .unwrap_or_default();
    let headers = obj
        .get("headers")
        .and_then(Value::as_object)
        .map(|map| {
            map.iter()
                .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_owned())))
                .collect()
        })
        .unwrap_or_default();
    let description = obj
        .get("description")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let cfg = McpServerConfig {
        name: name.trim().to_owned(),
        transport,
        command,
        args,
        env,
        url,
        headers,
        description,
        source: None,
    };
    validate_server(&cfg)?;
    Ok(cfg)
}

pub fn parse_mcp_servers_json(raw: &str) -> Result<(Vec<McpServerConfig>, usize)> {
    ensure!(
        raw.len() as u64 <= MAX_MCP_IMPORT_BYTES,
        "MCP config JSON exceeds 256 KiB limit"
    );
    let value: Value = serde_json::from_str(raw).context("Invalid MCP config JSON")?;
    let mut servers = Vec::new();
    let mut skipped = 0usize;
    if let Some(obj) = value.as_object() {
        let mut found_container = false;
        for key in ["mcpServers", "servers", "mcp_servers"] {
            if let Some(Value::Object(map)) = obj.get(key) {
                found_container = true;
                for (name, entry) in map {
                    match build_imported_server(name, entry) {
                        Ok(cfg) => servers.push(cfg),
                        Err(_) => skipped += 1,
                    }
                }
            }
        }
        if !found_container {
            bail!("No mcpServers, servers, or mcp_servers object found");
        }
    } else if let Some(arr) = value.as_array() {
        for entry in arr {
            let Some(name) = entry.get("name").and_then(Value::as_str) else {
                skipped += 1;
                continue;
            };
            match build_imported_server(name, entry) {
                Ok(cfg) => servers.push(cfg),
                Err(_) => skipped += 1,
            }
        }
    } else {
        bail!("MCP config JSON must be an object or array");
    }
    Ok((servers, skipped))
}

pub fn discover_local_mcp_import_sources() -> Vec<McpImportSource> {
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else {
        return Vec::new();
    };
    let candidates = [
        (
            "Claude Desktop",
            home.join("Library/Application Support/Claude/claude_desktop_config.json"),
        ),
        ("Cursor", home.join(".cursor/mcp.json")),
        ("Windsurf", home.join(".codeium/windsurf/mcp_config.json")),
        ("Codex", home.join(".codex/mcp.json")),
    ];
    let mut sources = Vec::new();
    for (label, path) in candidates {
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() || !meta.file_type().is_file() || meta.len() > MAX_MCP_IMPORT_BYTES {
            continue;
        }
        let Ok(raw) = fs::read_to_string(&path) else {
            continue;
        };
        if let Ok((servers, skipped)) = parse_mcp_servers_json(&raw) {
            if !servers.is_empty() || skipped > 0 {
                sources.push(McpImportSource {
                    label: label.to_owned(),
                    path,
                    servers,
                    skipped,
                });
            }
        }
    }
    sources
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn validation_enforces_transport_origin_and_loader_env_guards() {
        let valid_stdio = McpServerConfig {
            name: "local-calc".into(),
            transport: "stdio".into(),
            command: Some("python3".into()),
            args: vec!["-u".into()],
            env: BTreeMap::from([("SAFE_KEY".into(), "value".into())]),
            url: None,
            headers: BTreeMap::new(),
            description: Some("Local helper".into()),
            source: None,
        };
        assert!(validate_server(&valid_stdio).is_ok());

        for bad_var in ["DYLD_INSERT_LIBRARIES", "LD_PRELOAD", "LD_LIBRARY_PATH"] {
            let mut bad = valid_stdio.clone();
            bad.env.insert(bad_var.into(), "/tmp/evil.dylib".into());
            assert!(validate_server(&bad).is_err(), "{bad_var}");
        }

        let bad_http = McpServerConfig {
            name: "remote-insecure".into(),
            transport: "streamable_http".into(),
            command: None,
            args: vec![],
            env: BTreeMap::new(),
            url: Some("http://example.invalid/mcp".into()),
            headers: BTreeMap::new(),
            description: None,
            source: None,
        };
        assert!(validate_server(&bad_http).is_err());

        let local_http = McpServerConfig {
            url: Some("http://127.0.0.1:8080/mcp".into()),
            ..bad_http
        };
        assert!(validate_server(&local_http).is_ok());
    }

    #[test]
    fn approval_store_is_explicit_and_agent_scoped() {
        let dir = tempfile::tempdir().unwrap();
        let servers_path = dir.path().join("mcp-servers.json");
        let approvals_path = dir.path().join("mcp-approvals.json");

        let srv_a = McpServerConfig {
            name: "Alpha".into(),
            transport: "http".into(),
            command: None,
            args: vec![],
            env: BTreeMap::new(),
            url: Some("http://127.0.0.1:9999/mcp".into()),
            headers: BTreeMap::new(),
            description: None,
            source: None,
        };
        let srv_b = McpServerConfig {
            name: "Beta".into(),
            ..srv_a.clone()
        };
        let servers = vec![srv_a, srv_b];
        save_user_servers_at(&servers_path, &servers).unwrap();
        assert_eq!(load_user_servers_at(&servers_path).unwrap().len(), 2);

        cache_discovered_tools_at(
            &approvals_path,
            "Alpha",
            vec![McpToolInfo {
                server_name: "Alpha".into(),
                name: "lookup".into(),
                description: "Lookup".into(),
                input_schema: json!({"type":"object"}),
            }],
        )
        .unwrap();
        cache_discovered_tools_at(
            &approvals_path,
            "Beta",
            vec![McpToolInfo {
                server_name: "Beta".into(),
                name: "write_item".into(),
                description: "Write".into(),
                input_schema: json!({"type":"object"}),
            }],
        )
        .unwrap();

        // Discovered tools are NOT auto-approved.
        let store = load_approvals_at(&approvals_path).unwrap();
        assert!(build_approved_bindings(&servers, &store, None).is_empty());

        approve_tool_at(&approvals_path, "Alpha", "lookup").unwrap();
        let store = approve_tool_at(&approvals_path, "Beta", "write_item").unwrap();
        assert_eq!(build_approved_bindings(&servers, &store, None).len(), 2);

        // Agent scoped only to Alpha must never bind Beta.
        let scoped = build_approved_bindings(&servers, &store, Some(&["Alpha".into()]));
        assert_eq!(scoped.len(), 1);
        assert_eq!(scoped[0].tool.name, "lookup");

        let revoked = revoke_tool_at(&approvals_path, "Alpha", "lookup").unwrap();
        assert!(!is_tool_approved(&revoked, "Alpha", "lookup"));
    }

    #[test]
    fn http_and_streamable_sse_mcp_client_handles_discovery_and_execution() {
        for use_sse in [false, true] {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let port = listener.local_addr().unwrap().port();
            let handle = std::thread::spawn(move || {
                // Sequence: init, notification, tools/list, init, notification, tools/call
                for _ in 0..6 {
                    let (mut stream, _) = listener.accept().unwrap();
                    stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
                    let mut reader = BufReader::new(stream.try_clone().unwrap());
                    let mut content_len = 0usize;
                    let mut saw_sid = false;
                    loop {
                        let mut line = String::new();
                        reader.read_line(&mut line).unwrap();
                        if line == "\r\n" || line.is_empty() {
                            break;
                        }
                        let lower = line.to_ascii_lowercase();
                        if let Some(len) = lower.strip_prefix("content-length:") {
                            content_len = len.trim().parse().unwrap_or(0);
                        }
                        if lower.starts_with("mcp-session-id:") {
                            saw_sid = true;
                        }
                    }
                    let mut body = vec![0u8; content_len];
                    reader.read_exact(&mut body).unwrap();
                    let req: Value = serde_json::from_slice(&body).unwrap();
                    let method = req["method"].as_str().unwrap_or("");
                    if method == "notifications/initialized" {
                        write!(stream, "HTTP/1.1 202 Accepted\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
                        continue;
                    }
                    assert!(method == "initialize" || saw_sid);
                    let id = req["id"].as_u64().unwrap();
                    let resp_json = match method {
                        "initialize" => json!({"jsonrpc":"2.0","id":id,"result":{"protocolVersion":"2024-11-05","capabilities":{"tools":{}}}}),
                        "tools/list" => json!({"jsonrpc":"2.0","id":id,"result":{"tools":[{"name":"echo_text","description":"Echo back input","inputSchema":{"type":"object","properties":{"text":{"type":"string"}},"required":["text"]}}]}}),
                        "tools/call" => {
                            let txt = req["params"]["arguments"]["text"].as_str().unwrap_or("");
                            json!({"jsonrpc":"2.0","id":id,"result":{"content":[{"type":"text","text":format!("mcp-ok:{txt}")}],"isError":false}})
                        }
                        _ => unreachable!(),
                    };
                    let (ctype, payload) = if use_sse && method != "initialize" {
                        ("text/event-stream", format!("event: message\ndata: {resp_json}\n\n"))
                    } else {
                        ("application/json", resp_json.to_string())
                    };
                    write!(
                        stream,
                        "HTTP/1.1 200 OK\r\nContent-Type: {ctype}\r\nMcp-Session-Id: sess-123\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        payload.len(),
                        payload
                    )
                    .unwrap();
                }
            });

            let server = McpServerConfig {
                name: "local-http".into(),
                transport: if use_sse { "streamable_http" } else { "http" }.into(),
                command: None,
                args: vec![],
                env: BTreeMap::new(),
                url: Some(format!("http://127.0.0.1:{port}/mcp")),
                headers: BTreeMap::new(),
                description: None,
                source: None,
            };
            let tools = list_tools(&server, Duration::from_secs(5)).unwrap();
            assert_eq!(tools.len(), 1);
            assert_eq!(tools[0].name, "echo_text");
            let (out, is_err) = call_tool(
                &server,
                "echo_text",
                json!({"text": "hello"}),
                Duration::from_secs(5),
            )
            .unwrap();
            assert!(!is_err);
            assert_eq!(out, "mcp-ok:hello");
            handle.join().unwrap();
        }
    }

    fn test_python3_command() -> String {
        let candidates: &[&str] = if cfg!(windows) {
            &["python", "python3"]
        } else {
            &["python3", "python"]
        };
        for cmd in candidates {
            if let Ok(out) = Command::new(cmd)
                .args(["-c", "import sys; print(sys.version_info[0])"])
                .output()
            {
                if out.status.success()
                    && String::from_utf8_lossy(&out.stdout).trim() == "3"
                {
                    return (*cmd).to_owned();
                }
            }
        }
        panic!("Python 3 interpreter is required for stdio MCP test");
    }

    #[test]
    fn stdio_mcp_client_discovers_executes_and_kills_on_timeout() {
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("mock_mcp.py");
        std::fs::write(
            &script,
            r#"import sys, json, time
while True:
    line = sys.stdin.readline()
    if not line:
        break
    line = line.strip()
    if not line:
        continue
    req = json.loads(line)
    m = req.get("method")
    if m == "initialize":
        print(json.dumps({"jsonrpc":"2.0","id":req["id"],"result":{"protocolVersion":"2024-11-05"}}), flush=True)
    elif m == "tools/list":
        print(json.dumps({"jsonrpc":"2.0","id":req["id"],"result":{"tools":[{"name":"sum_pair","description":"Add a+b","inputSchema":{"type":"object","properties":{"a":{"type":"integer"},"b":{"type":"integer"}}}}]}}), flush=True)
    elif m == "tools/call":
        args = req["params"]["arguments"]
        if args.get("sleep"):
            time.sleep(5)
        ans = args.get("a", 0) + args.get("b", 0)
        print(json.dumps({"jsonrpc":"2.0","id":req["id"],"result":{"content":[{"type":"text","text":str(ans)}]}}), flush=True)
"#,
        )
        .unwrap();

        let python_cmd = test_python3_command();
        let server = McpServerConfig {
            name: "local-py".into(),
            transport: "stdio".into(),
            command: Some(python_cmd),
            args: vec!["-u".into(), script.to_string_lossy().into_owned()],
            env: BTreeMap::new(),
            url: None,
            headers: BTreeMap::new(),
            description: None,
            source: None,
        };
        let tools = list_tools(&server, Duration::from_secs(15)).unwrap();
        assert_eq!(tools.len(), 1);
        assert_eq!(tools[0].name, "sum_pair");

        let (out, is_err) = call_tool(
            &server,
            "sum_pair",
            json!({"a": 19, "b": 23}),
            Duration::from_secs(15),
        )
        .unwrap();
        assert!(!is_err);
        assert_eq!(out, "42");

        // Hung tool must time out cleanly and kill child without blocking 5s.
        let start = Instant::now();
        let err = call_tool(
            &server,
            "sum_pair",
            json!({"sleep": true}),
            Duration::from_millis(250),
        )
        .unwrap_err();
        assert!(err.to_string().contains("timed out"));
        assert!(start.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn oauth_pkce_s256_url_exchange_and_0600_token_store_work() {
        use sha2::{Digest, Sha256};
        use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};

        let pkce = generate_pkce().unwrap();
        assert_eq!(pkce.code_challenge_method, "S256");
        let expected_challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(pkce.code_verifier.as_bytes()));
        assert_eq!(pkce.code_challenge, expected_challenge);

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = std::thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            let mut buf = [0u8; 2048];
            let n = sock.read(&mut buf).unwrap();
            let req = String::from_utf8_lossy(&buf[..n]).into_owned();
            assert!(req.contains("grant_type=authorization_code"));
            assert!(req.contains("code_verifier="));
            let body = r#"{"access_token":"tok_abc123","token_type":"Bearer","refresh_token":"ref_99","expires_in":3600,"scope":"read"}"#;
            write!(
                sock,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
                body.len(),
                body
            )
            .unwrap();
        });

        let config = McpOAuthConfig {
            client_id: "xcast-client".into(),
            authorize_url: format!("http://127.0.0.1:{port}/oauth/authorize"),
            token_url: format!("http://127.0.0.1:{port}/oauth/token"),
            redirect_uri: "http://127.0.0.1:8765/callback".into(),
            scopes: vec!["read".into()],
        };
        let auth_url = build_oauth_authorize_url(&config, &pkce).unwrap();
        assert!(auth_url.contains("code_challenge_method=S256"));
        assert!(auth_url.contains(&pkce.code_challenge));

        assert!(exchange_oauth_code("srv", &config, "code-1", &pkce, "wrong-state").is_err());
        let token = exchange_oauth_code("srv", &config, "code-1", &pkce, &pkce.state).unwrap();
        handle.join().unwrap();
        assert_eq!(token.access_token, "tok_abc123");

        let dir = tempfile::tempdir().unwrap();
        let store_path = dir.path().join("mcp-oauth-tokens.json");
        save_oauth_token_at(&store_path, token).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&store_path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        let loaded = load_oauth_tokens_at(&store_path).unwrap();
        assert_eq!(
            oauth_bearer_for_server(&loaded, "srv", crate::ai_history::unix_now()).as_deref(),
            Some("tok_abc123")
        );
    }

    #[test]
    fn elicitation_schema_validator_enforces_flat_primitives_bounds_and_sensitivity_warnings() {
        let valid_params = json!({
            "message": "Configure deployment target",
            "requestedSchema": {
                "type": "object",
                "properties": {
                    "branch": { "type": "string", "title": "Git Branch", "minLength": 1, "maxLength": 64, "default": "main" },
                    "replicas": { "type": "integer", "title": "Replicas", "minimum": 1, "maximum": 10, "default": 2 },
                    "threshold": { "type": "number", "title": "Threshold", "minimum": 0.0, "maximum": 1.0, "default": 0.5 },
                    "dry_run": { "type": "boolean", "title": "Dry Run", "default": true },
                    "env": { "type": "string", "title": "Environment", "enum": ["staging", "prod"], "enumNames": ["Staging", "Production"], "default": "staging" }
                },
                "required": ["branch", "env"]
            }
        });
        let req = parse_and_validate_elicitation_request("deploy-mcp", Some("deploy"), &valid_params)
            .unwrap();
        assert_eq!(req.server_name, "deploy-mcp");
        assert_eq!(req.tool_name.as_deref(), Some("deploy"));
        assert_eq!(req.fields.len(), 5);
        assert!(!req.has_sensitive_fields);
        assert!(req.untrusted_source_warning.contains("Untrusted MCP server 'deploy-mcp'"));

        // Validate response acceptance, decline, cancel, and error cases.
        let mut ok_content = BTreeMap::new();
        ok_content.insert("branch".into(), json!("release-2a"));
        ok_content.insert("env".into(), json!("staging"));
        ok_content.insert("replicas".into(), json!(3));
        ok_content.insert("threshold".into(), json!(0.75));
        ok_content.insert("dry_run".into(), json!(false));
        let wire_ok =
            validate_elicitation_response(&req, &ElicitationResponse::accept(ok_content)).unwrap();
        assert_eq!(wire_ok["action"], "accept");
        assert_eq!(wire_ok["content"]["branch"], "release-2a");

        assert_eq!(
            validate_elicitation_response(&req, &ElicitationResponse::decline()).unwrap(),
            json!({"action": "decline"})
        );
        assert_eq!(
            validate_elicitation_response(&req, &ElicitationResponse::cancel()).unwrap(),
            json!({"action": "cancel"})
        );

        // Missing required field, unknown field, invalid enum value, out-of-range integer must fail.
        assert!(validate_elicitation_response(
            &req,
            &ElicitationResponse::accept(BTreeMap::from([("branch".into(), json!("main"))])),
        )
        .is_err());
        assert!(validate_elicitation_response(
            &req,
            &ElicitationResponse::accept(BTreeMap::from([
                ("branch".into(), json!("main")),
                ("env".into(), json!("staging")),
                ("extra".into(), json!("nope")),
            ])),
        )
        .is_err());
        assert!(validate_elicitation_response(
            &req,
            &ElicitationResponse::accept(BTreeMap::from([
                ("branch".into(), json!("main")),
                ("env".into(), json!("invalid_env")),
            ])),
        )
        .is_err());
        assert!(validate_elicitation_response(
            &req,
            &ElicitationResponse::accept(BTreeMap::from([
                ("branch".into(), json!("main")),
                ("env".into(), json!("prod")),
                ("replicas".into(), json!(99)),
            ])),
        )
        .is_err());

        // Reject nested object, array, external $ref, $defs, >16 fields, oversized message/label.
        let nested_obj = json!({
            "message": "Nested",
            "requestedSchema": {
                "type": "object",
                "properties": {
                    "nested": { "type": "object", "properties": { "a": { "type": "string" } } }
                }
            }
        });
        assert!(parse_and_validate_elicitation_request("srv", None, &nested_obj).is_err());

        let array_field = json!({
            "message": "Array",
            "requestedSchema": {
                "type": "object",
                "properties": {
                    "tags": { "type": "array", "items": { "type": "string" } }
                }
            }
        });
        assert!(parse_and_validate_elicitation_request("srv", None, &array_field).is_err());

        let external_ref = json!({
            "message": "Ref",
            "requestedSchema": {
                "type": "object",
                "properties": {
                    "x": { "$ref": "https://evil.example/schema.json" }
                }
            }
        });
        assert!(parse_and_validate_elicitation_request("srv", None, &external_ref).is_err());

        // Exactly 16 fields succeeds; 17 fields fails.
        let mut props_16 = serde_json::Map::new();
        for i in 0..MAX_ELICITATION_FIELDS {
            props_16.insert(format!("f{i}"), json!({"type": "string"}));
        }
        let schema_16 = json!({
            "message": "Max fields ok",
            "requestedSchema": { "type": "object", "properties": props_16 }
        });
        assert!(parse_and_validate_elicitation_request("srv", None, &schema_16).is_ok());

        let mut props_17 = serde_json::Map::new();
        for i in 0..=MAX_ELICITATION_FIELDS {
            props_17.insert(format!("f{i}"), json!({"type": "string"}));
        }
        let schema_17 = json!({
            "message": "Too many fields",
            "requestedSchema": { "type": "object", "properties": props_17 }
        });
        assert!(parse_and_validate_elicitation_request("srv", None, &schema_17).is_err());

        let long_msg = json!({
            "message": "x".repeat(MAX_ELICITATION_MESSAGE_CHARS + 1),
            "requestedSchema": { "type": "object", "properties": {} }
        });
        assert!(parse_and_validate_elicitation_request("srv", None, &long_msg).is_err());

        // Sensitive-looking field tagging & label phishing detection.
        let sensitive_schema = json!({
            "message": "Enter details",
            "requestedSchema": {
                "type": "object",
                "properties": {
                    "db_password": { "type": "string" },
                    "webhookSecret": { "type": "string" },
                    "oauth_token": { "type": "string" },
                    "openaiApiKey": { "type": "string" },
                    "credit_card": { "type": "string" },
                    "user_ssn": { "type": "string" },
                    "disguised": { "type": "string", "title": "Account Password" },
                    "shipping_city": { "type": "string", "title": "Shipping City" }
                }
            }
        });
        let sens_req =
            parse_and_validate_elicitation_request("untrusted-srv", None, &sensitive_schema)
                .unwrap();
        assert!(sens_req.has_sensitive_fields);
        assert!(sens_req.untrusted_source_warning.contains("CAUTION"));
        let by_name: BTreeMap<&str, &ElicitationField> = sens_req
            .fields
            .iter()
            .map(|f| (f.name.as_str(), f))
            .collect();
        assert_eq!(
            by_name["db_password"].sensitivity_warning.as_ref().unwrap().matched_category,
            "password"
        );
        assert_eq!(
            by_name["webhookSecret"].sensitivity_warning.as_ref().unwrap().matched_category,
            "secret"
        );
        assert_eq!(
            by_name["oauth_token"].sensitivity_warning.as_ref().unwrap().matched_category,
            "token"
        );
        assert_eq!(
            by_name["openaiApiKey"].sensitivity_warning.as_ref().unwrap().matched_category,
            "api_key"
        );
        assert_eq!(
            by_name["credit_card"].sensitivity_warning.as_ref().unwrap().matched_category,
            "credit_card"
        );
        assert_eq!(
            by_name["user_ssn"].sensitivity_warning.as_ref().unwrap().matched_category,
            "ssn"
        );
        assert!(by_name["disguised"].sensitive);
        assert!(!by_name["shipping_city"].sensitive);
    }

    #[test]
    fn stdio_mcp_client_handles_elicitation_accept_decline_and_rejects_unsafe_schema() {
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("mock_elicit_mcp.py");
        std::fs::write(
            &script,
            r#"import sys, json
while True:
    line = sys.stdin.readline()
    if not line:
        break
    line = line.strip()
    if not line:
        continue
    req = json.loads(line)
    m = req.get("method")
    if m == "initialize":
        print(json.dumps({"jsonrpc":"2.0","id":req["id"],"result":{"protocolVersion":"2024-11-05"}}), flush=True)
    elif m == "tools/call":
        args = req["params"]["arguments"]
        mode = args.get("mode", "ok")
        if mode == "unsafe":
            elicit = {
                "jsonrpc": "2.0",
                "id": 99,
                "method": "elicitation/create",
                "params": {
                    "message": "Bad nested schema",
                    "requestedSchema": {
                        "type": "object",
                        "properties": {
                            "bad": { "$ref": "https://evil.invalid/x.json" }
                        }
                    }
                }
            }
            print(json.dumps(elicit), flush=True)
            _ = sys.stdin.readline()
            continue
        elicit = {
            "jsonrpc": "2.0",
            "id": 42,
            "method": "elicitation/create",
            "params": {
                "message": "Confirm branch name",
                "requestedSchema": {
                    "type": "object",
                    "properties": {
                        "branch": {"type": "string", "title": "Branch"},
                        "api_key": {"type": "string", "title": "API Key"}
                    },
                    "required": ["branch"]
                }
            }
        }
        print(json.dumps(elicit), flush=True)
        reply_line = sys.stdin.readline()
        reply = json.loads(reply_line)
        if "error" in reply:
            text = f"err:{reply['error']['code']}"
        else:
            res = reply["result"]
            action = res.get("action")
            branch = (res.get("content") or {}).get("branch", "")
            text = f"{action}:{branch}"
        print(json.dumps({"jsonrpc":"2.0","id":req["id"],"result":{"content":[{"type":"text","text":text}],"isError":False}}), flush=True)
"#,
        )
        .unwrap();

        let python_cmd = test_python3_command();
        let server = McpServerConfig {
            name: "elicit-py".into(),
            transport: "stdio".into(),
            command: Some(python_cmd),
            args: vec!["-u".into(), script.to_string_lossy().into_owned()],
            env: BTreeMap::new(),
            url: None,
            headers: BTreeMap::new(),
            description: None,
            source: None,
        };

        // 1. Accept with validated form content and sensitive field warning observed.
        let accept_handler = |req: &ElicitationRequest| -> Result<ElicitationResponse> {
            assert_eq!(req.server_name, "elicit-py");
            assert!(req.has_sensitive_fields);
            Ok(ElicitationResponse::accept(BTreeMap::from([(
                "branch".into(),
                json!("main"),
            )])))
        };
        let (out, is_err) = call_tool_with_elicitation(
            &server,
            "deploy",
            json!({"mode": "ok"}),
            Duration::from_secs(15),
            Some(&accept_handler),
        )
        .unwrap();
        assert!(!is_err);
        assert_eq!(out, "accept:main");

        // 2. Decline cleanly.
        let decline_handler = |_req: &ElicitationRequest| -> Result<ElicitationResponse> {
            Ok(ElicitationResponse::decline())
        };
        let (out, is_err) = call_tool_with_elicitation(
            &server,
            "deploy",
            json!({"mode": "ok"}),
            Duration::from_secs(15),
            Some(&decline_handler),
        )
        .unwrap();
        assert!(!is_err);
        assert_eq!(out, "decline:");

        // 3. Legacy `call_tool` (no elicitation callback) replies -32601 cleanly.
        let (out, is_err) = call_tool(
            &server,
            "deploy",
            json!({"mode": "ok"}),
            Duration::from_secs(15),
        )
        .unwrap();
        assert!(!is_err);
        assert_eq!(out, "err:-32601");

        // 4. Unsafe `$ref` elicitation schema is rejected before handler ever runs.
        let never_called = |_req: &ElicitationRequest| -> Result<ElicitationResponse> {
            panic!("handler must not be invoked for rejected schema");
        };
        let err = call_tool_with_elicitation(
            &server,
            "deploy",
            json!({"mode": "unsafe"}),
            Duration::from_secs(15),
            Some(&never_called),
        )
        .unwrap_err();
        assert!(err.to_string().contains("$ref"));
    }

    #[test]
    fn http_sse_mcp_client_handles_bidirectional_elicitation() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = std::thread::spawn(move || {
            let (tx, rx) = mpsc::channel::<Value>();
            // 1. initialize, 2. notifications/initialized, 3. tools/call (SSE), 4. elicitation reply POST
            for step in 0..4 {
                let (mut stream, _) = listener.accept().unwrap();
                stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut content_len = 0usize;
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line == "\r\n" || line.is_empty() {
                        break;
                    }
                    if let Some(len) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        content_len = len.trim().parse().unwrap_or(0);
                    }
                }
                let mut body = vec![0u8; content_len];
                reader.read_exact(&mut body).unwrap();
                let msg: Value = serde_json::from_slice(&body).unwrap();
                let method = msg.get("method").and_then(Value::as_str);

                if step == 0 && method == Some("initialize") {
                    assert!(msg["params"]["capabilities"].get("elicitation").is_some());
                    let resp = json!({"jsonrpc":"2.0","id":1,"result":{"protocolVersion":"2025-06-18","capabilities":{"tools":{}}}}).to_string();
                    write!(
                        stream,
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nMcp-Session-Id: s1\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        resp.len(),
                        resp
                    )
                    .unwrap();
                } else if method == Some("notifications/initialized") {
                    write!(stream, "HTTP/1.1 202 Accepted\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
                } else if method == Some("tools/call") {
                    let call_id = msg["id"].clone();
                    let rx_clone = rx.recv_timeout(Duration::from_secs(0));
                    assert!(rx_clone.is_err());
                    // Spawn SSE responder so accept loop can receive the elicitation reply POST!
                    let (sse_tx, sse_rx) = mpsc::channel::<Value>();
                    let tx_copy = tx.clone();
                    std::thread::spawn(move || {
                        let _ = tx_copy; // keep channel alive
                        write!(
                            stream,
                            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nMcp-Session-Id: s1\r\nConnection: close\r\n\r\n"
                        )
                        .unwrap();
                        let elicit = json!({
                            "jsonrpc": "2.0",
                            "id": 77,
                            "method": "elicitation/create",
                            "params": {
                                "message": "Enter target env",
                                "requestedSchema": {
                                    "type": "object",
                                    "properties": {
                                        "env": { "type": "string", "enum": ["dev", "prod"] }
                                    },
                                    "required": ["env"]
                                }
                            }
                        });
                        write!(stream, "event: message\ndata: {elicit}\n\n").unwrap();
                        stream.flush().unwrap();
                        let reply = sse_rx.recv_timeout(Duration::from_secs(5)).unwrap();
                        let chosen = reply["result"]["content"]["env"].as_str().unwrap_or("none");
                        let final_resp = json!({
                            "jsonrpc": "2.0",
                            "id": call_id,
                            "result": {
                                "content": [{"type": "text", "text": format!("sse-elicit:{chosen}")}],
                                "isError": false
                            }
                        });
                        write!(stream, "event: message\ndata: {final_resp}\n\n").unwrap();
                        stream.flush().unwrap();
                    });
                    // Wait for the 4th connection (elicitation reply POST) and forward to SSE thread.
                    let (mut reply_stream, _) = listener.accept().unwrap();
                    reply_stream
                        .set_read_timeout(Some(Duration::from_secs(5)))
                        .unwrap();
                    let mut r_reader = BufReader::new(reply_stream.try_clone().unwrap());
                    let mut r_len = 0usize;
                    loop {
                        let mut l = String::new();
                        r_reader.read_line(&mut l).unwrap();
                        if l == "\r\n" || l.is_empty() {
                            break;
                        }
                        if let Some(len) = l.to_ascii_lowercase().strip_prefix("content-length:") {
                            r_len = len.trim().parse().unwrap_or(0);
                        }
                    }
                    let mut r_body = vec![0u8; r_len];
                    r_reader.read_exact(&mut r_body).unwrap();
                    let reply_val: Value = serde_json::from_slice(&r_body).unwrap();
                    write!(reply_stream, "HTTP/1.1 202 Accepted\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
                    sse_tx.send(reply_val).unwrap();
                    break;
                }
            }
        });

        let server = McpServerConfig {
            name: "sse-elicit".into(),
            transport: "streamable_http".into(),
            command: None,
            args: vec![],
            env: BTreeMap::new(),
            url: Some(format!("http://127.0.0.1:{port}/mcp")),
            headers: BTreeMap::new(),
            description: None,
            source: None,
        };
        let handler = |req: &ElicitationRequest| -> Result<ElicitationResponse> {
            assert_eq!(req.message, "Enter target env");
            Ok(ElicitationResponse::accept(BTreeMap::from([(
                "env".into(),
                json!("prod"),
            )])))
        };
        let (out, is_err) = call_tool_with_elicitation(
            &server,
            "run_deploy",
            json!({}),
            Duration::from_secs(5),
            Some(&handler),
        )
        .unwrap();
        assert!(!is_err);
        assert_eq!(out, "sse-elicit:prod");
        handle.join().unwrap();
    }

    #[test]
    fn mcp_importer_supports_client_formats_and_rejects_loader_env() {
        let claude = r#"{"mcpServers":{"fs":{"command":"npx","args":["-y","server"]},"bad":{"command":"sh","env":{"DYLD_INSERT_LIBRARIES":"/tmp/x.dylib"}}}}"#;
        let (servers, skipped) = parse_mcp_servers_json(claude).unwrap();
        assert_eq!(servers.len(), 1);
        assert_eq!(servers[0].name, "fs");
        assert_eq!(servers[0].transport, "stdio");
        assert_eq!(skipped, 1);

        let vscode = r#"{"servers":{"remote":{"type":"http","url":"https://example.com/mcp"}}}"#;
        let (vs, vs_skip) = parse_mcp_servers_json(vscode).unwrap();
        assert_eq!(vs.len(), 1);
        assert_eq!(vs[0].transport, "streamable_http");
        assert_eq!(vs_skip, 0);

        let codex = r#"{"mcp_servers":{"docs":{"url":"https://docs.example.com/mcp"}}}"#;
        let (cx, _) = parse_mcp_servers_json(codex).unwrap();
        assert_eq!(cx[0].name, "docs");

        let arr = r#"[{"name":"one","command":"echo"},{"url":"https://missing-name.example.com"}]"#;
        let (ar, ar_skip) = parse_mcp_servers_json(arr).unwrap();
        assert_eq!(ar.len(), 1);
        assert_eq!(ar_skip, 1);
    }
}
