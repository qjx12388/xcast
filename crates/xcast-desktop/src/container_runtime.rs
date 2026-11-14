//! Lifecycle management for local Docker-hosted XCast runtimes.
use anyhow::{bail, Context, Result};
use serde_json::Value;
use std::{
    collections::HashMap,
    fs::OpenOptions,
    io::Read,
    os::{fd::AsRawFd, unix::fs::OpenOptionsExt},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

const LABEL: &str = "org.xcast.runtime";

fn command_timeout(args: &[&str]) -> Duration {
    if args.first() == Some(&"pull")
        || (args.first() == Some(&"run") && args.windows(2).any(|v| v == ["--entrypoint", "/bin/sh"]))
    {
        Duration::from_secs(900)
    } else {
        Duration::from_secs(60)
    }
}

#[derive(Clone, Debug)]
pub struct Instance {
    pub id: String,
    pub image: String,
    pub port: u16,
    pub state: String,
    pub previous: bool,
}

fn name(id: &str) -> Result<String> {
    let parsed = uuid::Uuid::parse_str(id).context("invalid runtime ID")?;
    if parsed.to_string() != id {
        bail!("invalid runtime ID");
    }
    Ok(format!("xcast-runtime-{id}"))
}
fn check_image(image: &str) -> Result<()> {
    if image.is_empty()
        || image.len() > 512
        || image.starts_with('-')
        || image
            .chars()
            .any(|c| !(c.is_ascii_alphanumeric() || ".-_/:@".contains(c)))
    {
        bail!("invalid Docker image reference");
    }
    Ok(())
}
fn check_token(token: &str) -> Result<()> {
    if token.len() < 32 || token.len() > 4096 || token.chars().any(char::is_control) {
        bail!("invalid runtime token");
    }
    Ok(())
}
fn lock(id: &str) -> Result<std::fs::File> {
    name(id)?;
    let dir = xcast_core::default_db_path().with_file_name("container-locks");
    std::fs::create_dir_all(&dir)?;
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(dir.join(id))?;
    if unsafe { libc::flock(std::os::fd::AsRawFd::as_raw_fd(&file), libc::LOCK_EX) } != 0 {
        return Err(std::io::Error::last_os_error()).context("lock Docker runtime");
    }
    Ok(file)
}

struct Docker {
    program: std::path::PathBuf,
    deadline: Option<Instant>,
}
impl Docker {
    fn system() -> Self {
        let mut paths = vec![
            "/usr/local/bin/docker".into(),
            "/opt/homebrew/bin/docker".into(),
            "/Applications/Docker.app/Contents/Resources/bin/docker".into(),
        ];
        if let Some(home) = std::env::var_os("HOME") {
            paths.push(std::path::PathBuf::from(home).join(".docker/bin/docker"));
        }
        Self {
            program: paths
                .into_iter()
                .find(|path: &std::path::PathBuf| path.is_file())
                .unwrap_or_else(|| "docker".into()),
            deadline: None,
        }
    }
    // Docker diagnostics are deliberately not forwarded: inspect output and daemon
    // errors may contain environment variables or other sensitive configuration.
    fn command(&self, args: &[&str], token: Option<&str>) -> Result<Option<String>> {
        if self.deadline.is_some_and(|deadline| Instant::now() >= deadline) {
            bail!("Docker command timed out");
        }
        let mut command = Command::new(&self.program);
        command.args(args).env_remove("XCAST_RUNTIME_TOKEN");
        if let Some(token) = token {
            command.env("XCAST_RUNTIME_TOKEN", token);
        }
        command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut child = command.spawn().context("cannot start Docker CLI")?;
        let mut stdout = child.stdout.take().context("cannot read Docker output")?;
        let flags = unsafe { libc::fcntl(stdout.as_raw_fd(), libc::F_GETFL) };
        if flags < 0
            || unsafe { libc::fcntl(stdout.as_raw_fd(), libc::F_SETFL, flags | libc::O_NONBLOCK) }
                < 0
        {
            let _ = child.kill();
            let _ = child.wait();
            bail!("cannot configure Docker output");
        }
        let mut output = Vec::new();
        let timeout = command_timeout(args);
        let deadline = self.deadline.map_or(Instant::now() + timeout, |deadline| deadline.min(Instant::now() + timeout));
        let mut exited = None;
        let status = loop {
            let mut buffer = [0u8; 8192];
            loop {
                match stdout.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(count) => {
                        if output.len() + count > 4 * 1024 * 1024 {
                            let _ = child.kill();
                            let _ = child.wait();
                            bail!("Docker output exceeds limit");
                        }
                        output.extend_from_slice(&buffer[..count]);
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => break,
                    Err(error) => {
                        let _ = child.kill();
                        let _ = child.wait();
                        return Err(error).context("cannot read Docker output");
                    }
                }
            }
            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                bail!("Docker command timed out");
            }
            if let Some(status) = exited {
                break status;
            }
            exited = child.try_wait()?;
            if exited.is_some() {
                continue;
            }
            std::thread::sleep(Duration::from_millis(25).min(deadline.saturating_duration_since(Instant::now())));
        };
        if !status.success() {
            return Ok(None);
        }
        Ok(Some(
            String::from_utf8(output).context("invalid Docker output")?,
        ))
    }
    fn require(&self, args: &[&str], token: Option<&str>, operation: &str) -> Result<String> {
        self.command(args, token)?
            .with_context(|| format!("Docker {operation} failed"))
    }
    fn ensure_image(&self, image: &str) -> Result<()> {
        check_image(image)?;
        if self.command(&["image", "inspect", image], None)?.is_none() {
            self.require(&["pull", image], None, "image pull")?;
        }
        Ok(())
    }
    fn inspect(&self, container: &str) -> Result<Option<Value>> {
        let names = self.require(
            &[
                "ps",
                "-a",
                "--filter",
                &format!("name=^/{container}$"),
                "--format",
                "{{.Names}}",
            ],
            None,
            "container listing",
        )?;
        if !names.lines().any(|line| line == container) {
            return Ok(None);
        }
        let output = self.require(
            &["inspect", "--type", "container", container],
            None,
            "container inspection",
        )?;
        let value: Value =
            serde_json::from_str(&output).context("invalid Docker inspect response")?;
        Ok(Some(
            value
                .as_array()
                .and_then(|items| items.first())
                .context("invalid Docker inspect response")?
                .clone(),
        ))
    }
    fn owned(&self, container: &str, id: &str) -> Result<Option<Value>> {
        let item = self.inspect(container)?;
        if let Some(item) = &item {
            if item["Config"]["Labels"][LABEL].as_str() != Some(id) {
                bail!("Docker container name is already in use");
            }
        }
        Ok(item)
    }
    fn status(&self, id: &str) -> Result<Option<Instance>> {
        let container = name(id)?;
        let Some(item) = self.owned(&container, id)? else {
            for suffix in ["-swap", "-previous", "-older"] {
                if let Some(item) = self.owned(&format!("{container}{suffix}"), id)? {
                    return Ok(Some(Instance {
                        id: id.into(),
                        image: item["Config"]["Image"].as_str().unwrap_or("").into(),
                        port: 0,
                        state: "recovery required".into(),
                        previous: true,
                    }));
                }
            }
            return Ok(None);
        };
        let port = item["NetworkSettings"]["Ports"]["8790/tcp"]
            .as_array()
            .and_then(|ports| ports.iter().find(|port| port["HostIp"] == "127.0.0.1"))
            .and_then(|port| port["HostPort"].as_str())
            .and_then(|port| port.parse().ok())
            .unwrap_or(0);
        Ok(Some(Instance {
            id: id.into(),
            image: item["Config"]["Image"].as_str().unwrap_or("").into(),
            port,
            state: item["State"]["Status"].as_str().unwrap_or("unknown").into(),
            previous: self.owned(&format!("{container}-previous"), id)?.is_some(),
        }))
    }
    fn start_new(&self, id: &str, image: &str, token: &str, port: Option<u16>, data_volume: Option<&str>) -> Result<()> {
        crate::extension_safety::check_runtime_image(id, image)?;
        let container = name(id)?;
        let volume = data_volume.map(str::to_owned).unwrap_or_else(|| format!("{container}-data"));
        let binding = format!(
            "127.0.0.1:{}:8790",
            port.map(|port| port.to_string()).unwrap_or_default()
        );
        let label = format!("{LABEL}={id}");
        let (mount_flag, mount) = if data_volume.is_some() {
            ("--mount", format!("type=volume,src={volume},dst=/data,volume-nocopy"))
        } else {
            ("--volume", format!("{volume}:/data"))
        };
        let volumes = self.require(
            &[
                "volume",
                "ls",
                "--filter",
                &format!("name=^{volume}$"),
                "--format",
                "{{.Name}}",
            ],
            None,
            "volume listing",
        )?;
        if !volumes.lines().any(|line| line == volume) {
            self.require(
                &["volume", "create", "--label", &label, &volume],
                None,
                "volume creation",
            )?;
        }
        let details = self.require(&["volume", "inspect", &volume], None, "volume inspection")?;
        let value: Value =
            serde_json::from_str(&details).context("invalid Docker volume response")?;
        if value[0]["Labels"][LABEL].as_str() != Some(id) {
            bail!("Docker volume name is already in use");
        }
        self.require(
            &[
                "run",
                "-d",
                "--name",
                &container,
                "--label",
                &label,
                "--init",
                "--restart",
                "unless-stopped",
                "--read-only",
                "--tmpfs",
                "/tmp:rw,noexec,nosuid,size=16m",
                "--cap-drop",
                "ALL",
                "--security-opt",
                "no-new-privileges",
                "--pids-limit",
                "64",
                "--memory",
                "256m",
                "--cpus",
                "1",
                "--user",
                "1000:1000",
                "--publish",
                &binding,
                mount_flag,
                &mount,
                "--env",
                "XCAST_RUNTIME_TOKEN",
                image,
            ],
            Some(token),
            "container start",
        )?;
        Ok(())
    }
    fn data_volume(&self, container: &str, id: &str) -> Result<String> {
        let item = self.owned(container, id)?.context("Docker runtime container missing")?;
        let mounts = item["Mounts"].as_array().context("runtime data mount missing")?;
        let mount = mounts.iter().find(|mount| mount["Destination"] == "/data")
            .context("runtime data mount missing")?;
        if mount["Type"] != "volume" { bail!("runtime data is not a named volume"); }
        let volume = mount["Name"].as_str().context("runtime data volume missing")?;
        if volume.is_empty() || !volume.bytes().all(|c| c.is_ascii_alphanumeric() || b"_.-".contains(&c)) {
            bail!("invalid runtime data volume name");
        }
        let details = self.require(&["volume", "inspect", volume], None, "volume inspection")?;
        let value: Value = serde_json::from_str(&details).context("invalid Docker volume response")?;
        if value[0]["Labels"][LABEL].as_str() != Some(id) { bail!("runtime data volume is not owned by XCast"); }
        Ok(volume.to_owned())
    }
    fn clone_volume(&self, id: &str, source: &str, image: &str) -> Result<String> {
        let volume = format!("{}-data-{}", name(id)?, uuid::Uuid::new_v4());
        let helper = format!("{}-copy-{}", name(id)?, uuid::Uuid::new_v4());
        let label = format!("{LABEL}={id}");
        let source_label = format!("org.xcast.snapshot-source={source}");
        self.require(&["volume", "create", "--label", &label, "--label", &source_label, &volume], None, "volume creation")?;
        let src = format!("type=volume,src={source},dst=/source,readonly,volume-nocopy");
        let dst = format!("type=volume,src={volume},dst=/destination,volume-nocopy");
        let result = self.require(&["run", "--rm", "--name", &helper, "--label", &label,
            "--network", "none", "--read-only", "--user", "0:0", "--cap-drop", "ALL",
            "--cap-add", "CHOWN", "--cap-add", "FOWNER", "--cap-add", "DAC_OVERRIDE",
            "--security-opt", "no-new-privileges", "--pids-limit", "32", "--memory", "256m", "--cpus", "1",
            "--mount", &src, "--mount", &dst, "--entrypoint", "/bin/sh", image,
            "-c", "cp -a /source/. /destination/"], None, "data snapshot (image requires /bin/sh and cp -a)");
        if result.is_err() {
            if self.owned(&helper, id)?.is_some() {
                self.remove(&helper).context("cannot remove data snapshot helper")?;
            }
        }
        result?;
        Ok(volume)
    }
    fn verify(&self, id: &str, token: &str) -> Result<Instance> {
        self.verify_for(id, token, Duration::from_secs(20))
    }
    fn verify_for(&self, id: &str, token: &str, timeout: Duration) -> Result<Instance> {
        let deadline = Instant::now() + timeout;
        let docker = Docker { program: self.program.clone(), deadline: Some(deadline) };
        loop {
            let instance = docker
                .status(id)?
                .context("Docker runtime container disappeared")?;
            if instance.state != "running" {
                bail!("Docker runtime is not running");
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                bail!("Docker runtime did not become ready");
            }
            if instance.port != 0 {
                let client = crate::remote_extensions::Client::new(
                    &format!("http://127.0.0.1:{}", instance.port), token,
                )?;
                let remaining = deadline.saturating_duration_since(Instant::now());
                if !remaining.is_zero()
                    && client.extensions_with_timeout(remaining.min(Duration::from_secs(10))).is_ok()
                    && Instant::now() < deadline
                {
                    return Ok(instance);
                }
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                bail!("Docker runtime did not become ready");
            }
            std::thread::sleep(Duration::from_millis(250).min(remaining));
        }
    }
    fn stop(&self, container: &str) -> Result<()> {
        self.require(&["stop", "--time", "5", container], None, "container stop")?;
        Ok(())
    }
    fn rename(&self, from: &str, to: &str) -> Result<()> {
        self.require(&["rename", from, to], None, "container rename")?;
        Ok(())
    }
    fn start(&self, container: &str) -> Result<()> {
        let item = self.inspect(container)?.context("Docker runtime missing")?;
        let id = item["Config"]["Labels"][LABEL].as_str().context("runtime ownership missing")?;
        crate::extension_safety::check_runtime_image(id, item["Config"]["Image"].as_str().context("runtime image missing")?)?;
        self.require(&["start", container], None, "container restart")?;
        Ok(())
    }
    fn remove(&self, container: &str) -> Result<()> {
        self.require(&["rm", "-f", container], None, "container removal")?;
        Ok(())
    }
    fn recover_names(&self, id: &str) -> Result<()> {
        let container = name(id)?;
        let previous = format!("{container}-previous");
        let older = format!("{container}-older");
        let swap = format!("{container}-swap");
        let current_exists = self.owned(&container, id)?.is_some();
        let previous_exists = self.owned(&previous, id)?.is_some();
        let older_exists = self.owned(&older, id)?.is_some();
        let swap_exists = self.owned(&swap, id)?.is_some();
        if older_exists && !current_exists && !previous_exists && !swap_exists {
            self.rename(&older, &container)?;
            return Ok(());
        }
        if swap_exists {
            if current_exists && !previous_exists {
                self.rename(&swap, &previous)?;
            } else if !current_exists {
                self.rename(&swap, &container)?;
            } else {
                bail!("unfinished Docker rollback has conflicting container names");
            }
        }
        if self.owned(&container, id)?.is_none() && self.owned(&previous, id)?.is_some() {
            self.rename(&previous, &container)?;
        }
        if older_exists && self.owned(&container, id)?.is_none() {
            bail!("unfinished Docker operation has ambiguous container names");
        }
        if older_exists && self.owned(&previous, id)?.is_none() {
            self.rename(&older, &previous)?;
        }
        Ok(())
    }
    fn cleanup_older(&self, id: &str) -> Result<()> {
        let container = name(id)?;
        let older = format!("{container}-older");
        if self.owned(&older, id)?.is_some() {
            if self.owned(&format!("{container}-previous"), id)?.is_none() {
                bail!("older backup has no previous container; retained for recovery");
            }
            self.remove(&older)?;
        }
        Ok(())
    }
    fn check_managed(&self, id: &str) -> Result<()> {
        let container = name(id)?;
        let mut found = false;
        for suffix in ["", "-previous", "-swap", "-older"] {
            found |= self.owned(&format!("{container}{suffix}"), id)?.is_some();
        }
        if !found { bail!("managed Docker runtime does not exist"); }
        Ok(())
    }
    fn validate_retained_volume(&self, id: &str, volume: &str) -> Result<bool> {
        let prefix = format!("{}-data", name(id)?);
        if volume.len() > 255 || !(volume == prefix || volume.strip_prefix(&prefix).is_some_and(|s| s.starts_with('-') && s.len() > 1))
            || !volume.bytes().all(|c| c.is_ascii_alphanumeric() || b"_.-".contains(&c)) {
            bail!("invalid runtime volume name");
        }
        let details = self.require(&["volume", "inspect", volume], None, "volume inspection")?;
        let value: Value = serde_json::from_str(&details).context("invalid Docker volume response")?;
        if value[0]["Labels"][LABEL].as_str() != Some(id) { bail!("runtime data volume is not owned by XCast"); }
        let refs = self.require(&["ps", "-a", "--filter", &format!("volume={volume}"), "--format", "{{.ID}}"], None, "volume reference inspection")?;
        Ok(refs.lines().any(|line| !line.trim().is_empty()))
    }
    fn stop_if_running(&self, container: &str, id: &str) -> Result<bool> {
        let item = self.owned(container, id)?.context("Docker runtime container missing")?;
        match item["State"]["Status"].as_str() {
            Some("running") => {
                self.stop(container)?;
                let stopped = self.owned(container, id)?.context("runtime disappeared after stop")?;
                if stopped["State"]["Status"] != "exited" {
                    bail!("Docker runtime did not stop");
                }
                Ok(true)
            }
            Some("exited" | "created") => Ok(false),
            _ => bail!("Docker runtime is in an unsupported state for recovery"),
        }
    }
}

