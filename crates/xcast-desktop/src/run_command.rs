use anyhow::{bail, Context, Result};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

const MAX_COMMAND_BYTES: usize = 4096;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Path(PathBuf),
    Url(String),
    Shell(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellOutput {
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub timed_out: bool,
    pub truncated: bool,
}

pub fn classify(input: &str, home: Option<&Path>) -> Result<Target> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        bail!("Enter a path, URL, or shell command");
    }
    if trimmed.len() > MAX_COMMAND_BYTES || trimmed.contains('\0') {
        bail!("Input exceeds 4096 bytes or contains NUL");
    }
    let lower = trimmed.to_ascii_lowercase();
    if let Some(rest) = lower
        .strip_prefix("http://")
        .or_else(|| lower.strip_prefix("https://"))
    {
        if trimmed
            .chars()
            .any(|ch| ch.is_ascii_whitespace() || ch.is_control())
        {
            return Ok(Target::Shell(trimmed.to_owned()));
        }
        let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
        let host = authority.split(':').next().unwrap_or("");
        if host.is_empty() || host.starts_with('.') || host.ends_with('.') {
            bail!("URL host is missing or invalid");
        }
        return Ok(Target::Url(trimmed.to_owned()));
    }
    let candidate = if trimmed == "~" {
        home.map(Path::to_path_buf)
    } else if let Some(rel) = trimmed.strip_prefix("~/") {
        home.map(|dir| dir.join(rel))
    } else if trimmed.starts_with('/') {
        Some(PathBuf::from(trimmed))
    } else {
        None
    };
    if let Some(path) = candidate {
        if fs::symlink_metadata(&path).is_ok() {
            return Ok(Target::Path(path));
        }
    }
    Ok(Target::Shell(trimmed.to_owned()))
}

pub fn open_target(target: &Target) -> Result<String> {
    let mut command = Command::new("/usr/bin/open");
    match target {
        Target::Path(path) => {
            command.arg(path);
        }
        Target::Url(url) => {
            command.arg(url);
        }
        Target::Shell(_) => bail!("Shell execution requires explicit confirmation"),
    }
    let output = command.output()?;
    if output.status.success() {
        return Ok(match target {
            Target::Path(_) => "Opened path".into(),
            Target::Url(_) => "Opened URL".into(),
            Target::Shell(_) => unreachable!(),
        });
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stderr = stderr.trim();
    if stderr.is_empty() {
        bail!("open exited with {}", output.status);
    }
    bail!("{stderr}");
}

fn spawn_limited_reader<R: Read + Send + 'static>(
    reader: R,
    max_bytes: usize,
) -> std::thread::JoinHandle<Result<(Vec<u8>, bool)>> {
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let limit = (max_bytes as u64).saturating_add(1);
        reader.take(limit).read_to_end(&mut bytes)?;
        let truncated = bytes.len() > max_bytes;
        if truncated {
            bytes.truncate(max_bytes);
        }
        Ok((bytes, truncated))
    })
}

pub fn run_shell(command: &str, timeout: Duration, max_bytes: usize) -> Result<ShellOutput> {
    if command.is_empty() || command.contains('\0') {
        bail!("Invalid shell command");
    }
    let mut child = Command::new("/bin/sh")
        .args(["-c", command])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let stdout = child.stdout.take().context("Command stdout unavailable")?;
    let stderr = child.stderr.take().context("Command stderr unavailable")?;
    let stdout_handle = spawn_limited_reader(stdout, max_bytes);
    let stderr_handle = spawn_limited_reader(stderr, max_bytes);

    let deadline = Instant::now() + timeout;
    let mut timed_out = false;
    let status = loop {
        match child.try_wait()? {
            Some(status) => break Some(status),
            None if Instant::now() >= deadline => {
                timed_out = true;
                let _ = child.kill();
                break child.wait().ok();
            }
            None => std::thread::sleep(Duration::from_millis(20)),
        }
    };

    let (out_bytes, out_truncated) = stdout_handle
        .join()
        .map_err(|_| anyhow::anyhow!("Stdout reader panicked"))??;
    let (err_bytes, err_truncated) = stderr_handle
        .join()
        .map_err(|_| anyhow::anyhow!("Stderr reader panicked"))??;

    Ok(ShellOutput {
        exit_code: if timed_out {
            None
        } else {
            status.and_then(|s| s.code())
        },
        stdout: String::from_utf8_lossy(&out_bytes).into_owned(),
        stderr: String::from_utf8_lossy(&err_bytes).into_owned(),
        timed_out,
        truncated: out_truncated || err_truncated,
    })
}

