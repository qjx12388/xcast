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
    launcher: HotKey,
    commands: std::collections::HashMap<String, HotKey>,
}

impl Registry {
    pub fn from_registered(manager: global_hotkey::GlobalHotKeyManager, launcher: HotKey) -> Self {
        Self { manager, launcher, commands: Default::default() }
    }

    pub fn is_launcher(&self, id: u32) -> bool { self.launcher.id() == id }
    pub fn command(&self, id: u32) -> Option<String> {
        self.commands.iter().find(|(_, key)| key.id() == id).map(|(id, _)| id.clone())
    }

    pub fn set_launcher(&mut self, value: &str) -> Result<()> {
        let new = parse(value)?;
        if self.commands.values().any(|key| *key == new) { bail!("Shortcut is assigned to a command"); }
        if new != self.launcher {
            self.manager.register(new).context("Shortcut is already in use; choose another combination")?;
        }
        if new != self.launcher {
            if let Err(error) = self.manager.unregister(self.launcher) {
                let _ = self.manager.unregister(new);
                return Err(error).context("Could not release previous shortcut");
            }
        }
        if let Err(error) = save_hotkey(value) {
            if new != self.launcher {
                let _ = self.manager.unregister(new);
                self.manager.register(self.launcher).context(format!("{error}; could not restore previous shortcut"))?;
            }
            return Err(error);
        }
        if new != self.launcher {
            self.launcher = new;
        }
        Ok(())
    }

    pub fn set_command(&mut self, store: &xcast_core::Store, id: &str, preference: &xcast_core::LauncherPreference) -> Result<()> {
        let new = if preference.hotkey.trim().is_empty() { None } else { Some(parse(&preference.hotkey)?) };
        if let Some(key) = new {
            if key == self.launcher || self.commands.iter().any(|(other, assigned)| other != id && *assigned == key) {
                bail!("Shortcut is already assigned in XCast");
            }
        }
        let old = self.commands.get(id).copied();
        if new != old {
            if let Some(key) = new { self.manager.register(key).context("Shortcut is already in use; choose another combination")?; }
        }
        if new != old {
            if let Some(key) = old {
                if let Err(error) = self.manager.unregister(key) {
                    if let Some(key) = new { let _ = self.manager.unregister(key); }
                    return Err(error).context("Could not release previous command shortcut");
                }
            }
        }
        if let Err(error) = store.set_launcher_preference(id, preference) {
            if new != old {
                if let Some(key) = new { let _ = self.manager.unregister(key); }
                if let Some(key) = old { self.manager.register(key).context(format!("{error}; could not restore previous shortcut"))?; }
            }
            return Err(error);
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
                if preference.hotkey.is_empty() { continue; }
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
