use crate::{Entry, EntryKind, Store};
use anyhow::Result;
use rusqlite::params;

impl Store {
    pub(crate) fn init_calculator_history(&self) -> Result<()> {
        self.db.execute_batch("CREATE TABLE IF NOT EXISTS calculator_history (
            id TEXT PRIMARY KEY, result TEXT NOT NULL, expression TEXT NOT NULL, used INTEGER NOT NULL);")?;
        Ok(())
    }
    pub fn record_calculation(&self, entry: &Entry) -> Result<()> {
        anyhow::ensure!(entry.kind == EntryKind::Calculator && entry.id.starts_with("calculator:") && entry.id.len() <= 4096 && entry.target.len() <= 4096, "Invalid calculation");
        let tx = self.db.unchecked_transaction()?;
        tx.execute("INSERT INTO calculator_history(id,result,expression,used) VALUES(?1,?2,?3,MAX(?4,COALESCE((SELECT MAX(used)+1 FROM calculator_history),0)))
            ON CONFLICT(id) DO UPDATE SET result=excluded.result,expression=excluded.expression,used=excluded.used",
            params![entry.id,entry.target,entry.id.trim_start_matches("calculator:"),crate::clipboard::current_time()])?;
        tx.execute("DELETE FROM calculator_history WHERE id NOT IN (SELECT id FROM calculator_history ORDER BY used DESC, rowid DESC LIMIT 100)", [])?;
        tx.commit()?; Ok(())
    }
    pub fn calculator_history(&self) -> Result<Vec<Entry>> {
        let mut statement = self.db.prepare("SELECT id,result,expression FROM calculator_history ORDER BY used DESC,rowid DESC")?;
        let rows = statement.query_map([], |row| {
            let result: String = row.get(1)?;
            Ok(Entry {id:row.get(0)?,kind:EntryKind::Calculator,title:result.clone(),subtitle:row.get(2)?,target:result})
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
    pub fn delete_calculation(&self, id: Option<&str>) -> Result<()> {
        if let Some(id) = id { self.db.execute("DELETE FROM calculator_history WHERE id=?1", [id])?; }
        else { self.db.execute("DELETE FROM calculator_history", [])?; }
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
}
