//! HTTP client for separately hosted, untrusted XCast extensions.
use anyhow::{bail, Context, Result};
use reqwest::{
    blocking::{Client as Http, Response},
    redirect::Policy,
    Url,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{HashSet, VecDeque},
    env,
    fs::{self, OpenOptions},
    io::{Read, Write},
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
    path::Path,
    sync::mpsc,
    thread,
    time::Duration,
};

const MAX_RESPONSE: u64 = 4 * 1024 * 1024;
const MAX_MESSAGE: usize = 1024 * 1024;
const MAX_CONFIG: u64 = 128 * 1024;
pub const LEGACY_RUNTIME: &str = "legacy";

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Runtime {
    pub id: String,
    pub name: String,
    pub url: String,
    token: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_image: Option<String>,
}

impl Runtime {
    pub fn catalog_id(package: &xcast_core::ContainerPackageManifest) -> String {
        use sha2::{Digest, Sha256};
        let hash = Sha256::digest(format!("xcast-store-container:{}:{}", package.publisher_account_id, package.name));
        uuid::Uuid::from_bytes(hash[..16].try_into().expect("16-byte catalog identity")).to_string()
    }
    pub fn pending(package: &xcast_core::ContainerPackageManifest) -> Self {
        Self { id: Self::catalog_id(package), name: package.name.clone(), url: String::new(),
            token: String::new(), pending_image: Some(package.image.clone()) }
    }
}

#[derive(Serialize, Deserialize, Default)]
struct RuntimeFile {
    runtimes: Vec<Runtime>,
}

#[derive(Clone)]
pub struct Client {
    url: Url,
    token: String,
    http: Http,
    identity: String,
    managed_image: Option<(String, String)>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct RemoteTool {
    pub name: String,
    pub title: String,
    #[serde(default)]
    pub description: Option<String>,
}
#[derive(Clone, Debug, Deserialize)]
pub struct RemoteExtension {
    pub id: String,
    pub title: String,
    pub commands: Vec<RemoteCommand>,
    #[serde(default)]
    pub tools: Vec<RemoteTool>,
    #[serde(default)]
    pub permissions: Vec<String>,
    #[serde(default)]
    pub oauth: Vec<crate::remote_oauth::Provider>,
}
#[derive(Clone, Debug, Deserialize)]
pub struct RemoteCommand {
    pub name: String,
    pub title: String,
    pub mode: String,
    #[serde(default)]
    #[allow(dead_code)]
    pub interval: Option<String>,
    #[serde(default, rename = "intervalSeconds")]
    pub interval_seconds: Option<u64>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RemoteTarget {
    #[serde(rename = "runtimeId", default = "legacy_runtime")]
    pub runtime_id: String,
    #[serde(rename = "runtimeUrl", default)]
    pub runtime_url: Option<String>,
    #[serde(rename = "remoteExtensionId")]
    pub remote_extension_id: String,
    pub command: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    #[serde(rename = "intervalSeconds", default, skip_serializing_if = "Option::is_none")]
    pub interval_seconds: Option<u64>,
}

fn legacy_runtime() -> String {
    LEGACY_RUNTIME.to_owned()
}

impl Client {
    fn check_safety(&self) -> Result<()> {
        if let Some((id, image)) = &self.managed_image { crate::extension_safety::check_runtime_image(id, image)?; }
        Ok(())
    }
    pub fn new(url: &str, token: &str) -> Result<Self> {
        let mut url = Url::parse(url).context("invalid extension server URL")?;
        if url.username() != ""
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
            || url.path() != "/"
        {
            bail!("extension server URL must be an origin without credentials, path, query or fragment");
        }
        let local = url
            .host_str()
            .and_then(|host| {
                host.trim_matches(['[', ']'])
                    .parse::<std::net::IpAddr>()
                    .ok()
            })
            .is_some_and(|ip| ip.is_loopback());
        if url.scheme() != "https" && !(url.scheme() == "http" && local) {
            bail!("extension server requires HTTPS or a loopback IP");
        }
        if token.is_empty() || token.len() > 4096 || token.chars().any(char::is_control) {
            bail!("invalid extension token");
        }
        url.set_path("/");
        let http = Http::builder()
            .redirect(Policy::none())
            .timeout(Duration::from_secs(10))
            .build()?;
        Ok(Self {
            identity: url.to_string(),
            managed_image: None,
            url,
            token: token.to_owned(),
            http,
        })
    }
    fn request(&self, method: reqwest::Method, path: &str, body: Option<&Value>) -> Result<Value> {
        self.request_with_timeout(method, path, body, None)
    }
    fn request_with_timeout(&self, method: reqwest::Method, path: &str, body: Option<&Value>, timeout: Option<Duration>) -> Result<Value> {
        self.check_safety()?;
        let url = self.url.join(path)?;
        let mut req = self.http.request(method, url).bearer_auth(&self.token);
        if let Some(timeout) = timeout {
            req = req.timeout(timeout);
        }
        if let Some(body) = body {
            if serde_json::to_vec(body)?.len() > MAX_MESSAGE {
                bail!("extension request exceeds 1 MiB");
            }
            req = req.json(body);
        }
        let response = req
            .send()
            .context("extension server unavailable")?
            .error_for_status()
            .context("extension server rejected request")?;
        read_response(response)
    }
    pub fn extensions(&self) -> Result<Vec<RemoteExtension>> {
        self.extensions_with_timeout(Duration::from_secs(10))
    }
    pub(crate) fn extensions_with_timeout(&self, timeout: Duration) -> Result<Vec<RemoteExtension>> {
        let value = self.request_with_timeout(reqwest::Method::GET, "v1/extensions", None, Some(timeout))?;
        let extensions: Vec<RemoteExtension> = serde_json::from_value(value["extensions"].clone())
            .context("invalid extension catalog")?;
        if extensions.len() > 1024
            || extensions.iter().any(|e| {
                !valid_id(&e.id)
                    || e.title.len() > 512
                    || e.commands.len() > 256
                    || e.commands.iter().any(|c| {
                        !valid_id(&c.name)
                            || c.title.len() > 512
                            || !matches!(c.mode.as_str(), "view" | "no-view" | "menu-bar")
                    })
                    || e.tools.len() > 64
                    || e.tools.iter().any(|t| {
                        !valid_id(&t.name)
                            || t.title.len() > 512
                            || t.description.as_deref().is_some_and(|d| d.len() > 2048)
                    })
            })
        {
            bail!("invalid extension catalog");
        }
        for extension in &extensions { crate::remote_oauth::validate(&extension.oauth)?; }
        Ok(extensions)
    }

