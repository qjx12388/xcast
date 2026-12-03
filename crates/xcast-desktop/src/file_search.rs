use anyhow::{bail, Context, Result};
use std::{
    collections::HashSet,
    io::Read,
    path::PathBuf,
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc, Arc,
    },
    time::{Duration, Instant},
};
use xcast_core::{Entry, EntryKind};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SortOrder {
    #[default]
    Relevance,
    Name,
    ModifiedNewest,
}

const MAX_BYTES: u64 = 1024 * 1024;
pub const MAX_RESULTS: usize = 1000;
const MAX_RECENT_RESULTS: usize = 100;

pub fn roots() -> Result<Vec<PathBuf>> {
    configured_roots(&settings_path())
}

fn settings_path() -> PathBuf {
    crate::default_db_path().with_file_name("file-search.json")
}

fn configured_roots(settings: &std::path::Path) -> Result<Vec<PathBuf>> {
    let paths: Vec<_> = match std::env::var_os("XCAST_FILE_SEARCH_ROOTS") {
        Some(value) => std::env::split_paths(&value).collect(),
        None if settings.exists() => {
            let mut bytes = Vec::new();
            std::fs::File::open(settings)?.take(65_537).read_to_end(&mut bytes)?;
            anyhow::ensure!(bytes.len() <= 65_536, "File search settings exceed size limit");
            serde_json::from_slice(&bytes).context("Read file search directories")?
        },
        None => vec![PathBuf::from(std::env::var_os("HOME").context("Home directory unavailable")?)],
    };
    validate_roots(paths)
}

fn validate_roots(paths: Vec<PathBuf>) -> Result<Vec<PathBuf>> {
    if paths.is_empty() || paths.len() > 16 {
        bail!("Configure between 1 and 16 file search roots");
    }
    paths
        .into_iter()
        .map(|path| {
            if !path.is_absolute() || !path.is_dir() {
                bail!(
                    "File search root must be an existing absolute directory: {}",
                    path.display()
                );
            }
            path.canonicalize().context("Resolve file search root")
        })
        .collect()
}

pub fn save_roots(paths: Vec<PathBuf>) -> Result<()> {
    let paths = validate_roots(paths)?;
    let target = settings_path();
    std::fs::create_dir_all(target.parent().context("Settings directory unavailable")?)?;
    let temporary = target.with_extension(format!("{}.tmp", uuid::Uuid::new_v4()));
    let result = (|| {
        std::fs::write(&temporary, serde_json::to_vec_pretty(&paths)?)?;
        std::fs::rename(&temporary, target)?;
        Ok(())
    })();
    let _ = std::fs::remove_file(temporary);
    result
}

pub fn diagnostics() -> Result<String> {
    let roots = roots()?;
    let mut lines = Vec::new();
    for root in roots {
        let mut command = Command::new("/usr/bin/mdutil");
        command.arg("-s").arg(&root);
        let bytes = output(command, &AtomicU64::new(0), 0)?;
        lines.push(format!("{}\n{}", root.display(), String::from_utf8_lossy(&bytes).trim()));
    }
    Ok(lines.join("\n\n"))
}

pub fn settings_view() -> serde_json::Value {
    let scope = roots().map(|paths| paths.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join("\n"))
        .unwrap_or_else(|error| error.to_string());
    serde_json::json!({"kind":"detail", "xcastFileSettings":true,
        "markdown":format!("{}\n\n{}\n\n{}", crate::i18n::text("Search Directories"), scope,
            crate::i18n::text("Choose up to 16 directories. Environment overrides take precedence. Spotlight must index these directories. Search returns up to 1000 results; narrow the query when this limit is reached.")),
        "actions":[{"id":"choose-roots","title":crate::i18n::text("Choose Search Directories…")},
            {"id":"check-index","title":crate::i18n::text("Check Spotlight Indexing")},
            {"id":"reset-roots","title":crate::i18n::text("Reset to Home Directory")}]})
}

fn command(root: &std::path::Path, query: &str) -> Command {
    let mut command = Command::new("/usr/bin/mdfind");
    command.args(["-0", "-onlyin"]).arg(root);
    if let Some(content) = query.strip_prefix("content:") {
        command.arg(content.trim());
    } else {
        command.arg("-name").arg(query);
    }
    command
}

