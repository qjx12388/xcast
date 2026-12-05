use anyhow::{bail, Context, Result};
use std::{
    path::Path,
    process::{Command, Stdio},
};

const MAX_PROCESSES: usize = 300;
const PROTECTED_PROCESSES: &[&str] = &[
    "kernel_task",
    "launchd",
    "windowserver",
    "loginwindow",
    "finder",
    "dock",
    "systemuiserver",
    "mds",
    "mds_stores",
    "coreaudiod",
    "configd",
    "opendirectoryd",
    "securityd",
    "trustd",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessRecord {
    pub pid: u32,
    pub cpu_percent: String,
    pub rss_kib: u64,
    pub user: String,
    pub name: String,
    pub command: String,
    pub protected: bool,
}

pub fn is_protected_process(pid: u32, name: &str, self_pid: u32) -> bool {
    if pid <= 1 || pid == self_pid {
        return true;
    }
    let normalized = name.trim().to_ascii_lowercase();
    PROTECTED_PROCESSES.iter().any(|p| *p == normalized)
}

fn split_n_fields(line: &str, count: usize) -> Option<(Vec<&str>, &str)> {
    let mut fields = Vec::with_capacity(count);
    let mut rest = line.trim_start();
    for _ in 0..count {
        if rest.is_empty() {
            return None;
        }
        let end = rest.find(char::is_whitespace)?;
        fields.push(&rest[..end]);
        rest = rest[end..].trim_start();
    }
    if rest.is_empty() {
        return None;
    }
    Some((fields, rest))
}

pub fn parse_ps_output(stdout: &str, self_pid: u32) -> Vec<ProcessRecord> {
    let mut rows: Vec<(f64, ProcessRecord)> = stdout
        .lines()
        .filter_map(|line| {
            let (fields, comm) = split_n_fields(line, 4)?;
            let pid: u32 = fields[0].parse().ok()?;
            let cpu_num: f64 = fields[1].parse().unwrap_or(0.0);
            let rss_kib: u64 = fields[2].parse().ok()?;
            let user = fields[3].to_owned();
            let command = comm.trim().to_owned();
            let name = Path::new(&command)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| command.clone());
            let protected = is_protected_process(pid, &name, self_pid);
            Some((
                cpu_num,
                ProcessRecord {
                    pid,
                    cpu_percent: format!("{cpu_num:.1}"),
                    rss_kib,
                    user,
                    name,
                    command,
                    protected,
                },
            ))
        })
        .collect();
    rows.sort_by(|a, b| {
        b.0.total_cmp(&a.0)
            .then_with(|| b.1.rss_kib.cmp(&a.1.rss_kib))
            .then_with(|| a.1.pid.cmp(&b.1.pid))
    });
    rows.into_iter().take(MAX_PROCESSES).map(|(_, rec)| rec).collect()
}

pub fn list_processes() -> Result<Vec<ProcessRecord>> {
    let output = Command::new("/bin/ps")
        .args(["-axo", "pid=,pcpu=,rss=,user=,comm="])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .context("Failed to execute /bin/ps")?;
    if !output.status.success() {
        bail!(
            "/bin/ps failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(parse_ps_output(
        &String::from_utf8_lossy(&output.stdout),
        std::process::id(),
    ))
}

pub fn signal_process(pid: u32, name: &str, force: bool) -> Result<()> {
    if is_protected_process(pid, name, std::process::id()) {
        bail!("Refusing to terminate protected system process {name} (PID {pid})");
    }
    let sig = if force { "-KILL" } else { "-TERM" };
    let pid_s = pid.to_string();
    let output = Command::new("/bin/kill")
        .args([sig, &pid_s])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .context("Failed to invoke /bin/kill")?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        if stderr.is_empty() {
            bail!("/bin/kill exited with {}", output.status);
        }
        bail!("{stderr}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_ps_output_sorts_by_cpu_then_rss_and_preserves_spaces() {
        let sample = "\
  1   0.0  20480 root     /sbin/launchd
400   1.2  10240 alice    /Applications/Safari.app/Contents/MacOS/Safari
500   12.5 51200 alice    /Applications/Google Chrome.app/Contents/MacOS/Google Chrome
600   12.5 99999 alice    /usr/local/bin/worker
999   0.5   4096 alice    /Applications/XCast.app/Contents/MacOS/xcast-desktop
";
        let rows = parse_ps_output(sample, 999);
        assert_eq!(rows.len(), 5);
        assert_eq!(rows[0].pid, 600);
        assert_eq!(rows[1].pid, 500);
        assert_eq!(rows[1].name, "Google Chrome");
        assert!(rows.iter().find(|r| r.pid == 1).unwrap().protected);
        assert!(rows.iter().find(|r| r.pid == 999).unwrap().protected);
        assert!(!rows.iter().find(|r| r.pid == 500).unwrap().protected);
    }

    #[test]
    fn protected_processes_cannot_be_signaled() {
        let self_pid = std::process::id();
        assert!(is_protected_process(0, "anything", self_pid));
        assert!(is_protected_process(1, "launchd", self_pid));
        assert!(is_protected_process(55, "WindowServer", self_pid));
        assert!(is_protected_process(88, "Finder", self_pid));
        assert!(is_protected_process(self_pid, "xcast-desktop", self_pid));
        assert!(!is_protected_process(4242, "node", self_pid));

        assert!(signal_process(1, "launchd", false).is_err());
        assert!(signal_process(self_pid, "xcast-desktop", true).is_err());
        assert!(signal_process(4242, "Finder", true).is_err());
    }
}