    pub fn invoke_tool(&self, extension_id: &str, tool: &str, input: Value) -> Result<Value> {
        if !valid_id(extension_id) || !valid_id(tool) {
            bail!("invalid extension or tool identifier");
        }
        if let Some(managed) = xcast_core::enterprise_policy::load_effective_managed_policy()? {
            managed.enforce_extension(extension_id, None, xcast_core::enterprise_policy::unix_now())?;
        }
        if !input.is_object() {
            bail!("tool input must be a JSON object");
        }
        let body = json!({
            "extensionId": extension_id,
            "tool": tool,
            "input": input,
        });
        let resp = self.request_with_timeout(
            reqwest::Method::POST,
            "v1/tools",
            Some(&body),
            Some(Duration::from_secs(12)),
        )?;
        if resp["ok"] == true {
            return Ok(resp["value"].clone());
        }
        bail!(
            "remote tool failed: {}",
            resp["error"].as_str().unwrap_or("unknown error")
        );
    }
}
pub fn config_path() -> std::path::PathBuf {
    xcast_core::default_db_path().with_file_name("extension-runtime.json")
}

pub fn save_config(url: &str, token: &str) -> Result<()> {
    save_runtime(LEGACY_RUNTIME, "Default", url, token)
}

fn read_config_at(path: &Path) -> Result<Vec<Runtime>> {
    let mut file = match OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
    {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error).context("cannot read extension runtime configuration"),
    };
    if !file.metadata()?.is_file() {
        bail!("invalid extension runtime configuration");
    }
    let mut bytes = Vec::new();
    (&mut file).take(MAX_CONFIG + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_CONFIG {
        bail!("invalid extension runtime configuration");
    }
    let value: Value =
        serde_json::from_slice(&bytes).context("invalid extension runtime configuration")?;
    let runtimes = if value.get("runtimes").is_some() {
        serde_json::from_value::<RuntimeFile>(value)
            .context("invalid extension runtime configuration")?
            .runtimes
    } else {
        vec![Runtime {
            id: LEGACY_RUNTIME.into(),
            name: "Default".into(),
            url: value["url"]
                .as_str()
                .context("extension runtime URL missing")?
                .to_owned(),
            token: value["token"]
                .as_str()
                .context("extension runtime token missing")?
                .to_owned(),
            pending_image: None,
        }]
    };
    let mut ids = HashSet::new();
    if runtimes.len() > 16 {
        bail!("too many extension runtimes");
    }
    for runtime in &runtimes {
        if !(runtime.id == LEGACY_RUNTIME || uuid::Uuid::parse_str(&runtime.id).is_ok())
            || !ids.insert(&runtime.id)
            || runtime.name.trim().is_empty()
            || runtime.name.len() > 128
            || runtime.name.chars().any(char::is_control)
        {
            bail!("invalid extension runtime configuration");
        }
        Client::new(&runtime.url, &runtime.token)?;
    }
    Ok(runtimes)
}

pub fn runtimes() -> Result<Vec<Runtime>> {
    match (
        env::var("XCAST_EXTENSIONS_URL"),
        env::var("XCAST_EXTENSIONS_TOKEN"),
    ) {
        (Ok(url), Ok(token)) => {
            Client::new(&url, &token)?;
            Ok(vec![Runtime {
                id: LEGACY_RUNTIME.into(),
                name: "Environment".into(),
                url,
                token,
                pending_image: None,
            }])
        }
        (Err(env::VarError::NotPresent), Err(env::VarError::NotPresent)) => {
            read_config_at(&config_path())
        }
        _ => bail!("both XCAST_EXTENSIONS_URL and XCAST_EXTENSIONS_TOKEN are required"),
    }
}

pub fn client_for(id: &str) -> Result<Client> {
    let runtime = runtimes()?
        .into_iter()
        .find(|runtime| runtime.id == id)
        .context("extension runtime is not configured")?;
    let mut client = Client::new(&runtime.url, &runtime.token)?;
    client.managed_image = crate::extension_safety::runtime_image(id)?.map(|image| (id.to_owned(), image));
    Ok(client)
}

pub(crate) fn token_for_managed(id: &str) -> Result<String> {
    if environment_override() {
        bail!("environment-controlled extension connections cannot be edited");
    }
    Ok(runtimes()?.into_iter().find(|runtime| runtime.id == id)
        .context("extension runtime is not configured")?.token)
}

pub fn client_for_target(target: &RemoteTarget) -> Result<Client> {
    let runtime = runtimes()?
        .into_iter()
        .find(|runtime| runtime.id == target.runtime_id)
        .context("extension runtime is not configured")?;
    if target.runtime_url.as_deref() != Some(runtime.url.as_str()) {
        bail!("extension connection changed; refresh Docker extensions before launching");
    }
    let mut client = Client::new(&runtime.url, &runtime.token)?;
    client.managed_image = crate::extension_safety::runtime_image(&runtime.id)?.map(|image| (runtime.id.clone(), image));
    client.identity = format!("{} ({})\n{}", runtime.name, runtime.id, client.url);
    Ok(client)
}

fn lock_config(path: &Path) -> Result<std::fs::File> {
    let parent = path.parent().context("invalid configuration path")?;
    fs::create_dir_all(parent)?;
    fs::set_permissions(parent, fs::Permissions::from_mode(0o700))?;
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(parent.join(".extension-runtime.lock"))?;
    if unsafe { libc::flock(std::os::fd::AsRawFd::as_raw_fd(&lock), libc::LOCK_EX) } != 0 {
        return Err(std::io::Error::last_os_error())
            .context("lock extension runtime configuration");
    }
    Ok(lock)
}

fn update_config_at(
    path: &Path,
    update: impl FnOnce(&mut Vec<Runtime>) -> Result<()>,
) -> Result<()> {
    let _lock = lock_config(path)?;
    update_config_locked(path, update)
}

fn update_config_locked(
    path: &Path,
    update: impl FnOnce(&mut Vec<Runtime>) -> Result<()>,
) -> Result<()> {
    let parent = path.parent().context("invalid configuration path")?;
    let mut runtimes = read_config_at(path)?;
    update(&mut runtimes)?;
    let temp = parent.join(format!(".extension-runtime-{}", uuid::Uuid::new_v4()));
    let result = (|| -> Result<()> {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temp)?;
        serde_json::to_writer(&mut file, &RuntimeFile { runtimes })?;
        file.flush()?;
        file.sync_all()?;
        fs::rename(&temp, path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}

pub fn save_runtime(id: &str, name: &str, url: &str, token: &str) -> Result<()> {
    save_runtime_inner(id, name, url, token, None)
}

pub(crate) fn save_pending_runtime(id: &str, name: &str, url: &str, token: &str, image: &str) -> Result<()> {
    save_runtime_inner(id, name, url, token, Some(image))
}

fn save_runtime_inner(id: &str, name: &str, url: &str, token: &str, pending: Option<&str>) -> Result<()> {
    if environment_override() {
        bail!("environment-controlled extension connections cannot be edited");
    }
    if !(id == LEGACY_RUNTIME || uuid::Uuid::parse_str(id).is_ok())
        || name.trim().is_empty()
        || name.len() > 128
        || name.chars().any(char::is_control)
    {
        bail!("invalid runtime name or identity");
    }
    update_config_at(&config_path(), |runtimes| {
        let previous = runtimes.iter().find(|runtime| runtime.id == id);
        let token = if token.is_empty() {
            previous.map(|runtime| runtime.token.as_str()).unwrap_or("")
        } else {
            token
        };
        Client::new(url, token)?;
        let runtime = Runtime {
            id: id.into(),
            name: name.trim().into(),
            url: url.into(),
            token: token.into(),
            pending_image: pending.map(str::to_owned).or_else(|| previous.and_then(|runtime| runtime.pending_image.clone())),
        };
        if let Some(index) = runtimes.iter().position(|item| item.id == id) {
            runtimes[index] = runtime;
        } else {
            if runtimes.len() >= 16 {
                bail!("too many extension runtimes");
            }
            runtimes.push(runtime);
        }
        Ok(())
    })
}

pub(crate) fn set_pending_image(id: &str, image: Option<&str>) -> Result<()> {
    if environment_override() { bail!("environment-controlled extension connections cannot be edited"); }
    update_config_at(&config_path(), |runtimes| {
        let runtime = runtimes.iter_mut().find(|runtime| runtime.id == id)
            .context("extension runtime is not configured")?;
        runtime.pending_image = image.map(str::to_owned);
        Ok(())
    })
}

pub fn environment_override() -> bool {
    env::var_os("XCAST_EXTENSIONS_URL").is_some() || env::var_os("XCAST_EXTENSIONS_TOKEN").is_some()
}

pub fn with_current_runtime<T>(runtime: &Runtime, action: impl FnOnce() -> Result<T>) -> Result<T> {
    let _lock = lock_config(&config_path())?;
    if !runtimes()?.iter().any(|current| current == runtime) {
        bail!("extension connection changed during refresh");
    }
    action()
}

pub fn remove_runtime(id: &str, remove_entries: impl FnOnce() -> Result<()>) -> Result<()> {
    if environment_override() {
        bail!("environment-controlled extension connections cannot be removed");
    }
    let path = config_path();
    let _lock = lock_config(&path)?;
    update_config_locked(&path, |runtimes| {
        let old_len = runtimes.len();
        runtimes.retain(|runtime| runtime.id != id);
        if runtimes.len() == old_len {
            bail!("extension runtime is not configured");
        }
        Ok(())
    })?;
    remove_entries()
}
fn read_response(response: Response) -> Result<Value> {
    let mut bytes = Vec::new();
    response.take(MAX_RESPONSE + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_RESPONSE {
        bail!("extension response exceeds 4 MiB");
    }
    if bytes.is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_slice(&bytes).context("invalid extension response")
}
fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        && id != "."
        && id != ".."
}

struct RemoteSession<'a> {
    client: &'a Client,
    id: String,
}
impl RemoteSession<'_> {
    fn path(&self, suffix: &str) -> String {
        format!("v1/sessions/{}{suffix}", self.id)
    }
    fn send(&self, value: &Value) -> Result<()> {
        self.client
            .request(reqwest::Method::POST, &self.path("/messages"), Some(value))?;
        Ok(())
    }
}
impl Drop for RemoteSession<'_> {
    fn drop(&mut self) {
        let _ = self
            .client
            .request(reqwest::Method::DELETE, &self.path(""), None);
    }
}

/// Renders remote events using the existing native view. Host privileges are denied by default.
pub fn run_interactive(
    client: Client,
    extension: RemoteExtension,
    command: &str,
    args: Value,
    controls: mpsc::Receiver<Value>,
    events: mpsc::Sender<Value>,
) -> Result<()> {
    if !extension.commands.iter().any(|c| c.name == command) {
        bail!("unknown remote command");
    }
    if let Some(managed) = xcast_core::enterprise_policy::load_effective_managed_policy()? {
        managed.enforce_extension(
            &extension.id,
            None,
            xcast_core::enterprise_policy::unix_now(),
        )?;
    }
    let reply = client.request(
        reqwest::Method::POST,
        "v1/sessions",
        Some(&json!({"extensionId":extension.id,"command":command,"args":args})),
    )?;
    let id = reply["id"]
        .as_str()
        .filter(|id| valid_id(id))
        .context("invalid session id")?
        .to_owned();
    let session = RemoteSession {
        client: &client,
        id,
    };
    let mut sequence = 0u64;
    let mut request = 1u64;
    let mut grants = HashSet::new();
    let mut denied = HashSet::new();
    let mut pending = VecDeque::new();
    let mut files = crate::remote_files::SessionFiles::new(&extension.permissions);
    let mut oauth = crate::remote_oauth::Session::default();
    let declared = extension
        .permissions
        .iter()
        .any(|permission| permission == "clipboard.write");
    let browser_state = if extension.permissions.iter().any(|permission| permission == "browser.open") {
        "HTTPS open: confirmation required each time"
    } else {
        "HTTPS open: not declared"
    };
    let read_state = ["files.read", "clipboard.read"].map(|permission| {
        format!("{permission}: {}", if extension.permissions.iter().any(|p| p == permission) {
            "confirmation required each time"
        } else { "not declared" })
    }).join("; ");
    let permission_state = |clipboard: &str| format!("{clipboard}; {browser_state}; {read_state}");
    let _ = events.send(json!({"type":"xcast_permission_state", "state":permission_state(if declared { "Clipboard write: not requested" } else { "Clipboard write: not declared" })}));
    loop {
        loop {
            match pending
                .pop_front()
                .map(Ok)
                .unwrap_or_else(|| controls.try_recv())
            {
                Ok(mut value) => {
                    let kind = value["type"]
                        .as_str()
                        .context("invalid extension control")?;
                    if kind == "close" {
                        return Ok(());
                    }
                    if !matches!(
                        kind,
                        "action"
                            | "toast_action"
                            | "link"
                            | "metadata_link"
                            | "pop"
                            | "search"
                            | "selection"
                            | "load_more"
                            | "dropdown"
                            | "field"
                            | "focus"
                    ) {
                        bail!("unsupported remote control");
                    }
                    if kind == "field" && value["file_picker"] == true
                        && extension.permissions.iter().any(|p| p == "files.read")
                    {
                        if let Err(error) = files.grant_picker_paths(&value["value"]) {
                            let _ = events.send(json!({"type":"hud","text":format!("File access not granted: {error}")}));
                        }
                    }
                    request += 1;
                    value["request_id"] = json!(request.to_string());
                    session.send(&value)?;
                }
                Err(mpsc::TryRecvError::Disconnected) => return Ok(()),
                Err(mpsc::TryRecvError::Empty) => break,
            }
        }
        let response = client.request(
            reqwest::Method::GET,
            &format!("{}?after={sequence}", session.path("/events")),
            None,
        )?;
        let batch = response["events"]
            .as_array()
            .context("invalid extension events")?;
        for event in batch {
            let next = event["seq"]
                .as_u64()
                .context("invalid extension sequence")?;
            if next != sequence + 1 {
                bail!("extension event sequence lost");
            }
            sequence = next;
            let mut message = event["message"].clone();
            match message["type"].as_str() {
                Some("host_call") => {
                    let mut cancelled = false;
                    if declared
                        && message["method"] == "clipboard_copy"
                        && !grants.contains("clipboard.write")
                        && !denied.contains("clipboard.write")
                    {
                        let _ = events.send(json!({"type":"xcast_permission_state", "state":permission_state("Clipboard write: awaiting approval")}));
                    }
                    let answer = if message["method"].as_str().is_some_and(|method| method.starts_with("oauth_")) {
                        remote_oauth_call(&message, &extension, &client, &mut oauth, &controls, &mut pending, &mut cancelled)
                    } else if matches!(message["method"].as_str(), Some("file_read" | "clipboard_read")) {
                        read_host_value_with(&message, &extension, &client.identity, &files,
                            &controls, &mut pending, &mut cancelled,
                            |purpose, details, controls, pending, cancelled| {
                                let allowed = confirm_host_access(purpose, "Share", details, controls, pending, cancelled)?;
                                client.check_safety()?;
                                Ok(allowed)
                            },
                            || crate::clipboard::request(&json!({"method":"read_text"})))
                    } else { remote_host_call(
                        &message,
                        &extension,
                        &client.identity,
                        &mut grants,
                        &mut denied,
                        &controls,
                        &mut pending,
                        &mut cancelled,
                        || client.check_safety(),
                    ) };
                    if cancelled {
                        return Ok(());
                    }
                    if declared && message["method"] == "clipboard_copy" {
                        let state = if grants.contains("clipboard.write") {
                            "Clipboard write: allowed for this session"
                        } else if denied.contains("clipboard.write") {
                            "Clipboard write: denied for this session"
                        } else {
                            "Clipboard write: not requested"
                        };
                        let _ =
                            events.send(json!({"type":"xcast_permission_state", "state":permission_state(state)}));
                    }
                    let response = match answer {
                        Ok(value) => {
                            json!({"type":"host_result","call_id":message["call_id"],"ok":true,"value":value})
                        }
                        Err(error) => {
                            json!({"type":"host_result","call_id":message["call_id"],"ok":false,"error":error.to_string()})
                        }
                    };
                    session.send(&response)?;
                }
                Some(
                    "view"
                    | "result"
                    | "toast"
                    | "toast_hide"
                    | "hud"
                    | "window_closed"
                    | "focus_request"
                    | "field_reset"
                    | "search_clear_request",
                ) => {
                    sanitize_view(&mut message);
                    if events.send(message).is_err() {
                        return Ok(());
                    }
                }
                _ => {}
            }
        }
        if response["closed"] == true {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(50));
    }
}

// Preserve ordinary controls while permission is pending, but stop on close/disconnect.
fn session_active(controls: &mpsc::Receiver<Value>, pending: &mut VecDeque<Value>) -> bool {
    loop {
        match controls.try_recv() {
            Ok(value) if value["type"] == "close" => return false,
            Ok(value) => pending.push_back(value),
            Err(mpsc::TryRecvError::Empty) => return true,
            Err(mpsc::TryRecvError::Disconnected) => return false,
        }
    }
}

// Keep close/revocation responsive while the browser or provider is pending.
fn oauth_wait(
    controls: &mpsc::Receiver<Value>, pending: &mut VecDeque<Value>, cancelled: &mut bool,
    check: impl Fn() -> Result<()>,
    operation: impl FnOnce(std::sync::Arc<std::sync::atomic::AtomicBool>) -> Result<Value> + Send + 'static,
) -> Result<Value> {
    use std::sync::{Arc, atomic::{AtomicBool, Ordering}};
    let stop = Arc::new(AtomicBool::new(false));
    struct Cancel(Arc<AtomicBool>);
    impl Drop for Cancel { fn drop(&mut self) { self.0.store(true, Ordering::Relaxed); } }
    let _cancel = Cancel(stop.clone());
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || { let _ = tx.send(operation(stop)); });
    loop {
        if !session_active(controls, pending) { *cancelled = true; bail!("extension session closed"); }
        check()?;
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(result) => {
                check()?;
                if !session_active(controls, pending) { *cancelled = true; bail!("extension session closed"); }
                return result;
            },
            Err(mpsc::RecvTimeoutError::Timeout) => {},
            Err(mpsc::RecvTimeoutError::Disconnected) => bail!("OAuth host worker stopped"),
        }
    }
}