pub fn retained_volumes(id: &str) -> Result<Vec<String>> {
    let _lock = lock(id)?;
    retained_volumes_with(&Docker::system(), id)
}
fn retained_volumes_with(docker: &Docker, id: &str) -> Result<Vec<String>> {
    docker.check_managed(id)?;
    let volumes = docker.require(&["volume", "ls", "--filter", &format!("label={LABEL}={id}"), "--format", "{{.Name}}"], None, "volume listing")?;
    let mut retained = Vec::new();
    for volume in volumes.lines().filter(|line| !line.is_empty()) {
        if !docker.validate_retained_volume(id, volume)? { retained.push(volume.to_owned()); }
    }
    retained.sort();
    Ok(retained)
}
pub fn remove_retained_volume(id: &str, volume: &str) -> Result<()> {
    let _lock = lock(id)?;
    remove_retained_volume_with(&Docker::system(), id, volume)
}
fn remove_retained_volume_with(docker: &Docker, id: &str, volume: &str) -> Result<()> {
    docker.check_managed(id)?;
    if docker.validate_retained_volume(id, volume)? || docker.validate_retained_volume(id, volume)? {
        bail!("runtime volume is referenced by a container");
    }
    docker.require(&["volume", "rm", volume], None, "volume removal")?;
    Ok(())
}

