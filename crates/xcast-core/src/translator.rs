use crate::{default_db_path, focus::{unix_now, write_json_atomic}};
use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    io::Read,
    path::{Path, PathBuf},
};

pub const MAX_TRANSLATE_INPUT_BYTES: usize = 16 * 1024;
const MAX_TRANSLATION_HISTORY: usize = 100;
const MAX_HISTORY_FILE_BYTES: u64 = 2 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TranslationLanguage {
    pub id: &'static str,
    pub name: &'static str,
    pub native_name: &'static str,
}

pub const TRANSLATION_LANGUAGES: &[TranslationLanguage] = &[
    TranslationLanguage { id: "auto", name: "Auto Detect", native_name: "Auto" },
    TranslationLanguage { id: "en", name: "English", native_name: "English" },
    TranslationLanguage { id: "zh-CN", name: "Chinese (Simplified)", native_name: "简体中文" },
    TranslationLanguage { id: "zh-TW", name: "Chinese (Traditional)", native_name: "繁體中文" },
    TranslationLanguage { id: "ja", name: "Japanese", native_name: "日本語" },
    TranslationLanguage { id: "ko", name: "Korean", native_name: "한국어" },
    TranslationLanguage { id: "es", name: "Spanish", native_name: "Español" },
    TranslationLanguage { id: "fr", name: "French", native_name: "Français" },
    TranslationLanguage { id: "de", name: "German", native_name: "Deutsch" },
    TranslationLanguage { id: "pt", name: "Portuguese", native_name: "Português" },
    TranslationLanguage { id: "ru", name: "Russian", native_name: "Русский" },
    TranslationLanguage { id: "ar", name: "Arabic", native_name: "العربية" },
];

pub fn find_translation_language(id: &str) -> Option<&'static TranslationLanguage> {
    TRANSLATION_LANGUAGES
        .iter()
        .find(|lang| lang.id.eq_ignore_ascii_case(id.trim()))
}

