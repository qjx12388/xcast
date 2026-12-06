use crate::Store;
use anyhow::Result;
use rusqlite::{params, OptionalExtension, Transaction, TransactionBehavior};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct LauncherSettings {
    pub favorite: bool,
    pub alias: String,
}
#[derive(Debug)]
pub struct LauncherSettingsChange {
    pub id: String,
    pub settings: LauncherSettings,
    pub expected_revision: Option<i64>,
    pub local_version: i64,
}
impl Store {
    pub(crate) fn init_launcher_sync(&self) -> Result<()> {
        self.db.execute_batch("CREATE TABLE IF NOT EXISTS launcher_sync (
            id TEXT PRIMARY KEY, revision INTEGER, local_version INTEGER NOT NULL DEFAULT 1,
            dirty_alias INTEGER NOT NULL DEFAULT 0, dirty_favorite INTEGER NOT NULL DEFAULT 0);
            INSERT OR IGNORE INTO launcher_sync(id,dirty_alias,dirty_favorite)
            SELECT id,1,1 FROM launcher_preferences WHERE alias != ''
            UNION SELECT id,1,1 FROM launcher_usage WHERE favorite=1;")?;
        Ok(())
    }
    pub fn pending_launcher_settings(&self) -> Result<Vec<LauncherSettingsChange>> {
        let mut statement = self.db.prepare("SELECT s.id,COALESCE(p.alias,''),COALESCE(u.favorite,0),s.revision,s.local_version
            FROM launcher_sync s LEFT JOIN launcher_preferences p ON p.id=s.id LEFT JOIN launcher_usage u ON u.id=s.id
            WHERE dirty_alias=1 OR dirty_favorite=1 ORDER BY s.id")?;
        let rows = statement.query_map([], |row| Ok(LauncherSettingsChange { id:row.get(0)?,settings:LauncherSettings {alias:row.get(1)?,favorite:row.get(2)?},
            expected_revision:row.get(3)?,local_version:row.get(4)? }))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
    /// Merge independent fields; a concurrent edit to the same field keeps this device's value.
    pub fn merge_launcher_settings(&self, id: &str, remote: &LauncherSettings, revision: i64) -> Result<()> {
        anyhow::ensure!(!id.is_empty() && id.len() <= 4096 && !id.chars().any(char::is_control), "Invalid launcher settings identity");
        anyhow::ensure!(remote.alias.chars().count() <= 64 && remote.alias.trim() == remote.alias && !remote.alias.chars().any(char::is_control), "Invalid synced alias");
        anyhow::ensure!(revision > 0, "Invalid launcher settings revision");
        let tx = Transaction::new_unchecked(&self.db,TransactionBehavior::Immediate)?;
        let (previous,dirty_alias,dirty_favorite): (Option<i64>,bool,bool) = tx.query_row(
            "SELECT revision,dirty_alias,dirty_favorite FROM launcher_sync WHERE id=?1",[id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional()?.unwrap_or((None,false,false));
        if previous.is_none_or(|previous| revision > previous) {
            if !dirty_alias {
                if !remote.alias.is_empty() {
                    let conflict = self.launcher_preferences()?.iter().any(|(other,pref)| other != id && pref.alias.to_lowercase() == remote.alias.to_lowercase());
                    anyhow::ensure!(!conflict,"Synced alias is already assigned on this Mac; change the local alias and retry sync");
                }
                tx.execute("INSERT INTO launcher_preferences(id,alias) VALUES(?1,?2) ON CONFLICT(id) DO UPDATE SET alias=excluded.alias",params![id,remote.alias])?;
            }
            if !dirty_favorite {
                tx.execute("INSERT INTO launcher_usage(id,favorite) VALUES(?1,?2) ON CONFLICT(id) DO UPDATE SET favorite=excluded.favorite",params![id,remote.favorite])?;
            }
            tx.execute("INSERT INTO launcher_sync(id,revision) VALUES(?1,?2) ON CONFLICT(id) DO UPDATE SET revision=excluded.revision",params![id,revision])?;
        }
        tx.execute("INSERT INTO sync_cursors(collection,revision) VALUES('settings',?1) ON CONFLICT(collection) DO UPDATE SET revision=MAX(revision,excluded.revision)",[revision])?;
        tx.commit()?; Ok(())
    }
    pub fn mark_launcher_settings_uploaded(&self,id:&str,revision:i64,version:i64) -> Result<()> {
        self.db.execute("UPDATE launcher_sync SET revision=?2,
            dirty_alias=CASE WHEN local_version=?3 THEN 0 ELSE dirty_alias END,
            dirty_favorite=CASE WHEN local_version=?3 THEN 0 ELSE dirty_favorite END WHERE id=?1",params![id,revision,version])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::LauncherPreference;
    #[test]
    fn settings_merge_fields_keep_concurrent_edits_and_device_shortcuts() {
        let a=Store::open(std::path::Path::new(":memory:")).unwrap();
        let b=Store::open(std::path::Path::new(":memory:")).unwrap();
        b.set_launcher_preference("shortcut-only",&LauncherPreference{hotkey:"alt+KeyB".into(),..Default::default()}).unwrap();
        assert!(b.pending_launcher_settings().unwrap().is_empty(),"shortcuts alone never upload");
        a.set_launcher_preference("one",&LauncherPreference{alias:"launch".into(),hotkey:"alt+KeyL".into(),..Default::default()}).unwrap();
        a.set_launcher_favorite("one",true).unwrap();
        a.record_launcher_use("one").unwrap();
        let initial=a.pending_launcher_settings().unwrap().remove(0);
        b.merge_launcher_settings("one",&initial.settings,1).unwrap();
        a.mark_launcher_settings_uploaded("one",1,initial.local_version).unwrap();
        assert_eq!(b.launcher_preferences().unwrap()["one"].hotkey,"");
        assert_eq!(b.launcher_usage().unwrap()["one"].launches,0);
        b.set_launcher_favorite("one",false).unwrap();
        a.set_launcher_preference("one",&LauncherPreference{alias:"updated".into(),hotkey:"alt+KeyL".into(),..Default::default()}).unwrap();
        let from_b=b.pending_launcher_settings().unwrap().remove(0);
        a.merge_launcher_settings("one",&from_b.settings,2).unwrap();
        assert!(!a.launcher_usage().unwrap()["one"].favorite);
        let upload=a.pending_launcher_settings().unwrap().remove(0);
        assert_eq!(upload.settings.alias,"updated");
        a.set_launcher_favorite("one",true).unwrap();
        a.mark_launcher_settings_uploaded("one",3,upload.local_version).unwrap();
        assert_eq!(a.pending_launcher_settings().unwrap().len(),1,"in-flight edit retained");
        b.merge_launcher_settings("one",&upload.settings,3).unwrap();
        assert!(!b.launcher_usage().unwrap()["one"].favorite,"same-field local edit wins");
        assert_eq!(b.launcher_preferences().unwrap()["one"].alias,"updated");
        b.set_launcher_preference("two",&LauncherPreference{alias:"collision".into(),..Default::default()}).unwrap();
        let before=b.cursor("settings").unwrap();
        assert!(b.merge_launcher_settings("one",&LauncherSettings{alias:"collision".into(),favorite:true},4).is_err());
        assert_eq!(b.cursor("settings").unwrap(),before);
        assert_eq!(b.launcher_preferences().unwrap()["one"].alias,"updated");
        assert!(b.merge_launcher_settings("one",&LauncherSettings{alias:"bad\n".into(),favorite:true},4).is_err());
    }
}
