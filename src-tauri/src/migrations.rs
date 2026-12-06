//! 有序迁移运行器,逐字翻译自 `src/main/migrations.ts` 的语义。
//! SQL 文件用 `include_str!` 内嵌(等价 TS 的 `?raw`)。

use std::collections::HashSet;

use chrono::Utc;
use rusqlite::Connection;

const SQL_0001: &str = include_str!("../../migrations/0001.sql");
const SQL_0002: &str = include_str!("../../migrations/0002.sql");
const SQL_0003: &str = include_str!("../../migrations/0003.sql");
const SQL_0004: &str = include_str!("../../migrations/0004.sql");
const SQL_0005: &str = include_str!("../../migrations/0005.sql");
const SQL_0006: &str = include_str!("../../migrations/0006.sql");

struct Migration {
    version: i64,
    sql: &'static str,
}

const MIGRATIONS: [Migration; 6] = [
    Migration {
        version: 1,
        sql: SQL_0001,
    },
    Migration {
        version: 2,
        sql: SQL_0002,
    },
    Migration {
        version: 3,
        sql: SQL_0003,
    },
    Migration {
        version: 4,
        sql: SQL_0004,
    },
    Migration {
        version: 5,
        sql: SQL_0005,
    },
    Migration {
        version: 6,
        sql: SQL_0006,
    },
];