pub fn recover(id: &str, token: &str) -> Result<Instance> {
    let _lock = lock(id)?;
    recover_with(&Docker::system(), id, token)
}
fn recover_with(docker: &Docker, id: &str, token: &str) -> Result<Instance> {
    check_token(token)?;
    docker.recover_names(id)?;
    let container = name(id)?;
    docker.data_volume(&container, id)?;
    docker.stop_if_running(&container, id)?;
    docker.start(&container)?;
    let instance = docker.verify(id, token).context("runtime recovery failed; backups retained")?;
    docker.cleanup_older(id)?;
    Ok(instance)
}

pub fn status(id: &str) -> Result<Option<Instance>> {
    Docker::system().status(id)
}
/// Read-only probe with one deadline; never expose daemon diagnostics or configuration.
pub fn diagnostics() -> Value {
    let mut docker = Docker::system();
    docker.deadline = Some(Instant::now() + Duration::from_secs(8));
    diagnostic_view(&docker)
}
fn diagnostic_view(docker: &Docker) -> Value {
    let message = match docker.command(&["--version"], None) {
        Err(error) if error.chain().any(|cause| cause.downcast_ref::<std::io::Error>().is_some_and(|e| e.kind() == std::io::ErrorKind::NotFound)) =>
            "Docker CLI was not found. Install Docker Desktop, open it, then retry.",
        Ok(Some(_)) => match docker.command(&["info", "--format", "{{.ServerVersion}}"], None) {
            Ok(Some(_)) => "Docker is ready. You can install containers or manage existing connections.",
            _ => "Docker is not responding. Open Docker Desktop, wait for it to start, check your Docker context, then retry.",
        },
        _ => "Docker could not be checked within 8 seconds. Check the CLI and Docker context, then retry.",
    };
    serde_json::json!({"kind":"detail","xcastDockerDiagnostic":true,"markdown":crate::i18n::text(message),
        "actions":[{"id":"retry-docker-diagnostic","title":crate::i18n::text("Run Diagnostics Again")},
            {"id":"open-docker","title":crate::i18n::text("Open Docker Desktop")},
            {"id":"docker-download","title":crate::i18n::text("Install Docker Desktop…")},
            {"id":"docker-connections","title":crate::i18n::text("Docker Extensions")} ]})
}

