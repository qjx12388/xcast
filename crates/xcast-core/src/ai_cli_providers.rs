//! Subscription-backed official CLI AI providers (`claude-cli`, `codex-cli`).
//! Never scrapes external cookies or auth files; only spawns allow-listed CLI binaries directly.

use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

const MAX_CLI_PROMPT_BYTES: usize = 64 * 1024;
const MAX_CLI_OUTPUT_BYTES: usize = 45_000;
const CLI_VERSION_TIMEOUT: Duration = Duration::from_secs(3);
const CLI_RUN_TIMEOUT: Duration = Duration::from_secs(120);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CliProviderKind {
    ClaudeCode,
    CodexCli,
}

impl CliProviderKind {
    pub const ALL: [Self; 2] = [Self::ClaudeCode, Self::CodexCli];

    pub fn parse(protocol: &str) -> Option<Self> {
        match protocol.trim().to_ascii_lowercase().as_str() {
            "claude-cli" => Some(Self::ClaudeCode),
            "codex-cli" => Some(Self::CodexCli),
            _ => None,
        }
    }

    pub fn protocol(self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude-cli",
            Self::CodexCli => "codex-cli",
        }
    }

    pub fn binary_name(self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude",
            Self::CodexCli => "codex",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::ClaudeCode => "Claude Code CLI",
            Self::CodexCli => "Codex CLI",
        }
    }

    pub fn default_model(self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude-sonnet-4-20250514",
            Self::CodexCli => "codex-default",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CliProviderStatus {
    pub kind: CliProviderKind,
    pub installed: bool,
    pub version: Option<String>,
    pub note: String,
}

pub fn validate_cli_model_flag(model: Option<&str>) -> Result<Option<String>> {
    let Some(raw) = model.map(str::trim).filter(|m| !m.is_empty()) else {
        return Ok(None);
    };
    if matches!(raw, "default" | "codex-default" | "auto") {
        return Ok(None);
    }
    ensure!(
        !raw.starts_with('-')
            && raw.len() <= 128
            && raw
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ':' | '/')),
        "Invalid CLI model identifier"
    );
    Ok(Some(raw.to_owned()))
}

pub fn detect_cli_provider(kind: CliProviderKind) -> CliProviderStatus {
    detect_cli_binary(kind, kind.binary_name())
}

pub fn detect_cli_binary(kind: CliProviderKind, binary: &str) -> CliProviderStatus {
    match run_cli_binary(binary, &["--version"], "", CLI_VERSION_TIMEOUT, &|| true) {
        Ok(out) => {
            let version = out
                .lines()
                .map(str::trim)
                .find(|line| !line.is_empty())
                .map(|line| line.chars().take(120).collect());
            CliProviderStatus {
                kind,
                installed: true,
                version,
                note: "Installed locally; uses the CLI's own active login session".into(),
            }
        }
        Err(_) => CliProviderStatus {
            kind,
            installed: false,
            version: None,
            note: format!(
                "{} binary `{}` not found on PATH",
                kind.display_name(),
                kind.binary_name()
            ),
        },
    }
}

pub fn detect_cli_providers() -> Vec<CliProviderStatus> {
    CliProviderKind::ALL
        .into_iter()
        .map(detect_cli_provider)
        .collect()
}

pub fn run_cli_prompt(
    kind: CliProviderKind,
    prompt: &str,
    system_instructions: Option<&str>,
    model: Option<&str>,
    active: &impl Fn() -> bool,
) -> Result<String> {
    run_cli_prompt_in_dir(kind, prompt, system_instructions, model, None, active)
}

pub fn run_cli_prompt_in_dir(
    kind: CliProviderKind,
    prompt: &str,
    system_instructions: Option<&str>,
    model: Option<&str>,
    working_dir: Option<&std::path::Path>,
    active: &impl Fn() -> bool,
) -> Result<String> {
    ensure!(
        !prompt.trim().is_empty(),
        "CLI provider prompt cannot be empty"
    );
    let combined = match system_instructions
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(sys) => format!("<system_instructions>\n{sys}\n</system_instructions>\n\n{prompt}"),
        None => prompt.to_owned(),
    };
    ensure!(
        combined.len() <= MAX_CLI_PROMPT_BYTES,
        "CLI provider prompt exceeds 64 KiB limit"
    );
    let model_flag = validate_cli_model_flag(model)?;
    let mut args: Vec<String> = match kind {
        CliProviderKind::ClaudeCode => vec!["-p".into(), "--output-format".into(), "text".into()],
        CliProviderKind::CodexCli => vec!["exec".into(), "-".into()],
    };
    if let Some(m) = model_flag {
        args.push("--model".into());
        args.push(m);
    }
    let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
    run_cli_binary_in_dir(
        kind.binary_name(),
        &arg_refs,
        &combined,
        working_dir,
        CLI_RUN_TIMEOUT,
        active,
    )
}

pub fn run_cli_binary(
    binary: &str,
    args: &[&str],
    stdin_payload: &str,
    timeout: Duration,
    active: &impl Fn() -> bool,
) -> Result<String> {
    run_cli_binary_in_dir(binary, args, stdin_payload, None, timeout, active)
}

