//! 翻译历史：保存在配置同目录的 `history.json`，最新在前，最多 [`MAX_ENTRIES`] 条。

use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::config::{AppConfig, write_atomic};

pub const MAX_ENTRIES: usize = 200;

/// 旧版本缺少的字段按类型默认值补齐，避免将来加字段导致整份历史无法反序列化。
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

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct History {
    #[serde(default)]
    pub entries: Vec<HistoryEntry>,
}

impl History {
    pub fn path() -> PathBuf {
        AppConfig::path().with_file_name("history.json")
    }

    pub fn load() -> Self {
        let path = Self::path();
        let Ok(text) = std::fs::read_to_string(&path) else {
            return Self::default();
        };
        match serde_json::from_str(&text) {
            Ok(history) => history,
            Err(e) => {
                // 把坏文件改名留存，否则之后任何一次保存都会把它覆盖掉
                let backup = path.with_extension("json.bak");
                let _ = std::fs::rename(&path, &backup);
                eprintln!(
                    "忽略无效历史 {}（已备份到 {}）：{e}",
                    path.display(),
                    backup.display()
                );
                Self::default()
            }
        }
    }

    /// 改动历史前调用：重新读取磁盘上的内容，避免用过期的内存覆盖别处写入的记录。
    pub fn reload(&mut self) {
        self.reload_from(&Self::path());
    }

    fn reload_from(&mut self, path: &std::path::Path) {
        let Ok(text) = std::fs::read_to_string(path) else {
            return;
        };
        if let Ok(loaded) = serde_json::from_str::<History>(&text) {
            self.entries = loaded.entries;
        }
    }

    pub fn save(&self) -> Result<()> {
        write_atomic(
            &Self::path(),
            serde_json::to_string_pretty(self)?.as_bytes(),
        )?;
        Ok(())
    }

    pub fn get(&self, id: u64) -> Option<&HistoryEntry> {
        self.entries.iter().find(|entry| entry.id == id)
    }

    /// 插入一条新记录到最前面。若任意位置已有原文、译文、语言都相同的记录，则移除旧记录，
    /// 相当于刷新为最新（模型字段以本次为准）。
    pub fn push(&mut self, mut entry: HistoryEntry) {
        entry.id = self.next_id();
        let same = |first: &HistoryEntry| {
            first.source_text == entry.source_text
                && first.target_text == entry.target_text
                && first.source_lang == entry.source_lang
                && first.target_lang == entry.target_lang
        };
        if let Some(index) = self.entries.iter().position(same) {
            self.entries.remove(index);
        }
        self.entries.insert(0, entry);
        self.entries.truncate(MAX_ENTRIES);
    }

    pub fn remove(&mut self, id: u64) -> bool {
        let before = self.entries.len();
        self.entries.retain(|entry| entry.id != id);
        before != self.entries.len()
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    fn next_id(&self) -> u64 {
        let mut id = now_millis();
        if let Some(first) = self.entries.first() {
            id = id.max(first.id + 1);
        }
        id
    }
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
            id: 0,
            source_lang: "auto".into(),
            target_lang: "zh".into(),
            model: "deepseek-chat".into(),
            source_text: source.into(),
            target_text: target.into(),
        }
    }

    #[test]
    fn push_puts_newest_first_with_unique_ids() {
        let mut history = History::default();
        history.push(entry("a", "甲"));
        history.push(entry("b", "乙"));
        let ids: Vec<u64> = history.entries.iter().map(|e| e.id).collect();
        assert_eq!(history.entries.len(), 2);
        assert_eq!(history.entries[0].source_text, "b");
        assert_ne!(ids[0], ids[1]);
    }

    #[test]
    fn push_dedupes_identical_entry() {
        let mut history = History::default();
        history.push(entry("a", "甲"));
        history.push(entry("b", "乙"));
        history.push(entry("a", "甲"));
        assert_eq!(history.entries.len(), 2);
        assert_eq!(history.entries[0].source_text, "a");
    }

    #[test]
    fn push_truncates_to_max_entries() {
        let mut history = History::default();
        for i in 0..MAX_ENTRIES + 10 {
            history.push(entry(&format!("text {i}"), "译文"));
        }
        assert_eq!(history.entries.len(), MAX_ENTRIES);
        assert_eq!(
            history.entries[0].source_text,
            format!("text {}", MAX_ENTRIES + 9)
        );
    }

    #[test]
    fn remove_and_clear() {
        let mut history = History::default();
        history.push(entry("a", "甲"));
        let id = history.entries[0].id;
        assert!(history.remove(id));
        assert!(!history.remove(id));
        history.push(entry("b", "乙"));
        history.clear();
        assert!(history.entries.is_empty());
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

    #[test]
    fn reload_picks_up_entries_written_by_another_instance() {
        let path = std::env::temp_dir().join(format!(
            "gpui-translator-history-{}.json",
            std::process::id()
        ));
        let mut on_disk = History::default();
        on_disk.push(entry("a", "甲"));
        std::fs::write(&path, serde_json::to_string(&on_disk).unwrap()).unwrap();

        let mut stale = History::default();
        stale.reload_from(&path);
        assert_eq!(stale.entries.len(), 1);
        assert_eq!(stale.entries[0].source_text, "a");

        let _ = std::fs::remove_file(&path);
    }
}