fn remote_oauth_call(
    message: &Value, extension: &RemoteExtension, client: &Client, oauth: &mut crate::remote_oauth::Session,
    controls: &mpsc::Receiver<Value>, pending: &mut VecDeque<Value>, cancelled: &mut bool,
) -> Result<Value> {
    use sha2::{Digest, Sha256};
    client.check_safety()?;
    anyhow::ensure!(extension.permissions.iter().any(|p| p == "oauth"), "OAuth permission is not declared");
    crate::remote_oauth::validate(&extension.oauth)?;
    let payload = &message["payload"];
    let id = payload["providerId"].as_str().or_else(|| payload["providerName"].as_str()).context("OAuth provider ID required")?;
    let provider = extension.oauth.iter().find(|p| p.id == id).context("OAuth provider is not declared")?;
    let method = message["method"].as_str().context("OAuth operation required")?;
    provider.check(method,payload)?;
    let raw = !matches!(method,"oauth_connect"|"oauth_status"|"oauth_request"|"oauth_remove_tokens");
    if raw { anyhow::ensure!(extension.permissions.iter().any(|p|p == "oauth.raw-tokens"), "Direct OAuth tokens require the high-risk oauth.raw-tokens permission; use OAuth.HostClient"); }
    let approval = format!("{}:{id}", if raw {"raw"} else {"broker"});
    if !oauth.approved.contains(&approval) {
        let warning = if raw { "High-risk permission: OAuth tokens will be shared with this extension runtime. It can copy them and use them outside XCast until revoked." }
            else { "Tokens stay on this Mac. Allow this extension to sign in and request the declared API scopes and destinations for this session?" };
        let rules = provider.api.iter().map(|r|format!("{} {}{}",r.methods.join(", "),r.origin,r.path_prefix)).collect::<Vec<_>>().join("\n");
        let details = format!("{}\n{}\n{}\n\n{}\n{}\n{}\n{}\n{}\n\n{}\n{}\n\n{}", extension.title,extension.id,client.identity,
            provider.id,provider.client_id,provider.authorization_endpoint,provider.token_endpoint,provider.revocation_endpoint.as_deref().unwrap_or(""),
            provider.scopes.join(" "),rules,crate::i18n::text(warning));
        anyhow::ensure!(confirm_host_access("OAuth", "Allow", &details,controls,pending,cancelled)?, "OAuth access denied");
        client.check_safety()?;
        oauth.approved.insert(approval);
    }
    let identity = format!("{}:{:x}", client.identity, Sha256::digest(&client.token));
    let directory = provider.namespace(&identity,&extension.id);
    let label = format!("{} · {} · {}", extension.title,provider.id,client.identity);
    write_if_active(controls,pending,cancelled,||client.check_safety())?;
    match method {
        "oauth_connect" => {
            let previous = crate::oauth_accounts::snapshot(&directory,&provider.id)?;
            let request = crate::oauth_broker::connect(provider,&mut oauth.reservations)?;
            let listener = oauth.reservations.take(&request)?.context("Missing OAuth listener")?;
            let provider = provider.clone();
            oauth_wait(controls,pending,cancelled,||client.check_safety(),move |stop| {
                let reply = crate::oauth::authorize_reserved(&request,&stop,Some(listener))?;
                anyhow::ensure!(!stop.load(std::sync::atomic::Ordering::Acquire), "OAuth authorization cancelled");
                let tokens = crate::extension::oauth_token_request(&json!({"endpoint":provider.token_endpoint,"clientId":provider.client_id,
                    "authorizationCode":reply["authorizationCode"],"redirectURI":request["redirectURI"],"codeVerifier":request["codeVerifier"]}),false)?;
                crate::oauth_broker::store(&provider,&directory,&tokens,&previous,&label)?;
                Ok(json!({"connected":true}))
            })
        },
        "oauth_status" => {
            let tokens = crate::oauth_accounts::tokens("oauth_get_tokens",&provider.token_payload(&json!({"authorizationLabel":label})),&directory)?;
            Ok(json!({"connected":tokens["accessToken"].is_string()}))
        },
        "oauth_request" => {
            let provider = provider.clone(); let payload = payload.clone();
            oauth_wait(controls,pending,cancelled,||client.check_safety(),move |_| crate::oauth_broker::request(&provider,&directory,&payload,&label))
        },
        "oauth_prepare_loopback" => oauth.reservations.prepare(payload),
        "oauth_authorize" => {
            let listener = oauth.reservations.take(payload)?.context("Prepare a loopback callback before authorization")?;
            let request = payload.clone();
            let reply = oauth_wait(controls,pending,cancelled,||client.check_safety(),move |stop| {
                crate::oauth::authorize_reserved(&request,&stop,Some(listener))
            })?;
            oauth.authorized(id,payload,&reply)?;
            Ok(reply)
        },
        "oauth_exchange_code" | "oauth_refresh_tokens" => {
            if method == "oauth_exchange_code" { oauth.exchange(id,payload)?; }
            let request = payload.clone();
            let refresh = method == "oauth_refresh_tokens";
            oauth_wait(controls,pending,cancelled,||client.check_safety(),move |_| crate::extension::oauth_token_request(&request,refresh))
        },
        "oauth_get_tokens" | "oauth_set_tokens" | "oauth_remove_tokens" => {
            // Credential rotation creates a fresh namespace, even at the same runtime URL.
            let mut payload = provider.token_payload(payload);
            payload["authorizationLabel"] = json!(label);
            crate::extension::oauth_tokens(method, &payload, &directory)
        },
        _ => bail!("Unsupported Docker OAuth operation"),
    }
}

