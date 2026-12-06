//! settings 仓库,逐条翻译 `src/main/settings.ts`。
//!
//! 仓储层取 `&Connection` 参数(不自行锁全局);命令层在 `lib.rs` 锁全局后传入,
//! 以避免 Tauri 命令层与仓储层重入同一 `Mutex`(rusqlite `Mutex` 不可重入)。
//!
//! 本切片未引入 `serde`/`SettingsKey` 枚举 —— 当前命令入参用 `String` 键即可,
//! 避免引入非必要依赖;待切片2 与前端契约确定后再补 `serde` enum。

use rusqlite::{params, Connection};

/// 键名常量(对齐 TS `SettingsKey = keyof Settings`;renderer 侧 exportDir/draft 以
/// 字符串字面量读写,此处只保留 Rust 侧用到的键)。
pub const KEY_SHORTCUT: &str = "shortcut";
pub const KEY_MAIN_SHORTCUT: &str = "mainShortcut";
pub const KEY_IDLE_THRESHOLD_SEC: &str = "idleThresholdSec";
pub const KEY_MIN_SEGMENT_SEC: &str = "minSegmentSec";
pub const KEY_EXPORT_DIR: &str = "exportDir";
/// 追踪心跳:每轮 idle poll 写入最后活跃时刻,供启动时给异常退出遗留的开放段封口。
/// 仅内部使用,不在设置页暴露。
pub const KEY_TRACKER_HEARTBEAT: &str = "trackerHeartbeat";
pub const KEY_SHORTCUT_ERROR: &str = "shortcutError";
pub const KEY_MAIN_SHORTCUT_ERROR: &str = "mainShortcutError";
/// 自启动键:不落 DB 表(注册表 HKCU Run 为唯一事实源),入库特判直读插件状态。
pub const KEY_AUTOSTART: &str = "autostart";
/// 活动记录功能开关("true" 默认 / "false" 关闭)。关闭后 tracker 不再写入片段,
/// UI 隐藏「时间」页签与实际轨等入口。
pub const KEY_ACTIVITY_ENABLED: &str = "activityEnabled";
/// 更新子系统键(单源;`update.rs` 经 `use crate::settings::*` 引用,renderer 侧键名由
/// `tests/fixtures/update-state.json` 的 `settingsKeys` 与 TS `UPDATE_SETTINGS_KEYS` 对拍)。
pub const KEY_AUTO_UPDATE_CHECK: &str = "autoUpdateCheck";
pub const KEY_UPDATE_SKIP_CERT_CHECK: &str = "updateSkipCertCheck";
pub const KEY_NOTIFIED_SHA: &str = "updateNotifiedSha";
pub const KEY_LAST_CHECK: &str = "lastUpdateCheck";
/// 上次更新失败的简述(`[本地时间] 原因`,update.rs 写入,设置页只读展示);成功检查后清空。
/// 使自动检查失败也跨重启可见——排查入口不依赖状态机重启清零。
pub const KEY_LAST_ERROR: &str = "lastUpdateError";

/// 默认值表(对齐 TS `DEFAULTS`。TS 中 `shortcutError: null`,`getDefault` 把 null/undefined
/// 归一为空串;此处直接给空串)。
fn default_for(key: &str) -> String {
    match key {
        KEY_AUTO_UPDATE_CHECK => "true".to_string(),
        // 活动记录默认开启:旧数据无此键时保持既有行为。
        KEY_ACTIVITY_ENABLED => "true".to_string(),
        // 证书校验默认开启(仅设为 "true" 才绕过),避免默认行为变不安全。
        KEY_UPDATE_SKIP_CERT_CHECK => "false".to_string(),
        "shortcut" => "Ctrl+Shift+Space".to_string(),
        "mainShortcut" => "Ctrl+Shift+M".to_string(),
        KEY_EXPORT_DIR => String::new(),
        "draft" => String::new(),
        "idleThresholdSec" => "300".to_string(),
        "minSegmentSec" => "60".to_string(),
        KEY_TRACKER_HEARTBEAT => String::new(),
        "shortcutError" => String::new(),
        "mainShortcutError" => String::new(),
        _ => String::new(),
    }
}

