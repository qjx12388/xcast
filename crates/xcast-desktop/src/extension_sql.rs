use anyhow::{bail, Context, Result};
use rusqlite::{
    hooks::{AuthAction, AuthContext, Authorization},
    limits::Limit,
    types::ValueRef,
    Connection, OpenFlags,
};
use serde_json::{Map, Value};
use std::{
    collections::HashSet,
    fs,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

#[derive(Default)]
pub struct Databases {
    // Grants last only for this command session and this file identity.
    approved: HashSet<(PathBuf, u64, u64)>,
}

impl Databases {
    pub fn query(
        &mut self,
        payload: &Value,
        approve: impl FnOnce(&Path, &str) -> Result<bool>,
    ) -> Result<Value> {
        let raw = payload["databasePath"]
            .as_str()
            .context("database path required")?;
        if raw.is_empty() || raw.len() > 4096 || !Path::new(raw).is_absolute() {
            bail!("SQL requires an absolute local database path");
        }
        let sql = payload["query"].as_str().context("SQL query required")?;
        if sql.trim().is_empty() || sql.len() > 65_536 {
            bail!("SQL query must contain 1–65536 bytes");
        }
        let priming = payload["permissionPriming"].as_str().unwrap_or("");
        if priming.len() > 2048 {
            bail!("SQL permission explanation exceeds limit");
        }
        let path = fs::canonicalize(raw).map_err(access_error)?;
        let metadata = fs::metadata(&path).map_err(access_error)?;
        if !metadata.is_file() {
            bail!("SQL database must be a regular file");
        }
        let identity = (path.clone(), metadata.dev(), metadata.ino());
        if !self.approved.contains(&identity) {
            if !approve(&path, priming)? {
                bail!("database read was cancelled");
            }
            // A native prompt can remain open while the file is replaced.
            // Do not apply its approval to a different file at the same path.
            let current = fs::canonicalize(raw).map_err(access_error)?;
            let metadata = fs::metadata(&current).map_err(access_error)?;
            if (current, metadata.dev(), metadata.ino()) != identity {
                bail!("database changed during approval; retry to approve the current file");
            }
            self.approved.insert(identity);
        }
        read(&path, sql, Duration::from_secs(3))
    }
}

fn access_error(error: std::io::Error) -> anyhow::Error {
    if error.kind() == std::io::ErrorKind::PermissionDenied
        || error.raw_os_error() == Some(libc::EPERM)
    {
        anyhow::anyhow!("XCAST_SQL_ACCESS_DENIED: macOS denied database access")
    } else {
        error.into()
    }
}

fn read(path: &Path, sql: &str, timeout: Duration) -> Result<Value> {
    let connection = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    ).map_err(|error| {
        if matches!(&error, rusqlite::Error::SqliteFailure(code, _) if matches!(code.code,
            rusqlite::ErrorCode::PermissionDenied | rusqlite::ErrorCode::CannotOpen)) {
            anyhow::anyhow!("XCAST_SQL_ACCESS_DENIED: macOS could not open the database; check file permissions and Full Disk Access")
        } else { error.into() }
    })?;
    connection.busy_timeout(Duration::from_millis(500))?;
    connection.pragma_update(None, "query_only", true)?;
    connection.pragma_update(None, "trusted_schema", false)?;
    connection.set_limit(Limit::SQLITE_LIMIT_LENGTH, 1024 * 1024);
    connection.set_limit(Limit::SQLITE_LIMIT_SQL_LENGTH, 65_536);
    connection.set_limit(Limit::SQLITE_LIMIT_COLUMN, 256);
    connection.set_limit(Limit::SQLITE_LIMIT_EXPR_DEPTH, 128);
    connection.authorizer(Some(|context: AuthContext<'_>| match context.action {
        AuthAction::Select | AuthAction::Recursive => Authorization::Allow,
        // SQLite omits the database name for count(*) table reads. ATTACH and
        // temporary schema creation are denied, so these still read this file.
        AuthAction::Read { .. }
            if context.database_name.is_none() || context.database_name == Some("main") =>
        {
            Authorization::Allow
        }
        AuthAction::Function { function_name }
            if !function_name.eq_ignore_ascii_case("load_extension") =>
        {
            Authorization::Allow
        }
        _ => Authorization::Deny,
    }));
    let deadline = Instant::now() + timeout;
    connection.progress_handler(1000, Some(move || Instant::now() >= deadline));
    let mut batch = rusqlite::Batch::new(&connection, sql);
    let mut statement = batch.next()?.context("SQL query required")?;
    if batch.next()?.is_some() {
        bail!("only one SQL statement is supported per call");
    }
    if !statement.readonly() || statement.column_count() == 0 {
        bail!("only read-only SQL queries returning rows are supported");
    }
    let columns: Vec<String> = statement
        .column_names()
        .iter()
        .map(|name| name.to_string())
        .collect();
    let mut rows = statement.query([])?;
    let mut output = Vec::new();
    let mut bytes = 2;
    while let Some(row) = rows.next()? {
        if output.len() >= 10_000 || Instant::now() >= deadline {
            bail!("SQL query exceeded row or time limit");
        }
        let mut object = Map::new();
        for (index, column) in columns.iter().enumerate() {
            let value = match row.get_ref(index)? {
                ValueRef::Null => Value::Null,
                ValueRef::Integer(value) => Value::from(value),
                ValueRef::Real(value) => Value::from(value),
                ValueRef::Text(value) => Value::String(std::str::from_utf8(value)?.to_owned()),
                // JSON has no binary scalar; match SQLite JSON's textual representation.
                ValueRef::Blob(value) => Value::String(
                    std::str::from_utf8(value)
                        .context(
                            "SQL binary results must be converted with hex() or CAST in the query",
                        )?
                        .to_owned(),
                ),
            };
            object.insert(column.clone(), value);
        }
        let value = Value::Object(object);
        bytes += serde_json::to_vec(&value)?.len() + 1;
        if bytes > 1024 * 1024 {
            bail!("SQL result exceeds 1 MiB");
        }
        output.push(value);
    }
    Ok(Value::Array(output))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn fixture() -> PathBuf {
        let path = std::env::temp_dir().join(format!("xcast-sql-{}.db", uuid::Uuid::new_v4()));
        Connection::open(&path).unwrap().execute_batch(
            "CREATE TABLE items(id INTEGER, title TEXT, score REAL, empty TEXT);\nINSERT INTO items VALUES(1, 'Hello 世界', 1.5, NULL);"
        ).unwrap();
        path
    }

    #[test]
    fn reads_typed_rows_and_enforces_per_file_session_approval() -> Result<()> {
        let path = fixture();
        let other = fixture();
        let mut databases = Databases::default();
        let payload = json!({"databasePath":path,"query":"SELECT * FROM items"});
        assert!(databases.query(&payload, |_, _| Ok(false)).is_err());
        assert_eq!(
            databases.query(&payload, |target, _| {
                assert_eq!(target, fs::canonicalize(&path)?);
                Ok(true)
            })?,
            json!([{"id":1,"title":"Hello 世界","score":1.5,"empty":null}])
        );
        databases.query(&payload, |_, _| panic!("already granted"))?;
        assert!(databases
            .query(
                &json!({"databasePath":other,"query":"SELECT 1"}),
                |_, _| Ok(false)
            )
            .is_err());
        assert!(Databases::default()
            .query(&payload, |_, _| Ok(false))
            .is_err());
        fs::remove_file(path)?;
        fs::remove_file(other)?;
        Ok(())
    }

    #[test]
    fn replacing_a_database_requires_new_approval() -> Result<()> {
        let path = fixture();
        let replacement = fixture();
        let mut databases = Databases::default();
        let payload = json!({"databasePath":path,"query":"SELECT count(*) AS n FROM items"});
        let error = databases
            .query(&payload, |_, _| {
                fs::rename(&replacement, &path)?;
                Ok(true)
            })
            .unwrap_err();
        assert!(error.to_string().contains("changed during approval"));
        assert!(databases.query(&payload, |_, _| Ok(false)).is_err());
        databases.query(&payload, |_, _| Ok(true))?;
        let next = fixture();
        fs::rename(next, &path)?;
        assert!(databases.query(&payload, |_, _| Ok(false)).is_err());
        fs::remove_file(path)?;
        Ok(())
    }

    #[test]
    fn reads_committed_wal_rows_while_writer_is_open() -> Result<()> {
        let path = fixture();
        let writer = Connection::open(&path)?;
        writer.pragma_update(None, "journal_mode", "WAL")?;
        writer.execute("INSERT INTO items VALUES(2,'WAL row',2.5,NULL)", [])?;
        assert_eq!(
            read(
                &path,
                "SELECT title FROM items WHERE id=2",
                Duration::from_secs(1)
            )?,
            json!([{"title":"WAL row"}])
        );
        drop(writer);
        fs::remove_file(path)?;
        Ok(())
    }

    #[test]
    fn rejects_writes_attach_extension_loading_and_resource_exhaustion() -> Result<()> {
        let path = fixture();
        for sql in [
            "SELECT 1; SELECT 2",
            "DELETE FROM items",
            "PRAGMA writable_schema=ON",
            "ATTACH DATABASE '/tmp/other.db' AS other",
            "SELECT load_extension('/tmp/lib')",
            "VACUUM INTO '/tmp/xcast-unwanted.db'",
            "SELECT randomblob(2000000)",
            "WITH RECURSIVE r(x) AS (SELECT 1 UNION ALL SELECT x+1 FROM r) SELECT x FROM r",
        ] {
            assert!(
                read(&path, sql, Duration::from_secs(1)).is_err(),
                "accepted {sql}"
            );
        }
        assert!(read(
            &path,
            "WITH RECURSIVE r(x) AS (SELECT 1 UNION ALL SELECT x+1 FROM r) SELECT sum(x) FROM r",
            Duration::from_millis(20)
        )
        .is_err());
        assert_eq!(
            read(
                &path,
                "SELECT count(*) AS n FROM items",
                Duration::from_secs(1)
            )?,
            json!([{"n":1}])
        );
        assert_eq!(
            read(
                &path,
                "SELECT title FROM items WHERE 0",
                Duration::from_secs(1)
            )?,
            json!([])
        );
        fs::remove_file(path)?;
        Ok(())
    }
}