fn output(mut command: Command, generation: &AtomicU64, expected: u64) -> Result<Vec<u8>> {
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let stdout = child
        .stdout
        .take()
        .context("Spotlight stdout unavailable")?;
    let (tx, rx) = mpsc::channel();
    let reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let result = stdout
            .take(MAX_BYTES)
            .read_to_end(&mut bytes)
            .map(|_| bytes);
        let _ = tx.send(result);
    });
    let deadline = Instant::now() + Duration::from_secs(4);
    let mut received = None;
    let result = loop {
        if generation.load(Ordering::Relaxed) != expected {
            break Err(anyhow::anyhow!("File search cancelled"));
        }
        if Instant::now() >= deadline {
            break Err(anyhow::anyhow!("Spotlight search timed out"));
        }
        if received.is_some() {
            match child.try_wait() {
                Ok(Some(status)) if status.success() => break Ok(received.take().unwrap()),
                Ok(Some(_)) => {
                    break Err(anyhow::anyhow!(
                        "Spotlight search failed; check indexing and directory access"
                    ));
                }
                Err(error) => break Err(error.into()),
                Ok(None) => std::thread::sleep(Duration::from_millis(10)),
            }
            continue;
        }
        match rx.recv_timeout(Duration::from_millis(20)) {
            Ok(Ok(bytes)) if bytes.len() == MAX_BYTES as usize => break Ok(bytes),
            Ok(Ok(bytes)) => received = Some(bytes),
            Ok(Err(error)) => break Err(error).context("Read Spotlight output"),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                break Err(anyhow::anyhow!("Spotlight reader disconnected"));
            }
        }
    };
    // Reap on completion, cancellation, timeout, or a capped output stream.
    if !matches!(child.try_wait(), Ok(Some(_))) {
        let _ = child.kill();
    }
    let _ = child.wait();
    let _ = reader.join();
    result
}

fn entries(bytes: &[u8], roots: &[PathBuf]) -> Vec<Entry> {
    let mut seen = HashSet::new();
    bytes
        .split_inclusive(|byte| *byte == 0)
        .filter_map(|record| {
            let path = PathBuf::from(std::str::from_utf8(record.strip_suffix(&[0])?).ok()?);
            if !path.is_absolute() {
                return None;
            }
            let resolved = path.canonicalize().ok()?;
            if !roots.iter().any(|root| resolved.starts_with(root))
                || !seen.insert(resolved.clone())
            {
                return None;
            }
            let target = resolved.to_str()?.to_owned();
            let kind = if resolved.is_dir() { "Folder" } else { "File" };
            Some(Entry {
                id: format!("file:{target}"),
                kind: EntryKind::File,
                title: resolved.file_name()?.to_string_lossy().into_owned(),
                subtitle: format!("{kind} · {target}"),
                target,
            })
        })
        .take(MAX_RESULTS)
        .collect()
}

pub fn sort_entries(entries: &mut [Entry], sort: SortOrder) {
    match sort {
        SortOrder::Relevance => {}
        SortOrder::Name => {
            entries.sort_by(|a, b| {
                a.title
                    .to_lowercase()
                    .cmp(&b.title.to_lowercase())
                    .then_with(|| a.id.cmp(&b.id))
            });
        }
        SortOrder::ModifiedNewest => {
            entries.sort_by_cached_key(|entry| {
                let modified = std::fs::symlink_metadata(&entry.target)
                    .and_then(|meta| meta.modified())
                    .ok();
                (
                    std::cmp::Reverse(modified),
                    entry.title.to_lowercase(),
                    entry.id.clone(),
                )
            });
        }
    }
}

fn recent_command(root: &std::path::Path) -> Command {
    let mut command = Command::new("/usr/bin/mdfind");
    command
        .args(["-0", "-onlyin"])
        .arg(root)
        .arg("kMDItemFSContentChangeDate >= $time.today(-7)");
    command
}

