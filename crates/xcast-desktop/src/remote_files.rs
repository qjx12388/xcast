use anyhow::{bail, Context, Result};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    fs::{File, OpenOptions},
    os::unix::{
        ffi::OsStrExt,
        fs::{FileExt, MetadataExt, OpenOptionsExt},
    },
    path::PathBuf,
};

const MAX_FILES: usize = 64;
const MAX_READ: usize = 512 * 1024;

/// Scoped to one remote extension session. Only native picker controls may grant paths.
pub(crate) struct SessionFiles {
    allowed: bool,
    files: HashMap<PathBuf, File>,
}

impl SessionFiles {
    pub(crate) fn new(permissions: &[String]) -> Self {
        Self {
            allowed: permissions.iter().any(|p| p == "files.read"),
            files: HashMap::new(),
        }
    }

    /// Pass only the trusted native file-picker field value, never a remote message.
    pub(crate) fn grant_picker_paths(&mut self, value: &Value) -> Result<()> {
        self.check_permission()?;
        let paths = value.as_array().context("file picker paths required")?;
        if paths.len() > MAX_FILES {
            bail!("too many selected file paths");
        }
        let mut added = HashMap::new();
        for value in paths {
            let path = absolute_path(value)?;
            let canonical = path.canonicalize().context("selected file path")?;
            if canonical.as_os_str().as_bytes().len() > 4096 {
                bail!("path too long");
            }
            let before = std::fs::metadata(&canonical).context("selected file metadata")?;
            let file = OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
                .open(&canonical)
                .context("open selected file")?;
            let opened = file.metadata()?;
            let after = std::fs::metadata(&canonical).context("selected file metadata")?;
            if !opened.is_file() {
                bail!("selected path is not a regular file");
            }
            if (before.dev(), before.ino()) != (opened.dev(), opened.ino())
                || (after.dev(), after.ino()) != (opened.dev(), opened.ino())
            {
                bail!("selected file changed during authorization");
            }
            added.insert(path, file);
        }
        let new_count = added
            .keys()
            .filter(|path| !self.files.contains_key(*path))
            .count();
        if self.files.len() + new_count > MAX_FILES {
            bail!("too many selected file paths");
        }
        self.files.extend(added);
        Ok(())
    }

    /// The opened file remains the grant even if its path is replaced. In-place edits are visible.
    pub(crate) fn read(&self, payload: &Value) -> Result<Value> {
        let path = self.selected_path(payload)?;
        let file = &self.files[&path];
        let mut bytes = vec![0; MAX_READ + 1];
        let mut offset = 0;
        while offset < bytes.len() {
            let count = file.read_at(&mut bytes[offset..], offset as u64)?;
            if count == 0 {
                break;
            }
            offset += count;
        }
        if offset > MAX_READ {
            bail!("selected file exceeds 512 KiB read limit");
        }
        bytes.truncate(offset);
        Ok(json!({"data": STANDARD.encode(bytes)}))
    }

    pub(crate) fn selected_path(&self, payload: &Value) -> Result<PathBuf> {
        self.check_permission()?;
        let path = absolute_path(&payload["path"])?;
        if !self.files.contains_key(&path) {
            bail!("file path was not selected in FilePicker");
        }
        Ok(path)
    }

    fn check_permission(&self) -> Result<()> {
        if !self.allowed {
            bail!("extension does not declare files.read permission");
        }
        Ok(())
    }
}

fn absolute_path(value: &Value) -> Result<PathBuf> {
    let path = crate::extension::decode_path(value)?;
    if !path.is_absolute() {
        bail!("path must be absolute");
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        os::unix::{ffi::OsStringExt, fs::symlink},
    };

    fn permitted() -> SessionFiles {
        SessionFiles::new(&["files.read".into()])
    }
    fn value(path: &std::path::Path) -> Value {
        crate::extension::encode_path(path)
    }
    fn grant(session: &mut SessionFiles, path: &std::path::Path) -> Result<()> {
        session.grant_picker_paths(&json!([value(path)]))
    }
    fn read(session: &SessionFiles, path: &std::path::Path) -> Result<Vec<u8>> {
        let result = session.read(&json!({"path": value(path)}))?;
        Ok(STANDARD.decode(result["data"].as_str().unwrap())?)
    }

    #[test]
    fn selected_file_is_session_scoped_and_uses_existing_wire_format() -> Result<()> {
        let root = tempfile::tempdir()?;
        let non_utf8 = root
            .path()
            .join(std::ffi::OsString::from_vec(b"non-utf8-\xff".to_vec()));
        assert_eq!(absolute_path(&value(&non_utf8))?, non_utf8);
        let path = match fs::write(&non_utf8, [0, 128, 255]) {
            Ok(()) => non_utf8,
            Err(error) if error.raw_os_error() == Some(libc::EILSEQ) => root.path().join("file"),
            Err(error) => return Err(error.into()),
        };
        let other = root.path().join("other");
        fs::write(&path, [0, 128, 255])?;
        fs::write(&other, b"secret")?;
        let mut session = permitted();
        assert!(read(&session, &path).is_err());
        grant(&mut session, &path)?;
        assert_eq!(read(&session, &path)?, [0, 128, 255]);
        assert!(read(&session, &other).is_err());
        assert!(read(&permitted(), &path).is_err());
        assert!(session.read(&json!({"path": {"base64":"AA=="}})).is_err());
        Ok(())
    }

    #[test]
    fn replaced_path_cannot_expand_grant() -> Result<()> {
        let root = tempfile::tempdir()?;
        let selected = root.path().join("selected");
        let secret = root.path().join("secret");
        fs::write(&selected, b"selected")?;
        fs::write(&secret, b"secret")?;
        let mut session = permitted();
        grant(&mut session, &selected)?;
        fs::remove_file(&selected)?;
        symlink(&secret, &selected)?;
        assert_eq!(read(&session, &selected)?, b"selected");
        assert!(read(&session, &secret).is_err());
        Ok(())
    }

    #[test]
    fn permission_directories_size_and_total_grants_are_enforced() -> Result<()> {
        let root = tempfile::tempdir()?;
        let path = root.path().join("file");
        fs::write(&path, vec![1; MAX_READ + 1])?;
        let mut denied = SessionFiles::new(&[]);
        assert!(grant(&mut denied, &path).is_err());
        assert!(read(&denied, &path).is_err());
        let mut session = permitted();
        assert!(grant(&mut session, root.path()).is_err());
        grant(&mut session, &path)?;
        assert!(read(&session, &path).is_err());
        fs::write(&path, vec![2; MAX_READ])?;
        assert_eq!(read(&session, &path)?.len(), MAX_READ);
        let mut paths = Vec::new();
        for i in 0..64 {
            let p = root.path().join(format!("f{i}"));
            fs::write(&p, b"x")?;
            paths.push(value(&p));
        }
        assert!(session.grant_picker_paths(&json!(paths)).is_err());
        assert_eq!(session.files.len(), 1);
        Ok(())
    }
}