pub fn list_managed() -> Result<Vec<Instance>> {
    let docker = Docker::system();
    let output = docker.require(
        &[
            "ps",
            "-a",
            "--filter",
            &format!("label={LABEL}"),
            "--format",
            "{{.Names}}",
        ],
        None,
        "container listing",
    )?;
    let mut result = HashMap::new();
    for line in output.lines() {
        let Some(raw) = line.strip_prefix("xcast-runtime-") else {
            continue;
        };
        let id = raw
            .strip_suffix("-previous")
            .or_else(|| raw.strip_suffix("-swap"))
            .or_else(|| raw.strip_suffix("-older"))
            .unwrap_or(raw);
        if name(id).is_err() {
            continue;
        }
        if let Some(instance) = docker.status(id)? {
            result.insert(id.to_owned(), instance);
        }
    }
    let mut result: Vec<_> = result.into_values().collect();
    result.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(result)
}

pub fn install(id: &str, image: &str, token: &str, port: Option<u16>) -> Result<Instance> {
    crate::extension_safety::check_runtime_image(id, image)?;
    let _lock = lock(id)?;
    let docker = Docker::system();
    install_with(&docker, id, image, token, port)
}
fn install_with(
    docker: &Docker,
    id: &str,
    image: &str,
    token: &str,
    port: Option<u16>,
) -> Result<Instance> {
    check_token(token)?;
    if port == Some(0) {
        bail!("invalid runtime port");
    }
    docker.ensure_image(image)?;
    docker.recover_names(id)?;
    if let Some(existing) = docker.status(id)? {
        if existing.image != image {
            bail!("Docker runtime already exists with another image");
        }
        return docker.verify(id, token);
    }
    if let Err(error) = docker.start_new(id, image, token, port, None) {
        let container = name(id)?;
        if docker.owned(&container, id)?.is_some() {
            docker
                .remove(&container)
                .context("failed to remove incomplete runtime")?;
        }
        return Err(error);
    }
    match docker.verify(id, token) {
        Ok(instance) => Ok(instance),
        Err(error) => {
            let container = name(id)?;
            if docker.owned(&container, id)?.is_some() {
                docker
                    .remove(&container)
                    .context("failed to remove unhealthy new runtime")?;
            }
            Err(error)
        }
    }
}

pub fn upgrade(id: &str, image: &str, token: &str) -> Result<Instance> {
    crate::extension_safety::check_runtime_image(id, image)?;
    let _lock = lock(id)?;
    let docker = Docker::system();
    upgrade_with(&docker, id, image, token)
}
fn upgrade_with(docker: &Docker, id: &str, image: &str, token: &str) -> Result<Instance> {
    check_token(token)?;
    docker.ensure_image(image)?;
    docker.recover_names(id)?;
    if docker.owned(&format!("{}-older", name(id)?), id)?.is_some() {
        docker.verify(id, token).context("runtime is not ready; older backup retained for recovery")?;
        docker.cleanup_older(id)?;
    }
    let current = docker
        .status(id)?
        .context("Docker runtime does not exist")?;
    if current.state != "running" || current.port == 0 {
        bail!("existing Docker runtime is not running");
    }
    let container = name(id)?;
    let previous = format!("{container}-previous");
    let older = format!("{container}-older");
    if docker.owned(&older, id)?.is_some() {
        bail!("unfinished Docker runtime operation requires recovery");
    }
    if current.previous {
        docker.rename(&previous, &older)?;
    }
    let change = (|| -> Result<Instance> {
        docker.stop(&container)?;
        let stopped = docker.owned(&container, id)?.context("runtime disappeared after stop")?;
        if stopped["State"]["Status"] != "exited" {
            bail!("Docker runtime did not stop; data snapshot was not started");
        }
        let source = docker.data_volume(&container, id)?;
        let helper_image = stopped["Image"].as_str().context("runtime image ID missing")?;
        let cloned = docker.clone_volume(id, &source, helper_image)?;
        docker.rename(&container, &previous)?;
        docker.start_new(id, image, token, Some(current.port), Some(&cloned))?;
        docker.verify(id, token)
    })();
    match change {
        Ok(mut instance) => {
            if current.previous {
                docker.remove(&older)?;
            }
            instance.previous = true;
            Ok(instance)
        }
        Err(error) => {
            if docker.owned(&previous, id)?.is_some() {
                if docker.owned(&container, id)?.is_some() {
                    docker
                        .remove(&container)
                        .context("cannot remove failed upgrade; old runtime retained")?;
                }
                docker
                    .rename(&previous, &container)
                    .context("cannot restore old runtime name")?;
                docker
                    .start(&container)
                    .context("cannot restart old runtime")?;
            } else if docker
                .owned(&container, id)?
                .is_some_and(|item| item["State"]["Status"] != "running")
            {
                docker
                    .start(&container)
                    .context("cannot restart old runtime")?;
            }
            if current.previous {
                docker
                    .rename(&older, &previous)
                    .context("cannot restore previous rollback")?;
            }
            Err(error
                .context("upgrade failed; previous container restarted, readiness not verified"))
        }
    }
}