pub fn recent(generation: Arc<AtomicU64>, expected: u64) -> Result<Vec<Entry>> {
    let roots = roots()?;
    let mut results = Vec::new();
    for root in &roots {
        let bytes = output(recent_command(root), &generation, expected)?;
        results.extend(entries(&bytes, &roots));
    }
    let mut seen = HashSet::new();
    results.retain(|entry| seen.insert(entry.id.clone()));
    sort_entries(&mut results, SortOrder::ModifiedNewest);
    results.truncate(MAX_RECENT_RESULTS);
    Ok(results)
}

pub fn list_directory(
    directory: &std::path::Path,
    filter: &str,
    sort: SortOrder,
) -> Result<Vec<Entry>> {
    let meta = std::fs::metadata(directory).context("Open folder")?;
    anyhow::ensure!(meta.is_dir(), "Target is not a folder");
    let query = filter.trim().to_lowercase();
    let mut items: Vec<(bool, Entry)> = Vec::new();
    for item in std::fs::read_dir(directory)? {
        let item = item?;
        let path = item.path();
        let name = item.file_name().to_string_lossy().into_owned();
        if !query.is_empty() && !name.to_lowercase().contains(&query) {
            continue;
        }
        let child_meta = std::fs::symlink_metadata(&path)?;
        let file_type = child_meta.file_type();
        let is_dir = if file_type.is_symlink() {
            std::fs::metadata(&path).is_ok_and(|target| target.is_dir())
        } else {
            file_type.is_dir()
        };
        let kind = if file_type.is_symlink() {
            "Symlink"
        } else if is_dir {
            "Folder"
        } else {
            "File"
        };
        let target = path.to_string_lossy().into_owned();
        items.push((
            is_dir,
            Entry {
                id: format!("file:{target}"),
                kind: EntryKind::File,
                title: name,
                subtitle: format!("{kind} · {target}"),
                target,
            },
        ));
    }
    if sort == SortOrder::Relevance {
        items.sort_by(|(a_dir, a), (b_dir, b)| {
            b_dir
                .cmp(a_dir)
                .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
                .then_with(|| a.id.cmp(&b.id))
        });
        let mut results: Vec<Entry> = items.into_iter().map(|(_, entry)| entry).collect();
        results.truncate(MAX_RESULTS);
        return Ok(results);
    }
    let mut results: Vec<Entry> = items.into_iter().map(|(_, entry)| entry).collect();
    sort_entries(&mut results, sort);
    results.truncate(MAX_RESULTS);
    Ok(results)
}

