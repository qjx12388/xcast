use anyhow::{bail, Context, Result};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::io::Write;
#[cfg(unix)]
use std::os::fd::AsRawFd;
#[cfg(unix)]
use std::os::unix::process::CommandExt;
#[cfg(unix)]
use std::os::unix::process::ExitStatusExt;
use std::process::{Command, Stdio};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use std::thread;
use std::time::{Duration, Instant};

const MAX_OUTPUT: usize = 2 * 1024 * 1024;
const MAX_ARGS: usize = 128;
const MAX_ACTIVE: usize = 32;

fn string_list(value: &Value, name: &str) -> Result<Vec<String>> {
    value
        .as_array()
        .context(format!("{name} must be an array"))?
        .iter()
        .map(|v| {
            v.as_str()
                .map(str::to_owned)
                .context(format!("{name} must contain strings"))
        })
        .collect()
}

pub fn execute(payload: &Value) -> Result<Value> {
    execute_with_cancel(payload, None)
}

pub struct Processes {
    registry: Mutex<Registry>,
    closed: AtomicBool,
}

struct Registry {
    active: HashMap<String, Arc<AtomicBool>>,
    cancelled: HashSet<String>,
}

impl Default for Processes {
    fn default() -> Self {
        Self {
            registry: Mutex::new(Registry {
                active: HashMap::new(),
                cancelled: HashSet::new(),
            }),
            closed: AtomicBool::new(false),
        }
    }
}
impl Processes {
    pub fn start(&self, payload: &Value) -> Result<Value> {
        let id = payload["processId"].as_str().unwrap_or("").to_owned();
        if id.is_empty() {
            bail!("processId is required")
        }
        let flag = Arc::new(AtomicBool::new(true));
        {
            let mut registry = self.registry.lock().unwrap();
            if self.closed.load(Ordering::Acquire) {
                bail!("process session is closed")
            }
            if registry.active.contains_key(&id) {
                bail!("processId is already active")
            }
            if registry.active.len() >= MAX_ACTIVE {
                bail!("too many active processes")
            }
            if registry.cancelled.remove(&id) {
                flag.store(false, Ordering::Release);
            }
            registry.active.insert(id.clone(), flag.clone());
        }
        let result = execute_with_cancel(payload, Some(flag));
        self.registry.lock().unwrap().active.remove(&id);
        result
    }
    pub fn cancel(&self, payload: &Value) -> Result<Value> {
        let id = payload["processId"]
            .as_str()
            .context("processId is required")?;
        let mut registry = self.registry.lock().unwrap();
        if let Some(flag) = registry.active.get(id) {
            flag.store(false, Ordering::Release);
        } else {
            if registry.cancelled.len() >= 256 {
                registry.cancelled.clear();
            }
            registry.cancelled.insert(id.to_owned());
        }
        Ok(json!(true))
    }
    pub fn cancel_all(&self) {
        self.closed.store(true, Ordering::Release);
        if let Ok(registry) = self.registry.lock() {
            for flag in registry.active.values() {
                flag.store(false, Ordering::Release);
            }
        }
    }
    pub fn start_apple_script(&self, payload: &Value) -> Result<Value> {
        let id = payload["processId"].as_str().unwrap_or("").to_owned();
        if id.is_empty() {
            bail!("processId is required")
        }
        let script = payload["script"].as_str().context("script is required")?;
        if script.is_empty() || script.len() > 256 * 1024 {
            bail!("script must be 1..262144 bytes")
        }
        let language = payload["language"].as_str().unwrap_or("AppleScript");
        if language != "AppleScript" && language != "JavaScript" {
            bail!("language must be AppleScript or JavaScript")
        }
        let extra_args = string_list(&payload["arguments"], "arguments")?;
        let flag = Arc::new(AtomicBool::new(true));
        {
            let mut registry = self.registry.lock().unwrap();
            if self.closed.load(Ordering::Acquire) {
                bail!("process session is closed")
            }
            if registry.active.contains_key(&id) {
                bail!("processId is already active")
            }
            if registry.active.len() >= MAX_ACTIVE {
                bail!("too many active processes")
            }
            if registry.cancelled.remove(&id) {
                flag.store(false, Ordering::Release);
            }
            registry.active.insert(id.clone(), flag.clone());
        }
        let mut request = payload.clone();
        request["file"] = json!("/usr/bin/osascript");
        let mut args = vec![
            "-l",
            if language == "JavaScript" {
                "JavaScript"
            } else {
                "AppleScript"
            },
            "-e",
            script,
        ];
        args.extend(extra_args.iter().map(String::as_str));
        request["arguments"] = json!(args);
        let result = execute_with_cancel(&request, Some(flag));
        self.registry.lock().unwrap().active.remove(&id);
        result
    }
}

