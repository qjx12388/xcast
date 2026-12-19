use crate::{Entry, EntryKind, Store};
use anyhow::Result;
use rusqlite::params;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CalculationRecord {
    pub entry: Entry,
    pub pinned: bool,
}

impl Store {
    pub(crate) fn init_calculator_history(&self) -> Result<()> {
        self.db.execute_batch(
            "CREATE TABLE IF NOT EXISTS calculator_history (
                id TEXT PRIMARY KEY,
                result TEXT NOT NULL,
                expression TEXT NOT NULL,
                used INTEGER NOT NULL,
                pinned INTEGER NOT NULL DEFAULT 0
            );",
        )?;
        let mut pragma = self.db.prepare("PRAGMA table_info(calculator_history)")?;
        let has_pinned = pragma
            .query_map([], |row| row.get::<_, String>(1))?
            .collect::<rusqlite::Result<Vec<_>>>()?
            .iter()
            .any(|name| name == "pinned");
        if !has_pinned {
            self.db.execute_batch(
                "ALTER TABLE calculator_history ADD COLUMN pinned INTEGER NOT NULL DEFAULT 0;",
            )?;
        }
        Ok(())
    }

    pub fn record_calculation(&self, entry: &Entry) -> Result<()> {
        anyhow::ensure!(
            entry.kind == EntryKind::Calculator
                && entry.id.starts_with("calculator:")
                && entry.id.len() <= 4096
                && entry.target.len() <= 4096,
            "Invalid calculation"
        );
        let tx = self.db.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO calculator_history(id,result,expression,used,pinned)
             VALUES(?1,?2,?3,MAX(?4,COALESCE((SELECT MAX(used)+1 FROM calculator_history),0)),0)
             ON CONFLICT(id) DO UPDATE SET result=excluded.result,expression=excluded.expression,used=excluded.used",
            params![
                entry.id,
                entry.target,
                entry.id.trim_start_matches("calculator:"),
                crate::clipboard::current_time()
            ],
        )?;
        tx.execute(
            "DELETE FROM calculator_history
             WHERE pinned = 0 AND id NOT IN (
                 SELECT id FROM calculator_history WHERE pinned = 0 ORDER BY used DESC, rowid DESC LIMIT 100
             )",
            [],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn calculator_history_records(&self) -> Result<Vec<CalculationRecord>> {
        let mut statement = self.db.prepare(
            "SELECT id,result,expression,pinned FROM calculator_history ORDER BY pinned DESC, used DESC, rowid DESC",
        )?;
        let rows = statement.query_map([], |row| {
            let result: String = row.get(1)?;
            Ok(CalculationRecord {
                entry: Entry {
                    id: row.get(0)?,
                    kind: EntryKind::Calculator,
                    title: result.clone(),
                    subtitle: row.get(2)?,
                    target: result,
                },
                pinned: row.get::<_, i64>(3)? != 0,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn calculator_history(&self) -> Result<Vec<Entry>> {
        Ok(self
            .calculator_history_records()?
            .into_iter()
            .map(|rec| rec.entry)
            .collect())
    }

    pub fn search_calculator_history(&self, query: &str) -> Result<Vec<CalculationRecord>> {
        let normalized = query.trim().to_lowercase();
        let words: Vec<&str> = normalized.split_whitespace().collect();
        let records = self.calculator_history_records()?;
        if words.is_empty() {
            return Ok(records);
        }
        Ok(records
            .into_iter()
            .filter(|rec| {
                let hay = format!("{} {}", rec.entry.title, rec.entry.subtitle).to_lowercase();
                words.iter().all(|w| hay.contains(w))
            })
            .collect())
    }

    pub fn pin_calculation(&self, id: &str, pinned: bool) -> Result<()> {
        let updated = self.db.execute(
            "UPDATE calculator_history SET pinned = ?2 WHERE id = ?1",
            params![id, i64::from(pinned)],
        )?;
        anyhow::ensure!(updated > 0, "Calculation not found");
        Ok(())
    }

    pub fn delete_unpinned_calculations(&self) -> Result<usize> {
        Ok(self
            .db
            .execute("DELETE FROM calculator_history WHERE pinned = 0", [])?)
    }

    pub fn delete_calculation(&self, id: Option<&str>) -> Result<()> {
        if let Some(id) = id {
            self.db
                .execute("DELETE FROM calculator_history WHERE id=?1", [id])?;
        } else {
            self.db.execute("DELETE FROM calculator_history", [])?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn percentage_result_survives_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("db");
        let store = Store::open(&path).unwrap();
        store.record_calculation(&crate::calculator_entry("1/8 is what %").unwrap()).unwrap();
        drop(store);
        let store = Store::open(&path).unwrap();
        let history = store.calculator_history().unwrap();
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].title, "12.5%");
        assert_eq!(history[0].target, "12.5%");
        assert_eq!(history[0].subtitle, "1/8 is what %");
    }

    #[test]
    fn money_results_survive_reopen_as_formatted_strings() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("db");
        let store = Store::open(&path).unwrap();
        for query in ["$1 split 8", "$9007199254740993 split 1"] {
            store.record_calculation(&crate::calculator_entry(query).unwrap()).unwrap();
        }
        drop(store);
        let store = Store::open(&path).unwrap();
        let history = store.calculator_history().unwrap();
        assert_eq!(history[0].target, "$9,007,199,254,740,993.00");
        assert_eq!(history[1].target, "$0.13");
        assert_eq!(history[1].title, "$0.13");
        assert_eq!(history[1].subtitle, "$1 split 8");
        assert!(store.pending(EntryKind::Calculator).unwrap().is_empty());
    }

    #[test]
    fn history_is_bounded_persisted_and_separate_from_private_sync() {
        let dir = tempfile::tempdir().unwrap(); let path = dir.path().join("db");
        let store = Store::open(&path).unwrap();
        for n in 0..110 { store.record_calculation(&crate::calculator_entry(&format!("{n}+1")).unwrap()).unwrap(); }
        let last = crate::calculator_entry("109+1").unwrap(); store.record_calculation(&last).unwrap();
        drop(store); let store = Store::open(&path).unwrap();
        assert_eq!(store.calculator_history().unwrap().len(),100);
        assert_eq!(store.calculator_history().unwrap()[0].target,"110");
        let older = crate::calculator_entry("10+1").unwrap();
        store.record_calculation(&older).unwrap();
        assert_eq!(store.calculator_history().unwrap()[0].id,older.id,"recopy moves result to the top even within one clock tick");
        assert!(store.list().unwrap().is_empty());
        store.delete_calculation(Some(&last.id)).unwrap(); assert_eq!(store.calculator_history().unwrap().len(),99);
        store.delete_calculation(None).unwrap(); assert!(store.calculator_history().unwrap().is_empty());
    }

    #[test]
    fn pinned_calculations_survive_eviction_and_unpinned_clear() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("legacy.sqlite");
        // Simulate legacy table without `pinned` column and verify migration.
        {
            let conn = rusqlite::Connection::open(&path).unwrap();
            conn.execute_batch(
                "CREATE TABLE calculator_history (id TEXT PRIMARY KEY, result TEXT NOT NULL, expression TEXT NOT NULL, used INTEGER NOT NULL);",
            )
            .unwrap();
        }
        let store = Store::open(&path).unwrap();
        let fav = crate::calculator_entry("6 * 7").unwrap();
        store.record_calculation(&fav).unwrap();
        store.pin_calculation(&fav.id, true).unwrap();
        // Recopying the pinned item updates recency without dropping its pin.
        store.record_calculation(&fav).unwrap();

        for n in 0..110 {
            let e = crate::calculator_entry(&format!("{n} + 1000")).unwrap();
            store.record_calculation(&e).unwrap();
        }
        let records = store.calculator_history_records().unwrap();
        assert_eq!(records[0].entry.id, fav.id);
        assert!(records[0].pinned);
        assert_eq!(records.len(), 101);

        let removed = store.delete_unpinned_calculations().unwrap();
        assert_eq!(removed, 100);
        let after_clear = store.calculator_history_records().unwrap();
        assert_eq!(after_clear.len(), 1);
        assert_eq!(after_clear[0].entry.id, fav.id);

        assert!(store.pin_calculation("calculator:missing", true).is_err());
        store.delete_calculation(None).unwrap();
        assert!(store.calculator_history_records().unwrap().is_empty());
    }

    #[test]
    fn search_calculator_history_is_unicode_case_insensitive() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("db")).unwrap();
        for (id, result, expr) in [
            ("calculator:über fare", "€12.50", "ÜBER fare"),
            ("calculator:élève score", "95%", "ÉLÈVE score"),
            ("calculator:москва time", "18:00", "МОСКВА time"),
        ] {
            store
                .record_calculation(&Entry {
                    id: id.into(),
                    kind: EntryKind::Calculator,
                    title: result.into(),
                    subtitle: expr.into(),
                    target: result.into(),
                })
                .unwrap();
        }
        assert_eq!(store.search_calculator_history("über").unwrap().len(), 1);
        assert_eq!(store.search_calculator_history("ÜBER").unwrap().len(), 1);
        assert_eq!(store.search_calculator_history("élève").unwrap().len(), 1);
        assert_eq!(store.search_calculator_history("москва").unwrap().len(), 1);
    }
}
