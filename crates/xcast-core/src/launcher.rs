use crate::Store;
use anyhow::Result;
use rusqlite::{params, Transaction, TransactionBehavior};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LauncherUsage {
    pub favorite: bool,
    pub launches: i64,
    pub last_used: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LauncherPreference {
    pub alias: String,
    pub hotkey: String,
    pub disabled: bool,
}

impl Store {
    pub fn launcher_preferences(&self) -> Result<HashMap<String, LauncherPreference>> {
        let mut statement = self.db.prepare_cached("SELECT id, alias, hotkey, disabled FROM launcher_preferences")?;
        let rows = statement.query_map([], |row| Ok((row.get(0)?, LauncherPreference {
            alias: row.get(1)?, hotkey: row.get(2)?, disabled: row.get(3)?,
        })))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn set_launcher_preference(&self, id: &str, preference: &LauncherPreference) -> Result<()> {
        let tx = Transaction::new_unchecked(&self.db, TransactionBehavior::Immediate)?;
        let alias = preference.alias.trim();
        anyhow::ensure!(alias.chars().count() <= 64 && !alias.chars().any(char::is_control), "Alias must be at most 64 characters without control characters");
        anyhow::ensure!(preference.hotkey.len() <= 128, "Shortcut is too long");
        if !alias.is_empty() {
            let conflict = self.launcher_preferences()?.iter().any(|(other, pref)| other != id && pref.alias.to_lowercase() == alias.to_lowercase());
            anyhow::ensure!(!conflict, "Alias is already assigned to another command");
        }
        let changed = self.launcher_preferences()?.get(id).map_or("", |previous|previous.alias.as_str()) != alias;
        tx.execute("INSERT INTO launcher_preferences(id, alias, hotkey, disabled) VALUES (?1, ?2, ?3, ?4)
            ON CONFLICT(id) DO UPDATE SET alias=excluded.alias, hotkey=excluded.hotkey, disabled=excluded.disabled",
            params![id, alias, preference.hotkey, preference.disabled])?;
        if changed {
            tx.execute("INSERT INTO launcher_sync(id,dirty_alias) VALUES(?1,1)
                ON CONFLICT(id) DO UPDATE SET dirty_alias=1,local_version=local_version+1",[id])?;
        }
        tx.commit()?; Ok(())
    }

    pub fn launcher_usage(&self) -> Result<HashMap<String, LauncherUsage>> {
        let mut statement = self
            .db
            .prepare_cached("SELECT id, favorite, launches, last_used FROM launcher_usage")?;
        let rows = statement.query_map([], |row| {
            Ok((
                row.get(0)?,
                LauncherUsage {
                    favorite: row.get(1)?,
                    launches: row.get(2)?,
                    last_used: row.get(3)?,
                },
            ))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn set_launcher_favorite(&self, id: &str, favorite: bool) -> Result<()> {
        let tx = Transaction::new_unchecked(&self.db, TransactionBehavior::Immediate)?;
        let previous = self.launcher_usage()?.get(id).copied().unwrap_or_default().favorite;
        tx.execute(
            "INSERT INTO launcher_usage (id, favorite) VALUES (?1, ?2)
             ON CONFLICT(id) DO UPDATE SET favorite=excluded.favorite",
            params![id, favorite],
        )?;
        if previous != favorite {
            tx.execute("INSERT INTO launcher_sync(id,dirty_favorite) VALUES(?1,1)
                ON CONFLICT(id) DO UPDATE SET dirty_favorite=1,local_version=local_version+1",[id])?;
        }
        tx.commit()?; Ok(())
    }

    pub fn record_launcher_use(&self, id: &str) -> Result<()> {
        self.db.execute(
            "INSERT INTO launcher_usage (id, launches, last_used) VALUES (?1, 1, unixepoch())
             ON CONFLICT(id) DO UPDATE SET launches=launches+1, last_used=unixepoch()",
            [id],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aliases_are_local_persisted_and_unique_with_safe_updates() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("store.sqlite");
        let pref = LauncherPreference { alias: "chat".into(), hotkey: "alt+KeyC".into(), disabled: false };
        let store = Store::open(&path).unwrap();
        store.set_launcher_preference("one", &pref).unwrap();
        assert!(store.set_launcher_preference("two", &LauncherPreference { alias: "CHAT".into(), ..Default::default() }).is_err());
        assert!(store.set_launcher_preference("one", &LauncherPreference { alias: "bad\nalias".into(), ..Default::default() }).is_err());
        store.set_launcher_preference("unicode", &LauncherPreference { alias:"ÉDIT".into(), ..Default::default() }).unwrap();
        assert!(store.set_launcher_preference("other", &LauncherPreference { alias:"édit".into(), ..Default::default() }).is_err());
        drop(store);
        let store = Store::open(&path).unwrap();
        assert_eq!(store.launcher_preferences().unwrap()["one"], pref);
        assert!(store.list().unwrap().is_empty());
        store.set_launcher_preference("one", &LauncherPreference::default()).unwrap();
        store.set_launcher_preference("two", &pref).unwrap();
    }

    #[test]
    fn favorites_and_usage_survive_reopening_without_becoming_sync_items() {
        let path =
            std::env::temp_dir().join(format!("xcast-usage-{}.sqlite", uuid::Uuid::new_v4()));
        {
            let store = Store::open(&path).unwrap();
            store
                .set_launcher_favorite("xcast:search-files", true)
                .unwrap();
            store.record_launcher_use("xcast:search-files").unwrap();
            store.record_launcher_use("xcast:search-files").unwrap();
            store
                .set_launcher_favorite("xcast:search-files", false)
                .unwrap();
        }
        let store = Store::open(&path).unwrap();
        let usage = store.launcher_usage().unwrap()["xcast:search-files"];
        assert!(!usage.favorite);
        assert_eq!(usage.launches, 2);
        assert!(usage.last_used > 0);
        assert!(store
            .db
            .query_row("SELECT count(*) FROM sync_items", [], |row| row
                .get::<_, i64>(0))
            .unwrap() == 0);
        drop(store);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn disabled_preference_persists_with_alias_and_hotkey_and_migrates_legacy_table() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("legacy.sqlite");
        {
            let db = rusqlite::Connection::open(&path).unwrap();
            db.execute_batch(
                "CREATE TABLE entries (id TEXT PRIMARY KEY, kind TEXT NOT NULL, title TEXT NOT NULL, subtitle TEXT NOT NULL DEFAULT '', target TEXT NOT NULL, updated_at INTEGER NOT NULL DEFAULT (unixepoch()));
                 CREATE TABLE launcher_preferences (id TEXT PRIMARY KEY, alias TEXT NOT NULL DEFAULT '', hotkey TEXT NOT NULL DEFAULT '');
                 INSERT INTO launcher_preferences(id, alias, hotkey) VALUES ('cmd:legacy', 'leg', 'Alt+L');",
            )
            .unwrap();
        }
        let store = Store::open(&path).unwrap();
        let migrated = &store.launcher_preferences().unwrap()["cmd:legacy"];
        assert!(!migrated.disabled);
        assert_eq!(migrated.alias, "leg");
        assert_eq!(migrated.hotkey, "Alt+L");

        let toggled = LauncherPreference {
            alias: "leg".into(),
            hotkey: "Alt+L".into(),
            disabled: true,
        };
        store.set_launcher_preference("cmd:legacy", &toggled).unwrap();
        drop(store);

        let reopened = Store::open(&path).unwrap();
        assert_eq!(reopened.launcher_preferences().unwrap()["cmd:legacy"], toggled);
    }
}