fn write_if_active<T>(
    controls: &mpsc::Receiver<Value>,
    pending: &mut VecDeque<Value>,
    cancelled: &mut bool,
    write: impl FnOnce() -> Result<T>,
) -> Result<T> {
    if !session_active(controls, pending) {
        *cancelled = true;
        bail!("extension session closed");
    }
    write()
}

#[allow(clippy::too_many_arguments)]
fn open_https_with(
    message: &Value,
    extension: &RemoteExtension,
    identity: &str,
    controls: &mpsc::Receiver<Value>,
    pending: &mut VecDeque<Value>,
    cancelled: &mut bool,
    confirm: impl FnOnce(&str, &mpsc::Receiver<Value>, &mut VecDeque<Value>, &mut bool) -> Result<bool>,
    open: impl FnOnce(&str) -> Result<()>,
) -> Result<Value> {
    if !extension.permissions.iter().any(|p| p == "browser.open") {
        bail!("host operation is not permitted");
    }
    let payload = &message["payload"];
    if payload.get("application").is_some() {
        bail!("choosing an application is not permitted");
    }
    let target = payload["target"].as_str().context("HTTPS URL required")?;
    if target.len() > 4096 || !target.starts_with("https://")
        || target.chars().any(|c| c.is_control() || c.is_whitespace() || c == '\\')
    {
        bail!("invalid HTTPS URL");
    }
    let url = Url::parse(target).context("invalid HTTPS URL")?;
    let authority = target[8..].split(['/', '?', '#']).next().unwrap_or("");
    if url.scheme() != "https" || url.host_str().is_none() || authority.contains('@')
        || !url.username().is_empty() || url.password().is_some()
    {
        bail!("invalid HTTPS URL");
    }
    let details = format!("Connection: {identity}\nExtension: {}\n\nOpen this URL?\n{target}\n\nThe browser may follow redirects.", extension.id);
    if !confirm(&details, controls, pending, cancelled)? {
        bail!("opening HTTPS URL was declined");
    }
    write_if_active(controls, pending, cancelled, || open(target))?;
    Ok(Value::Null)
}