impl Drop for Processes {
    fn drop(&mut self) {
        if let Ok(registry) = self.registry.lock() {
            for flag in registry.active.values() {
                flag.store(false, Ordering::Release);
            }
        }
    }
}

fn execute_with_cancel(
    payload: &Value,
    cancelled: Option<Arc<std::sync::atomic::AtomicBool>>,
) -> Result<Value> {
    if cancelled
        .as_ref()
        .is_some_and(|flag| !flag.load(Ordering::Acquire))
    {
        bail!("process cancelled before start")
    }
    let file = payload["file"]
        .as_str()
        .context("process file is required")?;
    if file.is_empty() || file.len() > 4096 {
        bail!("invalid process file")
    }
    let args = string_list(&payload["arguments"], "arguments")?;
    if args.len() > MAX_ARGS || args.iter().any(|a| a.len() > 64 * 1024) {
        bail!("too many or oversized process arguments")
    }
    let shell = match &payload["shell"] {
        Value::Bool(true) => Some("/bin/sh".to_owned()),
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        _ => None,
    };
    let mut command = if let Some(shell) = shell {
        let mut c = Command::new(shell);
        c.arg("-c").arg(
            std::iter::once(file)
                .chain(args.iter().map(String::as_str))
                .collect::<Vec<_>>()
                .join(" "),
        );
        c
    } else {
        let mut c = Command::new(file);
        c.args(&args);
        c
    };
    if let Some(cwd) = payload["cwd"].as_str() {
        if cwd.len() > 4096 {
            bail!("invalid cwd")
        }
        command.current_dir(cwd);
    }
    command
        .env_clear()
        .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
        .env("TMPDIR", "/tmp");
    if let Ok(home) = std::env::var("HOME") {
        command.env("HOME", home);
    }
    if let Some(env) = payload["env"].as_object() {
        if env.len() > 256 {
            bail!("too many environment variables")
        }
        for (k, v) in env {
            if k.len() > 256 {
                bail!("invalid environment variable")
            }
            match v {
                Value::String(s) => {
                    command.env(k, s);
                }
                Value::Null => {
                    command.env_remove(k);
                }
                _ => bail!("environment values must be strings"),
            }
        }
    }
    command
        .stdin(if payload["input"].is_string() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    unsafe {
        command.pre_exec(|| {
            if libc::setpgid(0, 0) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    if let Some(input) = payload["input"].as_str() {
        if input.len() > MAX_OUTPUT {
            bail!("process input exceeded 2 MiB")
        }
    }
    let mut child = command
        .spawn()
        .with_context(|| format!("failed to spawn {file}"))?;
    let stdout_pipe = child.stdout.take().context("missing stdout pipe")?;
    let stderr_pipe = child.stderr.take().context("missing stderr pipe")?;
    #[cfg(unix)]
    for fd in [
        Some(stdout_pipe.as_raw_fd()),
        Some(stderr_pipe.as_raw_fd()),
        child.stdin.as_ref().map(AsRawFd::as_raw_fd),
    ]
    .into_iter()
    .flatten()
    {
        let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
        if flags < 0 || unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0 {
            let error = std::io::Error::last_os_error();
            kill_process_group(&child);
            let _ = child.wait();
            return Err(error.into());
        }
    }
    let overflow = Arc::new(AtomicBool::new(false));
    let finished = Arc::new(AtomicBool::new(false));
    let stdout_reader = thread::spawn({
        let overflow = overflow.clone();
        let finished = finished.clone();
        move || read_capped(stdout_pipe, &overflow, &finished)
    });
    let stderr_reader = thread::spawn({
        let overflow = overflow.clone();
        let finished = finished.clone();
        move || read_capped(stderr_pipe, &overflow, &finished)
    });
    let stdin_writer = if let Some(input) = payload["input"].as_str() {
        if let Some(mut stdin) = child.stdin.take() {
            let bytes = input.as_bytes().to_vec();
            let finished = finished.clone();
            Some(thread::spawn(move || {
                let mut offset = 0;
                while offset < bytes.len() && !finished.load(Ordering::Acquire) {
                    match stdin.write(&bytes[offset..]) {
                        Ok(0) => break,
                        Ok(count) => offset += count,
                        Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(5))
                        }
                        Err(_) => break,
                    }
                }
            }))
        } else {
            None
        }
    } else {
        None
    };
    let timeout = payload["timeout"].as_u64().unwrap_or(10000).min(120000);
    let started = Instant::now();
    let mut timed_out = false;
    let status = (|| -> Result<_> {
        loop {
            if let Some(status) = child.try_wait()? {
                break Ok(status);
            }
            let was_cancelled = cancelled
                .as_ref()
                .is_some_and(|flag| !flag.load(std::sync::atomic::Ordering::Acquire));
            let output_overflowed = overflow.load(Ordering::Acquire);
            let exceeded = timeout > 0 && started.elapsed() >= Duration::from_millis(timeout);
            if was_cancelled || exceeded || output_overflowed {
                timed_out = exceeded;
                kill_process_group(&child);
                break Ok(child.wait()?);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    })();
    // Detached sessions can retain pipes after the parent exits; never wait for their EOF.
    kill_process_group(&child);
    finished.store(true, Ordering::Release);
    if let Some(writer) = stdin_writer {
        let _ = writer.join();
    }
    let stdout = match stdout_reader
        .join()
        .map_err(|_| anyhow::anyhow!("stdout reader failed"))?
    {
        Ok(value) => value,
        Err(error) => {
            kill_process_group(&child);
            return Err(error);
        }
    };
    let stderr = match stderr_reader
        .join()
        .map_err(|_| anyhow::anyhow!("stderr reader failed"))?
    {
        Ok(value) => value,
        Err(error) => {
            kill_process_group(&child);
            return Err(error);
        }
    };
    let status = status?;
    let encoding = payload["encoding"].as_str().unwrap_or("utf8");
    let text = |bytes: &[u8]| -> Value {
        if encoding == "buffer" {
            json!({"type":"Buffer","data":bytes})
        } else {
            json!(String::from_utf8_lossy(bytes).to_string())
        }
    };
    let mut stdout = text(&stdout);
    let mut stderr = text(&stderr);
    if payload["stripFinalNewline"].as_bool().unwrap_or(true) && encoding != "buffer" {
        if let Some(s) = stdout.as_str() {
            stdout = json!(s
                .strip_suffix("\r\n")
                .or_else(|| s.strip_suffix('\n'))
                .unwrap_or(s));
        }
        if let Some(s) = stderr.as_str() {
            stderr = json!(s
                .strip_suffix("\r\n")
                .or_else(|| s.strip_suffix('\n'))
                .unwrap_or(s));
        }
    }
    #[cfg(unix)]
    let signal = status
        .signal()
        .map(|value| json!(value))
        .unwrap_or(Value::Null);
    #[cfg(not(unix))]
    let signal = Value::Null;
    Ok(
        json!({"stdout":stdout,"stderr":stderr,"exitCode":status.code(),"signal":signal,"timedOut":timed_out,"command":file}),
    )
}

fn kill_process_group(child: &std::process::Child) {
    #[cfg(unix)]
    unsafe {
        let _ = libc::killpg(child.id() as libc::pid_t, libc::SIGKILL);
    }
    #[cfg(not(unix))]
    {
        let _ = child.kill();
    }
}

fn read_capped(
    mut input: impl std::io::Read,
    overflow: &AtomicBool,
    finished: &AtomicBool,
) -> Result<Vec<u8>> {
    let mut output = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        let count = match input.read(&mut chunk) {
            Ok(count) => count,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                if finished.load(Ordering::Acquire) {
                    break;
                }
                thread::sleep(Duration::from_millis(5));
                continue;
            }
            Err(error) => {
                overflow.store(true, Ordering::Release);
                return Err(error.into());
            }
        };
        if count == 0 {
            break;
        }
        if output.len() + count > MAX_OUTPUT {
            overflow.store(true, Ordering::Release);
            bail!("process output exceeded 2 MiB")
        }
        output.extend_from_slice(&chunk[..count]);
    }
    Ok(output)
}

pub fn apple_script(payload: &Value) -> Result<Value> {
    let script = payload["script"].as_str().context("script is required")?;
    if script.is_empty() || script.len() > 256 * 1024 {
        bail!("script must be 1..262144 bytes")
    }
    let language = payload["language"].as_str().unwrap_or("AppleScript");
    let mut args = vec![
        "-l".to_owned(),
        if language == "JavaScript" {
            "JavaScript".to_owned()
        } else {
            "AppleScript".to_owned()
        },
        "-e".to_owned(),
        script.to_owned(),
    ];
    let extra = string_list(&payload["arguments"], "arguments")?;
    args.extend(extra);
    let request = json!({"file":"/usr/bin/osascript","arguments":args,"timeout":payload["timeout"],"processId":payload["processId"],"stripFinalNewline":true,"encoding":"utf8"});
    execute(&request).map(|mut value| {
        value["command"] = json!("osascript");
        value
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn runs_echo() {
        let v = execute(&json!({"file":"/bin/echo","arguments":["hello"],"timeout":1000})).unwrap();
        assert_eq!(v["stdout"], "hello");
    }
    #[test]
    fn rejects_huge_args() {
        assert!(execute(&json!({"file":"/bin/echo","arguments":vec!["x";129]})).is_err());
    }
    #[test]
    fn timeout_kills_and_returns() {
        let started = std::time::Instant::now();
        let value = execute(
            &json!({"file":"/bin/sh","arguments":["-c","trap '' TERM; sleep 2"],"timeout":20}),
        )
        .unwrap();
        assert!(started.elapsed() < Duration::from_secs(1));
        assert_eq!(value["timedOut"], true);
    }

    #[test]
    fn detached_pipe_holders_do_not_hold_broker_threads() {
        // The child exits on its own so the failing regression also leaves no permanent process.
        for parent in ["time.sleep(.1)", "time.sleep(3)"] {
            let script = format!("import os,time\nif os.fork()==0:\n os.setsid()\n time.sleep(2)\n os._exit(0)\n{parent}\n");
            let started = Instant::now();
            let value = execute(
                &json!({"file":"/usr/bin/python3", "arguments":["-c",script],
                "input":"x".repeat(MAX_OUTPUT), "timeout":500}),
            )
            .unwrap();
            assert!(started.elapsed() < Duration::from_millis(1500));
            assert_eq!(value["timedOut"], parent == "time.sleep(3)");
        }
    }

    #[test]
    fn explicit_environment_does_not_inherit_secret_values() {
        std::env::set_var("XCAST_PROCESS_SECRET_TEST", "secret");
        let value = execute(&json!({"file":"/usr/bin/env","arguments":[],"timeout":1000})).unwrap();
        assert!(!value["stdout"]
            .as_str()
            .unwrap_or("")
            .contains("XCAST_PROCESS_SECRET_TEST"));
    }

    #[test]
    fn registry_rejects_duplicate_and_closed_starts() {
        let processes = Processes::default();
        let payload =
            json!({"processId":"same", "file":"/bin/echo", "arguments":["ok"], "timeout":1000});
        let flag = Arc::new(AtomicBool::new(true));
        processes
            .registry
            .lock()
            .unwrap()
            .active
            .insert("same".into(), flag);
        assert!(processes.start(&payload).is_err());
        processes.registry.lock().unwrap().active.clear();
        processes.cancel_all();
        assert!(processes.start(&payload).is_err());
    }

    #[test]
    fn cancel_before_start_is_consumed_atomically() {
        let processes = Processes::default();
        processes.cancel(&json!({"processId":"before"})).unwrap();
        let payload =
            json!({"processId":"before", "file":"/bin/echo", "arguments":["ok"], "timeout":1000});
        assert!(processes.start(&payload).is_err());
        assert!(processes.registry.lock().unwrap().cancelled.is_empty());
    }

    #[test]
    fn oversized_output_terminates_without_waiting_for_timeout() {
        let started = Instant::now();
        let result = execute(&json!({
            "file":"/bin/sh",
            "arguments":["-c", "yes x | head -c 3000000"],
            "timeout": 0
        }));
        assert!(started.elapsed() < Duration::from_secs(2));
        assert!(result.is_err());
    }
}
