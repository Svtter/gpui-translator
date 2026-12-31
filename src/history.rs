//! 翻译历史：保存在配置同目录的 `history.db`（SQLite），最新在前，最多 [`MAX_ENTRIES`] 条。
//! 0.2.0 使用 `history.json`，首次启动时自动导入并改名留存。

use anyhow::{Context as _, Result};
use rusqlite::{Connection, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::config::AppConfig;

pub const MAX_ENTRIES: usize = 200;

const SELECT_ENTRIES: &str = "SELECT id, source_lang, target_lang, model, source_text, target_text \
     FROM history ORDER BY id DESC LIMIT ?";

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HistoryEntry {
    /// 创建时间（Unix 毫秒），同时作为唯一标识。
    pub id: u64,
    pub source_lang: String,
    pub target_lang: String,
    pub model: String,
    pub source_text: String,
    pub target_text: String,
}

/// 0.2.0 的 JSON 存储格式，仅用于一次性迁移。
#[derive(Debug, Default, Deserialize)]
struct LegacyHistory {
    #[serde(default)]
    entries: Vec<HistoryEntry>,
}

pub struct History {
    conn: Connection,
    /// 内存中用于渲染的列表，每次改动后从数据库重新读取。
    pub entries: Vec<HistoryEntry>,
}

impl std::fmt::Debug for History {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("History")
            .field("entries", &self.entries)
            .finish()
    }
}

impl History {
    pub fn path() -> PathBuf {
        AppConfig::path().with_file_name("history.db")
    }

    fn legacy_path() -> PathBuf {
        AppConfig::path().with_file_name("history.json")
    }

    /// 打开默认位置的数据库。只有持久化库打开成功才导入旧版 JSON：退回内存库时导入的话，
    /// 数据只在本次运行的内存里，旧文件却被改名，下次永远不会再自动导入。
    pub fn open_default() -> Self {
        match Self::open(&Self::path()) {
            Ok(mut history) => {
                history.import_legacy_json_from(&Self::legacy_path());
                history
            }
            Err(err) => {
                eprintln!("打开历史数据库失败，本次运行的历史不会保存：{err:#}");
                Self::open_in_memory()
            }
        }
    }

    pub fn open(path: &Path) -> Result<Self> {
        let conn = Connection::open(path).with_context(|| format!("打开 {}", path.display()))?;
        Self::init(conn).with_context(|| format!("初始化 {}", path.display()))
    }

    pub fn open_in_memory() -> Self {
        Self::init(Connection::open_in_memory().expect("open in-memory sqlite"))
            .expect("init in-memory sqlite")
    }

    fn init(conn: Connection) -> Result<Self> {
        conn.busy_timeout(Duration::from_secs(5))?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS history (
                id INTEGER PRIMARY KEY,
                source_lang TEXT NOT NULL,
                target_lang TEXT NOT NULL,
                model TEXT NOT NULL,
                source_text TEXT NOT NULL,
                target_text TEXT NOT NULL
            )",
        )?;
        let mut history = Self {
            conn,
            entries: Vec::new(),
        };
        history.reload()?;
        Ok(history)
    }

    pub fn get(&self, id: u64) -> Option<&HistoryEntry> {
        self.entries.iter().find(|entry| entry.id == id)
    }

    /// 从数据库重新读取列表。
    pub fn reload(&mut self) -> Result<()> {
        let mut stmt = self.conn.prepare(SELECT_ENTRIES)?;
        let rows = stmt.query_map([MAX_ENTRIES as i64], row_to_entry)?;
        self.entries = rows.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(())
    }

    /// 插入一条新记录。若已有原文、译文、语言都相同的记录，则移除旧记录，
    /// 相当于刷新为最新（模型字段以本次为准）；超出上限的旧记录一并清理。
    pub fn push(&mut self, entry: HistoryEntry) -> Result<()> {
        self.insert(entry, false)?;
        self.reload()
    }

    /// `keep_id` 为 true 时保留传入的 id（用于迁移旧记录，保住原始时间）；为 0 时仍重新分配。
    /// id 在写事务内分配，多个进程同时写入时由数据库串行化，不会撞主键。
    fn insert(&mut self, mut entry: HistoryEntry, keep_id: bool) -> Result<()> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute(
            "DELETE FROM history WHERE source_text = ?1 AND target_text = ?2 \
             AND source_lang = ?3 AND target_lang = ?4",
            params![
                entry.source_text,
                entry.target_text,
                entry.source_lang,
                entry.target_lang
            ],
        )?;
        if !keep_id || entry.id == 0 {
            let max_id: i64 =
                tx.query_row("SELECT COALESCE(MAX(id), 0) FROM history", [], |row| {
                    row.get(0)
                })?;
            entry.id = now_millis().max(max_id.max(0) as u64 + 1);
        }
        tx.execute(
            "INSERT INTO history (id, source_lang, target_lang, model, source_text, target_text) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                entry.id as i64,
                entry.source_lang,
                entry.target_lang,
                entry.model,
                entry.source_text,
                entry.target_text
            ],
        )?;
        tx.execute(
            "DELETE FROM history WHERE id NOT IN \
             (SELECT id FROM history ORDER BY id DESC LIMIT ?1)",
            [MAX_ENTRIES as i64],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// 删除一条记录，返回是否存在。
    pub fn remove(&mut self, id: u64) -> Result<bool> {
        let removed = self
            .conn
            .execute("DELETE FROM history WHERE id = ?1", [id as i64])?
            > 0;
        self.reload()?;
        Ok(removed)
    }

    pub fn clear(&mut self) -> Result<()> {
        self.conn.execute("DELETE FROM history", [])?;
        self.reload()
    }

    /// 导入 0.2.0 的 `history.json`，保留原始时间戳。全部写入成功才改名留存；有任何失败则
    /// 保留原文件，下次启动重试（内容相同的记录会先被删掉再插入，重试幂等）。
    fn import_legacy_json_from(&mut self, path: &Path) {
        let Ok(text) = std::fs::read_to_string(path) else {
            return;
        };
        match serde_json::from_str::<LegacyHistory>(&text) {
            Ok(legacy) => {
                let mut entries = legacy.entries;
                entries.sort_by_key(|entry| entry.id);
                let mut failed = false;
                for entry in &entries {
                    if let Err(err) = self.insert(entry.clone(), true) {
                        failed = true;
                        eprintln!("导入历史记录失败：{err:#}");
                    }
                }
                if failed {
                    eprintln!("部分记录导入失败，保留 {} 以便下次重试", path.display());
                    return;
                }
                if let Err(err) = self.reload() {
                    eprintln!("读取导入后的历史失败：{err:#}");
                }
            }
            Err(err) => eprintln!("忽略无效的旧版历史 {}：{err}", path.display()),
        }
        let backup = path.with_extension("json.migrated");
        if let Err(err) = std::fs::rename(path, &backup) {
            eprintln!("旧版历史改名失败 {}：{err}", backup.display());
        }
    }
}