fn confirm_host_access(
    purpose: &str,
    allow: &str,
    details: &str,
    controls: &mpsc::Receiver<Value>,
    pending: &mut VecDeque<Value>,
    cancelled: &mut bool,
) -> Result<bool> {
    let script = r#"
ObjC.import('AppKit');
function run(argv) {
    const app = $.NSApplication.sharedApplication;
    app.setActivationPolicy($.NSApplicationActivationPolicyAccessory);
    const alert = $.NSAlert.alloc.init;
    alert.messageText = $('XCast Extension: ' + argv[1]);
    alert.informativeText = 'Review the connection and requested access.';
    alert.addButtonWithTitle('Deny');
    alert.addButtonWithTitle($(argv[2]));
    const scroll = $.NSScrollView.alloc.initWithFrame($.NSMakeRect(0, 0, 500, 250));
    scroll.hasVerticalScroller = true;
    scroll.autohidesScrollers = false;
    scroll.borderType = $.NSBezelBorder;
    const view = $.NSTextView.alloc.initWithFrame($.NSMakeRect(0, 0, 480, 250));
    view.editable = false;
    view.selectable = true;
    view.verticallyResizable = true;
    view.horizontallyResizable = false;
    view.autoresizingMask = $.NSViewWidthSizable;
    view.textContainer.containerSize = $.NSMakeSize(480, 10000000);
    view.textContainer.widthTracksTextView = true;
    view.string = $(argv[0]);
    scroll.documentView = view;
    alert.accessoryView = scroll;
    view.setSelectedRange($.NSMakeRange(0, 0));
    view.scrollRangeToVisible($.NSMakeRange(0, 0));
    alert.window.layoutIfNeeded;
    view.layoutManager.ensureLayoutForTextContainer(view.textContainer);
    scroll.contentView.scrollToPoint($.NSMakePoint(0, 0));
    scroll.reflectScrolledClipView(scroll.contentView);
    // AppKit repositions the clip view while presenting the alert. Restore the
    // beginning once the modal run loop has completed that layout.
    ObjC.registerSubclass({name: 'XCastPermissionScrollReset', superclass: 'NSObject', methods: {
        'reset:': {types: ['void', ['id']], implementation: function(timer) {
            scroll.contentView.scrollToPoint($.NSMakePoint(0, 0));
            scroll.reflectScrolledClipView(scroll.contentView);
        }}
    }});
    const resetObserver = $.XCastPermissionScrollReset.alloc.init;
    const resetTimer = $.NSTimer.timerWithTimeIntervalTargetSelectorUserInfoRepeats(0.1, resetObserver, 'reset:', null, false);
    $.NSRunLoop.currentRunLoop.addTimerForMode(resetTimer, $.NSRunLoopCommonModes);
    app.activateIgnoringOtherApps(true);
    return Number(alert.runModal) === 1001 ? argv[2] : 'Deny';
}
"#;
    let mut child = std::process::Command::new("/usr/bin/osascript")
        .args(["-l", "JavaScript", "-e", script, details, purpose, allow])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn().context("show host permission")?;
    let deadline = std::time::Instant::now() + Duration::from_secs(35);
    let status = loop {
        if !session_active(controls, pending) {
            *cancelled = true;
            let _ = child.kill();
            let _ = child.wait();
            bail!("extension session closed");
        }
        if let Some(status) = child.try_wait()? { break status; }
        if std::time::Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            bail!("host permission timed out");
        }
        thread::sleep(Duration::from_millis(50));
    };
    let mut output = Vec::new();
    child.stdout.take().context("permission response unavailable")?.take(65).read_to_end(&mut output)?;
    Ok(status.success() && output.len() <= 64 && String::from_utf8_lossy(&output).trim() == allow)
}

#[allow(clippy::too_many_arguments)]
fn read_host_value_with(
    message: &Value,
    extension: &RemoteExtension,
    identity: &str,
    files: &crate::remote_files::SessionFiles,
    controls: &mpsc::Receiver<Value>,
    pending: &mut VecDeque<Value>,
    cancelled: &mut bool,
    confirm: impl FnOnce(&str, &str, &mpsc::Receiver<Value>, &mut VecDeque<Value>, &mut bool) -> Result<bool>,
    read_clipboard: impl FnOnce() -> Result<Value>,
) -> Result<Value> {
    let payload = &message["payload"];
    let file = message["method"] == "file_read";
    let (purpose, access) = if file {
        let path = files.selected_path(payload)?;
        ("Share File", format!("Share the contents of this selected file?\n{}\n\nUp to 512 KiB. This approval is for this read only.", path.display()))
    } else {
        if message["method"] != "clipboard_read"
            || !extension.permissions.iter().any(|p| p == "clipboard.read")
        {
            bail!("host operation is not permitted");
        }
        if payload.get("offset").is_some_and(|offset| offset.as_u64() != Some(0)) {
            bail!("only the current clipboard text is permitted");
        }
        ("Share Clipboard Text", "Share the current plain text on your clipboard?\nUp to 128 KiB. No history, files, images or HTML. This approval is for this read only.".into())
    };
    let details = format!("Connection: {identity}\nExtension: {}\n\n{access}", extension.id);
    if !session_active(controls, pending) {
        *cancelled = true;
        bail!("extension session closed");
    }
    if !confirm(purpose, &details, controls, pending, cancelled)? {
        bail!("sharing was declined");
    }
    write_if_active(controls, pending, cancelled, || {
        if file { files.read(payload) } else { read_clipboard() }
    })
}