pub fn build_translation_prompt(
    source_lang: &str,
    target_lang: &str,
    text: &str,
) -> Result<String> {
    let trimmed = text.trim();
    ensure!(!trimmed.is_empty(), "Enter text to translate");
    ensure!(
        text.len() <= MAX_TRANSLATE_INPUT_BYTES,
        "Text to translate exceeds 16 KiB limit"
    );
    let source = find_translation_language(source_lang)
        .with_context(|| format!("Unsupported source language: {source_lang}"))?;
    let target = find_translation_language(target_lang)
        .with_context(|| format!("Unsupported target language: {target_lang}"))?;
    if target.id == "auto" {
        bail!("Select an explicit target language");
    }
    if source.id != "auto" && source.id == target.id {
        bail!("Source and target languages must differ");
    }
    let instruction = if source.id == "auto" {
        format!(
            "Detect the source language and translate the text below into {} ({}). Output only the translated text.",
            target.name, target.native_name
        )
    } else {
        format!(
            "Translate the text below from {} ({}) into {} ({}). Output only the translated text.",
            source.name, source.native_name, target.name, target.native_name
        )
    };
    Ok(format!("{instruction}\n\n<source_text>\n{trimmed}\n</source_text>"))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TranslationEntry {
    pub id: String,
    pub source_lang: String,
    pub target_lang: String,
    pub source_text: String,
    pub translated_text: String,
    pub provider_label: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TranslationHistory {
    #[serde(default)]
    pub entries: Vec<TranslationEntry>,
}

impl TranslationHistory {
    pub fn default_path() -> PathBuf {
        default_db_path().with_file_name("translation-history.json")
    }

    pub fn load_from(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let file = std::fs::File::open(path)?;
        let mut bytes = Vec::new();
        file.take(MAX_HISTORY_FILE_BYTES + 1)
            .read_to_end(&mut bytes)?;
        ensure!(
            bytes.len() as u64 <= MAX_HISTORY_FILE_BYTES,
            "Translation history exceeds 2 MiB limit"
        );
        let mut history: Self = serde_json::from_slice(&bytes)?;
        history.entries.truncate(MAX_TRANSLATION_HISTORY);
        Ok(history)
    }

    pub fn save_to(&self, path: &Path) -> Result<()> {
        write_json_atomic(path, self)
    }

    pub fn add(
        &mut self,
        source_lang: &str,
        target_lang: &str,
        source_text: &str,
        translated_text: &str,
        provider_label: &str,
    ) -> TranslationEntry {
        let entry = TranslationEntry {
            id: uuid::Uuid::new_v4().to_string(),
            source_lang: source_lang.to_owned(),
            target_lang: target_lang.to_owned(),
            source_text: source_text.trim().to_owned(),
            translated_text: translated_text.trim().to_owned(),
            provider_label: provider_label.trim().to_owned(),
            created_at: unix_now(),
        };
        self.entries.insert(0, entry.clone());
        self.entries.truncate(MAX_TRANSLATION_HISTORY);
        entry
    }

    pub fn delete(&mut self, id: &str) -> bool {
        let before = self.entries.len();
        self.entries.retain(|entry| entry.id != id);
        self.entries.len() != before
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    pub fn list(&self) -> &[TranslationEntry] {
        &self.entries
    }
}

#[cfg(feature = "ai")]
pub fn translate_with_settings(
    settings: &crate::ai::Settings,
    source_lang: &str,
    target_lang: &str,
    text: &str,
) -> Result<String> {
    let prompt = build_translation_prompt(source_lang, target_lang, text)?;
    let history = [crate::ai_history::Message {
        role: "user".into(),
        content: prompt,
    }];
    let options = crate::ai::RunOptions {
        system_instructions: Some(
            "You are a precise translator. Preserve meaning, formatting, and tone. Output only the translated result without preamble.".into(),
        ),
        allow_web_fetch: false,
        ..Default::default()
    };
    let labels = crate::ai::RunLabels {
        shared_sources: "Shared context",
        read_only_tool: "Read-only tool",
    };
    let mut translated = String::new();
    crate::ai::run_with_options(
        settings,
        &history,
        &[],
        false,
        &options,
        &labels,
        || true,
        |chunk| {
            translated.push_str(chunk);
            Ok(())
        },
    )?;
    Ok(translated.trim().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prompt_builder_validates_languages_and_size() {
        let prompt = build_translation_prompt("auto", "ja", "Hello world").unwrap();
        assert!(prompt.contains("Japanese"));
        assert!(prompt.contains("Hello world"));

        assert!(build_translation_prompt("en", "auto", "Hello").is_err());
        assert!(build_translation_prompt("en", "en", "Hello").is_err());
        assert!(build_translation_prompt("xx", "en", "Hello").is_err());
        assert!(build_translation_prompt("auto", "en", "   ").is_err());
        let huge = "a".repeat(MAX_TRANSLATE_INPUT_BYTES + 1);
        assert!(build_translation_prompt("auto", "en", &huge).is_err());
    }

    #[test]
    fn history_enforces_cap_and_atomic_private_persistence() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("translation-history.json");
        let mut history = TranslationHistory::default();
        for idx in 0..(MAX_TRANSLATION_HISTORY + 15) {
            history.add("en", "zh-CN", &format!("hello {idx}"), &format!("你好 {idx}"), "OpenAI");
        }
        assert_eq!(history.list().len(), MAX_TRANSLATION_HISTORY);
        let newest_id = history.list()[0].id.clone();
        history.save_to(&path)?;

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path)?.permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }

        let mut loaded = TranslationHistory::load_from(&path)?;
        assert_eq!(loaded.list().len(), MAX_TRANSLATION_HISTORY);
        assert!(loaded.delete(&newest_id));
        assert_eq!(loaded.list().len(), MAX_TRANSLATION_HISTORY - 1);
        loaded.clear();
        assert!(loaded.list().is_empty());
        Ok(())
    }
}
