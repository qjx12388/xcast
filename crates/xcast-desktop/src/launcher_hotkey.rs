use anyhow::{bail, Context, Result};
use global_hotkey::hotkey::{Code, HotKey};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, OpenOptions},
    io::{Read, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
};

const DEFAULT: &str = "alt+Space";

#[derive(Serialize, Deserialize)]
struct Settings {
    hotkey: String,
}

fn path() -> PathBuf {
    xcast_core::default_db_path().with_file_name("launcher-settings.json")
}

pub fn parse(value: &str) -> Result<HotKey> {
    if value.len() > 128 {
        bail!("Shortcut is too long");
    }
    let key: HotKey = value.parse().context("Invalid shortcut")?;
    if key.mods.is_empty() {
        bail!("Shortcut needs at least one modifier, such as Alt or Command");
    }
    let name = key.key.to_string();
    let ordinary = name
        .strip_prefix("Key")
        .is_some_and(|v| v.len() == 1 && v.as_bytes()[0].is_ascii_uppercase())
        || name
            .strip_prefix("Digit")
            .is_some_and(|v| v.len() == 1 && v.as_bytes()[0].is_ascii_digit())
        || name
            .strip_prefix('F')
            .and_then(|v| v.parse::<u8>().ok())
            .is_some_and(|v| (1..=20).contains(&v));
    if !ordinary
        && !matches!(
            key.key,
            Code::Space
                | Code::Enter
                | Code::Tab
                | Code::Escape
                | Code::Backspace
                | Code::Delete
                | Code::ArrowUp
                | Code::ArrowDown
                | Code::ArrowLeft
                | Code::ArrowRight
                | Code::Home
                | Code::End
                | Code::PageUp
                | Code::PageDown
                | Code::Backquote
                | Code::Backslash
                | Code::BracketLeft
                | Code::BracketRight
                | Code::Comma
                | Code::Equal
                | Code::Minus
                | Code::Period
                | Code::Quote
                | Code::Semicolon
                | Code::Slash
        )
    {
        bail!("Unsupported shortcut key on macOS");
    }
    Ok(key)
}

fn load_from(path: &Path) -> Result<HotKey> {
    let file = match fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return parse(DEFAULT),
        Err(error) => return Err(error).context("Read launcher settings"),
    };
    let mut bytes = Vec::new();
    file.take(4097).read_to_end(&mut bytes)?;
    if bytes.len() > 4096 {
        bail!("Launcher settings exceed 4 KiB");
    }
    let settings: Settings = serde_json::from_slice(&bytes).context("Invalid launcher settings")?;
    parse(&settings.hotkey)
}

pub fn load_hotkey() -> Result<HotKey> {
    load_from(&path())
}

pub fn settings_text() -> Result<String> {
    Ok(load_hotkey()?.to_string())
}