fn row_to_entry(row: &rusqlite::Row<'_>) -> rusqlite::Result<HistoryEntry> {
    Ok(HistoryEntry {
        id: row.get::<_, i64>(0)? as u64,
        source_lang: row.get(1)?,
        target_lang: row.get(2)?,
        model: row.get(3)?,
        source_text: row.get(4)?,
        target_text: row.get(5)?,
    })
}

pub fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// 相对时间：刚刚 / N 分钟前 / N 小时前 / 昨天 / N 天前。
pub fn relative_time(millis: u64, now: u64) -> String {
    match now.saturating_sub(millis) / 1000 {
        0..=59 => "刚刚".into(),
        seconds @ 60..=3599 => format!("{} 分钟前", seconds / 60),
        seconds @ 3600..=86399 => format!("{} 小时前", seconds / 3600),
        86_400..=172_799 => "昨天".into(),
        seconds => format!("{} 天前", seconds / 86_400),
    }
}

/// 历史列表用的单行摘要：连续空白折叠为一个空格，超过 `max_chars` 个字符（含省略号）时截断。
pub fn preview(text: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    let mut out = String::new();
    let mut len = 0;
    let mut pending_space = false;
    for ch in text.chars() {
        if ch.is_whitespace() {
            pending_space |= len > 0;
            continue;
        }
        if pending_space {
            out.push(' ');
            len += 1;
            pending_space = false;
        }
        out.push(ch);
        len += 1;
        if len > max_chars {
            break;
        }
    }
    if len > max_chars {
        out = out.chars().take(max_chars - 1).collect();
        while out.ends_with(' ') {
            out.pop();
        }
        out.push('…');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(source: &str, target: &str) -> HistoryEntry {
        HistoryEntry {
            source_lang: "auto".into(),
            target_lang: "zh".into(),
            model: "deepseek-chat".into(),
            source_text: source.into(),
            target_text: target.into(),
            ..Default::default()
        }
    }

    fn temp_path(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("gpui-translator-{name}-{}.db", std::process::id()))
    }

    /// 一并清理 WAL 模式留下的 -wal / -shm 文件。
    fn remove_db(path: &Path) {
        for suffix in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
        }
    }

    #[test]
    fn push_puts_newest_first_with_unique_ids() {
        let mut history = History::open_in_memory();
        history.push(entry("a", "甲")).unwrap();
        history.push(entry("b", "乙")).unwrap();
        let ids: Vec<u64> = history.entries.iter().map(|e| e.id).collect();
        assert_eq!(history.entries.len(), 2);
        assert_eq!(history.entries[0].source_text, "b");
        assert_ne!(ids[0], ids[1]);
    }

    #[test]
    fn push_dedupes_identical_entry() {
        let mut history = History::open_in_memory();
        history.push(entry("a", "甲")).unwrap();
        history.push(entry("b", "乙")).unwrap();
        history.push(entry("a", "甲")).unwrap();
        assert_eq!(history.entries.len(), 2);
        assert_eq!(history.entries[0].source_text, "a");
    }

    #[test]
    fn push_truncates_to_max_entries() {
        let mut history = History::open_in_memory();
        for i in 0..MAX_ENTRIES + 10 {
            history.push(entry(&format!("text {i}"), "译文")).unwrap();
        }
        assert_eq!(history.entries.len(), MAX_ENTRIES);
        assert_eq!(
            history.entries[0].source_text,
            format!("text {}", MAX_ENTRIES + 9)
        );
    }

    #[test]
    fn remove_and_clear() {
        let mut history = History::open_in_memory();
        history.push(entry("a", "甲")).unwrap();
        let id = history.entries[0].id;
        assert!(history.remove(id).unwrap());
        assert!(!history.remove(id).unwrap());
        history.push(entry("b", "乙")).unwrap();
        history.clear().unwrap();
        assert!(history.entries.is_empty());
    }

    #[test]
    fn persists_across_reopen() {
        let path = temp_path("persist");
        remove_db(&path);
        let mut history = History::open(&path).unwrap();
        history.push(entry("a", "甲")).unwrap();
        let reopened = History::open(&path).unwrap();
        assert_eq!(reopened.entries.len(), 1);
        assert_eq!(reopened.entries[0].source_text, "a");
        remove_db(&path);
    }

    /// 两个实例各开一个连接写同一个文件：互相 reload 都能看到对方的记录，id 不冲突。
    #[test]
    fn two_connections_on_the_same_file_share_entries() {
        let path = temp_path("concurrent");
        remove_db(&path);
        let mut a = History::open(&path).unwrap();
        let mut b = History::open(&path).unwrap();

        a.push(entry("a", "甲")).unwrap();
        assert!(b.entries.is_empty(), "B 未重新读取前不应看到 A 的记录");
        b.reload().unwrap();
        assert_eq!(b.entries.len(), 1);

        b.push(entry("b", "乙")).unwrap();
        a.reload().unwrap();
        assert_eq!(a.entries.len(), 2);
        let ids: Vec<u64> = a.entries.iter().map(|e| e.id).collect();
        assert_ne!(ids[0], ids[1]);
        remove_db(&path);
    }

    #[test]
    fn imports_legacy_json_once_and_renames_it() {
        let dir = temp_path("legacy");
        remove_db(&dir);
        let db = dir.with_extension("db");
        let legacy = dir.with_extension("json");
        let migrated = dir.with_extension("json.migrated");
        std::fs::write(
            &legacy,
            r#"{"entries":[{"id":1700000000000,"source_lang":"auto","target_lang":"zh","model":"deepseek-chat","source_text":"hello","target_text":"你好"}]}"#,
        )
        .unwrap();

        let mut history = History::open(&db).unwrap();
        history.import_legacy_json_from(&legacy);
        assert_eq!(history.entries.len(), 1);
        assert_eq!(history.entries[0].source_text, "hello");
        assert_eq!(
            history.entries[0].id, 1_700_000_000_000,
            "迁移应保留原始时间戳"
        );
        assert!(!legacy.exists());
        assert!(migrated.exists());

        remove_db(&db);
        let _ = std::fs::remove_file(migrated);
    }

    #[test]
    fn import_keeps_legacy_file_when_writes_fail() {
        let dir = temp_path("legacy-retry");
        remove_db(&dir);
        let db = dir.with_extension("db");
        let legacy = dir.with_extension("json");
        let migrated = dir.with_extension("json.migrated");
        std::fs::write(
            &legacy,
            r#"{"entries":[{"id":1,"source_lang":"auto","target_lang":"zh","model":"deepseek-chat","source_text":"hello","target_text":"你好"}]}"#,
        )
        .unwrap();

        let mut history = History::open(&db).unwrap();
        // 让写入失败：删掉表
        history.conn.execute_batch("DROP TABLE history").unwrap();
        history.import_legacy_json_from(&legacy);
        assert!(legacy.exists(), "写入失败时必须保留旧文件以便重试");
        assert!(!migrated.exists());

        remove_db(&db);
        let _ = std::fs::remove_file(legacy);
    }

    #[test]
    fn relative_time_buckets() {
        let now = 10_000_000_000;
        assert_eq!(relative_time(now, now), "刚刚");
        assert_eq!(relative_time(now - 5 * 60_000, now), "5 分钟前");
        assert_eq!(relative_time(now - 3 * 3_600_000, now), "3 小时前");
        assert_eq!(relative_time(now - 86_400_000, now), "昨天");
        assert_eq!(relative_time(now - 3 * 86_400_000, now), "3 天前");
    }

    #[test]
    fn preview_flattens_whitespace_and_truncates_by_chars() {
        assert_eq!(preview("  hello\n\nworld  ", 20), "hello world");
        assert_eq!(preview("hello world", 5), "hell…");
        assert_eq!(preview("中文翻译测试文本", 4), "中文翻…");
        assert_eq!(preview("", 10), "");
    }
}
