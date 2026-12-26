use crate::db::Database;
use rusqlite::types::Value as SqlValue;
use rusqlite::{Connection, OpenFlags, params_from_iter};
use serde_json::Value as JsonValue;
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const MYSQL_CREATE_TABLES: &str = r#"
CREATE TABLE IF NOT EXISTS users (
    user_id BIGINT PRIMARY KEY,
    username VARCHAR(255),
    first_name VARCHAR(255),
    last_name VARCHAR(255),
    created_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP
);
CREATE TABLE IF NOT EXISTS favorites (
    id BIGINT AUTO_INCREMENT PRIMARY KEY,
    user_id BIGINT NOT NULL,
    actress_name VARCHAR(255) NOT NULL,
    actress_id VARCHAR(255),
    actress_data JSON,
    created_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP,
    FOREIGN KEY (user_id) REFERENCES users(user_id),
    UNIQUE KEY uk_user_actress (user_id, actress_name)
);
CREATE TABLE IF NOT EXISTS favorite_queries (
    id BIGINT AUTO_INCREMENT PRIMARY KEY,
    user_id BIGINT NOT NULL,
    actress_name VARCHAR(255) NOT NULL,
    query_time TIMESTAMP DEFAULT CURRENT_TIMESTAMP,
    FOREIGN KEY (user_id) REFERENCES users(user_id)
);
CREATE TABLE IF NOT EXISTS actress_works (
    id BIGINT AUTO_INCREMENT PRIMARY KEY,
    actress_name VARCHAR(255) NOT NULL,
    av_id VARCHAR(255) NOT NULL,
    title VARCHAR(500),
    date VARCHAR(20),
    url VARCHAR(500),
    img TEXT,
    created_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP,
    UNIQUE KEY uk_actress_av (actress_name, av_id)
);
CREATE TABLE IF NOT EXISTS user_push_settings (
    user_id BIGINT PRIMARY KEY,
    push_enabled BOOLEAN DEFAULT 1,
    push_mode VARCHAR(16) NOT NULL DEFAULT 'instant',
    last_check TIMESTAMP NULL DEFAULT CURRENT_TIMESTAMP,
    FOREIGN KEY (user_id) REFERENCES users(user_id)
);
"#;

struct StagingDir(PathBuf);

impl Drop for StagingDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn quote_sqlite_ident(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

fn quote_mysql_ident(name: &str) -> String {
    format!("`{}`", name.replace('`', "``"))
}

fn create_private_file(path: &Path) -> Result<File, String> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options
        .open(path)
        .map_err(|e| format!("创建临时数据库失败 {}: {e}", path.display()))
}

fn build_export_queries(conn: &Connection) -> Result<(String, Vec<(String, String)>), String> {
    let mut stmt = conn
        .prepare(
            "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' \
             AND name NOT IN ('push_outbox', 'push_outbox_sources', 'push_rate_limits', \
             'push_magnet_pending') ORDER BY rowid",
        )
        .map_err(|e| e.to_string())?;
    let tables: Vec<String> = stmt
        .query_map([], |row| row.get(0))
        .map_err(|e| e.to_string())?
        .collect::<Result<_, _>>()
        .map_err(|e| e.to_string())?;

    let mut queries = vec![
        "SET SESSION time_zone = '+00:00'".to_string(),
        "SET SESSION TRANSACTION ISOLATION LEVEL REPEATABLE READ".to_string(),
        "START TRANSACTION WITH CONSISTENT SNAPSHOT, READ ONLY".to_string(),
    ];
    let mut inserts = Vec::new();
    for table in tables {
        let pragma = format!("PRAGMA table_info({})", quote_sqlite_ident(&table));
        let mut col_stmt = conn.prepare(&pragma).map_err(|e| e.to_string())?;
        let columns: Vec<(String, String)> = col_stmt
            .query_map([], |row| {
                Ok((row.get::<_, String>(1)?, row.get::<_, String>(2)?))
            })
            .map_err(|e| e.to_string())?
            .collect::<Result<_, _>>()
            .map_err(|e| e.to_string())?;
        if columns.is_empty() {
            return Err(format!("表 {table} 没有列"));
        }
        let mysql_table = quote_mysql_ident(&table);
        let fields: Vec<String> = columns
            .iter()
            .map(|(name, kind)| {
                let col = quote_mysql_ident(name);
                if kind.eq_ignore_ascii_case("TEXT") {
                    format!("CAST({col} AS CHAR CHARACTER SET utf8mb4)")
                } else {
                    col
                }
            })
            .collect();
        let table_literal = table.replace('\'', "''");
        queries.push(format!(
            "SELECT JSON_ARRAY('{table_literal}', 'count', COUNT(*), \
             (SELECT AUTO_INCREMENT FROM information_schema.TABLES \
             WHERE TABLE_SCHEMA = DATABASE() AND TABLE_NAME = '{table_literal}')) FROM {mysql_table}"
        ));
        queries.push(format!(
            "SELECT JSON_ARRAY('{table_literal}', 'row', {}) FROM {mysql_table}",
            fields.join(", ")
        ));
        let placeholders = vec!["?"; columns.len()].join(", ");
        inserts.push((
            table.clone(),
            format!(
                "INSERT INTO {} VALUES ({placeholders})",
                quote_sqlite_ident(&table)
            ),
        ));
    }
    queries.push("COMMIT".to_string());
    Ok((format!("{};\n", queries.join(";\n")), inserts))
}