fn save_to(path: &Path, value: &str) -> Result<()> {
    let key = parse(value)?;
    let directory = path.parent().context("Launcher settings directory")?;
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(directory)?;
    let temporary = directory.join(format!(".launcher-settings-{}", uuid::Uuid::new_v4()));
    let result = (|| -> Result<()> {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temporary)?;
        serde_json::to_writer(
            &mut file,
            &Settings {
                hotkey: key.to_string(),
            },
        )?;
        file.write_all(b"\n")?;
        file.sync_all()?;
        fs::rename(&temporary, path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(temporary);
    }
    result.context("Save launcher settings")
}

pub fn save_hotkey(value: &str) -> Result<()> {
    save_to(&path(), value)
}

pub struct Registry {
    manager: global_hotkey::GlobalHotKeyManager,
    launcher: Option<HotKey>,
    commands: std::collections::HashMap<String, HotKey>,
    orphaned: Vec<HotKey>,
}

struct ChangeFailure { error: anyhow::Error, lost_old: bool, orphaned: Option<HotKey> }

fn change_registered(
    old: Option<HotKey>, new: Option<HotKey>,
    mut register: impl FnMut(HotKey) -> Result<()>,
    mut unregister: impl FnMut(HotKey) -> Result<()>,
    persist: impl FnOnce() -> Result<()>,
) -> std::result::Result<(), ChangeFailure> {
    let failure = |error| ChangeFailure { error, lost_old: false, orphaned: None };
    if old != new {
        if let Some(key) = new { register(key).context("Shortcut is already in use; choose another combination").map_err(failure)?; }
        if let Some(key) = old {
            if let Err(error) = unregister(key) {
                if let Some(new) = new {
                    if let Err(cleanup) = unregister(new) {
                        return Err(ChangeFailure { error: anyhow::anyhow!("Could not release previous shortcut: {error}; could not release new shortcut: {cleanup}. Restart XCast to recover"), lost_old: false, orphaned: Some(new) });
                    }
                }
                return Err(failure(error.context("Could not release previous shortcut")));
            }
        }
    }
    if let Err(error) = persist() {
        let mut failures = Vec::new();
        let mut orphaned = None;
        let mut lost_old = false;
        if old != new {
            if let Some(key) = new {
                if let Err(cleanup) = unregister(key) { orphaned = Some(key); failures.push(format!("could not release new shortcut: {cleanup}")); }
            }
            if let Some(key) = old {
                if let Err(restore) = register(key) { lost_old = true; failures.push(format!("could not restore previous shortcut: {restore}")); }
            }
        }
        return Err(ChangeFailure { error: if failures.is_empty() { error } else { anyhow::anyhow!("{error}; {}. Restart XCast to recover", failures.join("; ")) }, lost_old, orphaned });
    }
    Ok(())
}

fn delete_registered(
    commands: &mut std::collections::HashMap<String, HotKey>,
    id: &str,
    mut unregister: impl FnMut(HotKey) -> Result<()>,
    mut register: impl FnMut(HotKey) -> Result<()>,
    delete: impl FnOnce() -> Result<()>,
) -> Result<()> {
    let old = commands.get(id).copied();
    if let Some(key) = old {
        unregister(key).context("Could not release command shortcut")?;
    }
    if let Err(error) = delete() {
        if let Some(key) = old {
            if let Err(restore_error) = register(key) {
                commands.remove(id);
                return Err(error).context(format!("Could not restore command shortcut: {restore_error}"));
            }
        }
        return Err(error);
    }
    commands.remove(id);
    Ok(())
}

impl Registry {
    pub fn from_registered(manager: global_hotkey::GlobalHotKeyManager, launcher: HotKey) -> Self {
        Self { manager, launcher: Some(launcher), commands: Default::default(), orphaned: Vec::new() }
    }

    pub fn is_launcher(&self, id: u32) -> bool { self.launcher.is_some_and(|key| key.id() == id) }
    pub fn command(&self, id: u32) -> Option<String> {
        self.commands.iter().find(|(_, key)| key.id() == id).map(|(id, _)| id.clone())
    }

    pub fn delete_command(&mut self, store: &xcast_core::Store, id: &str) -> Result<()> {
        delete_registered(
            &mut self.commands,
            id,
            |key| self.manager.unregister(key).map_err(Into::into),
            |key| self.manager.register(key).map_err(Into::into),
            || store.delete(id),
        )
    }

    pub fn reconcile_cleared_commands(&mut self, store: &xcast_core::Store) -> Result<Vec<String>> {
        let preferences = store.launcher_preferences()?;
        let cleared = self.commands.iter().filter_map(|(id, key)| {
            if preferences.get(id).is_none_or(|preference| preference.disabled || preference.hotkey.trim().is_empty()) {
                Some((id.clone(), *key))
            } else {
                None
            }
        }).collect::<Vec<_>>();
        let mut errors = Vec::new();
        for (id, key) in cleared {
            match self.manager.unregister(key) {
                Ok(()) => { self.commands.remove(&id); }
                Err(error) => errors.push(format!("{id}: {error}")),
            }
        }
        Ok(errors)
    }

    pub fn set_launcher(&mut self, value: &str) -> Result<()> {
        let new = parse(value)?;
        if self.commands.values().any(|key| *key == new) || self.orphaned.contains(&new) { bail!("Shortcut is assigned in XCast"); }
        if let Err(failure) = change_registered(self.launcher, Some(new), |key| self.manager.register(key).map_err(Into::into), |key| self.manager.unregister(key).map_err(Into::into), || save_hotkey(value)) {
            if failure.lost_old { self.launcher = None; }
            if let Some(key) = failure.orphaned { self.orphaned.push(key); }
            return Err(failure.error);
        }
        self.launcher = Some(new);
        Ok(())
    }

    pub fn set_command(&mut self, store: &xcast_core::Store, id: &str, preference: &xcast_core::LauncherPreference) -> Result<()> {
        let new = if preference.disabled || preference.hotkey.trim().is_empty() { None } else { Some(parse(&preference.hotkey)?) };
        if let Some(key) = new {
            if Some(key) == self.launcher || self.orphaned.contains(&key) || self.commands.iter().any(|(other, assigned)| other != id && *assigned == key) {
                bail!("Shortcut is already assigned in XCast");
            }
        }
        let old = self.commands.get(id).copied();
        if let Err(failure) = change_registered(old, new, |key| self.manager.register(key).map_err(Into::into), |key| self.manager.unregister(key).map_err(Into::into), || store.set_launcher_preference(id, preference)) {
            if failure.lost_old { self.commands.remove(id); }
            if let Some(key) = failure.orphaned { self.orphaned.push(key); }
            return Err(failure.error);
        }
        if new != old {
            self.commands.remove(id);
            if let Some(key) = new { self.commands.insert(id.to_owned(), key); }
        }
        Ok(())
    }

    pub fn restore_commands(&mut self, store: &xcast_core::Store) -> Vec<String> {
        let mut errors = Vec::new();
        if let Ok(preferences) = store.launcher_preferences() {
            let mut preferences = preferences.into_iter().collect::<Vec<_>>();
            preferences.sort_by(|a, b| a.0.cmp(&b.0));
            for (id, preference) in preferences {
                if preference.disabled || preference.hotkey.is_empty() { continue; }
                if let Err(error) = self.set_command(store, &id, &preference) { errors.push(format!("{id}: {error}")); }
            }
        }
        errors
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn shortcut_change_reports_failed_cleanup_and_restore() {
        use std::cell::RefCell;
        let old = parse("Alt+K").unwrap();
        let new = parse("Alt+J").unwrap();
        let registered = RefCell::new(vec![old]);
        let failure = change_registered(Some(old), Some(new),
            |key| { if key == old { bail!("restore failed") } registered.borrow_mut().push(key); Ok(()) },
            |key| { if key == new { bail!("cleanup failed") } registered.borrow_mut().retain(|item| *item != key); Ok(()) },
            || bail!("storage failed"),
        ).err().unwrap();
        assert!(failure.lost_old);
        assert_eq!(failure.orphaned, Some(new));
        assert!(failure.error.to_string().contains("Restart XCast"));
        assert_eq!(*registered.borrow(), vec![new]);

        let failure = change_registered(Some(old), Some(new), |_| Ok(()),
            |_| bail!("unregister failed"), || panic!("must not persist"),
        ).err().unwrap();
        assert!(!failure.lost_old);
        assert_eq!(failure.orphaned, Some(new));
        assert!(failure.error.to_string().contains("Restart XCast"));
    }

    #[test]
    fn deleting_a_command_rolls_back_its_shortcut_when_persistence_fails() {
        use std::cell::RefCell;
        let key = parse("Alt+K").unwrap();
        let mut commands = std::collections::HashMap::from([("item".into(), key)]);
        let events = RefCell::new(Vec::new());
        let result = delete_registered(
            &mut commands, "item",
            |_| { events.borrow_mut().push("unregister"); Ok(()) },
            |_| { events.borrow_mut().push("register"); Ok(()) },
            || { events.borrow_mut().push("delete"); bail!("delete failed") },
        );
        assert!(result.is_err());
        assert_eq!(*events.borrow(), ["unregister", "delete", "register"]);
        assert_eq!(commands.get("item"), Some(&key));

        let result = delete_registered(
            &mut commands, "item", |_| bail!("unregister failed"), |_| Ok(()),
            || panic!("must not delete after unregister failure"),
        );
        assert!(result.is_err());
        assert_eq!(commands.get("item"), Some(&key));

        let result = delete_registered(
            &mut commands, "item", |_| Ok(()), |_| bail!("restore failed"),
            || bail!("delete failed"),
        );
        assert!(format!("{:#}", result.unwrap_err()).contains("restore failed"));
        assert!(!commands.contains_key("item"));
    }

    #[test]
    fn validates_shortcuts_and_normalizes_aliases() {
        assert_eq!(parse("Option + Space").unwrap(), parse(DEFAULT).unwrap());
        assert_eq!(
            parse("Command+Shift+K").unwrap().to_string(),
            "shift+meta+KeyK"
        );
        for value in [
            "Space",
            "Alt",
            "Alt+Shift",
            "Alt+Space+K",
            "Alt+Fn",
            "Alt+Unidentified",
            "Alt++K",
        ] {
            assert!(parse(value).is_err(), "{value}");
        }
    }

    #[test]
    fn persists_privately_and_rejects_corrupt_or_invalid_settings() {
        let dir = std::env::temp_dir().join(format!("xcast-hotkey-{}", uuid::Uuid::new_v4()));
        let path = dir.join("launcher-settings.json");
        assert_eq!(load_from(&path).unwrap(), parse(DEFAULT).unwrap());
        save_to(&path, "Ctrl+Shift+K").unwrap();
        let expected = load_from(&path).unwrap();
        assert_eq!(expected, parse("Ctrl+Shift+K").unwrap());
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert!(save_to(&path, "K").is_err());
        assert_eq!(load_from(&path).unwrap(), expected);
        fs::write(&path, b"not json").unwrap();
        assert!(load_from(&path).is_err());
        fs::remove_dir_all(dir).unwrap();
    }
}
