use anyhow::{bail, Context, Result};
use global_hotkey::{hotkey::HotKey, GlobalHotKeyManager};
use std::collections::HashMap;
use xcast_core::Store;

pub(crate) trait Backend {
    fn register(&self, key: HotKey) -> Result<()>;
    fn unregister(&self, key: HotKey) -> Result<()>;
}
impl Backend for GlobalHotKeyManager {
    fn register(&self, key: HotKey) -> Result<()> {
        self.register(key)?;
        Ok(())
    }
    fn unregister(&self, key: HotKey) -> Result<()> {
        self.unregister(key)?;
        Ok(())
    }
}

fn parse(value: &str) -> Result<HotKey> {
    if value.len() > 128 {
        bail!("Shortcut is too long");
    }
    let key: HotKey = value.parse().context("Invalid shortcut")?;
    if key.mods.is_empty() {
        bail!("Shortcut requires a modifier");
    }
    Ok(key)
}

pub struct Registry<B = GlobalHotKeyManager> {
    backend: B,
    launcher: HotKey,
    commands: HashMap<String, HotKey>,
    orphaned: Vec<HotKey>,
}
impl Registry {
    pub fn new(manager: GlobalHotKeyManager, launcher: HotKey) -> Self {
        Self {
            backend: manager,
            launcher,
            commands: HashMap::new(),
            orphaned: Vec::new(),
        }
    }
}
impl<B: Backend> Registry<B> {
    pub fn command(&self, event: u32) -> Option<String> {
        self.commands
            .iter()
            .find(|(_, key)| key.id() == event)
            .map(|(id, _)| id.clone())
    }
    pub fn is_launcher(&self, event: u32) -> bool {
        self.launcher.id() == event
    }
    pub fn set(&mut self, store: &Store, id: &str, value: &str) -> Result<()> {
        let mut pref = store.launcher_preferences()?.remove(id).unwrap_or_default();
        pref.hotkey = value.trim().into();
        let active_value = if pref.disabled { "" } else { value };
        self.change(id, active_value, || store.set_launcher_preference(id, &pref))
    }
    pub fn delete(&mut self, store: &Store, id: &str) -> Result<()> {
        self.change(id, "", || store.delete(id))
    }
    fn change(
        &mut self,
        id: &str,
        value: &str,
        persist: impl FnOnce() -> Result<()>,
    ) -> Result<()> {
        let new = if value.trim().is_empty() {
            None
        } else {
            Some(parse(value.trim())?)
        };
        if let Some(key) = new {
            if key == self.launcher
                || self.orphaned.contains(&key)
                || self
                    .commands
                    .iter()
                    .any(|(other, assigned)| other != id && *assigned == key)
            {
                bail!("Shortcut is already assigned in XCast");
            }
        }
        let old = self.commands.get(id).copied();
        if new != old {
            if let Some(key) = new {
                self.backend
                    .register(key)
                    .context("Shortcut is already in use")?;
            }
            if let Some(key) = old {
                if let Err(error) = self.backend.unregister(key) {
                    if let Some(key) = new {
                        if let Err(cleanup) = self.backend.unregister(key) {
                            self.orphaned.push(key);
                            bail!("Could not release previous shortcut: {error}; could not release new shortcut: {cleanup}. Restart XCast to recover");
                        }
                    }
                    return Err(error).context("Could not release previous shortcut");
                }
            }
        }
        let result = persist();
        if let Err(error) = result {
            if new != old {
                let mut failures = Vec::new();
                if let Some(key) = new {
                    if let Err(cleanup) = self.backend.unregister(key) {
                        self.orphaned.push(key);
                        failures.push(format!("could not release new shortcut: {cleanup}"));
                    }
                }
                if let Some(key) = old {
                    if let Err(restore) = self.backend.register(key) {
                        self.commands.remove(id);
                        failures.push(format!("could not restore previous shortcut: {restore}"));
                    }
                }
                if !failures.is_empty() {
                    bail!("{error}; {}. Restart XCast to recover", failures.join("; "));
                }
            }
            return Err(error);
        }
        if new != old {
            self.commands.remove(id);
            if let Some(key) = new {
                self.commands.insert(id.into(), key);
            }
        }
        Ok(())
    }
    pub fn restore(&mut self, store: &Store) -> Vec<String> {
        let mut errors = Vec::new();
        match store.launcher_preferences() {
            Ok(preferences) => {
                let mut entries: Vec<_> = preferences.into_iter().collect();
                entries.sort_by(|a, b| a.0.cmp(&b.0));
                for (id, preference) in entries {
                    if !preference.disabled && !preference.hotkey.is_empty() {
                        if let Err(error) = self.change(&id, &preference.hotkey, || Ok(())) {
                            errors.push(format!("{id}: {error}"));
                        }
                    }
                }
            }
            Err(error) => errors.push(error.to_string()),
        }
        errors
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    #[derive(Default)]
    struct Fake {
        keys: RefCell<Vec<HotKey>>,
        fail_register: RefCell<Option<HotKey>>,
        fail_unregister: RefCell<Option<HotKey>>,
    }
    impl Backend for Fake {
        fn register(&self, key: HotKey) -> Result<()> {
            if *self.fail_register.borrow() == Some(key) {
                bail!("register failure");
            }
            if self.keys.borrow().contains(&key) {
                bail!("in use");
            }
            self.keys.borrow_mut().push(key);
            Ok(())
        }
        fn unregister(&self, key: HotKey) -> Result<()> {
            if *self.fail_unregister.borrow() == Some(key) {
                bail!("unregister failure");
            }
            self.keys.borrow_mut().retain(|item| *item != key);
            Ok(())
        }
    }
    #[test]
    fn deletion_rolls_back_registration_on_storage_failure() {
        let mut registry = Registry {
            backend: Fake::default(),
            launcher: parse("Ctrl+Alt+F12").unwrap(),
            commands: HashMap::new(),
            orphaned: Vec::new(),
        };
        let key = parse("Ctrl+Alt+K").unwrap();
        registry.change("one", "Ctrl+Alt+K", || Ok(())).unwrap();
        assert!(registry
            .change("one", "", || bail!("storage failure"))
            .is_err());
        assert_eq!(registry.command(key.id()).as_deref(), Some("one"));
        assert!(registry.backend.keys.borrow().contains(&key));
        registry.change("one", "", || Ok(())).unwrap();
        assert!(registry.command(key.id()).is_none());
        registry.change("two", "Ctrl+Alt+K", || Ok(())).unwrap();
        assert_eq!(registry.command(key.id()).as_deref(), Some("two"));
    }

    #[test]
    fn failed_rollback_tracks_actual_registrations() {
        let old = parse("Ctrl+Alt+F9").unwrap();
        let new = parse("Ctrl+Alt+F8").unwrap();
        let mut registry = Registry {
            backend: Fake::default(),
            launcher: parse("Ctrl+Alt+F12").unwrap(),
            commands: HashMap::new(),
            orphaned: Vec::new(),
        };
        registry.change("one", "Ctrl+Alt+F9", || Ok(())).unwrap();
        *registry.backend.fail_unregister.borrow_mut() = Some(old);
        assert!(registry.change("one", "Ctrl+Alt+F8", || Ok(())).is_err());
        assert_eq!(registry.command(old.id()).as_deref(), Some("one"));
        assert!(!registry.backend.keys.borrow().contains(&new));
        *registry.backend.fail_unregister.borrow_mut() = Some(new);
        *registry.backend.fail_register.borrow_mut() = Some(old);
        let error = registry
            .change("one", "Ctrl+Alt+F8", || bail!("storage failure"))
            .unwrap_err()
            .to_string();
        assert!(error.contains("Restart XCast"));
        assert!(registry.command(old.id()).is_none());
        assert!(registry.orphaned.contains(&new));
        assert!(registry.change("two", "Ctrl+Alt+F8", || Ok(())).is_err());
    }

    #[test]
    fn conflicts_and_storage_failure_keep_old_registration_and_alias() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("store.sqlite");
        let store = Store::open(&path).unwrap();
        store
            .set_launcher_preference(
                "one",
                &xcast_core::LauncherPreference {
                    alias: "find".into(),
                    hotkey: String::new(),
                    ..Default::default()
                },
            )
            .unwrap();
        let launcher = parse("Ctrl+Alt+F12").unwrap();
        let mut registry = Registry {
            backend: Fake::default(),
            launcher,
            commands: HashMap::new(),
            orphaned: Vec::new(),
        };
        registry.set(&store, "one", "Ctrl+Alt+F9").unwrap();
        assert!(registry.set(&store, "two", "Ctrl+Alt+F9").is_err());
        assert!(registry.set(&store, "two", "Ctrl+Alt+F12").is_err());
        assert!(registry.set(&store, "one", "F8").is_err());
        assert!(registry
            .change("one", "Ctrl+Alt+F8", || bail!("blocked"))
            .is_err());
        assert_eq!(
            registry
                .command(parse("Ctrl+Alt+F9").unwrap().id())
                .as_deref(),
            Some("one")
        );
        assert!(registry
            .backend
            .keys
            .borrow()
            .contains(&parse("Ctrl+Alt+F9").unwrap()));
        assert!(!registry
            .backend
            .keys
            .borrow()
            .contains(&parse("Ctrl+Alt+F8").unwrap()));
        let pref = &store.launcher_preferences().unwrap()["one"];
        assert_eq!(pref.alias, "find");
        assert_eq!(pref.hotkey, "Ctrl+Alt+F9");
    }
}