fn json_to_sql(value: &JsonValue) -> SqlValue {
    match value {
        JsonValue::Null => SqlValue::Null,
        JsonValue::Bool(value) => SqlValue::Integer(i64::from(*value)),
        JsonValue::Number(number) => {
            if let Some(value) = number.as_i64() {
                SqlValue::Integer(value)
            } else if let Some(value) = number.as_u64() {
                SqlValue::Integer(value as i64)
            } else {
                SqlValue::Real(number.as_f64().unwrap_or(0.0))
            }
        }
        JsonValue::String(value) => SqlValue::Text(value.clone()),
        other => SqlValue::Text(other.to_string()),
    }
}

fn run_mysql_command(
    mysql_command: &[String],
    extra_args: &[&str],
    sql: &str,
    stdout: Stdio,
) -> Result<(), String> {
    let Some(program) = mysql_command.first() else {
        return Err("provide the MySQL client command after --".to_string());
    };
    let mut child = Command::new(program)
        .args(&mysql_command[1..])
        .args(extra_args)
        .stdin(Stdio::piped())
        .stdout(stdout)
        .stderr(Stdio::inherit())
        .spawn()
        .map_err(|e| format!("启动 MySQL 客户端失败: {e}"))?;
    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| "无法打开 MySQL 客户端 stdin".to_string())?;
    if let Err(err) = stdin.write_all(sql.as_bytes()) {
        let _ = child.kill();
        return Err(format!("写入 MySQL 客户端失败: {err}"));
    }
    drop(stdin);
    let status = child
        .wait()
        .map_err(|e| format!("等待 MySQL 客户端失败: {e}"))?;
    if !status.success() {
        return Err(format!(
            "MySQL command failed with exit code {}",
            status.code().unwrap_or(-1)
        ));
    }
    Ok(())
}