#[allow(clippy::too_many_arguments)]
fn remote_host_call(
    message: &Value,
    extension: &RemoteExtension,
    identity: &str,
    grants: &mut HashSet<String>,
    denied: &mut HashSet<String>,
    controls: &mpsc::Receiver<Value>,
    pending: &mut VecDeque<Value>,
    cancelled: &mut bool,
    check_safety: impl Fn() -> Result<()>,
) -> Result<Value> {
    check_safety()?;
    if message["method"] == "open" {
        return open_https_with(
            message, extension, identity, controls, pending, cancelled,
            |details, controls, pending, cancelled| confirm_host_access("Open URL", "Open", details, controls, pending, cancelled),
            |target| {
                check_safety()?;
                if !std::process::Command::new("/usr/bin/open").arg("--").arg(target).status()?.success() {
                    bail!("opening HTTPS URL failed");
                }
                Ok(())
            },
        );
    }
    if message["method"] != "clipboard_copy"
        || !extension.permissions.iter().any(|p| p == "clipboard.write")
    {
        bail!("host operation is not permitted");
    }
    let payload = &message["payload"];
    if payload.get("file").is_some() || payload.get("html").is_some() {
        bail!("only text clipboard writes are permitted");
    }
    let text = payload["text"]
        .as_str()
        .context("clipboard text required")?;
    if text.len() > MAX_MESSAGE {
        bail!("clipboard text exceeds 1 MiB");
    }
    if denied.contains("clipboard.write") {
        bail!("clipboard permission denied for this session");
    }
    if !grants.contains("clipboard.write") {
        denied.insert("clipboard.write".to_owned());
        let script = "on run argv\ndisplay dialog ((item 1 of argv) & \" wants to copy text to your clipboard for this session.\") with title \"XCast Extension Permission\" buttons {\"Deny\", \"Allow\"} default button \"Deny\" giving up after 30\nreturn button returned of result\nend run";
        let mut child = std::process::Command::new("/usr/bin/osascript")
            .args(["-e", script, &extension.title])
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .context("show clipboard permission")?;
        let deadline = std::time::Instant::now() + Duration::from_secs(35);
        let status = loop {
            if !session_active(controls, pending) {
                *cancelled = true;
                let _ = child.kill();
                let _ = child.wait();
                bail!("extension session closed");
            }
            if let Some(status) = child.try_wait()? {
                break status;
            }
            if std::time::Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                bail!("clipboard permission timed out");
            }
            thread::sleep(Duration::from_millis(50));
        };
        let mut output = Vec::new();
        child
            .stdout
            .take()
            .context("permission response unavailable")?
            .take(65)
            .read_to_end(&mut output)?;
        if !status.success()
            || output.len() > 64
            || String::from_utf8_lossy(&output).trim() != "Allow"
        {
            bail!("clipboard permission denied");
        }
        denied.remove("clipboard.write");
        grants.insert("clipboard.write".to_owned());
    }
    write_if_active(controls, pending, cancelled, || {
        check_safety()?;
        crate::clipboard::request(
            &json!({"method":"write","text":text,"concealed":payload["concealed"] == true,"transient":payload["transient"] == true}),
        )
    })?;
    Ok(Value::Null)
}