/// 在给定连接上执行所有未应用的迁移,返回最后应用的版本号。
/// 语义对齐 TS:`CREATE TABLE IF NOT EXISTS migrations` → 读已应用版本入 Set →
/// 对每个未应用迁移在单个 transaction 内 `execute_batch(sql)` + 插入 `(version, appliedAt)`。
pub fn run_migrations(conn: &mut Connection) -> Result<i64, String> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS migrations (\n\
         \x20\x20version   INTEGER PRIMARY KEY,\n\
         \x20\x20appliedAt TEXT NOT NULL\n\
         );",
    )
    .map_err(|e| e.to_string())?;

    let mut applied: HashSet<i64> = HashSet::new();
    {
        let mut stmt = conn
            .prepare("SELECT version FROM migrations")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| r.get::<_, i64>(0))
            .map_err(|e| e.to_string())?;
        for r in rows {
            applied.insert(r.map_err(|e| e.to_string())?);
        }
    }

    // 数据库由更新版本写入(降级运行)时旧代码不认识未来 schema,直接拒绝启动更安全。
    let known_max = MIGRATIONS.last().map(|m| m.version).unwrap_or(0);
    if let Some(future) = applied.iter().filter(|v| **v > known_max).max() {
        return Err(format!(
            "数据库 schema 版本 {future} 高于当前程序支持的 {known_max},请升级 Herbie 后再打开"
        ));
    }

    let mut last: i64 = 0;
    for m in &MIGRATIONS {
        if applied.contains(&m.version) {
            if m.version > last {
                last = m.version;
            }
            continue;
        }
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        tx.execute_batch(m.sql).map_err(|e| e.to_string())?;
        tx.execute(
            "INSERT INTO migrations (version, appliedAt) VALUES (?1, ?2)",
            rusqlite::params![m.version, crate::time::iso_utc_z_millis(Utc::now())],
        )
        .map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
        last = m.version;
    }
    Ok(last)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::params;

    // 等价 better-sqlite3 默认 `foreign_keys = ON`(TS 迁移测试 beforeEach 仅 new Database,
    // 而 better-sqlite3 构造时默认开启 fk)。rusqlite 默认 fk=OFF,故在此显式开启以对齐。
    fn make() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        let _ = conn.pragma_update(None, "foreign_keys", "ON");
        conn
    }

    fn table_names(conn: &Connection) -> Vec<String> {
        let mut stmt = conn
            .prepare("SELECT name FROM sqlite_master WHERE type='table' ORDER BY name")
            .unwrap();
        let rows = stmt.query_map([], |r| r.get::<_, String>(0)).unwrap();
        rows.map(|r| r.unwrap()).collect()
    }

    #[test]
    fn creates_all_v1_tables() {
        let mut conn = make();
        run_migrations(&mut conn).unwrap();
        let names = table_names(&conn);
        for expected in ["todos", "todo_labels", "settings", "migrations"] {
            assert!(
                names.contains(&expected.to_string()),
                "missing table {expected}: {names:?}"
            );
        }
    }

    #[test]
    fn records_version_1_as_applied() {
        let mut conn = make();
        run_migrations(&mut conn).unwrap();
        let v: i64 = conn
            .query_row(
                "SELECT version FROM migrations WHERE version = 1",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(v, 1);
    }

    #[test]
    fn rejects_database_written_by_newer_version() {
        let mut conn = make();
        run_migrations(&mut conn).unwrap();
        conn.execute(
            "INSERT INTO migrations (version, appliedAt) VALUES (99, '2026-01-01T00:00:00.000Z')",
            [],
        )
        .unwrap();
        let err = run_migrations(&mut conn).unwrap_err();
        assert!(err.contains("99"), "unexpected error: {err}");
    }

    #[test]
    fn is_idempotent_running_twice_does_not_error() {
        let mut conn = make();
        run_migrations(&mut conn).unwrap();
        run_migrations(&mut conn).expect("rerun should not error");
        let mut stmt = conn
            .prepare("SELECT version FROM migrations ORDER BY version")
            .unwrap();
        let rows: Vec<i64> = stmt
            .query_map([], |r| r.get(0))
            .unwrap()
            .map(|r| r.unwrap())
            .collect();
        assert_eq!(rows.len(), 6);
        assert_eq!(rows[0], 1);
        assert_eq!(rows[1], 2);
        assert_eq!(rows[2], 3);
        assert_eq!(rows[3], 4);
        assert_eq!(rows[4], 5);
        assert_eq!(rows[5], 6);
    }

    #[test]
    fn creates_the_segments_table_v2_and_records_version_2() {
        let mut conn = make();
        run_migrations(&mut conn).unwrap();
        let names = table_names(&conn);
        assert!(names.contains(&"segments".to_string()));
        let v: i64 = conn
            .query_row(
                "SELECT version FROM migrations WHERE version = 2",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(v, 2);
    }

    #[test]
    fn v2_migration_is_idempotent_on_rerun() {
        let mut conn = make();
        run_migrations(&mut conn).unwrap();
        run_migrations(&mut conn).expect("rerun should not error");
    }

    #[test]
    fn segments_table_accepts_a_row_with_open_endat_and_defaults() {
        let mut conn = make();
        run_migrations(&mut conn).unwrap();
        conn.execute(
            "INSERT INTO segments (id, startAt, endAt, processName, title, note, todoId, kind)
             VALUES (?1, ?2, NULL, ?3, ?4, ?5, NULL, ?6)",
            params![
                "seg1",
                "2026-08-03T10:00:00Z",
                "app.exe",
                "Title",
                "",
                "activity"
            ],
        )
        .unwrap();
        let (end_at, kind, process_name): (Option<String>, String, String) = conn
            .query_row(
                "SELECT endAt, kind, processName FROM segments WHERE id = ?1",
                params!["seg1"],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert!(end_at.is_none());
        assert_eq!(kind, "activity");
        assert_eq!(process_name, "app.exe");
    }

    #[test]
    fn segments_todo_id_is_set_null_when_its_todo_is_hard_deleted() {
        let mut conn = make();
        run_migrations(&mut conn).unwrap();
        conn.execute(
            "INSERT INTO todos (id, title, detail, createdAt, updatedAt, completedAt, deletedAt)
             VALUES (?1, ?2, '', ?3, ?4, NULL, NULL)",
            params!["t1", "t", "2026-01-01T00:00:00Z", "2026-01-01T00:00:00Z"],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO segments (id, startAt, endAt, processName, title, note, todoId, kind)
             VALUES (?1, ?2, NULL, ?3, '', '', ?4, 'activity')",
            params!["seg1", "2026-08-03T10:00:00Z", "app.exe", "t1"],
        )
        .unwrap();
        conn.execute("DELETE FROM todos WHERE id = ?1", params!["t1"])
            .unwrap();
        let todo_id: Option<String> = conn
            .query_row(
                "SELECT todoId FROM segments WHERE id = ?1",
                params!["seg1"],
                |r| r.get(0),
            )
            .unwrap();
        assert!(todo_id.is_none());
    }

    #[test]
    fn enables_inserting_a_todo_row_with_all_required_fields() {
        let mut conn = make();
        run_migrations(&mut conn).unwrap();
        conn.execute(
            "INSERT INTO todos (id, title, detail, createdAt, updatedAt, completedAt, deletedAt)
             VALUES (?1, ?2, '', ?3, ?4, NULL, NULL)",
            params!["id1", "t", "2026-01-01T00:00:00Z", "2026-01-01T00:00:00Z"],
        )
        .unwrap();
        let title: String = conn
            .query_row(
                "SELECT title FROM todos WHERE id = ?1",
                params!["id1"],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(title, "t");
    }

    #[test]
    fn cascades_todo_delete_to_todo_labels() {
        let mut conn = make();
        run_migrations(&mut conn).unwrap();
        conn.execute(
            "INSERT INTO todos (id, title, detail, createdAt, updatedAt, completedAt, deletedAt)
             VALUES (?1, ?2, '', ?3, ?4, NULL, NULL)",
            params!["id1", "t", "2026-01-01T00:00:00Z", "2026-01-01T00:00:00Z"],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO todo_labels (todoId, label) VALUES (?1, ?2)",
            params!["id1", "work"],
        )
        .unwrap();
        conn.execute("DELETE FROM todos WHERE id = ?1", params!["id1"])
            .unwrap();
        let n: i64 = conn
            .query_row("SELECT COUNT(*) FROM todo_labels", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 0);
    }

    #[test]
    fn creates_the_journal_entries_table_v3_and_records_version_3() {
        let mut conn = make();
        run_migrations(&mut conn).unwrap();
        let names = table_names(&conn);
        assert!(names.contains(&"journal_entries".to_string()));
        assert!(names.contains(&"journal_labels".to_string()));
        let v: i64 = conn
            .query_row(
                "SELECT version FROM migrations WHERE version = 3",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(v, 3);
    }

    #[test]
    fn journal_entries_accepts_a_row_with_optional_null_title() {
        let mut conn = make();
        run_migrations(&mut conn).unwrap();
        conn.execute(
            "INSERT INTO journal_entries (id, title, body, date, createdAt, updatedAt, deletedAt)
             VALUES (?1, NULL, ?2, ?3, ?4, ?5, NULL)",
            params![
                "j1",
                "日记正文",
                "2026-08-04",
                "2026-08-04T10:00:00Z",
                "2026-08-04T10:00:00Z"
            ],
        )
        .unwrap();
        let (title, body, date): (Option<String>, String, String) = conn
            .query_row(
                "SELECT title, body, date FROM journal_entries WHERE id = ?1",
                params!["j1"],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert!(title.is_none());
        assert_eq!(body, "日记正文");
        assert_eq!(date, "2026-08-04");
    }

    #[test]
    fn v4_backfills_pending_todos_sort_order_by_created_at_desc_rank() {
        let conn = make();
        // 只建 v1 schema,插入数据后单独跑 0004,验证回填语义。
        conn.execute_batch(SQL_0001).unwrap();
        conn.execute(
            "INSERT INTO todos (id, title, detail, createdAt, updatedAt, completedAt, deletedAt)
             VALUES ('old', 'old', '', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z', NULL, NULL)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO todos (id, title, detail, createdAt, updatedAt, completedAt, deletedAt)
             VALUES ('new', 'new', '', '2026-02-01T00:00:00Z', '2026-02-01T00:00:00Z', NULL, NULL)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO todos (id, title, detail, createdAt, updatedAt, completedAt, deletedAt)
             VALUES ('done', 'done', '', '2026-03-01T00:00:00Z', '2026-03-01T00:00:00Z', '2026-03-02T00:00:00Z', NULL)",
            [],
        )
        .unwrap();
        conn.execute_batch(SQL_0004).unwrap();
        let order = |id: &str| -> f64 {
            conn.query_row(
                "SELECT sortOrder FROM todos WHERE id = ?1",
                params![id],
                |r| r.get(0),
            )
            .unwrap()
        };
        // 既有展示顺序为 createdAt DESC:new 在顶(1),old 其次(2);已完成不参与。
        assert_eq!(order("new"), 1.0);
        assert_eq!(order("old"), 2.0);
        assert_eq!(order("done"), 0.0);
    }

    #[test]
    fn cascades_journal_delete_to_journal_labels() {
        let mut conn = make();
        run_migrations(&mut conn).unwrap();
        conn.execute(
            "INSERT INTO journal_entries (id, title, body, date, createdAt, updatedAt, deletedAt)
             VALUES (?1, NULL, ?2, ?3, ?4, ?5, NULL)",
            params![
                "j1",
                "b",
                "2026-08-04",
                "2026-08-04T10:00:00Z",
                "2026-08-04T10:00:00Z"
            ],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO journal_labels (journalId, label) VALUES (?1, ?2)",
            params!["j1", "work"],
        )
        .unwrap();
        conn.execute("DELETE FROM journal_entries WHERE id = ?1", params!["j1"])
            .unwrap();
        let n: i64 = conn
            .query_row("SELECT COUNT(*) FROM journal_labels", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 0);
    }

    #[test]
    fn v5_adds_planned_slot_columns_and_index() {
        let mut conn = make();
        run_migrations(&mut conn).unwrap();
        let v: i64 = conn
            .query_row(
                "SELECT version FROM migrations WHERE version = 5",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(v, 5);

        conn.execute(
            "INSERT INTO todos (id, title, detail, createdAt, updatedAt, completedAt, deletedAt)
             VALUES ('s1', 'scheduled', '', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z', NULL, NULL)",
            [],
        )
        .unwrap();
        conn.execute(
            "UPDATE todos SET plannedDate = '2026-11-02', plannedStart = '09:00', plannedEnd = '10:00' WHERE id = 's1'",
            [],
        )
        .unwrap();
        let slot: (Option<String>, Option<String>, Option<String>) = conn
            .query_row(
                "SELECT plannedDate, plannedStart, plannedEnd FROM todos WHERE id = 's1'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(slot.0.as_deref(), Some("2026-11-02"));
        assert_eq!(slot.1.as_deref(), Some("09:00"));
        assert_eq!(slot.2.as_deref(), Some("10:00"));

        let idx: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'index' AND name = 'idx_todos_plannedDate'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(idx, 1);
    }

    #[test]
    fn v6_adds_a_nullable_journal_time_column_without_backfill() {
        let conn = make();
        for sql in [SQL_0001, SQL_0002, SQL_0003, SQL_0004, SQL_0005] {
            conn.execute_batch(sql).unwrap();
        }
        conn.execute(
            "INSERT INTO journal_entries (id, title, body, date, createdAt, updatedAt, deletedAt)
             VALUES ('j1', NULL, 'b', '2026-11-09', '2026-11-09T10:00:00Z', '2026-11-09T10:00:00Z', NULL)",
            [],
        )
        .unwrap();
        conn.execute_batch(SQL_0006).unwrap();

        let time: Option<String> = conn
            .query_row(
                "SELECT time FROM journal_entries WHERE id = 'j1'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(
            time.is_none(),
            "existing entries keep a NULL time (no backfill)"
        );

        conn.execute(
            "UPDATE journal_entries SET time = '14:30' WHERE id = 'j1'",
            [],
        )
        .unwrap();
        let time: String = conn
            .query_row(
                "SELECT time FROM journal_entries WHERE id = 'j1'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(time, "14:30");
    }

    #[test]
    fn records_version_6_as_applied() {
        let mut conn = make();
        run_migrations(&mut conn).unwrap();
        let v: i64 = conn
            .query_row(
                "SELECT version FROM migrations WHERE version = 6",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(v, 6);
        run_migrations(&mut conn).expect("rerun should not error");
    }

    #[test]
    fn v5_migration_is_idempotent_on_rerun() {
        let mut conn = make();
        run_migrations(&mut conn).unwrap();
        run_migrations(&mut conn).expect("rerun should not error");
    }
}