pub fn search(query: &str, generation: Arc<AtomicU64>, expected: u64) -> Result<Vec<Entry>> {
    let roots = roots()?;
    let query = query.trim();
    if query.is_empty()
        || query
            .strip_prefix("content:")
            .is_some_and(|value| value.trim().is_empty())
    {
        return Ok(Vec::new());
    }
    if query.len() > 4096 || query.contains('\0') {
        bail!("File search query exceeds limit or contains NUL");
    }
    let mut results = Vec::new();
    for root in &roots {
        let bytes = output(command(root, query), &generation, expected)?;
        results.extend(entries(&bytes, &roots));

    }
    let mut seen = HashSet::new();
    results.retain(|entry| seen.insert(entry.id.clone()));
    results.truncate(MAX_RESULTS);
    Ok(results)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn directories_validate_before_saving_and_results_exceed_old_limit() {
        assert!(validate_roots(vec![]).is_err());
        assert!(validate_roots(vec![PathBuf::from("relative")]).is_err());
        assert!(validate_roots(vec![std::env::temp_dir(); 17]).is_err());
        let root = std::env::temp_dir().join(format!("xcast-search-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&root).unwrap();
        let root = root.canonicalize().unwrap();
        let mut bytes = Vec::new();
        for i in 0..1010 {
            let file = root.join(format!("{i}.txt"));
            std::fs::write(&file, "").unwrap();
            bytes.extend_from_slice(file.to_str().unwrap().as_bytes());
            bytes.push(0);
        }
        assert_eq!(entries(&bytes, std::slice::from_ref(&root)).len(), MAX_RESULTS);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn spotlight_arguments_preserve_literal_queries_and_content_mode() {
        let root = std::path::Path::new("/Users/test user");
        let command = command(root, "京都 $(touch nope)");
        let args: Vec<_> = command
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            args,
            [
                "-0",
                "-onlyin",
                "/Users/test user",
                "-name",
                "京都 $(touch nope)"
            ]
        );
        let content = super::command(root, "content: telescope");
        assert_eq!(content.get_args().last().unwrap(), "telescope");
        assert!(!content.get_args().any(|arg| arg == "-name"));
    }

    #[test]
    fn results_enforce_scope_deduplicate_and_preserve_newline_names() {
        let root = std::env::temp_dir().join(format!("xcast-file-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&root).unwrap();
        let root = root.canonicalize().unwrap();
        let file = root.join("京都\nfile.txt");
        std::fs::write(&file, "content").unwrap();
        std::os::unix::fs::symlink("/etc/hosts", root.join("outside")).unwrap();
        let bytes = format!(
            "{}\0{}\0{}\0/etc/hosts\0relative\0incomplete",
            file.display(),
            file.display(),
            root.join("outside").display()
        );
        let results = entries(bytes.as_bytes(), std::slice::from_ref(&root));
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].title, "京都\nfile.txt");
        assert_eq!(results[0].kind, EntryKind::File);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn subprocess_failure_and_cancellation_are_reported() {
        let generation = AtomicU64::new(2);
        let mut failed = Command::new("/bin/sh");
        failed.args(["-c", "exit 3"]);
        assert!(output(failed, &generation, 2)
            .unwrap_err()
            .to_string()
            .contains("failed"));
        let mut slow = Command::new("/bin/sleep");
        slow.arg("10");
        let start = Instant::now();
        assert!(output(slow, &generation, 1)
            .unwrap_err()
            .to_string()
            .contains("cancelled"));
        assert!(start.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn subprocess_output_is_bounded_and_success_is_preserved() {
        let generation = AtomicU64::new(1);
        let mut small = Command::new("/usr/bin/printf");
        small.arg("fixture");
        assert_eq!(output(small, &generation, 1).unwrap(), b"fixture");
        let large = Command::new("/usr/bin/yes");
        assert_eq!(
            output(large, &generation, 1).unwrap().len(),
            MAX_BYTES as usize
        );
    }

    #[test]
    fn subprocess_timeout_also_applies_after_stdout_closes() {
        let generation = AtomicU64::new(1);
        let mut command = Command::new("/bin/sh");
        command.args(["-c", "exec 1>&-; exec /bin/sleep 10"]);
        let start = Instant::now();
        assert!(output(command, &generation, 1)
            .unwrap_err()
            .to_string()
            .contains("timed out"));
        assert!(start.elapsed() < Duration::from_secs(7));
    }

    #[test]
    fn recent_command_uses_seven_day_spotlight_predicate() {
        let root = std::path::Path::new("/Users/test user");
        let cmd = recent_command(root);
        let args: Vec<_> = cmd
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            args,
            [
                "-0",
                "-onlyin",
                "/Users/test user",
                "kMDItemFSContentChangeDate >= $time.today(-7)"
            ]
        );
    }

    #[test]
    fn list_directory_filters_sorts_and_marks_kinds() {
        let dir = tempfile::tempdir().unwrap();
        let sub = dir.path().join("beta-dir");
        std::fs::create_dir(&sub).unwrap();
        let alpha = dir.path().join("alpha.txt");
        let zeta = dir.path().join("Zeta.md");
        std::fs::write(&alpha, "a").unwrap();
        std::fs::write(&zeta, "z").unwrap();
        std::os::unix::fs::symlink(dir.path().join("missing"), dir.path().join("broken-link"))
            .unwrap();

        let all = list_directory(dir.path(), "", SortOrder::Relevance).unwrap();
        assert_eq!(all.len(), 4);
        assert_eq!(all[0].title, "beta-dir");
        assert!(all[0].subtitle.starts_with("Folder · "));
        assert!(all.iter().any(|e| e.title == "broken-link" && e.subtitle.starts_with("Symlink · ")));

        let by_name = list_directory(dir.path(), "", SortOrder::Name).unwrap();
        let titles: Vec<_> = by_name.iter().map(|e| e.title.as_str()).collect();
        assert_eq!(titles, ["alpha.txt", "beta-dir", "broken-link", "Zeta.md"]);

        let filtered = list_directory(dir.path(), "zeta", SortOrder::Name).unwrap();
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].title, "Zeta.md");
    }
}