/// Copy an existing JavBot MySQL 8 database into a new SQLite file.
pub fn migrate_mysql_to_sqlite(
    destination: &Path,
    mysql_command: &[String],
) -> Result<BTreeMap<String, i64>, String> {
    if mysql_command.is_empty() {
        return Err("provide the MySQL client command after --".to_string());
    }
    if destination.exists() {
        return Err(format!(
            "Destination already exists: {}",
            destination.display()
        ));
    }
    let parent = destination
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)
        .map_err(|e| format!("创建目标目录失败 {}: {e}", parent.display()))?;
    let staging_path = parent.join(format!(".javbot-migrate-{}", uuid::Uuid::new_v4().simple()));
    fs::create_dir(&staging_path)
        .map_err(|e| format!("创建临时目录失败 {}: {e}", staging_path.display()))?;
    let _staging = StagingDir(staging_path.clone());
    let database_path = staging_path.join("import.db");
    drop(create_private_file(&database_path)?);
    Database::new(&database_path)
        .initialize()
        .map_err(|e| format!("初始化临时 SQLite 失败: {e}"))?;
    let (sql, inserts) = {
        let conn = Connection::open(&database_path).map_err(|e| e.to_string())?;
        build_export_queries(&conn)?
    };
    let export_path = staging_path.join("export.jsonl");
    let export_file = File::create(&export_path)
        .map_err(|e| format!("创建导出文件失败 {}: {e}", export_path.display()))?;
    run_mysql_command(
        mysql_command,
        &[
            "--batch",
            "--raw",
            "--skip-column-names",
            "--default-character-set=utf8mb4",
        ],
        &sql,
        Stdio::from(export_file),
    )?;

    let mut conn = Connection::open(&database_path).map_err(|e| e.to_string())?;
    conn.execute_batch("PRAGMA foreign_keys = ON;")
        .map_err(|e| e.to_string())?;
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    let mut counts: BTreeMap<String, i64> = BTreeMap::new();
    let reader =
        BufReader::new(File::open(&export_path).map_err(|e| format!("打开导出文件失败: {e}"))?);
    for line in reader.lines() {
        let line = line.map_err(|e| e.to_string())?;
        if line.trim().is_empty() {
            continue;
        }
        let record: JsonValue =
            serde_json::from_str(&line).map_err(|e| format!("解析 MySQL 导出记录失败: {e}"))?;
        let values = record
            .as_array()
            .ok_or_else(|| "MySQL 导出记录不是 JSON 数组".to_string())?;
        let table = values
            .first()
            .and_then(JsonValue::as_str)
            .ok_or_else(|| "MySQL 导出记录缺少表名".to_string())?;
        let kind = values
            .get(1)
            .and_then(JsonValue::as_str)
            .ok_or_else(|| "MySQL 导出记录缺少类型".to_string())?;
        match kind {
            "row" => {
                let insert_sql = inserts
                    .iter()
                    .find(|(name, _)| name == table)
                    .map(|(_, sql)| sql.as_str())
                    .ok_or_else(|| format!("导出记录包含未知表: {table}"))?;
                let row_values: Vec<SqlValue> = values.iter().skip(2).map(json_to_sql).collect();
                tx.execute(insert_sql, params_from_iter(row_values))
                    .map_err(|e| format!("写入表 {table} 失败: {e}"))?;
            }
            "count" => {
                let count = values
                    .get(2)
                    .and_then(|value| value.as_i64().or_else(|| value.as_u64().map(|v| v as i64)))
                    .ok_or_else(|| format!("表 {table} 缺少记录数"))?;
                counts.insert(table.to_string(), count);
                if let Some(next_id) = values.get(3).and_then(JsonValue::as_i64) {
                    tx.execute(
                        "INSERT INTO sqlite_sequence(name, seq) VALUES (?1, ?2)",
                        rusqlite::params![table, next_id - 1],
                    )
                    .map_err(|e| format!("写入 sqlite_sequence 失败: {e}"))?;
                }
            }
            other => return Err(format!("Unknown export record: {other}")),
        }
    }
    for (table, _) in &inserts {
        let actual: i64 = tx
            .query_row(
                &format!("SELECT COUNT(*) FROM {}", quote_sqlite_ident(table)),
                [],
                |row| row.get(0),
            )
            .map_err(|e| format!("统计表 {table} 失败: {e}"))?;
        let expected = counts.get(table).copied();
        if expected != Some(actual) {
            return Err(format!(
                "{table}: expected {} rows, found {actual}",
                expected.map_or_else(|| "None".to_string(), |v| v.to_string())
            ));
        }
    }
    {
        let mut stmt = tx
            .prepare("PRAGMA foreign_key_check")
            .map_err(|e| e.to_string())?;
        let mut rows = stmt.query([]).map_err(|e| e.to_string())?;
        if rows.next().map_err(|e| e.to_string())?.is_some() {
            return Err("SQLite foreign-key check failed".to_string());
        }
    }
    {
        let mut stmt = tx
            .prepare("PRAGMA integrity_check")
            .map_err(|e| e.to_string())?;
        let rows: Vec<String> = stmt
            .query_map([], |row| row.get(0))
            .map_err(|e| e.to_string())?
            .collect::<Result<_, _>>()
            .map_err(|e| e.to_string())?;
        if rows != vec!["ok".to_string()] {
            return Err("SQLite integrity check failed".to_string());
        }
    }
    tx.commit().map_err(|e| e.to_string())?;
    drop(conn);
    fs::hard_link(&database_path, destination)
        .map_err(|e| format!("发布 SQLite 文件失败 {}: {e}", destination.display()))?;
    Ok(counts)
}

fn sql_string(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('\'');
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\'' => out.push_str("\\'"),
            '\0' => out.push_str("\\0"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            _ => out.push(ch),
        }
    }
    out.push('\'');
    out
}

fn sql_literal(value: &SqlValue) -> String {
    match value {
        SqlValue::Null => "NULL".to_string(),
        SqlValue::Integer(value) => value.to_string(),
        SqlValue::Real(value) if value.is_finite() => value.to_string(),
        SqlValue::Real(_) => "NULL".to_string(),
        SqlValue::Text(value) => sql_string(value),
        SqlValue::Blob(value) => format!("X'{}'", hex::encode(value)),
    }
}

fn query_rows(conn: &Connection, sql: &str) -> Result<Vec<Vec<SqlValue>>, String> {
    let mut stmt = conn.prepare(sql).map_err(|e| e.to_string())?;
    let column_count = stmt.column_count();
    let rows = stmt
        .query_map([], |row| {
            let mut values = Vec::with_capacity(column_count);
            for index in 0..column_count {
                values.push(row.get::<_, SqlValue>(index)?);
            }
            Ok(values)
        })
        .map_err(|e| e.to_string())?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())
}