pub fn combined_plain_output(output: &ShellOutput) -> String {
    let mut parts = Vec::new();
    if !output.stdout.is_empty() {
        parts.push(output.stdout.trim_end_matches('\n').to_owned());
    }
    if !output.stderr.is_empty() {
        parts.push(output.stderr.trim_end_matches('\n').to_owned());
    }
    parts.join("\n")
}

fn code_fence_for(parts: &[&str]) -> String {
    let max_run = parts
        .iter()
        .flat_map(|text| text.split(|ch| ch != '`').map(str::len))
        .max()
        .unwrap_or(0);
    "`".repeat(max_run.max(2) + 1)
}

pub fn format_output_markdown(command: &str, output: &ShellOutput) -> String {
    let t = crate::i18n::text;
    let fence = code_fence_for(&[command, &output.stdout, &output.stderr]);
    let status = if output.timed_out {
        t("Timed out")
    } else {
        match output.exit_code {
            Some(code) => format!("{} {code}", t("Exit code")),
            None => t("Terminated by signal"),
        }
    };
    let mut sections = vec![
        format!("{}: {status}", t("Status")),
        format!("{fence}sh\n{command}\n{fence}"),
    ];
    if output.truncated {
        sections.push(t("Output was truncated to stay within the capture limit."));
    }
    if !output.stdout.is_empty() {
        sections.push(format!(
            "{}\n\n{fence}text\n{}\n{fence}",
            t("Standard Output"),
            output.stdout.trim_end_matches('\n')
        ));
    }
    if !output.stderr.is_empty() {
        sections.push(format!(
            "{}\n\n{fence}text\n{}\n{fence}",
            t("Standard Error"),
            output.stderr.trim_end_matches('\n')
        ));
    }
    if output.stdout.is_empty() && output.stderr.is_empty() {
        sections.push(t("No output written to stdout or stderr."));
    }
    sections.join("\n\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_distinguishes_paths_urls_and_shell_commands() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("my note.txt");
        fs::write(&file, "hi").unwrap();

        assert_eq!(
            classify(file.to_str().unwrap(), Some(dir.path())).unwrap(),
            Target::Path(file.clone())
        );
        assert_eq!(
            classify("~/my note.txt", Some(dir.path())).unwrap(),
            Target::Path(file)
        );
        assert_eq!(
            classify("https://example.com/path?q=1", Some(dir.path())).unwrap(),
            Target::Url("https://example.com/path?q=1".into())
        );
        assert_eq!(
            classify("http://localhost:8080/test", None).unwrap(),
            Target::Url("http://localhost:8080/test".into())
        );
        assert_eq!(
            classify("echo hello && uname -s", Some(dir.path())).unwrap(),
            Target::Shell("echo hello && uname -s".into())
        );
        assert!(classify("   ", None).is_err());
        assert!(classify("https://", None).is_err());
    }

    #[test]
    fn run_shell_captures_stdout_stderr_and_exit_code() {
        let out = run_shell(
            "printf 'out-line\\n'; printf 'err-line\\n' >&2; exit 7",
            Duration::from_secs(3),
            64 * 1024,
        )
        .unwrap();
        assert_eq!(out.exit_code, Some(7));
        assert!(!out.timed_out);
        assert!(!out.truncated);
        assert_eq!(out.stdout, "out-line\n");
        assert_eq!(out.stderr, "err-line\n");
        assert_eq!(combined_plain_output(&out), "out-line\nerr-line");
    }

    #[test]
    fn run_shell_bounds_large_output_and_enforces_timeout() {
        let large = run_shell("yes x", Duration::from_secs(2), 1024).unwrap();
        assert!(large.truncated);
        assert_eq!(large.stdout.len(), 1024);

        let timed = run_shell("/bin/sleep 5", Duration::from_millis(120), 1024).unwrap();
        assert!(timed.timed_out);
        assert_eq!(timed.exit_code, None);
    }

    #[test]
    fn format_output_markdown_uses_dynamic_fence_for_backticks() {
        let out = ShellOutput {
            exit_code: Some(0),
            stdout: "value ```embedded``` ok\n".into(),
            stderr: String::new(),
            timed_out: false,
            truncated: false,
        };
        let markdown = format_output_markdown("echo '```'", &out);
        assert!(markdown.contains("````sh\necho '```'\n````"));
        assert!(markdown.contains("````text\nvalue ```embedded``` ok\n````"));
    }
}