pub fn rollback(id: &str, token: &str) -> Result<Instance> {
    let _lock = lock(id)?;
    let docker = Docker::system();
    rollback_with(&docker, id, token)
}
fn rollback_with(docker: &Docker, id: &str, token: &str) -> Result<Instance> {
    check_token(token)?;
    docker.recover_names(id)?;
    let current = docker
        .status(id)?
        .context("Docker runtime does not exist")?;
    if !current.previous {
        bail!("no previous runtime available");
    }
    let container = name(id)?;
    let previous = format!("{container}-previous");
    let temp = format!("{container}-swap");
    if docker.owned(&temp, id)?.is_some() {
        bail!("unfinished Docker rollback requires recovery");
    }
    let retained = docker.owned(&previous, id)?.context("previous runtime missing")?;
    crate::extension_safety::check_runtime_image(
        id,
        retained["Config"]["Image"].as_str().context("previous runtime image missing")?,
    )?;
    if docker.data_volume(&container, id)? == docker.data_volume(&previous, id)? {
        bail!("previous runtime shares the current data volume; data rollback is unavailable");
    }
    let was_running = docker.stop_if_running(&container, id)?;
    if let Err(error) = docker.rename(&container, &temp) {
        if was_running { let _ = docker.start(&container); }
        return Err(error);
    }
    let change = (|| -> Result<Instance> {
        docker.rename(&previous, &container)?;
        docker.start(&container)?;
        docker.verify(id, token)
    })();
    match change {
        Ok(mut instance) => {
            docker.rename(&temp, &previous)?;
            instance.previous = true;
            docker.cleanup_older(id)?;
            Ok(instance)
        }
        Err(error) => {
            if docker.owned(&container, id)?.is_some() {
                let _ = docker.stop(&container);
                docker
                    .rename(&container, &previous)
                    .context("cannot restore previous runtime")?;
            }
            docker
                .rename(&temp, &container)
                .context("cannot restore current runtime")?;
            if was_running {
                docker.start(&container).context("cannot restart current runtime")?;
            }
            Err(error
                .context("rollback failed; original container restarted, readiness not verified"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{io::{Read, Write}, os::unix::fs::PermissionsExt};
    const ID: &str = "12345678-1234-4234-8234-123456789abc";
    const TOKEN: &str = "01234567890123456789012345678901";

    #[test]
    fn diagnostic_does_not_expose_raw_output_and_distinguishes_missing_cli() {
        let docker = Docker {program: "/definitely-missing-xcast-docker".into(),deadline:None};
        assert!(diagnostic_view(&docker)["markdown"].as_str().unwrap().contains("not found"));
        let docker = Docker {program:"/usr/bin/true".into(),deadline:None};
        assert!(diagnostic_view(&docker)["markdown"].as_str().unwrap().contains("ready"));
        let docker = Docker {program:"/usr/bin/false".into(),deadline:None};
        assert!(!diagnostic_view(&docker).to_string().contains("environment"));
        let docker = Docker {program:"/usr/bin/true".into(),deadline:Some(Instant::now())};
        assert!(diagnostic_view(&docker)["markdown"].as_str().unwrap().contains("8 seconds"));
    }
    fn fake(existing: bool) -> Result<(tempfile::TempDir, Docker, std::path::PathBuf)> {
        let dir = tempfile::tempdir()?;
        let state = dir.path().join("state.json");
        let current = format!("xcast-runtime-{ID}");
        let mut containers = serde_json::Map::new();
        if existing {
            containers.insert(
                current,
                serde_json::json!({"image":"old:v1","state":"running"}),
            );
        }
        std::fs::write(
            &state,
            serde_json::to_vec(&serde_json::json!({"containers":containers,"volume":false}))?,
        )?;
        let script = dir.path().join("docker");
        let source = format!(
            r##"#!/usr/bin/python3
import json, sys, time
p = {path}
s = json.load(open(p))
a = sys.argv[1:]
c = s['containers']
def save():
    with open(p, 'w') as f: json.dump(s, f)
if a[:2] == ['image','inspect']: sys.exit(0)
if a[:2] == ['volume','ls']:
    if 'volumes' in s:
        for n, owner in s['volumes'].items():
            if owner == '{id}': print(n)
    elif s['volume']: print('xcast-runtime-{id}-data')
elif a[:2] == ['volume','create']:
    s['volume'] = True; save()
elif a[:2] == ['volume','inspect']:
    owner=s.get('volumes',{{}}).get(a[-1],'{id}')
    print(json.dumps([{{'Labels':{{'org.xcast.runtime':owner}}}}]))
elif a[:2] == ['volume','rm']:
    if s.get('fail_remove'): sys.exit(1)
    s['volumes'].pop(a[-1]); save()
elif a[0] == 'ps':
    time.sleep(s.get('ps_delay', 0))
    volume=next((f[7:] for f in a if f.startswith('volume=')),None)
    if volume:
        s['reference_checks']=s.get('reference_checks',0)+1; save()
        if volume in s.get('external_refs',[]) or (s.get('race_ref') and s['reference_checks'] >= 2): print('external')
        for n,v in c.items():
            if v.get('volume','xcast-runtime-{id}-data') == volume: print(n)
    else:
        for n in c: print(n)
elif a[0] == 'inspect':
    n = a[-1]
    if n not in c: sys.exit(1)
    v = c[n]
    print(json.dumps([{{'Image':v['image'],'Mounts':[{{'Destination':'/data','Type':'volume','Name':v.get('volume','xcast-runtime-{id}-data')}}], 'Config':{{'Labels':{{'org.xcast.runtime':'{id}'}},'Image':v['image']}},'State':{{'Status':v['state']}},'NetworkSettings':{{'Ports':{{'8790/tcp':[{{'HostIp':'127.0.0.1','HostPort':str(s.get('port',8790))}}]}}}}}}]))
elif a[0] == 'stop':
    if s.get('fail_stop'): sys.exit(1)
    if not s.get('stay_running'): c[a[-1]]['state']='exited'
    save()
elif a[0] == 'start': c[a[-1]]['state']='exited' if s.get('start_exited') else 'running'; save()
elif a[0] == 'rename': c[a[2]]=c.pop(a[1]); save()
elif a[0] == 'rm': c.pop(a[-1],None); save()
elif a[0] == 'run':
    if '--entrypoint' in a:
        s['copied_from'] = a[a.index('--mount')+1]; s['copied_to'] = a[a.index('--mount',a.index('--mount')+1)+1]
        if s.get('fail_copy'): save(); sys.exit(1)
        source=s['copied_from'].split('src=')[1].split(',')[0]; dest=s['copied_to'].split('src=')[1].split(',')[0]
        data=s.setdefault('data',{{'xcast-runtime-{id}-data':'original'}}); data[dest]=data[source]; save(); sys.exit(0)
    volume=(a[a.index('--mount')+1].split('src=')[1].split(',')[0] if '--mount' in a else a[a.index('--volume')+1].split(':')[0])
    if 'data' in s: s['data'][volume]='failed migration'
    c[a[a.index('--name')+1]]={{'image':a[-1], 'state':'created', 'volume':volume}}; save(); sys.exit(1)
else: sys.exit(1)
"##,
            path = serde_json::to_string(&state.to_string_lossy().to_string())?,
            id = ID
        );
        std::fs::write(&script, source)?;
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700))?;
        Ok((dir, Docker { program: script, deadline: None }, state))
    }

    fn discovery() -> Result<(u16, std::thread::JoinHandle<()>)> {
        let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
        let port = listener.local_addr()?.port();
        let thread = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0u8; 4096];
            let count = stream.read(&mut request).unwrap();
            let request = String::from_utf8_lossy(&request[..count]).to_lowercase();
            assert!(request.contains(&format!("authorization: bearer {TOKEN}")));
            let body = "{\"extensions\":[]}";
            write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body).unwrap();
        });
        Ok((port, thread))
    }

    #[test]
    fn verify_respects_total_budget_when_docker_is_slow() -> Result<()> {
        let (_dir, docker, state) = fake(true)?;
        let mut value: Value = serde_json::from_slice(&std::fs::read(&state)?)?;
        value["ps_delay"] = serde_json::json!(0.8);
        std::fs::write(&state, serde_json::to_vec(&value)?)?;
        let start = Instant::now();
        let result = docker.verify_for(ID, TOKEN, Duration::from_millis(200));
        assert!(result.is_err());
        assert!(start.elapsed() < Duration::from_millis(650), "verification exceeded its total budget");
        Ok(())
    }

    #[test]
    fn verify_respects_total_budget_when_catalog_body_stalls() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
        let port = listener.local_addr()?.port();
        // This test budgets HTTP body reads; avoid Python startup in the Docker fixture.
        let program = dir.path().join("docker");
        let inspect = serde_json::json!([{
            "Config":{"Labels":{LABEL:ID},"Image":"fixture:v1"},
            "State":{"Status":"running"},
            "NetworkSettings":{"Ports":{"8790/tcp":[{"HostIp":"127.0.0.1","HostPort":port.to_string()}]}}
        }]);
        std::fs::write(&program, format!(
            "#!/bin/sh\ncase \"$1\" in\nps) echo xcast-runtime-{ID} ;;\ninspect) echo '{inspect}' ;;\n*) exit 1 ;;\nesac\n"
        ))?;
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755))?;
        let docker = Docker { program, deadline: None };
        let (release, stalled) = std::sync::mpsc::channel();
        listener.set_nonblocking(true)?;
        let server = std::thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(8);
            let mut stream = loop {
                match listener.accept() {
                    Ok((stream, _)) => break stream,
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock && Instant::now() < deadline => {
                        if stalled.try_recv().is_ok() { return false; }
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    Err(_) => return false,
                }
            };
            stream.set_nonblocking(false).unwrap();
            stream.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
            let mut request = [0u8; 4096];
            assert!(stream.read(&mut request).unwrap() > 0);
            write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: 17\r\nConnection: close\r\n\r\n{{").unwrap();
            let _ = stalled.recv_timeout(Duration::from_secs(8));
            true
        });
        let start = Instant::now();
        let result = docker.verify_for(ID, TOKEN, Duration::from_secs(5));
        let elapsed = start.elapsed();
        let _ = release.send(());
        assert!(server.join().unwrap(), "catalog test did not receive a connection; verification result: {result:?}");
        assert!(result.is_err());
        assert!(elapsed < Duration::from_secs(8), "catalog response exceeded total budget: {elapsed:?}");
        Ok(())
    }

    #[test]
    fn recover_stopped_runtime_and_interrupted_swap() -> Result<()> {
        for swap in [false, true] {
            let (_dir, docker, state) = fake(false)?;
            let current = format!("xcast-runtime-{ID}");
            let name = if swap { format!("{current}-swap") } else { current.clone() };
            let (port, server) = discovery()?;
            std::fs::write(&state, serde_json::to_vec(&serde_json::json!({"containers":{
                name:{"image":"old:v1","state":"exited"}},"volume":true,"port":port}))?)?;
            let instance = recover_with(&docker, ID, TOKEN)?;
            server.join().unwrap();
            assert_eq!(instance.state, "running");
            let value: Value = serde_json::from_slice(&std::fs::read(state)?)?;
            assert_eq!(value["containers"][current]["image"], "old:v1");
            assert_eq!(value["containers"].as_object().unwrap().len(), 1);
        }
        Ok(())
    }

    #[test]
    fn rollback_stopped_current_with_older_backup_after_authenticated_discovery() -> Result<()> {
        let (_dir, docker, state) = fake(false)?;
        let current = format!("xcast-runtime-{ID}");
        let previous = format!("{current}-previous");
        let older = format!("{current}-older");
        let (port, server) = discovery()?;
        std::fs::write(&state, serde_json::to_vec(&serde_json::json!({"containers":{
            current.clone():{"image":"bad:v3","state":"exited","volume":"current-data"},
            previous.clone():{"image":"old:v2","state":"exited","volume":"previous-data"},
            older.clone():{"image":"old:v1","state":"exited","volume":"older-data"}},"volume":true,"port":port}))?)?;
        let instance = rollback_with(&docker, ID, TOKEN)?;
        server.join().unwrap();
        assert_eq!(instance.image, "old:v2");
        let value: Value = serde_json::from_slice(&std::fs::read(state)?)?;
        assert_eq!(value["containers"][current]["volume"], "previous-data");
        assert_eq!(value["containers"][previous]["volume"], "current-data");
        assert!(value["containers"].get(older).is_none());
        Ok(())
    }

    #[test]
    fn failed_rollback_keeps_all_containers_and_their_volumes() -> Result<()> {
        let (_dir, docker, state) = fake(false)?;
        let current = format!("xcast-runtime-{ID}");
        let previous = format!("{current}-previous");
        let older = format!("{current}-older");
        std::fs::write(&state, serde_json::to_vec(&serde_json::json!({"containers":{
            current.clone():{"image":"bad:v3","state":"exited","volume":"current-data"},
            previous.clone():{"image":"old:v2","state":"exited","volume":"previous-data"},
            older.clone():{"image":"old:v1","state":"exited","volume":"older-data"}},"volume":true,"start_exited":true}))?)?;
        assert!(rollback_with(&docker, ID, TOKEN).is_err());
        let value: Value = serde_json::from_slice(&std::fs::read(state)?)?;
        assert_eq!(value["containers"][current]["volume"], "current-data");
        assert_eq!(value["containers"][previous]["volume"], "previous-data");
        assert_eq!(value["containers"][older]["volume"], "older-data");
        Ok(())
    }

    #[test]
    fn recover_only_older_and_reject_conflicting_swap() -> Result<()> {
        let (_dir, docker, state) = fake(false)?;
        let current = format!("xcast-runtime-{ID}");
        let previous = format!("{current}-previous");
        let older = format!("{current}-older");
        let swap = format!("{current}-swap");
        std::fs::write(&state, serde_json::to_vec(&serde_json::json!({"containers":{
            older:{"image":"old:v1","state":"exited"}},"volume":true}))?)?;
        docker.recover_names(ID)?;
        let mut value: Value = serde_json::from_slice(&std::fs::read(&state)?)?;
        assert_eq!(value["containers"][&current]["image"], "old:v1");
        value["containers"][&previous] = serde_json::json!({"image":"old:v2","state":"exited"});
        value["containers"][&swap] = serde_json::json!({"image":"old:v3","state":"exited"});
        std::fs::write(&state, serde_json::to_vec(&value)?)?;
        assert!(docker.recover_names(ID).is_err());
        let after: Value = serde_json::from_slice(&std::fs::read(state)?)?;
        assert_eq!(after["containers"], value["containers"]);
        Ok(())
    }

    #[test]
    fn failed_install_removes_created_container_but_keeps_volume() -> Result<()> {
        let (_dir, docker, state) = fake(false)?;
        assert!(install_with(&docker, ID, "new:v2", TOKEN, None).is_err());
        let value: Value = serde_json::from_slice(&std::fs::read(state)?)?;
        assert_eq!(value["containers"].as_object().unwrap().len(), 0);
        assert_eq!(value["volume"], true);
        Ok(())
    }
    #[test]
    fn rollback_rejects_legacy_shared_volume_without_stopping_container() -> Result<()> {
        let (_dir, docker, state) = fake(false)?;
        let current = format!("xcast-runtime-{ID}");
        let previous = format!("{current}-previous");
        std::fs::write(&state, serde_json::to_vec(&serde_json::json!({"containers":{
            current:{"image":"new:v2","state":"running"},
            previous:{"image":"old:v1","state":"exited"}},"volume":true}))?)?;
        let error = rollback_with(&docker, ID, TOKEN).unwrap_err().to_string();
        assert!(error.contains("shares the current data volume"));
        let value: Value = serde_json::from_slice(&std::fs::read(state)?)?;
        assert_eq!(value["containers"][format!("xcast-runtime-{ID}")]["state"], "running");
        Ok(())
    }
    #[test]
    fn failed_upgrade_restarts_original_and_keeps_volume() -> Result<()> {
        let (_dir, docker, state) = fake(true)?;
        assert!(upgrade_with(&docker, ID, "new:v2", TOKEN).is_err());
        let value: Value = serde_json::from_slice(&std::fs::read(state)?)?;
        let containers = value["containers"].as_object().unwrap();
        assert_eq!(containers.len(), 1);
        assert_eq!(
            containers[&format!("xcast-runtime-{ID}")]["image"],
            "old:v1"
        );
        assert_eq!(
            containers[&format!("xcast-runtime-{ID}")]["state"],
            "running"
        );
        assert_eq!(value["volume"], true);
        let data = value["data"].as_object().unwrap();
        assert_eq!(data[&format!("xcast-runtime-{ID}-data")], "original");
        assert!(data.values().any(|value| value == "failed migration"));
        assert!(value["copied_from"].as_str().unwrap().contains("dst=/source,readonly,volume-nocopy"));
        Ok(())
    }
    #[test]
    fn upgrade_never_copies_running_data_and_restores_after_copy_failure() -> Result<()> {
        for failure in ["fail_stop", "stay_running", "fail_copy"] {
            let (_dir, docker, state) = fake(true)?;
            let mut value: Value = serde_json::from_slice(&std::fs::read(&state)?)?;
            value[failure] = true.into();
            std::fs::write(&state, serde_json::to_vec(&value)?)?;
            assert!(upgrade_with(&docker, ID, "new:v2", TOKEN).is_err());
            let value: Value = serde_json::from_slice(&std::fs::read(state)?)?;
            assert_eq!(value["containers"][format!("xcast-runtime-{ID}")]["state"], "running");
            assert_eq!(value["containers"].as_object().unwrap().len(), 1);
            if failure != "fail_copy" { assert!(value.get("copied_from").is_none()); }
            assert!(value.get("data").is_none());
        }
        Ok(())
    }
    #[test]
    fn interrupted_rename_remains_visible_and_is_recovered() -> Result<()> {
        let (_dir, docker, state) = fake(false)?;
        let previous = format!("xcast-runtime-{ID}-previous");
        std::fs::write(
            &state,
            serde_json::to_vec(
                &serde_json::json!({"containers":{previous:{"image":"old:v1","state":"exited"}},"volume":true}),
            )?,
        )?;
        assert_eq!(docker.status(ID)?.unwrap().state, "recovery required");
        docker.recover_names(ID)?;
        let instance = docker.status(ID)?.unwrap();
        assert_eq!(instance.state, "exited");
        assert_eq!(instance.image, "old:v1");
        Ok(())
    }
    #[test]
    fn interrupted_upgrade_preserves_older_backup_when_current_is_not_ready() -> Result<()> {
        let (_dir, docker, state) = fake(false)?;
        let current = format!("xcast-runtime-{ID}");
        let previous = format!("{current}-previous");
        let older = format!("{current}-older");
        std::fs::write(
            &state,
            serde_json::to_vec(&serde_json::json!({"containers":{
            current:{"image":"new:v3","state":"exited"},
            previous:{"image":"old:v2","state":"exited"},
            older:{"image":"old:v1","state":"exited"}},"volume":true}))?,
        )?;
        let mut value: Value = serde_json::from_slice(&std::fs::read(&state)?)?;
        value["start_exited"] = true.into();
        std::fs::write(&state, serde_json::to_vec(&value)?)?;
        let error = recover_with(&docker, ID, TOKEN).unwrap_err().to_string();
        assert!(error.contains("backups retained"));
        let value: Value = serde_json::from_slice(&std::fs::read(state)?)?;
        assert_eq!(
            value["containers"][format!("xcast-runtime-{ID}-older")]["image"],
            "old:v1"
        );
        assert_eq!(
            value["containers"][format!("xcast-runtime-{ID}-previous")]["image"],
            "old:v2"
        );
        Ok(())
    }
    #[test]
    fn validates_user_controlled_values() {
        assert!(name("../../other").is_err());
        assert!(check_image("--privileged").is_err());
        assert!(check_image("repo/image:v2").is_ok());
        assert!(check_token("short").is_err());
    }
    #[test]
    fn retained_volumes_exclude_all_container_references_and_delete_only_selection() -> Result<()> {
        let (_dir, docker, state) = fake(true)?;
        let base = format!("xcast-runtime-{ID}-data");
        let old = format!("{base}-old");
        let backup = format!("{base}-backup");
        let previous = format!("{base}-previous");
        let external = format!("{base}-external");
        let mut value: Value = serde_json::from_slice(&std::fs::read(&state)?)?;
        value["volumes"] = serde_json::json!({base.clone():ID, old.clone():ID, backup.clone():ID, previous.clone():ID, external.clone():ID});
        value["containers"][format!("xcast-runtime-{ID}-previous")] = serde_json::json!({"image":"old:v0","state":"exited","volume":previous});
        value["external_refs"] = serde_json::json!([external]);
        std::fs::write(&state, serde_json::to_vec(&value)?)?;
        assert_eq!(retained_volumes_with(&docker, ID)?, vec![backup.clone(), old.clone()]);
        assert!(remove_retained_volume_with(&docker, ID, &base).is_err());
        assert!(remove_retained_volume_with(&docker, ID, &previous).is_err());
        assert!(remove_retained_volume_with(&docker, ID, &external).is_err());
        remove_retained_volume_with(&docker, ID, &old)?;
        let value: Value = serde_json::from_slice(&std::fs::read(state)?)?;
        assert!(value["volumes"].get(old).is_none());
        assert!(value["volumes"].get(backup).is_some());
        assert!(value["volumes"].get(base).is_some());
        Ok(())
    }
    #[test]
    fn retained_volume_deletion_rechecks_and_rejects_foreign_or_unmanaged() -> Result<()> {
        let (_dir, docker, state) = fake(true)?;
        let volume = format!("xcast-runtime-{ID}-data-old");
        let mut value: Value = serde_json::from_slice(&std::fs::read(&state)?)?;
        value["volumes"] = serde_json::json!({volume.clone():"foreign"});
        std::fs::write(&state, serde_json::to_vec(&value)?)?;
        assert!(remove_retained_volume_with(&docker, ID, &volume).is_err());
        assert!(remove_retained_volume_with(&docker, ID, "../../bad").is_err());
        value["volumes"][&volume] = ID.into();
        value["race_ref"] = true.into();
        value["reference_checks"] = 0.into();
        std::fs::write(&state, serde_json::to_vec(&value)?)?;
        assert!(remove_retained_volume_with(&docker, ID, &volume).is_err());
        let mut after: Value = serde_json::from_slice(&std::fs::read(&state)?)?;
        assert!(after["volumes"].get(&volume).is_some());
        after["race_ref"] = false.into();
        after["fail_remove"] = true.into();
        std::fs::write(&state, serde_json::to_vec(&after)?)?;
        assert!(remove_retained_volume_with(&docker, ID, &volume).is_err());
        after = serde_json::from_slice(&std::fs::read(&state)?)?;
        assert!(after["volumes"].get(&volume).is_some());
        after["containers"] = serde_json::json!({});
        std::fs::write(&state, serde_json::to_vec(&after)?)?;
        assert!(retained_volumes_with(&docker, ID).is_err());
        assert!(remove_retained_volume_with(&docker, ID, &volume).is_err());
        Ok(())
    }
    #[test]
    fn snapshot_and_pull_have_extended_timeouts() {
        assert_eq!(command_timeout(&["run", "--entrypoint", "/bin/sh"]), Duration::from_secs(900));
        assert_eq!(command_timeout(&["pull", "image"]), Duration::from_secs(900));
        assert_eq!(command_timeout(&["run", "image"]), Duration::from_secs(60));
    }
}

pub(crate) fn safety_stop(id: &str) -> Result<()> {
    let _lock = lock(id)?;
    let docker = Docker::system();
    for suffix in ["", "-previous", "-swap", "-older"] {
        let container = format!("{}{suffix}", name(id)?);
        if docker.owned(&container, id)?.is_some() { docker.stop_if_running(&container, id)?; }
    }
    Ok(())
}
