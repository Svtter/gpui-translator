use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// 旧版本配置文件缺少的字段按 [`AppConfig::default`] 补齐。
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub api_key: String,
    pub base_url: String,
    pub model: String,
    pub source_lang: String,
    pub target_lang: String,
    pub always_on_top: bool,
    pub compact: bool,
    pub history_open: bool,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            api_key: std::env::var("DEEPSEEK_API_KEY").unwrap_or_default(),
            base_url: "https://api.deepseek.com".into(),
            model: "deepseek-chat".into(),
            source_lang: "auto".into(),
            target_lang: "zh".into(),
            always_on_top: false,
            compact: false,
            history_open: false,
        }
    }
}

impl AppConfig {
    pub fn path() -> PathBuf {
        dirs::config_dir()
            .unwrap_or_else(std::env::temp_dir)
            .join("gpui-translator")
            .join("config.json")
    }

    pub fn load() -> Self {
        let path = Self::path();
        let Ok(text) = std::fs::read_to_string(&path) else {
            return Self::default();
        };
        serde_json::from_str(&text).unwrap_or_else(|e| {
            eprintln!("忽略无效配置 {}：{e}", path.display());
            Self::default()
        })
    }

    pub fn save(&self) -> Result<()> {
        write_atomic(
            &Self::path(),
            serde_json::to_string_pretty(self)?.as_bytes(),
        )?;
        Ok(())
    }
}

/// 先写临时文件再重命名覆盖，避免写到一半崩溃留下截断的 JSON。
pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Language {
    pub code: &'static str,
    pub name: &'static str,
}

pub const AUTO: Language = Language {
    code: "auto",
    name: "自动检测",
};

pub const LANGUAGES: &[Language] = &[
    Language {
        code: "zh",
        name: "中文",
    },
    Language {
        code: "zh-TW",
        name: "繁體中文",
    },
    Language {
        code: "en",
        name: "English",
    },
    Language {
        code: "ja",
        name: "日本語",
    },
    Language {
        code: "ko",
        name: "한국어",
    },
    Language {
        code: "fr",
        name: "Français",
    },
    Language {
        code: "de",
        name: "Deutsch",
    },
    Language {
        code: "es",
        name: "Español",
    },
    Language {
        code: "pt",
        name: "Português",
    },
    Language {
        code: "it",
        name: "Italiano",
    },
    Language {
        code: "ru",
        name: "Русский",
    },
    Language {
        code: "ar",
        name: "العربية",
    },
    Language {
        code: "th",
        name: "ไทย",
    },
    Language {
        code: "vi",
        name: "Tiếng Việt",
    },
];

pub const MODELS: &[&str] = &["deepseek-chat", "deepseek-reasoner"];

pub fn language_by_code(code: &str) -> Option<Language> {
    if code == AUTO.code {
        return Some(AUTO);
    }
    LANGUAGES.iter().copied().find(|l| l.code == code)
}

pub fn language_by_name(name: &str) -> Option<Language> {
    if name == AUTO.name {
        return Some(AUTO);
    }
    LANGUAGES.iter().copied().find(|l| l.name == name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_config_without_new_fields_gets_defaults() {
        let config: AppConfig = serde_json::from_str(
            r#"{"api_key":"sk-x","base_url":"https://api.deepseek.com","model":"deepseek-chat","source_lang":"auto","target_lang":"zh"}"#,
        )
        .unwrap();
        assert_eq!(config.api_key, "sk-x");
        assert_eq!(config.target_lang, "zh");
        assert!(!config.always_on_top);
        assert!(!config.compact);
        assert!(!config.history_open);
    }

    #[test]
    fn missing_fields_fall_back_to_app_defaults() {
        let config: AppConfig = serde_json::from_str(r#"{"api_key":"sk-x"}"#).unwrap();
        assert_eq!(config.base_url, "https://api.deepseek.com");
        assert_eq!(config.model, "deepseek-chat");
        assert_eq!(config.source_lang, "auto");
        assert_eq!(config.target_lang, "zh");
    }
}