/// Copy legacy SQLite favorites data into an existing MySQL database via the mysql CLI.
pub fn migrate_sqlite_to_mysql(
    sqlite_path: &Path,
    mysql_command: &[String],
) -> Result<BTreeMap<String, i64>, String> {
    if mysql_command.is_empty() {
        return Err("provide the MySQL client command after --".to_string());
    }
    let conn = Connection::open_with_flags(sqlite_path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|e| format!("打开 SQLite 失败 {}: {e}", sqlite_path.display()))?;
    let mut sql = String::new();
    sql.push_str("SET NAMES utf8mb4;\n");
    sql.push_str(MYSQL_CREATE_TABLES);
    sql.push_str("\nSTART TRANSACTION;\n");
    let mut counts: BTreeMap<String, i64> = BTreeMap::new();

    let users = query_rows(
        &conn,
        "SELECT user_id, username, first_name, last_name, created_at FROM users",
    )?;
    for row in &users {
        let values: Vec<String> = row.iter().map(sql_literal).collect();
        sql.push_str(&format!(
            "INSERT IGNORE INTO users (user_id, username, first_name, last_name, created_at) VALUES ({});\n",
            values.join(", ")
        ));
    }
    counts.insert("users".to_string(), users.len() as i64);

    let favorites = query_rows(
        &conn,
        "SELECT id, user_id, actress_name, actress_id, actress_data, created_at FROM favorites ORDER BY id",
    )?;
    for row in &favorites {
        let data_literal = match row.get(4) {
            Some(SqlValue::Text(text)) if !text.is_empty() => {
                if serde_json::from_str::<JsonValue>(text).is_ok() {
                    sql_string(text)
                } else {
                    "NULL".to_string()
                }
            }
            Some(SqlValue::Null) | None => "NULL".to_string(),
            Some(other) => sql_literal(other),
        };
        sql.push_str(&format!(
            "INSERT IGNORE INTO favorites (id, user_id, actress_name, actress_id, actress_data, created_at) VALUES ({}, {}, {}, {}, {}, {});\n",
            sql_literal(&row[0]),
            sql_literal(&row[1]),
            sql_literal(&row[2]),
            sql_literal(&row[3]),
            data_literal,
            sql_literal(&row[5])
        ));
    }
    counts.insert("favorites".to_string(), favorites.len() as i64);

    let queries = query_rows(
        &conn,
        "SELECT id, user_id, actress_name, query_time FROM favorite_queries ORDER BY id",
    )?;
    for row in &queries {
        let values: Vec<String> = row.iter().map(sql_literal).collect();
        sql.push_str(&format!(
            "INSERT IGNORE INTO favorite_queries (id, user_id, actress_name, query_time) VALUES ({});\n",
            values.join(", ")
        ));
    }
    counts.insert("favorite_queries".to_string(), queries.len() as i64);

    let works = query_rows(
        &conn,
        "SELECT id, actress_name, av_id, title, date, url, img, created_at FROM actress_works ORDER BY id",
    )?;
    for row in &works {
        let values: Vec<String> = row.iter().map(sql_literal).collect();
        sql.push_str(&format!(
            "INSERT IGNORE INTO actress_works (id, actress_name, av_id, title, date, url, img, created_at) VALUES ({});\n",
            values.join(", ")
        ));
    }
    counts.insert("actress_works".to_string(), works.len() as i64);

    let push_settings = query_rows(
        &conn,
        "SELECT user_id, push_enabled, last_check FROM user_push_settings",
    )?;
    for row in &push_settings {
        let enabled = match row.get(1) {
            Some(SqlValue::Null) | None => true,
            Some(SqlValue::Integer(value)) => *value != 0,
            Some(SqlValue::Real(value)) => *value != 0.0,
            Some(SqlValue::Text(value)) => !value.is_empty() && value != "0",
            Some(SqlValue::Blob(value)) => !value.is_empty(),
        };
        let push_mode = if enabled { "instant" } else { "off" };
        sql.push_str(&format!(
            "INSERT IGNORE INTO user_push_settings (user_id, push_enabled, push_mode, last_check) VALUES ({}, {}, {}, {});\n",
            sql_literal(&row[0]),
            sql_literal(&row[1]),
            sql_string(push_mode),
            sql_literal(&row[2])
        ));
    }
    counts.insert("user_push_settings".to_string(), push_settings.len() as i64);
    sql.push_str("COMMIT;\n");
    run_mysql_command(
        mysql_command,
        &["--default-character-set=utf8mb4"],
        &sql,
        Stdio::inherit(),
    )?;
    Ok(counts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mysql_to_sqlite_copies_rows_counts_and_sequences() {
        let dir = tempfile::tempdir().unwrap();
        let capture = dir.path().join("captured.sql");
        let script_path = dir.path().join("mysql_stub.sh");
        let script = format!(
            "#!/bin/sh\ncat > \"{}\"\nfor table in $(sed -n \"s/^SELECT JSON_ARRAY('\\([^']*\\)', 'count'.*/\\1/p\" \"{}\"); do\n  printf '[\"%s\", \"count\", 0, null]\\n' \"$table\"\ndone\nprintf '[\"users\", \"row\", 42, \"alice\", \"A\", null, \"2026-01-01 00:00:00\"]\\n'\nprintf '[\"users\", \"count\", 1, 100]\\n'\nprintf '[\"favorites\", \"row\", 7, 42, \"三上悠亜\", null, \"[1,2]\", \"2026-01-02 00:00:00\"]\\n'\nprintf '[\"favorites\", \"count\", 1, 50]\\n'",
            capture.display(),
            capture.display()
        );
        fs::write(&script_path, script).unwrap();
        let destination = dir.path().join("out.db");
        let command = vec![
            "sh".to_string(),
            script_path.to_string_lossy().into_owned(),
            capture.to_string_lossy().into_owned(),
        ];
        let counts = migrate_mysql_to_sqlite(&destination, &command).unwrap();
        assert_eq!(counts.get("users"), Some(&1));
        assert_eq!(counts.get("favorites"), Some(&1));
        assert_eq!(counts.get("actress_works"), Some(&0));
        let conn = Connection::open(&destination).unwrap();
        let name: String = conn
            .query_row(
                "SELECT first_name FROM users WHERE user_id = 42",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(name, "A");
        let actress: String = conn
            .query_row(
                "SELECT actress_name FROM favorites WHERE id = 7",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(actress, "三上悠亜");
        let seq: i64 = conn
            .query_row(
                "SELECT seq FROM sqlite_sequence WHERE name = 'users'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(seq, 99);
        let sql_text = fs::read_to_string(&capture).unwrap();
        assert!(sql_text.contains("SELECT JSON_ARRAY('users', 'count'"));
        assert!(sql_text.contains("CAST(`actress_data` AS CHAR CHARACTER SET utf8mb4)"));
        assert!(sql_text.contains("START TRANSACTION WITH CONSISTENT SNAPSHOT, READ ONLY"));
        let err = migrate_mysql_to_sqlite(&destination, &command).unwrap_err();
        assert!(err.contains("Destination already exists"));
    }

    #[test]
    fn sqlite_to_mysql_emits_schema_rows_and_push_modes() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("source.db");
        Database::new(&db_path).initialize().unwrap();
        let conn = Connection::open(&db_path).unwrap();
        conn.execute(
            "INSERT INTO users(user_id, username, first_name) VALUES (1, 'alice', 'A')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO favorites(user_id, actress_name, actress_data) VALUES (1, '三上悠亜', '[1]')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO favorites(user_id, actress_name, actress_data) VALUES (1, 'bad json', 'not json')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO favorite_queries(user_id, actress_name) VALUES (1, '三上悠亜')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO actress_works(actress_name, av_id, title) VALUES ('三上悠亜', 'SSIS-123', 'title')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO user_push_settings(user_id, push_enabled) VALUES (1, 0)",
            [],
        )
        .unwrap();
        drop(conn);
        let exported = dir.path().join("import.sql");
        let command = vec![
            "sh".to_string(),
            "-c".to_string(),
            "cat > \"$1\"".to_string(),
            "sh".to_string(),
            exported.to_string_lossy().into_owned(),
        ];
        let counts = migrate_sqlite_to_mysql(&db_path, &command).unwrap();
        assert_eq!(counts.get("users"), Some(&1));
        assert_eq!(counts.get("favorites"), Some(&2));
        assert_eq!(counts.get("user_push_settings"), Some(&1));
        let sql = fs::read_to_string(&exported).unwrap();
        assert!(sql.contains("CREATE TABLE IF NOT EXISTS users"));
        assert!(sql.contains("INSERT IGNORE INTO users"));
        assert!(sql.contains("INSERT IGNORE INTO favorites"));
        assert!(sql.contains("'三上悠亜'"));
        assert!(!sql.contains("INSTANT"));
        assert!(sql.contains("'off'"));
        assert!(sql.matches("not json").count() == 0);
        assert!(sql.contains("COMMIT;"));
    }
}