pub fn run_cli_binary_in_dir(
    binary: &str,
    args: &[&str],
    stdin_payload: &str,
    working_dir: Option<&std::path::Path>,
    timeout: Duration,
    active: &impl Fn() -> bool,
) -> Result<String> {
    ensure!(!binary.trim().is_empty(), "Missing CLI binary name");
    let mut cmd = Command::new(binary);
    cmd.args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(dir) = working_dir {
        let canonical = dir
            .canonicalize()
            .with_context(|| format!("Invalid CLI working directory: {}", dir.display()))?;
        ensure!(canonical.is_dir(), "CLI working directory is not a folder");
        cmd.current_dir(canonical);
    }
    let mut child = cmd
        .spawn()
        .with_context(|| format!("Failed to start CLI provider binary `{binary}`"))?;

    if let Some(mut stdin) = child.stdin.take() {
        if !stdin_payload.is_empty() {
            let _ = stdin.write_all(stdin_payload.as_bytes());
        }
        let _ = stdin.flush();
    }

    let mut stdout = child.stdout.take().context("CLI stdout unavailable")?;
    let mut stderr = child.stderr.take().context("CLI stderr unavailable")?;

    let (tx_out, rx_out) = mpsc::channel();
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        let res = (&mut stdout)
            .take((MAX_CLI_OUTPUT_BYTES + 1) as u64)
            .read_to_end(&mut buf);
        let _ = tx_out.send(res.map(|_| buf));
    });

    let (tx_err, rx_err) = mpsc::channel();
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        let res = (&mut stderr).take(16_384).read_to_end(&mut buf);
        let _ = tx_err.send(res.map(|_| buf));
    });

    let started = Instant::now();
    let status = loop {
        if !active() || started.elapsed() >= timeout {
            let _ = child.kill();
            let _ = child.wait();
            bail!("CLI provider stopped or timed out");
        }
        match child.try_wait()? {
            Some(status) => break status,
            None => std::thread::sleep(Duration::from_millis(25)),
        }
    };

    let out_bytes = rx_out
        .recv_timeout(Duration::from_secs(1))
        .ok()
        .and_then(Result::ok)
        .unwrap_or_default();
    let err_bytes = rx_err
        .recv_timeout(Duration::from_secs(1))
        .ok()
        .and_then(Result::ok)
        .unwrap_or_default();

    if !status.success() {
        let err_msg = String::from_utf8_lossy(&err_bytes)
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .take(3)
            .collect::<Vec<_>>()
            .join(" | ");
        if err_msg.is_empty() {
            bail!("CLI provider exited with status {}", status);
        }
        bail!("CLI provider error: {err_msg}");
    }

    ensure!(
        out_bytes.len() <= MAX_CLI_OUTPUT_BYTES,
        "CLI provider output exceeds 45000 bytes"
    );
    let text = String::from_utf8(out_bytes).context("CLI provider output was not UTF-8")?;
    ensure!(
        !text.trim().is_empty(),
        "CLI provider returned an empty response"
    );
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_flag_rejects_option_injection_and_detects_missing_binary() {
        assert!(validate_cli_model_flag(Some("--dangerously-skip-permissions")).is_err());
        assert!(validate_cli_model_flag(Some("claude-sonnet-4-20250514")).unwrap().is_some());
        assert_eq!(validate_cli_model_flag(Some("codex-default")).unwrap(), None);
        let missing = detect_cli_binary(CliProviderKind::ClaudeCode, "xcast-missing-cli-bin-xyz");
        assert!(!missing.installed);
    }

    #[cfg(unix)]
    #[test]
    fn mock_cli_binary_handles_stdin_timeout_and_nonzero_exit() {
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("mock_cli.py");
        std::fs::write(
            &script,
            r#"import sys, time
mode = sys.argv[1] if len(sys.argv) > 1 else ""
if mode == "--version":
    print("mock-cli 1.2.3")
elif mode == "fail":
    sys.stderr.write("not logged in\n")
    sys.exit(2)
elif mode == "sleep":
    time.sleep(5)
else:
    data = sys.stdin.read()
    sys.stdout.write("reply:" + data.strip())
"#,
        )
        .unwrap();

        let script_str = script.to_string_lossy().into_owned();
        let detected = detect_cli_binary(CliProviderKind::CodexCli, "python3");
        assert!(detected.installed);

        let reply = run_cli_binary(
            "python3",
            &[&script_str, "chat"],
            "hello world",
            Duration::from_secs(5),
            &|| true,
        )
        .unwrap();
        assert_eq!(reply, "reply:hello world");

        let err = run_cli_binary(
            "python3",
            &[&script_str, "fail"],
            "hello",
            Duration::from_secs(5),
            &|| true,
        )
        .unwrap_err();
        assert!(err.to_string().contains("not logged in"));

        let start = Instant::now();
        let timeout_err = run_cli_binary(
            "python3",
            &[&script_str, "sleep"],
            "hello",
            Duration::from_millis(180),
            &|| true,
        )
        .unwrap_err();
        assert!(timeout_err.to_string().contains("timed out"));
        assert!(start.elapsed() < Duration::from_secs(2));
    }
}