fn sanitize_view(value: &mut Value) {
    match value {
        Value::Object(map) => {
            map.retain(|key, _| {
                let key = key.to_ascii_lowercase();
                !(key.contains("icon")
                    || key.contains("image")
                    || key.contains("path")
                    || key.contains("url")
                    || key == "href"
                    || key.starts_with("xcast")
                    || key == "developerhub"
                    || key == "storedirectory"
                    || key == "target"
                    || key == "launch")
            });
            for (key, value) in map.iter_mut() {
                if key == "markdown" {
                    if let Some(text) = value.as_str() {
                        // Untrusted Markdown must not make the native renderer fetch or open host paths.
                        let longest = text.split(|c| c != '`').map(str::len).max().unwrap_or(0);
                        let fence = "`".repeat(longest.max(2) + 1);
                        *value = json!(format!("{fence}text\n{text}\n{fence}"));
                    }
                } else {
                    sanitize_view(value);
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                sanitize_view(item);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn oauth_wait_cancels_workers_on_close_disconnect_or_safety_failure() {
        use std::sync::{Arc, atomic::{AtomicBool, Ordering}};
        for reason in 0..3 {
            let (tx, controls) = mpsc::channel();
            if reason == 0 { tx.send(json!({"type":"close"})).unwrap(); }
            if reason == 1 { drop(tx); }
            let stopped = Arc::new(AtomicBool::new(false));
            let observed = stopped.clone();
            let mut cancelled = false;
            let result = oauth_wait(&controls, &mut VecDeque::new(), &mut cancelled,
                || { if reason == 2 { bail!("disabled") } else { Ok(()) } },
                move |stop| {
                    while !stop.load(Ordering::Relaxed) { thread::sleep(Duration::from_millis(1)); }
                    observed.store(true, Ordering::Relaxed);
                    Ok(Value::Null)
                });
            assert!(result.is_err());
            assert_eq!(cancelled, reason != 2);
            let deadline = std::time::Instant::now() + Duration::from_secs(2);
            while !stopped.load(Ordering::Relaxed) && std::time::Instant::now() < deadline { thread::sleep(Duration::from_millis(1)); }
            assert!(stopped.load(Ordering::Relaxed));
        }
    }
    #[test]
    fn catalog_runtime_identity_survives_updates_and_isolates_publishers() {
        let mut package = xcast_core::ContainerPackageManifest {
            name: "demo".into(), publisher_account_id: uuid::Uuid::new_v4(),
            version: "1.0.0".parse().unwrap(), min_xcast_version: "0.1.0".parse().unwrap(),
            image: format!("demo@sha256:{}", "ab".repeat(32)) };
        let id = super::Runtime::pending(&package).id;
        package.version = "2.0.0".parse().unwrap();
        package.image = format!("demo@sha256:{}", "cd".repeat(32));
        assert_eq!(id, super::Runtime::pending(&package).id);
        package.publisher_account_id = uuid::Uuid::new_v4();
        assert_ne!(id, super::Runtime::pending(&package).id);
        uuid::Uuid::parse_str(&id).unwrap();
    }
    use super::*;
    #[test]
    fn only_safe_origins_and_identifiers() {
        assert!(Client::new("http://127.0.0.1:8788", "token").is_ok());
        assert!(Client::new("http://example.com", "token").is_err());
        assert!(Client::new("https://example.com/path", "token").is_err());
        assert!(Client::new("https://example.com", "a\nb").is_err());
        assert!(!valid_id("../x"));
        assert!(!valid_id(".."));
    }
    #[test]
    fn remote_view_cannot_supply_native_image_paths_or_links() {
        let mut value = json!({"type":"view","view":{"xcastSaas":"account","developerHub":true,"icon":"/etc/passwd","markdown_image_paths":{"x":"/etc/passwd"},"markdown":"![x](file:///etc/passwd)","items":[{"xcastScriptEntry":{"target":"unsafe"},"image":"http://localhost","title":"kept"}]}});
        sanitize_view(&mut value);
        assert!(value["view"].get("icon").is_none());
        assert!(value["view"].get("xcastSaas").is_none());
        assert!(value["view"].get("developerHub").is_none());
        assert!(value["view"]["items"][0].get("xcastScriptEntry").is_none());
        assert!(value["view"].get("markdown_image_paths").is_none());
        assert!(value["view"]["items"][0].get("image").is_none());
        assert_eq!(value["view"]["items"][0]["title"], "kept");
        assert!(value["view"]["markdown"]
            .as_str()
            .unwrap()
            .starts_with("```text\n"));
    }
    #[test]
    fn remote_non_view_events_are_sanitized_recursively() {
        for kind in ["result", "toast", "hud", "field_reset"] {
            let mut event = json!({"type":kind,"title":"kept","id":"id-1","payload":{"icon":"/etc/passwd","url":"file:///etc/passwd","xcastScriptEntry":{"target":"bad"},"items":[{"image":"bad","title":"kept"}]}});
            sanitize_view(&mut event);
            assert_eq!(event["type"], kind);
            assert_eq!(event["title"], "kept");
            assert_eq!(event["id"], "id-1");
            assert!(event["payload"].get("icon").is_none());
            assert!(event["payload"].get("url").is_none());
            assert!(event["payload"].get("xcastScriptEntry").is_none());
            assert!(event["payload"]["items"][0].get("image").is_none());
        }
    }
    #[test]
    fn remote_reads_require_selection_declaration_and_fresh_consent() -> Result<()> {
        let (_sender, controls) = mpsc::channel();
        let mut extension = RemoteExtension { id: "demo".into(), title: "Demo".into(), commands: vec![], tools: vec![], oauth: vec![], permissions: vec![] };
        let empty = crate::remote_files::SessionFiles::new(&[]);
        let message = json!({"method":"clipboard_read","payload":{"offset":0}});
        let never_confirm = |_: &str, _: &str, _: &mpsc::Receiver<Value>, _: &mut VecDeque<Value>, _: &mut bool| -> Result<bool> { panic!("unexpected confirmation") };
        assert!(read_host_value_with(&message, &extension, "runtime", &empty, &controls,
            &mut VecDeque::new(), &mut false, never_confirm, || panic!("unexpected clipboard read")).is_err());
        extension.permissions = vec!["files.read".into(), "clipboard.read".into()];
        let root = tempfile::tempdir()?;
        let path = root.path().join("selected");
        fs::write(&path, b"selected contents")?;
        let mut files = crate::remote_files::SessionFiles::new(&extension.permissions);
        let file_message = json!({"method":"file_read","payload":{"path":crate::extension::encode_path(&path)}});
        assert!(read_host_value_with(&file_message, &extension, "runtime", &files, &controls,
            &mut VecDeque::new(), &mut false, never_confirm, || unreachable!()).is_err());
        files.grant_picker_paths(&json!([crate::extension::encode_path(&path)]))?;
        assert!(read_host_value_with(&json!({"method":"clipboard_read","payload":{"offset":1}}), &extension, "runtime", &files, &controls,
            &mut VecDeque::new(), &mut false, never_confirm, || panic!("unexpected history read")).is_err());
        let reads = std::cell::Cell::new(0);
        let confirmations = std::cell::Cell::new(0);
        for allow in [false, true, true] {
            let result = read_host_value_with(&message, &extension, "Name (stable-id)\nhttps://runtime.example/", &files, &controls,
                &mut VecDeque::new(), &mut false,
                |purpose, details, _, _, _| {
                    assert_eq!(purpose, "Share Clipboard Text");
                    assert!(details.contains("Name (stable-id)\nhttps://runtime.example/") && details.contains("Extension: demo"));
                    confirmations.set(confirmations.get() + 1);
                    Ok(allow)
                }, || { reads.set(reads.get() + 1); Ok(json!({"text":"fixture"})) });
            assert_eq!(result.is_ok(), allow);
        }
        assert_eq!((confirmations.get(), reads.get()), (3, 2));
        let value = read_host_value_with(&file_message, &extension, "runtime", &files, &controls,
            &mut VecDeque::new(), &mut false,
            |purpose, details, _, _, _| { assert_eq!(purpose, "Share File"); assert!(details.contains(path.to_str().unwrap())); Ok(true) },
            || panic!("file request must not read clipboard"))?;
        use base64::Engine as _;
        assert_eq!(base64::engine::general_purpose::STANDARD.decode(value["data"].as_str().unwrap())?, b"selected contents");
        Ok(())
    }

    #[test]
    fn remote_read_approval_cannot_outlive_session() {
        let (sender, controls) = mpsc::channel();
        let extension = RemoteExtension { id: "demo".into(), title: "Demo".into(), commands: vec![], tools: vec![], oauth: vec![], permissions: vec!["clipboard.read".into()] };
        let mut cancelled = false;
        let result = read_host_value_with(&json!({"method":"clipboard_read","payload":{}}), &extension, "runtime",
            &crate::remote_files::SessionFiles::new(&[]), &controls, &mut VecDeque::new(), &mut cancelled,
            |_, _, _, _, _| { sender.send(json!({"type":"close"})).unwrap(); Ok(true) },
            || panic!("closed session read the clipboard"));
        assert!(result.is_err() && cancelled);
    }

    #[test]
    fn undeclared_and_arbitrary_host_operations_are_denied() {
        let (_sender, controls) = mpsc::channel();
        let ext = RemoteExtension {
            id: "demo".into(),
            title: "Demo".into(),
            commands: vec![],
            tools: vec![],
            permissions: vec![],
            oauth: vec![],
        };
        assert!(remote_host_call(
            &json!({"method":"clipboard_copy","payload":{"text":"x"}}),
            &ext,
            "test runtime",
            &mut HashSet::new(),
            &mut HashSet::new(),
            &controls,
            &mut VecDeque::new(),
            &mut false,
            || Ok(()),
        )
        .is_err());
        assert!(remote_host_call(
            &json!({"method":"process_exec"}),
            &ext,
            "test runtime",
            &mut HashSet::new(),
            &mut HashSet::new(),
            &controls,
            &mut VecDeque::new(),
            &mut false,
            || Ok(()),
        )
        .is_err());
        let mut declared = ext;
        declared.permissions.push("clipboard.write".into());
        let mut denied = HashSet::from(["clipboard.write".to_owned()]);
        assert!(remote_host_call(
            &json!({"method":"clipboard_copy","payload":{"text":"x"}}),
            &declared,
            "test runtime",
            &mut HashSet::new(),
            &mut denied,
            &controls,
            &mut VecDeque::new(),
            &mut false,
            || Ok(()),
        )
        .is_err());
    }
    #[test]
    fn https_open_requires_permission_and_safe_target() {
        let (_sender, controls) = mpsc::channel();
        let mut extension = RemoteExtension { id: "demo".into(), title: "Demo".into(), commands: vec![], tools: vec![], oauth: vec![], permissions: vec![] };
        let attempt = |payload: Value, extension: &RemoteExtension| {
            open_https_with(&json!({"payload": payload}), extension, "runtime identity", &controls,
                &mut VecDeque::new(), &mut false,
                |_, _, _, _| panic!("invalid request must not prompt"),
                |_| panic!("invalid request must not open"))
        };
        assert!(attempt(json!({"target":"https://example.com/"}), &extension).is_err());
        extension.permissions.push("browser.open".into());
        for target in ["http://example.com", "file:///tmp/a", "https://user@example.com", "https://@example.com", "https://example.com/\nnext", "https://example.com\\@evil.com", "https://"] {
            assert!(attempt(json!({"target":target}), &extension).is_err(), "{target:?}");
        }
        assert!(attempt(json!({"target":"https://example.com", "application":"Safari"}), &extension).is_err());
        assert!(attempt(json!({"target":"https://example.com", "application":null}), &extension).is_err());
        assert!(attempt(json!({"target":format!("https://example.com/{}", "a".repeat(4096))}), &extension).is_err());
    }

    #[test]
    fn https_open_confirms_every_invocation_and_close_cancels() {
        let (sender, controls) = mpsc::channel();
        let extension = RemoteExtension { id: "demo".into(), title: "Demo".into(), commands: vec![], tools: vec![], oauth: vec![], permissions: vec!["browser.open".into()] };
        let message = json!({"payload":{"target":"https://example.com/path?q=1#section"}});
        let mut pending = VecDeque::new();
        let mut cancelled = false;
        let mut prompts = 0;
        let mut opened = 0;
        for approve in [true, false] {
            let result = open_https_with(&message, &extension, "Name (id)\nhttps://runtime.example/", &controls,
                &mut pending, &mut cancelled,
                |details, _, _, _| {
                    prompts += 1;
                    assert!(details.contains("Name (id)\nhttps://runtime.example/"));
                    assert!(details.contains("Extension: demo"));
                    assert!(details.contains("https://example.com/path?q=1#section"));
                    Ok(approve)
                }, |target| { assert_eq!(target, "https://example.com/path?q=1#section"); opened += 1; Ok(()) });
            assert_eq!(result.is_ok(), approve);
        }
        assert_eq!((prompts, opened), (2, 1));
        let result = open_https_with(&message, &extension, "runtime", &controls, &mut pending, &mut cancelled,
            |_, _, _, _| { sender.send(json!({"type":"close"})).unwrap(); Ok(true) },
            |_| panic!("closed session must not open"));
        assert!(result.is_err() && cancelled);
    }
    #[test]
    fn closing_before_approved_write_cancels_and_preserves_controls() {
        let (sender, controls) = mpsc::channel();
        let mut pending = VecDeque::new();
        let mut cancelled = false;
        sender
            .send(json!({"type":"search","value":"first"}))
            .unwrap();
        assert!(session_active(&controls, &mut pending));
        sender
            .send(json!({"type":"selection","value":"second"}))
            .unwrap();
        sender.send(json!({"type":"close"})).unwrap();
        let mut wrote = false;
        assert!(
            write_if_active(&controls, &mut pending, &mut cancelled, || {
                wrote = true;
                Ok(())
            })
            .is_err()
        );
        assert!(cancelled && !wrote);
        assert_eq!(pending.pop_front().unwrap()["value"], "first");
        assert_eq!(pending.pop_front().unwrap()["value"], "second");
        let (sender, controls) = mpsc::channel();
        let mut cancelled = false;
        let mut wrote = false;
        write_if_active(&controls, &mut VecDeque::new(), &mut cancelled, || {
            wrote = true;
            Ok(())
        })
        .unwrap();
        assert!(wrote && !cancelled);
        drop(sender);
        let (sender, controls) = mpsc::channel();
        drop(sender);
        assert!(!session_active(&controls, &mut VecDeque::new()));
    }
    #[test]
    fn configuration_is_private_and_rejects_symlinks() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("config.json");
        let untouched = dir.path().join("untouched");
        fs::write(&untouched, "original")?;
        std::os::unix::fs::symlink(&untouched, &path)?;
        let write = |runtimes: &mut Vec<Runtime>| {
            runtimes.push(Runtime {
                id: LEGACY_RUNTIME.into(),
                name: "Default".into(),
                url: "http://127.0.0.1:8788".into(),
                token: "secret".into(),
                pending_image: None,
            });
            Ok(())
        };
        assert!(update_config_at(&path, write).is_err());
        assert_eq!(fs::read_to_string(&untouched)?, "original");
        fs::remove_file(&path)?;
        update_config_at(&path, write)?;
        assert_eq!(fs::metadata(&path)?.permissions().mode() & 0o777, 0o600);
        assert_eq!(
            serde_json::from_slice::<Value>(&fs::read(path)?)?["runtimes"][0]["token"],
            "secret"
        );
        Ok(())
    }
    #[test]
    fn configuration_migrates_legacy_and_rejects_invalid_files() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("config.json");
        fs::write(&path, r#"{"url":"http://127.0.0.1:8788","token":"secret"}"#)?;
        assert_eq!(read_config_at(&path)?[0].id, LEGACY_RUNTIME);
        update_config_at(&path, |items| {
            items.push(Runtime {
                id: uuid::Uuid::new_v4().to_string(),
                name: "Second".into(),
                url: "http://127.0.0.1:8789".into(),
                token: "other".into(),
                pending_image: None,
            });
            Ok(())
        })?;
        assert_eq!(read_config_at(&path)?.len(), 2);
        let mut data: Value = serde_json::from_slice(&fs::read(&path)?)?;
        data["runtimes"][1]["id"] = json!(LEGACY_RUNTIME);
        fs::write(&path, serde_json::to_vec(&data)?)?;
        assert!(read_config_at(&path).is_err());
        fs::write(&path, vec![b' '; MAX_CONFIG as usize + 1])?;
        assert!(read_config_at(&path).is_err());
        let target: RemoteTarget =
            serde_json::from_value(json!({"remoteExtensionId":"example","command":"hello"}))?;
        assert_eq!(target.runtime_id, LEGACY_RUNTIME);
        Ok(())
    }
    #[test]
    fn docker_runtime_smoke_when_configured() -> Result<()> {
        let Ok(url) = env::var("XCAST_REMOTE_SMOKE_URL") else {
            return Ok(());
        };
        let token = env::var("XCAST_REMOTE_SMOKE_TOKEN")?;
        let client = Client::new(&url, &token)?;
        let extension = client
            .extensions()?
            .into_iter()
            .find(|e| e.id == "docker-demo")
            .context("docker-demo missing")?;
        let (control, controls) = mpsc::channel();
        let (events, incoming) = mpsc::channel();
        let worker = thread::spawn(move || {
            run_interactive(client, extension, "hello", json!({}), controls, events)
        });
        let mut view = None;
        for _ in 0..10 {
            let event = incoming.recv_timeout(Duration::from_secs(10))?;
            if event["type"] == "view" {
                view = Some(event);
                break;
            }
        }
        assert!(view.is_some(), "Docker extension did not render a view");
        control.send(json!({"type":"close"}))?;
        worker
            .join()
            .map_err(|_| anyhow::anyhow!("extension client panicked"))??;
        Ok(())
    }

    #[test]
    fn remote_catalog_deserializes_tools_intervals_and_validates_tool_calls() -> Result<()> {
        let ext: RemoteExtension = serde_json::from_value(json!({
            "id": "npm-registry",
            "title": "npm Registry",
            "commands": [
                {"name": "search", "title": "Search", "mode": "view"},
                {"name": "status", "title": "Status", "mode": "menu-bar", "interval": "5m", "intervalSeconds": 300}
            ],
            "tools": [
                {"name": "lookup-package", "title": "Lookup Package", "description": "Fetch npm metadata"}
            ]
        }))?;
        assert_eq!(ext.tools.len(), 1);
        assert_eq!(ext.tools[0].name, "lookup-package");
        assert_eq!(ext.commands[1].interval.as_deref(), Some("5m"));
        assert_eq!(ext.commands[1].interval_seconds, Some(300));

        let client = Client::new("http://127.0.0.1:8790", "test-token-with-sufficient-length-0123")?;
        assert!(client.invoke_tool("../bad", "lookup-package", json!({})).is_err());
        assert!(client.invoke_tool("npm-registry", "bad/tool", json!({})).is_err());
        assert!(client.invoke_tool("npm-registry", "lookup-package", json!(["array"])).is_err());
        Ok(())
    }
}