/// `getSetting(key) -> string | null`:查无返 None。
pub fn get(conn: &Connection, key: &str) -> Option<String> {
    conn.query_row(
        "SELECT value FROM settings WHERE key = ?1",
        params![key],
        |r| r.get::<_, String>(0),
    )
    .ok()
}

/// `setSetting(key, value)`:upsert。
pub fn set(conn: &Connection, key: &str, value: &str) -> Result<(), rusqlite::Error> {
    conn.execute(
        "INSERT INTO settings (key, value) VALUES (?1, ?2) \
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )?;
    Ok(())
}

/// `getSettingWithDefault(key)`:get ?? default。
pub fn get_with_default(conn: &Connection, key: &str) -> String {
    get(conn, key).unwrap_or_else(|| default_for(key))
}

/// 活动记录是否启用:只有显式存 "false" 才算关闭,其余(缺省/异常值)按开启处理。
pub fn activity_enabled(conn: &Connection) -> bool {
    get_with_default(conn, KEY_ACTIVITY_ENABLED) != "false"
}

/// `getAllSettings()`:取全表 key/value,以 `Vec<(String,String)>` 返回。
pub fn get_all(conn: &Connection) -> rusqlite::Result<Vec<(String, String)>> {
    let mut stmt = conn.prepare("SELECT key, value FROM settings")?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
    rows.collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::migrations::run_migrations;
    use rusqlite::Connection;

    // 等价 better-sqlite3 默认 `foreign_keys = ON`;用例各自持有**局部** `Connection`,
    // 不经全局 `db::DB`,避免 cargo test 多线程并行下共享单例的竞态数据污染。
    fn make() -> Connection {
        let mut conn = Connection::open_in_memory().unwrap();
        let _ = conn.pragma_update(None, "foreign_keys", "ON");
        run_migrations(&mut conn).unwrap();
        conn
    }

    #[test]
    fn returns_none_for_unset_key() {
        let conn = make();
        assert_eq!(get(&conn, "shortcut"), None);
    }

    #[test]
    fn writes_and_reads_back_a_value() {
        let conn = make();
        set(&conn, "shortcut", "Alt+Space").unwrap();
        assert_eq!(get(&conn, "shortcut"), Some("Alt+Space".to_string()));
    }

    #[test]
    fn upserts_on_conflict() {
        let conn = make();
        set(&conn, "exportDir", "/a").unwrap();
        set(&conn, "exportDir", "/b").unwrap();
        assert_eq!(get(&conn, "exportDir"), Some("/b".to_string()));
    }

    #[test]
    fn returns_default_when_unset_via_getting_with_default() {
        let conn = make();
        assert_eq!(get_with_default(&conn, "shortcut"), "Ctrl+Shift+Space");
        assert_eq!(get_with_default(&conn, "mainShortcut"), "Ctrl+Shift+M");
    }

    #[test]
    fn overrides_default_once_set() {
        let conn = make();
        set(&conn, "shortcut", "Ctrl+K").unwrap();
        assert_eq!(get_with_default(&conn, "shortcut"), "Ctrl+K");
    }

    #[test]
    fn activity_is_enabled_by_default_and_can_be_disabled() {
        let conn = make();
        assert!(activity_enabled(&conn));
        set(&conn, KEY_ACTIVITY_ENABLED, "false").unwrap();
        assert!(!activity_enabled(&conn));
        set(&conn, KEY_ACTIVITY_ENABLED, "true").unwrap();
        assert!(activity_enabled(&conn));
    }

    #[test]
    fn get_all_returns_empty_when_nothing_set() {
        let conn = make();
        assert!(get_all(&conn).unwrap().is_empty());
    }

    #[test]
    fn get_all_returns_all_set_keys() {
        let conn = make();
        set(&conn, "shortcut", "Ctrl+K").unwrap();
        set(&conn, "exportDir", "/x").unwrap();
        let all = get_all(&conn).unwrap();
        assert_eq!(all.len(), 2);
        let map: std::collections::HashMap<String, String> = all.into_iter().collect();
        assert_eq!(map.get("shortcut"), Some(&"Ctrl+K".to_string()));
        assert_eq!(map.get("exportDir"), Some(&"/x".to_string()));
    }
}
