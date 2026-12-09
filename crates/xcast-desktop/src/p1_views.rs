use crate::{
    app_uninstall,
    browser_data::{BrowserBookmark, BrowserTab},
    color_picker::SavedColor,
    hyper_key::HyperKeyConfig,
    i18n,
    native_apple::{
        AppleNoteRecord, AudioDevice, AudioInputDevice, CalendarEventRecord, CameraDevice,
        CameraPreferences, ContactRecord, MenuItemRecord, ReminderRecord,
    },
    processes::ProcessRecord,
    screenshots::ScreenshotEntry,
    shortcuts::ShortcutEntry,
};
use serde_json::{json, Value};
use std::collections::HashMap;
use xcast_core::{
    ai_cli_providers::CliProviderStatus,
    auto_quit::AutoQuitConfig,
    calculator_online::OnlineCalculatorSettings,
    dictation::{DictationHistory, DictationSettings, DictationStyle},
    quicklink_library::QuicklinkPreset,
    translator::{
        detect_zh_en, find_translation_language, format_blockquote_markdown,
        format_markdown_preserving_linebreaks, TranslationEntry, ZhEnDetection,
        BIDIRECTIONAL_ZH_EN_ID, BIDIRECTIONAL_ZH_EN_LANGUAGE, TRANSLATION_LANGUAGES,
        TRANSLATION_TARGET_LANGUAGES,
    },
    BackupScheduleConfig, BackupScheduleFrequency, Entry,
};

pub fn translator_actions(
    source_lang: &str,
    target_lang: &str,
    input_text: &str,
    pending_choice: Option<ZhEnDetection>,
) -> Vec<Value> {
    if pending_choice.is_some() {
        return vec![
            json!({"id": "translate-to-en", "title": i18n::text("Translate to English")}),
            json!({"id": "translate-to-zh", "title": i18n::text("Translate to Chinese")}),
            json!({"id": "use-selection", "title": i18n::text("Use Selected Text")}),
            json!({"id": "swap", "title": i18n::text("Swap Languages")}),
            json!({"id": "copy", "title": i18n::text("Copy Translation")}),
            json!({"id": "history", "title": i18n::text("Translation History")}),
        ];
    }
    let primary_title = if target_lang == BIDIRECTIONAL_ZH_EN_ID
        && source_lang == "auto"
        && !input_text.trim().is_empty()
    {
        match detect_zh_en(input_text) {
            ZhEnDetection::Chinese => i18n::text("Translate to English"),
            ZhEnDetection::English => i18n::text("Translate to Chinese"),
            ZhEnDetection::Mixed | ZhEnDetection::Unknown => i18n::text("Translate"),
        }
    } else {
        i18n::text("Translate")
    };
    vec![
        json!({"id": "translate", "title": primary_title}),
        json!({"id": "use-selection", "title": i18n::text("Use Selected Text")}),
        json!({"id": "swap", "title": i18n::text("Swap Languages")}),
        json!({"id": "copy", "title": i18n::text("Copy Translation")}),
        json!({"id": "history", "title": i18n::text("Translation History")}),
    ]
}

pub fn translator_result_description(
    source_lang: &str,
    target_lang: &str,
    input_text: &str,
    result_text: &str,
    pending_choice: Option<ZhEnDetection>,
) -> (String, String) {
    match pending_choice {
        Some(ZhEnDetection::Mixed) => (
            i18n::text("Choose Translation Direction"),
            i18n::text("Both Chinese and English were detected. Choose Translate to English or Translate to Chinese."),
        ),
        Some(ZhEnDetection::Unknown) => (
            i18n::text("Choose Translation Direction"),
            i18n::text("Could not detect Chinese or English. Choose Translate to English or Translate to Chinese."),
        ),
        Some(ZhEnDetection::Chinese | ZhEnDetection::English) | None if !result_text.is_empty() => {
            (i18n::text("Translation"), result_text.to_owned())
        }
        None if target_lang == BIDIRECTIONAL_ZH_EN_ID
            && source_lang == "auto"
            && !input_text.trim().is_empty() =>
        {
            match detect_zh_en(input_text) {
                ZhEnDetection::Chinese => (
                    i18n::text("Translation"),
                    i18n::text("Detected Chinese → English. Press ⌘↵ or choose Translate."),
                ),
                ZhEnDetection::English => (
                    i18n::text("Translation"),
                    i18n::text("Detected English → Chinese. Press ⌘↵ or choose Translate."),
                ),
                ZhEnDetection::Mixed => (
                    i18n::text("Choose Translation Direction"),
                    i18n::text("Both Chinese and English detected. Press ⌘↵ to choose English or Chinese."),
                ),
                ZhEnDetection::Unknown => (
                    i18n::text("Choose Translation Direction"),
                    i18n::text("Could not detect Chinese or English. Press ⌘↵ to choose target language."),
                ),
            }
        }
        _ => (
            i18n::text("Translation"),
            i18n::text("Press ⌘↵ or choose Translate to run using your active local/BYOK AI profile"),
        ),
    }
}

pub fn translator_form(
    source_lang: &str,
    target_lang: &str,
    input_text: &str,
    result_text: &str,
    pending_choice: Option<ZhEnDetection>,
) -> Value {
    let options: Vec<Value> = TRANSLATION_LANGUAGES
        .iter()
        .map(|l| json!({"value": l.id, "title": format!("{} ({})", i18n::text(l.name), l.native_name)}))
        .collect();
    let target_options: Vec<Value> = TRANSLATION_TARGET_LANGUAGES
        .iter()
        .map(|l| json!({"value": l.id, "title": format!("{} ({})", i18n::text(l.name), l.native_name)}))
        .collect();
    let (desc_title, desc_text) = translator_result_description(
        source_lang,
        target_lang,
        input_text,
        result_text,
        pending_choice,
    );
    let actions = translator_actions(source_lang, target_lang, input_text, pending_choice);
    json!({
        "kind": "form",
        "xcastLocalSettings": true,
        "xcastTranslationManual": true,
        "fields": [
            {"id": "source", "kind": "dropdown", "title": i18n::text("Source Language"), "value": source_lang, "options": options},
            {"id": "target", "kind": "dropdown", "title": i18n::text("Target Language"), "value": target_lang, "options": target_options},
            {"id": "text", "kind": "textarea", "title": i18n::text("Text"), "value": input_text, "placeholder": i18n::text("Enter text to translate with your AI provider")},
            {"kind": "description", "title": desc_title, "text": desc_text}
        ],
        "actions": actions
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TranslatorPageState {
    Capturing,
    AccessibilityRequired,
    NoSelection,
    NeedsChoice(ZhEnDetection),
    Translating,
    Done,
    Error(String),
}

fn language_display_name(id: &str) -> String {
    if id.trim().eq_ignore_ascii_case(BIDIRECTIONAL_ZH_EN_ID) {
        return format!(
            "{} ({})",
            i18n::text(BIDIRECTIONAL_ZH_EN_LANGUAGE.name),
            BIDIRECTIONAL_ZH_EN_LANGUAGE.native_name
        );
    }
    if let Some(lang) = find_translation_language(id) {
        let localized = i18n::text(lang.name);
        if localized == lang.native_name {
            return localized;
        }
        return format!("{localized} ({})", lang.native_name);
    }
    id.to_owned()
}

pub fn short_language_name(id: &str) -> String {
    let trimmed = id.trim();
    if trimmed.eq_ignore_ascii_case(BIDIRECTIONAL_ZH_EN_ID) {
        return i18n::text("Chinese ↔ English");
    }
    if let Some(lang) = find_translation_language(trimmed) {
        return lang.native_name.to_owned();
    }
    id.to_owned()
}

pub fn translator_result_view(
    source_lang: &str,
    target_lang: &str,
    source_text: &str,
    translated_text: &str,
    provider_label: &str,
    state: &TranslatorPageState,
    segment_progress: Option<(usize, usize)>,
) -> Value {
    let original_section = if source_text.trim().is_empty() {
        String::new()
    } else {
        format!(
            "\n\n---\n\n### {}\n\n{}",
            i18n::text("Original"),
            format_blockquote_markdown(source_text)
        )
    };
    let active_segments = segment_progress.filter(|(_, total)| *total > 1);
    let markdown = match state {
        TranslatorPageState::Capturing => format!(
            "## {}\n\n{}",
            i18n::text("Reading Selected Text…"),
            i18n::text("Capturing the current selection from your active window.")
        ),
        TranslatorPageState::AccessibilityRequired => format!(
            "## {}\n\n{}\n\n> {}",
            i18n::text("Accessibility Permission Required"),
            i18n::text(
                "XCast needs macOS Accessibility permission to read selected text from your active window. System Settings → Privacy & Security → Accessibility has been opened for you."
            ),
            i18n::text(
                "Enable XCast in the Accessibility list (if XCast is already listed from an earlier build, remove it with \"−\" and re-add /Applications/XCast.app), then return and run Translator again."
            )
        ),
        TranslatorPageState::NoSelection => format!(
            "## {}\n\n{}\n\n> {}",
            i18n::text("No Selected Text Found"),
            i18n::text("Select text in your active window and run **Translator** again."),
            i18n::text(
                "If macOS Accessibility permission is disabled for XCast, enable it in System Settings → Privacy & Security → Accessibility."
            )
        ),
        TranslatorPageState::NeedsChoice(detected) => {
            let prompt = if *detected == ZhEnDetection::Mixed {
                i18n::text(
                    "Both Chinese and English were detected in the selected text. Choose Translate to English or Translate to Chinese.",
                )
            } else {
                i18n::text(
                    "Could not detect Chinese or English in the selected text. Choose Translate to English or Translate to Chinese.",
                )
            };
            format!(
                "## {}\n\n{}\n\n---\n\n### {}\n\n{}",
                i18n::text("Choose Translation Direction"),
                prompt,
                i18n::text("Selected Text"),
                format_blockquote_markdown(source_text)
            )
        }
        TranslatorPageState::Translating => {
            let body = if translated_text.trim().is_empty() {
                format!("_{}_", i18n::text("Translating…"))
            } else {
                format_markdown_preserving_linebreaks(translated_text)
            };
            format!("## {}\n\n{}{}", language_display_name(target_lang), body, original_section)
        }
        TranslatorPageState::Done => format!(
            "## {}\n\n{}{}",
            language_display_name(target_lang),
            format_markdown_preserving_linebreaks(translated_text),
            original_section
        ),
        TranslatorPageState::Error(err) => {
            let partial = if translated_text.trim().is_empty() {
                String::new()
            } else {
                format!(
                    "\n\n---\n\n### {}\n\n{}",
                    i18n::text("Partial Translation"),
                    format_markdown_preserving_linebreaks(translated_text)
                )
            };
            format!(
                "## {}\n\n{}{}{}",
                i18n::text("Translation Failed"),
                err,
                partial,
                original_section
            )
        }
    };

    let direction = match state {
        TranslatorPageState::Capturing
        | TranslatorPageState::AccessibilityRequired
        | TranslatorPageState::NoSelection
        | TranslatorPageState::NeedsChoice(_) => short_language_name(BIDIRECTIONAL_ZH_EN_ID),
        TranslatorPageState::Error(_)
            if source_lang.trim().is_empty()
                || target_lang.trim().is_empty()
                || target_lang.trim().eq_ignore_ascii_case(BIDIRECTIONAL_ZH_EN_ID) =>
        {
            short_language_name(BIDIRECTIONAL_ZH_EN_ID)
        }
        _ => format!(
            "{} → {}",
            short_language_name(source_lang),
            short_language_name(target_lang)
        ),
    };

    let (status_label, status_color) = match state {
        TranslatorPageState::Capturing => (i18n::text("Reading Selection…"), "#3B82F6"),
        TranslatorPageState::AccessibilityRequired => (i18n::text("Permission Required"), "#F59E0B"),
        TranslatorPageState::NoSelection => (i18n::text("No Selection"), "#94A3B8"),
        TranslatorPageState::NeedsChoice(_) => (i18n::text("Choose Direction"), "#F59E0B"),
        TranslatorPageState::Translating => {
            let label = match active_segments {
                Some((cur, total)) => format!("{} {cur}/{total}…", i18n::text("Segment")),
                None => i18n::text("Translating…"),
            };
            (label, "#3B82F6")
        }
        TranslatorPageState::Done => (i18n::text("Completed"), "#22C55E"),
        TranslatorPageState::Error(_) => (i18n::text("Failed"), "#EF4444"),
    };

    let mut metadata = vec![
        json!({"title": i18n::text("Direction"), "text": direction}),
        json!({
            "kind": "tags",
            "title": i18n::text("Status"),
            "tags": [status_label],
            "tag_items": [{"text": status_label, "color": status_color}]
        }),
    ];
    match (state, active_segments) {
        (TranslatorPageState::Translating, Some((cur, total))) => {
            metadata.push(json!({"title": i18n::text("Segments"), "text": format!("{cur}/{total}")}));
        }
        (TranslatorPageState::Done, Some((_, total))) => {
            metadata.push(json!({"title": i18n::text("Segments"), "text": format!("{total}")}));
        }
        _ => {}
    }
    if !provider_label.trim().is_empty() {
        metadata.push(json!({"title": i18n::text("Provider"), "text": provider_label}));
    }
    if !source_text.trim().is_empty() {
        metadata.push(json!({
            "title": i18n::text("Source"),
            "text": format!("{} {}", source_text.chars().count(), i18n::text("chars"))
        }));
    }
    if !translated_text.trim().is_empty() {
        metadata.push(json!({
            "title": i18n::text("Translation"),
            "text": format!("{} {}", translated_text.chars().count(), i18n::text("chars"))
        }));
    }

    let actions = match state {
        TranslatorPageState::NeedsChoice(_) => vec![
            json!({"id": "translate-to-en", "title": i18n::text("Translate to English")}),
            json!({"id": "translate-to-zh", "title": i18n::text("Translate to Chinese")}),
            json!({"id": "open-reply", "title": i18n::text("Reply")}),
            json!({"id": "refresh-selection", "title": i18n::text("Refresh Selected Text")}),
            json!({"id": "history", "title": i18n::text("Translation History")}),
            json!({"id": "open-manual-translator", "title": i18n::text("Open Manual Translator")}),
        ],
        TranslatorPageState::Done | TranslatorPageState::Translating => {
            let opposite = if target_lang == "en" {
                json!({"id": "translate-to-zh", "title": i18n::text("Translate to Chinese")})
            } else {
                json!({"id": "translate-to-en", "title": i18n::text("Translate to English")})
            };
            vec![
                json!({"id": "copy-translation", "title": i18n::text("Copy Translation")}),
                json!({"id": "paste-translation", "title": i18n::text("Paste to Active App")}),
                json!({"id": "open-reply", "title": i18n::text("Reply")}),
                opposite,
                json!({"id": "retranslate", "title": i18n::text("Retranslate")}),
                json!({"id": "refresh-selection", "title": i18n::text("Refresh Selected Text")}),
                json!({"id": "history", "title": i18n::text("Translation History")}),
                json!({"id": "open-manual-translator", "title": i18n::text("Open Manual Translator")}),
            ]
        }
        TranslatorPageState::Error(_) => {
            let mut list = Vec::new();
            if !translated_text.trim().is_empty() {
                list.push(json!({"id": "copy-translation", "title": i18n::text("Copy Translation")}));
            }
            list.extend([
                json!({"id": "retranslate", "title": i18n::text("Retry Translation")}),
                json!({"id": "translate-to-en", "title": i18n::text("Translate to English")}),
                json!({"id": "translate-to-zh", "title": i18n::text("Translate to Chinese")}),
                json!({"id": "refresh-selection", "title": i18n::text("Refresh Selected Text")}),
                json!({"id": "open-reply", "title": i18n::text("Reply")}),
                json!({"id": "open-manual-translator", "title": i18n::text("Open Manual Translator")}),
                json!({"id": "history", "title": i18n::text("Translation History")}),
            ]);
            list
        }
        TranslatorPageState::AccessibilityRequired => vec![
            json!({"id": "open-accessibility-settings", "title": i18n::text("Open Accessibility Settings")}),
            json!({"id": "refresh-selection", "title": i18n::text("Refresh Selected Text")}),
            json!({"id": "open-reply", "title": i18n::text("Reply")}),
            json!({"id": "open-manual-translator", "title": i18n::text("Open Manual Translator")}),
            json!({"id": "history", "title": i18n::text("Translation History")}),
        ],
        TranslatorPageState::NoSelection => vec![
            json!({"id": "refresh-selection", "title": i18n::text("Refresh Selected Text")}),
            json!({"id": "open-accessibility-settings", "title": i18n::text("Open Accessibility Settings")}),
            json!({"id": "open-reply", "title": i18n::text("Reply")}),
            json!({"id": "open-manual-translator", "title": i18n::text("Open Manual Translator")}),
            json!({"id": "history", "title": i18n::text("Translation History")}),
        ],
        TranslatorPageState::Capturing => vec![
            json!({"id": "refresh-selection", "title": i18n::text("Refresh Selected Text")}),
            json!({"id": "open-manual-translator", "title": i18n::text("Open Manual Translator")}),
            json!({"id": "history", "title": i18n::text("Translation History")}),
        ],
    };

    json!({
        "kind": "detail",
        "xcastTranslationResult": true,
        "isLoading": matches!(state, TranslatorPageState::Capturing | TranslatorPageState::Translating),
        "markdown": markdown,
        "metadata": metadata,
        "actions": actions,
    })
}

pub fn translator_reply_actions(
    input_text: &str,
    result_text: &str,
    resolved_target: &str,
    translating: bool,
    pending_choice: Option<ZhEnDetection>,
) -> Vec<Value> {
    if pending_choice.is_some() {
        return vec![
            json!({"id": "translate-to-en", "title": i18n::text("Translate to English")}),
            json!({"id": "translate-to-zh", "title": i18n::text("Translate to Chinese")}),
            json!({"id": "open-translation", "title": i18n::text("Back to Translation")}),
        ];
    }
    if !translating && !result_text.trim().is_empty() {
        let opposite = if resolved_target == "en" {
            json!({"id": "translate-to-zh", "title": i18n::text("Translate to Chinese")})
        } else {
            json!({"id": "translate-to-en", "title": i18n::text("Translate to English")})
        };
        return vec![
            json!({"id": "copy-reply", "title": i18n::text("Copy Translation")}),
            json!({"id": "paste-reply", "title": i18n::text("Paste to Active App")}),
            opposite,
            json!({"id": "translate-reply", "title": i18n::text("Retranslate")}),
            json!({"id": "clear-reply", "title": i18n::text("Clear Reply")}),
            json!({"id": "open-translation", "title": i18n::text("Back to Translation")}),
        ];
    }
    if !input_text.trim().is_empty()
        && matches!(
            detect_zh_en(input_text),
            ZhEnDetection::Mixed | ZhEnDetection::Unknown
        )
    {
        return vec![
            json!({"id": "translate-to-en", "title": i18n::text("Translate to English")}),
            json!({"id": "translate-to-zh", "title": i18n::text("Translate to Chinese")}),
            json!({"id": "translate-reply", "title": i18n::text("Translate Reply")}),
            json!({"id": "open-translation", "title": i18n::text("Back to Translation")}),
        ];
    }
    vec![
        json!({"id": "translate-reply", "title": i18n::text("Translate Reply")}),
        json!({"id": "translate-to-en", "title": i18n::text("Translate to English")}),
        json!({"id": "translate-to-zh", "title": i18n::text("Translate to Chinese")}),
        json!({"id": "open-translation", "title": i18n::text("Back to Translation")}),
    ]
}

pub fn translator_reply_view(
    input_text: &str,
    result_text: &str,
    resolved_target: &str,
    translating: bool,
    pending_choice: Option<ZhEnDetection>,
) -> Value {
    json!({
        "kind": "form",
        "xcastLocalSettings": true,
        "xcastTranslationReply": true,
        "isLoading": translating,
        "fields": [
            {
                "id": "reply",
                "kind": "textarea",
                "title": i18n::text("Your Reply"),
                "value": input_text,
                "placeholder": i18n::text("Type Chinese → English or English → Chinese…")
            }
        ],
        "actions": translator_reply_actions(
            input_text,
            result_text,
            resolved_target,
            translating,
            pending_choice,
        ),
    })
}

pub fn translation_history_view(entries: &[TranslationEntry]) -> Value {
    let items: Vec<Value> = entries
        .iter()
        .map(|e| {
            json!({
                "id": e.id,
                "title": format!("[{} → {}] {}", e.source_lang, e.target_lang, e.translated_text),
                "subtitle": e.source_text,
                "translated": e.translated_text,
                "source": e.source_text,
                "sourceLang": e.source_lang,
                "targetLang": e.target_lang,
                "actions": [
                    {"id": "copy-translation", "title": i18n::text("Copy Translation")},
                    {"id": "reuse-translation", "title": i18n::text("Open in Translator")},
                    {"id": "delete-translation", "title": i18n::text("Delete Entry")},
                    {"id": "clear-translations", "title": i18n::text("Clear History")}
                ]
            })
        })
        .collect();
    json!({
        "kind": "list",
        "xcastTranslationHistory": true,
        "items": items,
        "empty": i18n::text("No translations saved yet"),
        "actions": [
            {"id": "back-translator", "title": i18n::text("Back to Translator")},
            {"id": "clear-translations", "title": i18n::text("Clear History")}
        ]
    })
}

pub fn contacts_view(contacts: &[ContactRecord]) -> Value {
    let items: Vec<Value> = contacts
        .iter()
        .map(|c| {
            let sub = [c.email.as_str(), c.phone.as_str(), c.organization.as_str()]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" · ");
            let mut actions = Vec::new();
            if !c.email.is_empty() {
                actions.push(json!({"id": "copy-email", "title": i18n::text("Copy Email")}));
            }
            if !c.phone.is_empty() {
                actions.push(json!({"id": "copy-phone", "title": i18n::text("Copy Phone")}));
            }
            actions.push(json!({"id": "copy-name", "title": i18n::text("Copy Name")}));
            actions.push(json!({"id": "create-contact", "title": i18n::text("Create Contact")}));
            actions.push(json!({"id": "refresh-contacts", "title": i18n::text("Refresh Contacts")}));
            json!({
                "id": c.id,
                "title": c.name,
                "subtitle": if sub.is_empty() { i18n::text("No email or phone") } else { sub },
                "email": c.email,
                "phone": c.phone,
                "keywords": [c.name, c.email, c.phone, c.organization],
                "actions": actions,
            })
        })
        .collect();
    json!({
        "kind": "list",
        "xcastContacts": true,
        "items": items,
        "empty": i18n::text("No matching contacts"),
        "actions": [
            {"id": "create-contact", "title": i18n::text("Create Contact")},
            {"id": "refresh-contacts", "title": i18n::text("Refresh Contacts")}
        ]
    })
}

pub fn create_contact_form() -> Value {
    json!({
        "kind": "form",
        "xcastLocalSettings": true,
        "fields": [
            {"id": "given", "kind": "textfield", "title": i18n::text("First Name"), "value": "", "placeholder": i18n::text("Given name")},
            {"id": "family", "kind": "textfield", "title": i18n::text("Last Name"), "value": "", "placeholder": i18n::text("Family name")},
            {"id": "email", "kind": "textfield", "title": i18n::text("Email"), "value": "", "placeholder": "name@example.com"},
            {"id": "phone", "kind": "textfield", "title": i18n::text("Phone"), "value": "", "placeholder": "+1 555 0100"},
            {"id": "org", "kind": "textfield", "title": i18n::text("Organization"), "value": "", "placeholder": i18n::text("Company or team")}
        ],
        "actions": [{"id": "save", "title": i18n::text("Save Contact")}]
    })
}

pub fn calendar_view(events: &[CalendarEventRecord]) -> Value {
    let items: Vec<Value> = events
        .iter()
        .map(|ev| {
            let mut actions = Vec::new();
            if !ev.meeting_url.is_empty() {
                actions.push(json!({"id": "join-meeting", "title": i18n::text("Join Meeting")}));
            }
            actions.push(json!({"id": "copy-event", "title": i18n::text("Copy Event Details")}));
            actions.push(json!({"id": "create-event", "title": i18n::text("Create Calendar Event")}));
            actions.push(json!({"id": "refresh-calendar", "title": i18n::text("Refresh Calendar")}));
            let loc = if ev.location.is_empty() {
                String::new()
            } else {
                format!(" · {}", ev.location)
            };
            json!({
                "id": ev.id,
                "title": ev.title,
                "subtitle": format!("{} → {} · {}{}", ev.start, ev.end, ev.calendar, loc),
                "start": ev.start,
                "end": ev.end,
                "meetingUrl": ev.meeting_url,
                "keywords": [ev.title, ev.calendar, ev.location],
                "actions": actions,
            })
        })
        .collect();
    json!({
        "kind": "list",
        "xcastCalendar": true,
        "items": items,
        "empty": i18n::text("No upcoming calendar events in the next 14 days"),
        "actions": [
            {"id": "create-event", "title": i18n::text("Create Calendar Event")},
            {"id": "refresh-calendar", "title": i18n::text("Refresh Calendar")}
        ]
    })
}

pub fn create_event_form() -> Value {
    create_event_form_prefilled("", "", "", "", "", "")
}

pub fn create_event_form_prefilled(
    quick: &str,
    title: &str,
    start: &str,
    end: &str,
    location: &str,
    notes: &str,
) -> Value {
    json!({
        "kind": "form",
        "xcastLocalSettings": true,
        "fields": [
            {"id": "quick", "kind": "textfield", "title": i18n::text("Quick Add (Natural Language)"), "value": quick, "placeholder": "Team Sync tomorrow 3pm for 45m"},
            {"id": "title", "kind": "textfield", "title": i18n::text("Title"), "value": title, "placeholder": i18n::text("Team Sync")},
            {"id": "start", "kind": "textfield", "title": i18n::text("Start (ISO-8601)"), "value": start, "placeholder": "2026-12-03T10:00:00Z"},
            {"id": "end", "kind": "textfield", "title": i18n::text("End (ISO-8601)"), "value": end, "placeholder": "2026-12-03T11:00:00Z"},
            {"id": "location", "kind": "textfield", "title": i18n::text("Location or Link"), "value": location, "placeholder": "https://meet.google.com/..."},
            {"id": "notes", "kind": "textarea", "title": i18n::text("Notes"), "value": notes, "placeholder": i18n::text("Optional agenda")}
        ],
        "actions": [
            {"id": "save", "title": i18n::text("Create Event")},
            {"id": "parse", "title": i18n::text("Parse Quick Add")}
        ]
    })
}

pub fn screenshots_view(items: &[ScreenshotEntry]) -> Value {
    let list_items: Vec<Value> = items
        .iter()
        .map(|s| {
            let kb = s.size_bytes.div_ceil(1024);
            let path_s = s.path.display().to_string();
            json!({
                "id": path_s,
                "title": s.name,
                "subtitle": format!("{kb} KiB · {}", s.path.parent().map_or_else(String::new, |p| p.display().to_string())),
                "path": path_s,
                "keywords": [s.name, path_s],
                "actions": [
                    {"id": "copy-screenshot", "title": i18n::text("Copy Image")},
                    {"id": "paste-screenshot", "title": i18n::text("Paste Screenshot")},
                    {"id": "ocr-screenshot", "title": i18n::text("Extract Text / QR (OCR)")},
                    {"id": "reveal-screenshot", "title": i18n::text("Reveal in Finder")},
                    {"id": "trash-screenshot", "title": i18n::text("Move to Trash")},
                    {"id": "refresh-screenshots", "title": i18n::text("Refresh Screenshots")}
                ]
            })
        })
        .collect();
    json!({
        "kind": "list",
        "xcastScreenshots": true,
        "items": list_items,
        "empty": i18n::text("No screenshots found in system screenshot folder or Desktop"),
        "actions": [{"id": "refresh-screenshots", "title": i18n::text("Refresh Screenshots")}]
    })
}

pub fn cameras_view(devices: &[CameraDevice], prefs: &CameraPreferences) -> Value {
    let items: Vec<Value> = devices
        .iter()
        .map(|d| {
            let preferred = prefs.preferred_id.as_deref() == Some(d.id.as_str());
            json!({
                "id": d.id,
                "title": d.name,
                "subtitle": if preferred { i18n::text("Selected default camera") } else { d.id.clone() },
                "accessories": if preferred { vec![json!({"text": i18n::text("Preferred")})] } else { vec![] },
                "keywords": [d.name, d.id],
                "actions": [
                    {"id": "select-camera", "title": i18n::text("Set Preferred Camera & Open Preview")},
                    {"id": "open-facetime", "title": i18n::text("Open in FaceTime")},
                    {"id": "refresh-cameras", "title": i18n::text("Refresh Cameras")}
                ]
            })
        })
        .collect();
    json!({
        "kind": "list",
        "xcastCameras": true,
        "items": items,
        "empty": i18n::text("No video capture cameras detected"),
        "actions": [
            {"id": "open-photobooth", "title": i18n::text("Open Photo Booth")},
            {"id": "refresh-cameras", "title": i18n::text("Refresh Cameras")}
        ]
    })
}

pub fn auto_quit_view(cfg: &AutoQuitConfig) -> Value {
    let items: Vec<Value> = cfg
        .rules
        .iter()
        .map(|r| {
            json!({
                "id": r.app_id,
                "title": r.app_name,
                "subtitle": format!("{} · Idle {}m · {}", r.app_id, r.idle_minutes, if r.enabled { i18n::text("Enabled") } else { i18n::text("Paused") }),
                "enabled": r.enabled,
                "keywords": [r.app_name, r.app_id],
                "actions": [
                    {"id": "toggle-rule", "title": if r.enabled { i18n::text("Pause Rule") } else { i18n::text("Enable Rule") }},
                    {"id": "add-rule", "title": i18n::text("Add Auto Quit Rule")},
                    {"id": "remove-rule", "title": i18n::text("Remove Rule")}
                ]
            })
        })
        .collect();
    json!({
        "kind": "list",
        "xcastAutoQuit": true,
        "items": items,
        "empty": i18n::text("No Auto Quit rules configured. Protected system apps (Finder, XCast) are always exempt."),
        "actions": [{"id": "add-rule", "title": i18n::text("Add Auto Quit Rule")}]
    })
}

pub fn auto_quit_add_form() -> Value {
    json!({
        "kind": "form",
        "xcastLocalSettings": true,
        "fields": [
            {"id": "app_id", "kind": "textfield", "title": i18n::text("Bundle ID or App Name"), "value": "", "placeholder": "com.spotify.client"},
            {"id": "app_name", "kind": "textfield", "title": i18n::text("Display Name"), "value": "", "placeholder": "Spotify"},
            {"id": "idle_minutes", "kind": "textfield", "title": i18n::text("Idle Timeout (Minutes)"), "value": "30", "placeholder": "1–1440"}
        ],
        "actions": [{"id": "save", "title": i18n::text("Save Auto Quit Rule")}]
    })
}

pub fn hyper_key_form(cfg: &HyperKeyConfig) -> Value {
    json!({
        "kind": "form",
        "xcastLocalSettings": true,
        "fields": [
            {
                "id": "enabled",
                "kind": "dropdown",
                "title": i18n::text("Caps Lock Remap"),
                "value": if cfg.enabled { "enabled" } else { "disabled" },
                "options": [
                    {"value": "disabled", "title": i18n::text("Disabled (Standard Caps Lock)")},
                    {"value": "enabled", "title": i18n::text("Enabled (Caps Lock → Right Control via hidutil)")}
                ]
            },
            {
                "kind": "description",
                "title": i18n::text("Details"),
                "text": i18n::text("Remaps Caps Lock via macOS /usr/bin/hidutil only when explicitly saved. Restore defaults immediately switches Caps Lock back.")
            }
        ],
        "actions": [
            {"id": "save", "title": i18n::text("Apply Hyper Key Setting")},
            {"id": "restore", "title": i18n::text("Restore Defaults")}
        ]
    })
}

pub fn quicklink_library_view(presets: &[&QuicklinkPreset]) -> Value {
    let items: Vec<Value> = presets
        .iter()
        .map(|p| {
            json!({
                "id": p.id,
                "title": p.title,
                "subtitle": format!("{} · {}", p.category, p.subtitle),
                "accessories": [{"text": p.category}],
                "keywords": [p.title, p.subtitle, p.category, p.target],
                "actions": [
                    {"id": "install-preset", "title": i18n::text("Install Quicklink")},
                    {"id": "install-all", "title": i18n::text("Install All Library Presets")}
                ]
            })
        })
        .collect();
    json!({
        "kind": "list",
        "xcastQuicklinkLibrary": true,
        "items": items,
        "empty": i18n::text("No matching quicklink presets"),
        "actions": [{"id": "install-all", "title": i18n::text("Install All Library Presets")}]
    })
}

pub fn backup_schedule_form(cfg: &BackupScheduleConfig) -> Value {
    let last_text = cfg
        .last_run_at
        .map(|ts| format!("Last run timestamp: {ts}"))
        .unwrap_or_else(|| i18n::text("No scheduled backup run yet"));
    json!({
        "kind": "form",
        "xcastLocalSettings": true,
        "fields": [
            {
                "id": "frequency",
                "kind": "dropdown",
                "title": i18n::text("Schedule"),
                "value": match cfg.frequency {
                    BackupScheduleFrequency::Off => "off",
                    BackupScheduleFrequency::Daily => "daily",
                    BackupScheduleFrequency::Weekly => "weekly",
                },
                "options": [
                    {"value": "off", "title": i18n::text("Off")},
                    {"value": "daily", "title": i18n::text("Daily (every 24h)")},
                    {"value": "weekly", "title": i18n::text("Weekly (every 7d)")}
                ]
            },
            {"id": "directory", "kind": "textfield", "title": i18n::text("Backup Folder"), "value": cfg.directory},
            {"id": "retention", "kind": "textfield", "title": i18n::text("Keep Latest Backups"), "value": cfg.retention_count.to_string(), "placeholder": "1–30"},
            {"kind": "description", "title": i18n::text("Status"), "text": last_text}
        ],
        "actions": [
            {"id": "save", "title": i18n::text("Save Backup Schedule")},
            {"id": "run-now", "title": i18n::text("Run Backup Now")}
        ]
    })
}

pub fn online_calculator_form(settings: &OnlineCalculatorSettings) -> Value {
    json!({
        "kind": "form",
        "xcastLocalSettings": true,
        "fields": [
            {
                "id": "enabled",
                "kind": "dropdown",
                "title": i18n::text("Online Calculator Queries"),
                "value": if settings.enabled { "enabled" } else { "disabled" },
                "options": [
                    {"value": "disabled", "title": i18n::text("Disabled (Offline Only)")},
                    {"value": "enabled", "title": i18n::text("Enabled (=weather, =distance queries)")}
                ]
            },
            {
                "id": "metric",
                "kind": "dropdown",
                "title": i18n::text("Units"),
                "value": if settings.metric { "metric" } else { "imperial" },
                "options": [
                    {"value": "metric", "title": i18n::text("Metric (°C, km, km/h)")},
                    {"value": "imperial", "title": i18n::text("Imperial (°F, mi, mph)")}
                ]
            },
            {
                "id": "flight_url",
                "kind": "textfield",
                "title": i18n::text("Optional Flight Status HTTPS Endpoint"),
                "value": settings.flight_api_url.clone().unwrap_or_default(),
                "placeholder": "https://api.example.com/flight"
            },
            {
                "kind": "description",
                "title": i18n::text("Privacy Boundary"),
                "text": i18n::text("Off by default. When enabled, only queries prefixed with = matching weather, forecast, distance, or flight syntax contact external HTTPS endpoints.")
            }
        ],
        "actions": [{"id": "save", "title": i18n::text("Save Online Calculator Settings")}]
    })
}

pub fn dictation_view_with_streaming(
    settings: &DictationSettings,
    history: &DictationHistory,
    audio_inputs: &[AudioInputDevice],
    transcript_preview: &str,
    streaming: bool,
) -> Value {
    let style_options: Vec<Value> = DictationStyle::ALL
        .into_iter()
        .map(|s| json!({"value": s.id(), "title": i18n::text(s.label())}))
        .collect();
    let input_summary = if audio_inputs.is_empty() {
        i18n::text("Default system microphone")
    } else {
        audio_inputs
            .iter()
            .map(|d| d.name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    };
    let history_summary = if history.entries.is_empty() {
        i18n::text("No recent dictation entries")
    } else {
        history
            .entries
            .iter()
            .take(5)
            .map(|e| format!("- [{}] {}", e.style.label(), e.formatted_text))
            .collect::<Vec<_>>()
            .join("\n")
    };
    let status_banner = if streaming {
        format!(
            "{}\n\n{}: {input_summary}\n\n{history_summary}",
            i18n::text("Streaming dictation active — speak now, press Enter to Stop & Insert, or Esc to Cancel."),
            i18n::text("Microphones")
        )
    } else {
        format!("{}: {input_summary}\n\n{history_summary}", i18n::text("Microphones"))
    };
    let actions = if streaming {
        vec![
            json!({
                "id": "dictate-stream-toggle",
                "title": i18n::text("Stop & Insert"),
                "shortcut": {"modifiers": [], "key": "enter"},
            }),
            json!({
                "id": "dictate-stream-cancel",
                "title": i18n::text("Cancel Streaming Dictation"),
                "shortcut": {"modifiers": [], "key": "escape"},
            }),
            json!({"id": "copy", "title": i18n::text("Copy Formatted Text")}),
            json!({"id": "save", "title": i18n::text("Save Dictation Settings")}),
        ]
    } else {
        vec![
            json!({"id": "dictate-stream-toggle", "title": i18n::text("Start Streaming Dictation")}),
            json!({"id": "dictate-capture", "title": i18n::text("Capture Speech & Format")}),
            json!({"id": "format-only", "title": i18n::text("Format Draft Text")}),
            json!({"id": "copy", "title": i18n::text("Copy Formatted Text")}),
            json!({"id": "save", "title": i18n::text("Save Dictation Settings")}),
            json!({"id": "clear-history", "title": i18n::text("Clear Dictation History")}),
        ]
    };
    json!({
        "kind": "form",
        "xcastLocalSettings": true,
        "xcastDictationStreaming": streaming,
        "fields": [
            {
                "id": "style",
                "kind": "dropdown",
                "title": i18n::text("Dictation Style"),
                "value": settings.style.id(),
                "options": style_options
            },
            {
                "id": "ai_cleanup",
                "kind": "checkbox",
                "title": i18n::text("AI Post-Processing"),
                "label": i18n::text("Rewrite transcript with active AI provider (offline cleanup when disabled)"),
                "value": settings.ai_cleanup
            },
            {
                "id": "history_enabled",
                "kind": "checkbox",
                "title": i18n::text("Save Dictation History"),
                "label": i18n::text("Store up to 100 entries locally in private 0600 file"),
                "value": settings.history_enabled
            },
            {
                "id": "draft_text",
                "kind": "textarea",
                "title": i18n::text(if streaming { "Live Transcript" } else { "Transcript / Draft Text" }),
                "placeholder": i18n::text("Click Dictate (Speech) or type/paste speech draft to format…"),
                "value": transcript_preview
            },
            {
                "kind": "description",
                "title": i18n::text("Audio Inputs & Recent History"),
                "text": status_banner
            }
        ],
        "actions": actions
    })
}

pub fn image_generation_form(last_output_path: Option<&str>) -> Value {
    let mut fields = vec![
        json!({
            "id": "prompt",
            "kind": "textarea",
            "title": i18n::text("Image Prompt"),
            "placeholder": i18n::text("Describe the image to generate…"),
            "value": ""
        }),
        json!({
            "id": "size",
            "kind": "dropdown",
            "title": i18n::text("Size"),
            "value": "1024x1024",
            "options": [
                {"value": "1024x1024", "title": "1024x1024 (Square)"},
                {"value": "1792x1024", "title": "1792x1024 (Landscape)"},
                {"value": "1024x1792", "title": "1024x1792 (Portrait)"},
                {"value": "512x512", "title": "512x512 (Fast)"}
            ]
        }),
    ];
    if let Some(path) = last_output_path {
        fields.push(json!({
            "kind": "description",
            "title": i18n::text("Last Generated Image"),
            "text": path
        }));
    }
    json!({
        "kind": "form",
        "xcastLocalSettings": true,
        "fields": fields,
        "actions": [
            {"id": "generate", "title": i18n::text("Generate Image")}
        ]
    })
}

pub fn cli_providers_view(statuses: &[CliProviderStatus]) -> Value {
    let items: Vec<Value> = statuses
        .iter()
        .map(|s| {
            let ver = s.version.as_deref().unwrap_or("not installed");
            let state = if s.installed {
                i18n::text("Installed")
            } else {
                i18n::text("Not Installed")
            };
            json!({
                "id": s.kind.protocol(),
                "title": format!("{} ({state})", s.kind.display_name()),
                "subtitle": format!("{ver} · {}", s.note),
                "keywords": [s.kind.display_name(), s.kind.protocol(), s.kind.binary_name()],
                "actions": [
                    {"id": "install-preset", "title": i18n::text("Enable & Activate AI Profile")},
                    {"id": "refresh", "title": i18n::text("Refresh CLI Status")}
                ]
            })
        })
        .collect();
    json!({
        "kind": "list",
        "xcastCliProviders": true,
        "items": items,
        "empty": i18n::text("No supported local CLI providers detected"),
        "actions": [
            {"id": "refresh", "title": i18n::text("Refresh CLI Status")}
        ]
    })
}

#[allow(dead_code)]
pub const ACTION_RESET_MENU_ITEM_USAGE: &str = "reset-menu-item-usage";
#[allow(dead_code)]
pub const ACTION_RESET_ALL_MENU_USAGE: &str = "reset-all-menu-usage";

pub fn menu_item_frecency_key(item: &MenuItemRecord) -> String {
    let path = item.path.trim();
    let title = item.title.trim();
    if path.is_empty() || path == title {
        return title.to_owned();
    }
    if path.ends_with(&format!("→ {title}")) || path.ends_with(&format!("> {title}")) {
        return path.to_owned();
    }
    format!("{path} → {title}")
}

pub fn menu_items_view(app_name: &str, pid: u32, items: &[MenuItemRecord]) -> Value {
    menu_items_view_with_frecency(app_name, pid, items, &HashMap::new())
}

pub fn menu_items_view_with_frecency(
    app_name: &str,
    pid: u32,
    items: &[MenuItemRecord],
    scores: &HashMap<String, f64>,
) -> Value {
    let has_any_usage = scores.values().any(|&score| score.is_finite() && score > 0.0);
    let mut ranked: Vec<(usize, &MenuItemRecord, String, f64)> = items
        .iter()
        .enumerate()
        .map(|(ax_index, item)| {
            let menu_path = menu_item_frecency_key(item);
            let raw_score = scores
                .get(&menu_path)
                .or_else(|| scores.get(item.path.trim()))
                .copied()
                .unwrap_or(0.0);
            let score = if raw_score.is_finite() && raw_score > 0.0 {
                raw_score
            } else {
                0.0
            };
            (ax_index, item, menu_path, score)
        })
        .collect();
    ranked.sort_by(|a, b| b.3.total_cmp(&a.3).then_with(|| a.0.cmp(&b.0)));

    let rows: Vec<Value> = ranked
        .into_iter()
        .map(|(_, item, menu_path, score)| {
            let mut accessories = Vec::new();
            if !item.shortcut.is_empty() {
                accessories.push(json!({"text": item.shortcut}));
            }
            let used = score > 0.0;
            let mut actions = vec![json!({
                "id": "trigger-menu-item",
                "title": i18n::text("Trigger Menu Item"),
            })];
            if used {
                actions.push(json!({
                    "id": ACTION_RESET_MENU_ITEM_USAGE,
                    "title": i18n::text("Reset Usage"),
                }));
            }
            actions.push(json!({
                "id": "refresh-menu-items",
                "title": i18n::text("Refresh Menu Items"),
            }));
            if has_any_usage {
                actions.push(json!({
                    "id": ACTION_RESET_ALL_MENU_USAGE,
                    "title": i18n::text("Reset All Menu Usage"),
                    "style": "destructive",
                }));
            }
            json!({
                "id": item.id,
                "pid": pid,
                "expectedTitle": item.title,
                "menuPath": menu_path,
                "frecencyScore": score,
                "used": used,
                "title": item.title,
                "subtitle": item.path,
                "accessories": accessories,
                "keywords": [item.title, item.path, app_name],
                "actions": actions,
            })
        })
        .collect();
    let mut root_actions = vec![
        json!({"id": "refresh-menu-items", "title": i18n::text("Refresh Menu Items")}),
    ];
    if has_any_usage {
        root_actions.push(json!({
            "id": ACTION_RESET_ALL_MENU_USAGE,
            "title": i18n::text("Reset All Menu Usage"),
            "style": "destructive",
        }));
    }
    if rows.is_empty() {
        root_actions.push(json!({
            "id": "open-accessibility-settings",
            "title": i18n::text("Open Accessibility Settings"),
        }));
    }
    json!({
        "kind": "list",
        "xcastMenuItems": true,
        "targetPid": pid,
        "items": rows,
        "empty": i18n::text("No enabled menu items found for target application"),
        "actions": root_actions,
    })
}

pub fn define_word_form(word: &str, definition: &str) -> Value {
    json!({
        "kind": "form",
        "xcastLocalSettings": true,
        "fields": [
            {"id": "word", "kind": "textfield", "title": i18n::text("Word"), "value": word, "placeholder": i18n::text("Type a word to look up")},
            {"kind": "description", "title": i18n::text("Definition"), "text": if definition.is_empty() { i18n::text("Press Enter to look up offline via macOS Dictionary") } else { definition.to_owned() }}
        ],
        "actions": [
            {"id": "lookup", "title": i18n::text("Look Up Word")},
            {"id": "copy", "title": i18n::text("Copy Definition")},
            {"id": "open-dictionary", "title": i18n::text("Open in Dictionary App")}
        ]
    })
}

pub fn processes_view(items: &[ProcessRecord]) -> Value {
    let rows: Vec<Value> = items
        .iter()
        .map(|proc_item| {
            let mb = proc_item.rss_kib / 1024;
            let pid_s = proc_item.pid.to_string();
            let mut actions = Vec::new();
            if !proc_item.protected {
                actions.push(json!({"id": "quit-process", "title": i18n::text("Quit Process (SIGTERM)")}));
                actions.push(json!({"id": "force-kill-process", "title": i18n::text("Force Kill Process (SIGKILL)"), "style": "destructive"}));
            }
            actions.push(json!({"id": "copy-pid", "title": i18n::text("Copy PID")}));
            actions.push(json!({"id": "refresh-processes", "title": i18n::text("Refresh Processes")}));
            let title = if proc_item.protected {
                format!("{} [{}]", proc_item.name, i18n::text("Protected"))
            } else {
                proc_item.name.clone()
            };
            json!({
                "id": pid_s,
                "pid": proc_item.pid,
                "name": proc_item.name,
                "protected": proc_item.protected,
                "title": title,
                "subtitle": format!("PID {} · {}% CPU · {} MiB · {} · {}", proc_item.pid, proc_item.cpu_percent, mb, proc_item.user, proc_item.command),
                "keywords": [proc_item.name, pid_s, proc_item.user, proc_item.command],
                "actions": actions
            })
        })
        .collect();
    json!({
        "kind": "list",
        "xcastProcesses": true,
        "items": rows,
        "empty": i18n::text("No running processes reported"),
        "actions": [
            {"id": "refresh-processes", "title": i18n::text("Refresh Processes")}
        ]
    })
}

pub fn audio_devices_view(devices: &[AudioDevice]) -> Value {
    let rows: Vec<Value> = devices
        .iter()
        .map(|dev| {
            let kind_label = if dev.kind == "output" {
                i18n::text("Output")
            } else {
                i18n::text("Input")
            };
            let mut accessories = vec![json!({"text": kind_label})];
            if dev.is_default {
                accessories.push(json!({"text": i18n::text("Active")}));
            }
            json!({
                "id": format!("{}:{}", dev.kind, dev.id),
                "deviceId": dev.id,
                "deviceKind": dev.kind,
                "title": dev.name,
                "subtitle": if dev.is_default { format!("{kind_label} · {}", i18n::text("Default Device")) } else { kind_label },
                "accessories": accessories,
                "keywords": [dev.name, dev.kind, dev.uid],
                "actions": [
                    {"id": "set-audio-device", "title": i18n::text("Set as Default Audio Device")},
                    {"id": "refresh-audio-devices", "title": i18n::text("Refresh Audio Devices")}
                ]
            })
        })
        .collect();
    json!({
        "kind": "list",
        "xcastAudioDevices": true,
        "items": rows,
        "empty": i18n::text("No macOS audio devices detected"),
        "actions": [
            {"id": "refresh-audio-devices", "title": i18n::text("Refresh Audio Devices")}
        ]
    })
}

pub fn file_share_view(path: &str) -> Value {
    let services = [
        ("airdrop", "Share via AirDrop", "Send selected file or folder nearby with AirDrop"),
        ("mail", "Share via Mail", "Compose a new Apple Mail message with this attachment"),
        ("messages", "Share via Messages", "Open macOS Messages share sheet for this item"),
    ];
    let rows: Vec<Value> = services
        .into_iter()
        .map(|(id, title, subtitle)| {
            json!({
                "id": id,
                "path": path,
                "title": i18n::text(title),
                "subtitle": i18n::text(subtitle),
                "keywords": [id, title, path],
                "actions": [
                    {"id": "share-now", "title": i18n::text("Share File")}
                ]
            })
        })
        .collect();
    json!({
        "kind": "list",
        "xcastFileShare": true,
        "path": path,
        "items": rows,
        "empty": i18n::text("No macOS sharing services available")
    })
}

pub fn uninstall_apps_view(apps: &[Entry]) -> Value {
    let rows: Vec<Value> = apps
        .iter()
        .map(|app| {
            let parent = std::path::Path::new(&app.target)
                .parent()
                .map(|p| p.display().to_string())
                .unwrap_or_default();
            json!({
                "id": app.id,
                "path": app.target,
                "title": app.title,
                "subtitle": parent,
                "icon_file_path": app.target,
                "icon_fallback": "app-window-16",
                "icon_mask": "roundedRectangle",
                "accessories": [{"text": i18n::text("Application")}],
                "keywords": [app.title, app.target],
                "actions": [
                    {"id": "inspect-uninstall", "title": i18n::text("Review & Uninstall…")},
                    {"id": "reveal-app", "title": i18n::text("Show in Finder"), "shortcut": {"modifiers": ["cmd"], "key": "enter"}},
                    {"id": "refresh-uninstall-apps", "title": i18n::text("Refresh Applications")}
                ]
            })
        })
        .collect();
    json!({
        "kind": "list",
        "xcastUninstallApps": true,
        "items": rows,
        "empty": i18n::text("No uninstallable applications found in Applications folders"),
        "actions": [
            {"id": "refresh-uninstall-apps", "title": i18n::text("Refresh Applications")}
        ]
    })
}

pub fn uninstall_review_view(plan: &app_uninstall::UninstallPlan, from_list: bool) -> Value {
    let selected = plan.selected_count();
    let total = plan.artifacts.len();
    let selected_size = app_uninstall::format_bytes(plan.selected_bytes());
    let total_size = app_uninstall::format_bytes(plan.total_bytes());
    let bundle_id_str = plan.bundle_id.as_deref().unwrap_or("—");
    let version_str = plan.version.as_deref().unwrap_or("—");

    let mut summary_actions = vec![
        json!({"id": "uninstall-selected", "title": i18n::text("Uninstall (Move to Trash)"), "style": "destructive"}),
        json!({"id": "delete-selected-permanently", "title": i18n::text("Delete Permanently (Bypass Trash)"), "style": "destructive"}),
        json!({"id": "select-all-artifacts", "title": i18n::text("Select All Items")}),
        json!({"id": "select-bundle-only", "title": i18n::text("App Bundle Only")}),
        json!({"id": "reveal-bundle", "title": i18n::text("Show App in Finder")}),
    ];
    if from_list {
        summary_actions.push(json!({"id": "back-uninstall-apps", "title": i18n::text("Back to Applications")}));
    }

    let summary_md = format!(
        "# {}\n\n{}\n\n**{selected}/{total}** · **{}**",
        plan.app_name,
        i18n::text("Selected files (the app bundle and its associated data) will be moved to Trash by default so you can restore them, or choose Delete Permanently from the action menu to remove them immediately. Protected macOS apps and XCast itself are never modified."),
        selected_size,
    );

    let mut rows = vec![json!({
        "id": "uninstall-summary",
        "path": plan.bundle_path.display().to_string(),
        "title": format!("{} {}", i18n::text("Uninstall"), plan.app_name),
        "subtitle": format!("{selected}/{total} · {selected_size}"),
        "icon_file_path": plan.bundle_path.display().to_string(),
        "icon_fallback": "app-window-16",
        "icon_mask": "roundedRectangle",
        "accessories": [{"text": selected_size.clone()}],
        "actions": summary_actions,
        "detail": {
            "markdown": summary_md,
            "metadata": [
                {"title": i18n::text("Application"), "text": plan.app_name},
                {"title": i18n::text("Version"), "text": version_str},
                {"title": i18n::text("Bundle ID"), "text": bundle_id_str},
                {"title": i18n::text("Bundle Path"), "text": plan.bundle_path.display().to_string()},
                {"title": i18n::text("Selected Items"), "text": format!("{selected} / {total}")},
                {"title": i18n::text("Reclaimable Space"), "text": format!("{selected_size} / {total_size}")}
            ]
        }
    })];

    for (idx, artifact) in plan.artifacts.iter().enumerate() {
        let name = artifact
            .path
            .file_name()
            .and_then(|n| n.to_str())
            .map(str::to_owned)
            .unwrap_or_else(|| artifact.path.display().to_string());
        let size_str = app_uninstall::format_bytes(artifact.size_bytes);
        let category = i18n::text(artifact.kind.label());
        let state_label = i18n::text(if artifact.selected { "Included" } else { "Excluded" });

        let mut item_actions = vec![
            json!({"id": "toggle-artifact", "title": i18n::text(if artifact.selected { "Exclude Item" } else { "Include Item" })}),
            json!({"id": "uninstall-selected", "title": i18n::text("Uninstall Selected (Move to Trash)"), "style": "destructive"}),
            json!({"id": "delete-selected-permanently", "title": i18n::text("Delete Selected Permanently"), "style": "destructive"}),
            json!({"id": "reveal-artifact", "title": i18n::text("Show in Finder")}),
            json!({"id": "select-all-artifacts", "title": i18n::text("Select All Items")}),
            json!({"id": "select-bundle-only", "title": i18n::text("App Bundle Only")}),
        ];
        if from_list {
            item_actions.push(json!({"id": "back-uninstall-apps", "title": i18n::text("Back to Applications")}));
        }

        let artifact_path = artifact.path.display().to_string();
        let icon_fallback = if artifact.kind == app_uninstall::ArtifactKind::ApplicationBundle {
            "app-window-16"
        } else if artifact.path.is_dir() {
            "folder-16"
        } else {
            "blank-document-16"
        };
        let icon_mask = if artifact.kind == app_uninstall::ArtifactKind::ApplicationBundle {
            json!("roundedRectangle")
        } else {
            Value::Null
        };

        rows.push(json!({
            "id": format!("artifact:{idx}"),
            "artifactIndex": idx,
            "path": artifact_path,
            "title": format!("[{}] {}", if artifact.selected { "✓" } else { " " }, name),
            "subtitle": format!("{category} · {size_str}"),
            "icon_file_path": artifact_path,
            "icon_fallback": icon_fallback,
            "icon_mask": icon_mask,
            "accessories": [{"text": size_str.clone()}],
            "actions": item_actions,
            "detail": {
                "markdown": format!("### {name}\n\n`{}`", artifact.path.display()),
                "metadata": [
                    {"title": i18n::text("Category"), "text": category},
                    {"title": i18n::text("Size"), "text": size_str},
                    {"title": i18n::text("Status"), "text": state_label},
                    {"title": i18n::text("Path"), "text": artifact.path.display().to_string()}
                ]
            }
        }));
    }

    let mut view_actions = vec![
        json!({"id": "uninstall-selected", "title": i18n::text("Uninstall Selected (Move to Trash)"), "style": "destructive"}),
        json!({"id": "delete-selected-permanently", "title": i18n::text("Delete Permanently (Bypass Trash)"), "style": "destructive"}),
        json!({"id": "select-all-artifacts", "title": i18n::text("Select All Items")}),
        json!({"id": "select-bundle-only", "title": i18n::text("App Bundle Only")}),
    ];
    if from_list {
        view_actions.push(json!({"id": "back-uninstall-apps", "title": i18n::text("Back to Applications")}));
    }

    json!({
        "kind": "list",
        "xcastUninstallReview": true,
        "isShowingDetail": true,
        "items": rows,
        "empty": i18n::text("No application items found"),
        "actions": view_actions
    })
}

pub fn shortcuts_view(entries: &[ShortcutEntry]) -> Value {
    let rows: Vec<Value> = entries
        .iter()
        .map(|entry| {
            json!({
                "id": entry.name,
                "name": entry.name,
                "title": entry.name,
                "subtitle": i18n::text("Apple Shortcut"),
                "keywords": [entry.name, "shortcut", "apple"],
                "actions": [
                    {"id": "run-shortcut", "title": i18n::text("Run Shortcut")},
                    {"id": "run-shortcut-input", "title": i18n::text("Run Shortcut with Input…")},
                    {"id": "edit-shortcut", "title": i18n::text("Edit in Shortcuts App")},
                    {"id": "open-shortcuts-app", "title": i18n::text("Open Shortcuts App")},
                    {"id": "refresh-shortcuts", "title": i18n::text("Refresh Shortcuts")}
                ]
            })
        })
        .collect();
    json!({
        "kind": "list",
        "xcastShortcuts": true,
        "items": rows,
        "empty": i18n::text("No macOS Shortcuts found"),
        "actions": [
            {"id": "open-shortcuts-app", "title": i18n::text("Open Shortcuts App")},
            {"id": "refresh-shortcuts", "title": i18n::text("Refresh Shortcuts")}
        ]
    })
}

pub fn shortcut_input_form(name: &str) -> Value {
    json!({
        "kind": "form",
        "xcastLocalSettings": true,
        "fields": [
            {
                "kind": "description",
                "title": i18n::text("Shortcut"),
                "text": name
            },
            {
                "id": "input",
                "kind": "textarea",
                "title": i18n::text("Input Text"),
                "value": "",
                "placeholder": i18n::text("Optional text passed to /usr/bin/shortcuts run -i")
            }
        ],
        "actions": [
            {"id": "run", "title": i18n::text("Run Shortcut")}
        ]
    })
}

pub fn colors_view(colors: &[SavedColor]) -> Value {
    let rows: Vec<Value> = colors
        .iter()
        .map(|c| {
            let hex = c.hex();
            let rgb = c.rgb();
            let hsl = c.hsl();
            let css = c.css();
            let swiftui = c.swiftui();
            let mut accessories = Vec::new();
            if c.pinned {
                accessories.push(json!({"text": i18n::text("Pinned")}));
            }
            accessories.push(json!({"text": hex.clone()}));
            let detail_md = format!(
                "### {}\n\n- **HEX:** `{hex}`\n- **RGB:** `{rgb}`\n- **HSL:** `{hsl}`\n- **CSS:** `{css}`\n- **SwiftUI:** `{swiftui}`",
                c.name
            );
            json!({
                "id": c.id,
                "title": c.name,
                "subtitle": format!("{hex} · {rgb}"),
                "colorName": c.name,
                "swatchRgba": c.rgba_u32(),
                "hex": hex,
                "rgb": rgb,
                "hsl": hsl,
                "css": css,
                "swiftui": swiftui,
                "pinned": c.pinned,
                "accessories": accessories,
                "keywords": [c.name, hex, rgb, hsl, css, swiftui],
                "actions": [
                    {"id": "copy-hex", "title": i18n::text("Copy HEX")},
                    {"id": "copy-rgb", "title": i18n::text("Copy RGB")},
                    {"id": "copy-hsl", "title": i18n::text("Copy HSL")},
                    {"id": "copy-css", "title": i18n::text("Copy CSS")},
                    {"id": "copy-swiftui", "title": i18n::text("Copy SwiftUI")},
                    {"id": "toggle-pin", "title": i18n::text(if c.pinned { "Unpin Color" } else { "Pin Color" })},
                    {"id": "rename-color", "title": i18n::text("Rename Color…")},
                    {"id": "pick-color", "title": i18n::text("Pick Color from Screen")},
                    {"id": "add-color", "title": i18n::text("Add Color Literal…")},
                    {"id": "delete-color", "title": i18n::text("Delete Color"), "style": "destructive"}
                ],
                "detail": {
                    "markdown": detail_md,
                    "metadata": [
                        {"title": "HEX", "text": hex},
                        {"title": "RGB", "text": rgb},
                        {"title": "HSL", "text": hsl},
                        {"title": "CSS", "text": css},
                        {"title": "SwiftUI", "text": swiftui},
                        {"title": i18n::text("Status"), "text": i18n::text(if c.pinned { "Pinned" } else { "Saved" })}
                    ]
                }
            })
        })
        .collect();
    json!({
        "kind": "list",
        "xcastColors": true,
        "isShowingDetail": true,
        "items": rows,
        "empty": i18n::text("No saved colors yet. Pick a color from screen or add a CSS literal."),
        "actions": [
            {"id": "pick-color", "title": i18n::text("Pick Color from Screen")},
            {"id": "add-color", "title": i18n::text("Add Color Literal…")},
            {"id": "refresh-colors", "title": i18n::text("Refresh Colors")}
        ]
    })
}

pub fn add_color_form() -> Value {
    json!({
        "kind": "form",
        "xcastLocalSettings": true,
        "fields": [
            {
                "id": "literal",
                "kind": "textfield",
                "title": i18n::text("Color Literal"),
                "value": "",
                "placeholder": "#007AFF, rgb(0, 122, 255), or hsl(211, 100%, 50%)"
            },
            {
                "id": "name",
                "kind": "textfield",
                "title": i18n::text("Name (Optional)"),
                "value": "",
                "placeholder": i18n::text("System Blue")
            }
        ],
        "actions": [
            {"id": "save", "title": i18n::text("Save Color")}
        ]
    })
}

pub fn rename_color_form(current_name: &str, hex: &str) -> Value {
    json!({
        "kind": "form",
        "xcastLocalSettings": true,
        "fields": [
            {
                "id": "name",
                "kind": "textfield",
                "title": i18n::text("Color Name"),
                "value": current_name,
                "placeholder": hex
            },
            {
                "kind": "description",
                "title": "HEX",
                "text": hex
            }
        ],
        "actions": [
            {"id": "save", "title": i18n::text("Rename Color")}
        ]
    })
}

pub fn reminders_view(reminders: &[ReminderRecord], include_completed: bool) -> Value {
    let toggle_filter_label = i18n::text(if include_completed {
        "Hide Completed Reminders"
    } else {
        "Show Completed Reminders"
    });
    let rows: Vec<Value> = reminders
        .iter()
        .map(|r| {
            let mut sub_parts = Vec::new();
            if !r.list.is_empty() {
                sub_parts.push(r.list.clone());
            }
            if !r.due_iso.is_empty() {
                sub_parts.push(r.due_iso.clone());
            }
            if !r.notes.is_empty() {
                let first_line = r.notes.lines().next().unwrap_or("").trim();
                if !first_line.is_empty() {
                    sub_parts.push(first_line.to_owned());
                }
            }
            let mut accessories = Vec::new();
            if !r.due_iso.is_empty() {
                accessories.push(json!({"text": r.due_iso}));
            }
            if r.completed {
                accessories.push(json!({"text": i18n::text("Completed")}));
            } else if r.priority > 0 {
                let label = match r.priority {
                    1..=4 => i18n::text("High"),
                    5 => i18n::text("Medium"),
                    _ => i18n::text("Low"),
                };
                accessories.push(json!({"text": label}));
            }
            json!({
                "id": r.id,
                "reminderId": r.id,
                "completed": r.completed,
                "rawTitle": r.title,
                "notes": r.notes,
                "title": format!("[{}] {}", if r.completed { "✓" } else { " " }, r.title),
                "subtitle": if sub_parts.is_empty() { i18n::text("Reminder") } else { sub_parts.join(" · ") },
                "accessories": accessories,
                "keywords": [r.title, r.list, r.notes, r.due_iso],
                "actions": [
                    {"id": "toggle-reminder", "title": i18n::text(if r.completed { "Mark Incomplete" } else { "Mark Complete" })},
                    {"id": "copy-reminder", "title": i18n::text("Copy Reminder")},
                    {"id": "create-reminder", "title": i18n::text("Create Reminder")},
                    {"id": "toggle-completed-filter", "title": toggle_filter_label},
                    {"id": "refresh-reminders", "title": i18n::text("Refresh Reminders")}
                ]
            })
        })
        .collect();
    json!({
        "kind": "list",
        "xcastReminders": true,
        "includeCompleted": include_completed,
        "items": rows,
        "empty": i18n::text("No reminders found"),
        "actions": [
            {"id": "create-reminder", "title": i18n::text("Create Reminder")},
            {"id": "toggle-completed-filter", "title": toggle_filter_label},
            {"id": "refresh-reminders", "title": i18n::text("Refresh Reminders")}
        ]
    })
}

pub fn create_reminder_form() -> Value {
    json!({
        "kind": "form",
        "xcastLocalSettings": true,
        "fields": [
            {
                "id": "title",
                "kind": "textfield",
                "title": i18n::text("Title"),
                "value": "",
                "placeholder": i18n::text("Pay electricity bill")
            },
            {
                "id": "due",
                "kind": "textfield",
                "title": i18n::text("Due Date (Optional)"),
                "value": "",
                "placeholder": "tomorrow 5pm or 2026-12-10T17:00:00Z"
            },
            {
                "id": "list",
                "kind": "textfield",
                "title": i18n::text("List (Optional)"),
                "value": "",
                "placeholder": i18n::text("Default Reminders list")
            },
            {
                "id": "priority",
                "kind": "dropdown",
                "title": i18n::text("Priority"),
                "value": "0",
                "options": [
                    {"value": "0", "title": i18n::text("None")},
                    {"value": "1", "title": i18n::text("High")},
                    {"value": "5", "title": i18n::text("Medium")},
                    {"value": "9", "title": i18n::text("Low")}
                ]
            },
            {
                "id": "notes",
                "kind": "textarea",
                "title": i18n::text("Notes"),
                "value": "",
                "placeholder": i18n::text("Optional reminder notes")
            }
        ],
        "actions": [
            {"id": "save", "title": i18n::text("Create Reminder")}
        ]
    })
}

pub fn apple_notes_view(notes: &[AppleNoteRecord]) -> Value {
    let rows: Vec<Value> = notes
        .iter()
        .map(|n| {
            let mut sub_parts = Vec::new();
            if !n.folder.is_empty() {
                sub_parts.push(n.folder.clone());
            }
            if !n.modified.is_empty() {
                sub_parts.push(n.modified.clone());
            }
            let md = if n.snippet.trim().is_empty() {
                format!("### {}\n\n*{}*", n.name, i18n::text("No text preview"))
            } else {
                format!("### {}\n\n{}", n.name, n.snippet.trim())
            };
            json!({
                "id": n.id,
                "noteId": n.id,
                "title": n.name,
                "subtitle": if sub_parts.is_empty() { i18n::text("Apple Notes") } else { sub_parts.join(" · ") },
                "snippet": n.snippet,
                "folder": n.folder,
                "modified": n.modified,
                "accessories": if n.folder.is_empty() { vec![] } else { vec![json!({"text": n.folder})] },
                "keywords": [n.name, n.folder, n.snippet],
                "actions": [
                    {"id": "open-apple-note", "title": i18n::text("Open in Apple Notes")},
                    {"id": "copy-note-snippet", "title": i18n::text("Copy Note Excerpt")},
                    {"id": "refresh-apple-notes", "title": i18n::text("Refresh Apple Notes")}
                ],
                "detail": {
                    "markdown": md,
                    "metadata": [
                        {"title": i18n::text("Folder"), "text": if n.folder.is_empty() { "—".to_owned() } else { n.folder.clone() }},
                        {"title": i18n::text("Modified"), "text": if n.modified.is_empty() { "—".to_owned() } else { n.modified.clone() }}
                    ]
                }
            })
        })
        .collect();
    json!({
        "kind": "list",
        "xcastAppleNotes": true,
        "isShowingDetail": true,
        "items": rows,
        "empty": i18n::text("No matching Apple Notes found"),
        "actions": [
            {"id": "refresh-apple-notes", "title": i18n::text("Refresh Apple Notes")}
        ]
    })
}

pub fn browser_bookmarks_view(bookmarks: &[BrowserBookmark], warnings: &[String]) -> Value {
    let needs_fda = warnings.iter().any(|w| w.contains("Full Disk Access"));
    let mut base_actions = vec![
        json!({"id": "open-bookmark", "title": i18n::text("Open Bookmark")}),
        json!({"id": "copy-bookmark-url", "title": i18n::text("Copy URL")}),
        json!({"id": "refresh-bookmarks", "title": i18n::text("Refresh Bookmarks")}),
    ];
    let mut root_actions = vec![
        json!({"id": "refresh-bookmarks", "title": i18n::text("Refresh Bookmarks")}),
    ];
    if needs_fda {
        let fda_action = json!({
            "id": "open-full-disk-access",
            "title": i18n::text("Open Full Disk Access Settings"),
        });
        base_actions.push(fda_action.clone());
        root_actions.push(fda_action);
    }
    let rows: Vec<Value> = bookmarks
        .iter()
        .map(|b| {
            let subtitle = if b.folder.is_empty() {
                format!("{} · {}", b.browser, b.url)
            } else {
                format!("{} · {} · {}", b.browser, b.folder, b.url)
            };
            json!({
                "id": b.id,
                "title": b.title,
                "subtitle": subtitle,
                "url": b.url,
                "browser": b.browser,
                "folder": b.folder,
                "accessories": [{"text": b.browser}],
                "keywords": [b.title, b.url, b.browser, b.folder],
                "actions": base_actions.clone()
            })
        })
        .collect();
    json!({
        "kind": "list",
        "xcastBrowserBookmarks": true,
        "warnings": warnings,
        "items": rows,
        "empty": i18n::text("No matching browser bookmarks found"),
        "actions": root_actions
    })
}

pub fn browser_tabs_view(tabs: &[BrowserTab]) -> Value {
    let rows: Vec<Value> = tabs
        .iter()
        .map(|t| {
            let mut accessories = vec![json!({"text": t.browser})];
            if t.active {
                accessories.push(json!({"text": i18n::text("Active")}));
            }
            json!({
                "id": t.id,
                "title": t.title,
                "subtitle": format!("{} · {}", t.browser, t.url),
                "url": t.url,
                "browser": t.browser,
                "tab": t,
                "accessories": accessories,
                "keywords": [t.title, t.url, t.browser],
                "actions": [
                    {"id": "focus-tab", "title": i18n::text("Switch to Tab")},
                    {"id": "copy-tab-url", "title": i18n::text("Copy Tab URL")},
                    {"id": "refresh-tabs", "title": i18n::text("Refresh Tabs")}
                ]
            })
        })
        .collect();
    json!({
        "kind": "list",
        "xcastBrowserTabs": true,
        "items": rows,
        "empty": i18n::text("No open browser tabs detected"),
        "actions": [
            {"id": "refresh-tabs", "title": i18n::text("Refresh Tabs")}
        ]
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn uninstall_views_include_app_and_artifact_icon_metadata() {
        let tmp = tempfile::tempdir().unwrap();
        let app_dir = tmp.path().join("Demo.app");
        let support_dir = tmp.path().join("Support");
        let plist_file = tmp.path().join("com.example.demo.plist");
        fs::create_dir_all(&app_dir).unwrap();
        fs::create_dir_all(&support_dir).unwrap();
        fs::write(&plist_file, b"plist").unwrap();

        let entry = Entry {
            id: "app:/Applications/Demo.app".into(),
            kind: xcast_core::EntryKind::Application,
            title: "Demo".into(),
            subtitle: "Application".into(),
            target: "/Applications/Demo.app".into(),
        };
        let apps_view = uninstall_apps_view(&[entry]);
        assert_eq!(apps_view["items"][0]["icon_file_path"], "/Applications/Demo.app");
        assert_eq!(apps_view["items"][0]["icon_fallback"], "app-window-16");
        assert_eq!(apps_view["items"][0]["icon_mask"], "roundedRectangle");

        let plan = app_uninstall::UninstallPlan {
            app_name: "Demo".into(),
            bundle_path: app_dir.clone(),
            bundle_id: Some("com.example.demo".into()),
            version: Some("1.0".into()),
            artifacts: vec![
                app_uninstall::UninstallArtifact {
                    path: app_dir.clone(),
                    kind: app_uninstall::ArtifactKind::ApplicationBundle,
                    size_bytes: 100,
                    selected: true,
                },
                app_uninstall::UninstallArtifact {
                    path: support_dir.clone(),
                    kind: app_uninstall::ArtifactKind::ApplicationSupport,
                    size_bytes: 50,
                    selected: true,
                },
                app_uninstall::UninstallArtifact {
                    path: plist_file.clone(),
                    kind: app_uninstall::ArtifactKind::Preferences,
                    size_bytes: 5,
                    selected: true,
                },
            ],
        };
        let review = uninstall_review_view(&plan, true);
        let items = review["items"].as_array().unwrap();
        assert_eq!(items[0]["id"], "uninstall-summary");
        assert_eq!(items[0]["icon_file_path"], app_dir.display().to_string());
        assert_eq!(items[0]["icon_fallback"], "app-window-16");
        assert_eq!(items[0]["icon_mask"], "roundedRectangle");

        assert_eq!(items[1]["icon_file_path"], app_dir.display().to_string());
        assert_eq!(items[1]["icon_fallback"], "app-window-16");
        assert_eq!(items[1]["icon_mask"], "roundedRectangle");

        assert_eq!(items[2]["icon_file_path"], support_dir.display().to_string());
        assert_eq!(items[2]["icon_fallback"], "folder-16");
        assert!(items[2]["icon_mask"].is_null());

        assert_eq!(items[3]["icon_file_path"], plist_file.display().to_string());
        assert_eq!(items[3]["icon_fallback"], "blank-document-16");
        assert!(items[3]["icon_mask"].is_null());
    }

    #[test]
    fn phase1_views_emit_expected_markers_swatches_and_actions() {
        let color = SavedColor::new("System Blue", 0, 122, 255, 255);
        let cv = colors_view(std::slice::from_ref(&color));
        assert_eq!(cv["xcastColors"], true);
        assert_eq!(cv["isShowingDetail"], true);
        assert_eq!(cv["items"][0]["swatchRgba"], color.rgba_u32());
        assert_eq!(cv["items"][0]["hex"], "#007AFF");
        let action_ids: Vec<&str> = cv["items"][0]["actions"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|a| a["id"].as_str())
            .collect();
        assert!(action_ids.contains(&"copy-hex"));
        assert!(action_ids.contains(&"copy-rgb"));
        assert!(action_ids.contains(&"copy-hsl"));
        assert!(action_ids.contains(&"copy-css"));
        assert!(action_ids.contains(&"copy-swiftui"));
        assert!(action_ids.contains(&"toggle-pin"));
        assert!(action_ids.contains(&"delete-color"));

        let sv = shortcuts_view(&[ShortcutEntry { name: "Morning Routine".into() }]);
        assert_eq!(sv["xcastShortcuts"], true);
        assert_eq!(sv["items"][0]["name"], "Morning Routine");

        let rv = reminders_view(
            &[ReminderRecord {
                id: "rem-1".into(),
                title: "Buy milk".into(),
                notes: "2%".into(),
                list: "Groceries".into(),
                completed: false,
                priority: 1,
                due_unix: None,
                due_iso: "2026-12-10T17:00:00Z".into(),
            }],
            false,
        );
        assert_eq!(rv["xcastReminders"], true);
        assert_eq!(rv["items"][0]["title"], "[ ] Buy milk");

        let nv = apple_notes_view(&[AppleNoteRecord {
            id: "note-1".into(),
            name: "Project Ideas".into(),
            folder: "Notes".into(),
            snippet: "Build XCast".into(),
            modified: "2026-12-05".into(),
        }]);
        assert_eq!(nv["xcastAppleNotes"], true);
        assert_eq!(nv["isShowingDetail"], true);

        let bv = browser_bookmarks_view(
            &[BrowserBookmark {
                id: "bm-1".into(),
                title: "Rust".into(),
                url: "https://www.rust-lang.org".into(),
                browser: "Safari".into(),
                folder: "Favorites".into(),
            }],
            &["Safari Full Disk Access needed".into()],
        );
        assert_eq!(bv["xcastBrowserBookmarks"], true);
        assert_eq!(bv["warnings"][0], "Safari Full Disk Access needed");

        let tv = browser_tabs_view(&[BrowserTab {
            id: "tab-1".into(),
            title: "Docs".into(),
            url: "https://docs.rs".into(),
            browser: "Google Chrome".into(),
            window_index: Some(1),
            tab_index: Some(2),
            bridge_tab_id: None,
            active: true,
        }]);
        assert_eq!(tv["xcastBrowserTabs"], true);
        assert_eq!(tv["items"][0]["tab"]["browser"], "Google Chrome");
    }

    #[test]
    fn translator_accessibility_required_state_exposes_settings_action_and_status() {
        let view = translator_result_view(
            "auto",
            BIDIRECTIONAL_ZH_EN_ID,
            "",
            "",
            "",
            &TranslatorPageState::AccessibilityRequired,
            None,
        );
        assert_eq!(view["kind"], "detail");
        assert_eq!(view["xcastTranslationResult"], true);
        assert_eq!(view["isLoading"], false);
        assert_eq!(
            view["metadata"][1]["tag_items"][0]["text"],
            i18n::text("Permission Required")
        );
        assert_eq!(view["metadata"][1]["tag_items"][0]["color"], "#F59E0B");
        let action_ids: Vec<&str> = view["actions"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|a| a["id"].as_str())
            .collect();
        assert_eq!(
            action_ids,
            vec![
                "open-accessibility-settings",
                "refresh-selection",
                "open-reply",
                "open-manual-translator",
                "history",
            ]
        );

        let no_sel = translator_result_view(
            "auto",
            BIDIRECTIONAL_ZH_EN_ID,
            "",
            "",
            "",
            &TranslatorPageState::NoSelection,
            None,
        );
        let no_sel_actions: Vec<&str> = no_sel["actions"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|a| a["id"].as_str())
            .collect();
        assert!(no_sel_actions.contains(&"open-accessibility-settings"));
        assert!(no_sel_actions.contains(&"open-reply"));

        let done = translator_result_view(
            "zh-CN",
            "en",
            "你好",
            "Hello",
            "OpenAI",
            &TranslatorPageState::Done,
            None,
        );
        let done_actions: Vec<&str> = done["actions"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|a| a["id"].as_str())
            .collect();
        assert!(done_actions.contains(&"open-reply"));
    }

    #[test]
    fn translator_result_view_shows_segment_progress_and_preserves_partial_on_error() {
        let streaming = translator_result_view(
            "zh-CN",
            "en",
            "Paragraph 1\n\nParagraph 2",
            "Translated segment 1",
            "OpenAI",
            &TranslatorPageState::Translating,
            Some((2, 5)),
        );
        assert_eq!(
            streaming["metadata"][1]["tag_items"][0]["text"],
            format!("{} 2/5…", i18n::text("Segment"))
        );
        assert_eq!(streaming["metadata"][2]["title"], i18n::text("Segments"));
        assert_eq!(streaming["metadata"][2]["text"], "2/5");

        let done = translator_result_view(
            "zh-CN",
            "en",
            "Paragraph 1\n\nParagraph 2",
            "All translated",
            "OpenAI",
            &TranslatorPageState::Done,
            Some((5, 5)),
        );
        assert_eq!(done["metadata"][2]["title"], i18n::text("Segments"));
        assert_eq!(done["metadata"][2]["text"], "5");

        let err = translator_result_view(
            "zh-CN",
            "en",
            "Paragraph 1\n\nParagraph 2",
            "Translated segment 1",
            "OpenAI",
            &TranslatorPageState::Error("AI connection closed".into()),
            Some((2, 5)),
        );
        let md = err["markdown"].as_str().unwrap();
        assert!(md.contains(&i18n::text("Partial Translation")));
        assert!(md.contains("Translated segment 1"));
        let err_actions: Vec<&str> = err["actions"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|a| a["id"].as_str())
            .collect();
        assert_eq!(err_actions[0], "copy-translation");
    }

    #[test]
    fn translator_reply_view_emits_expected_fields_and_actions() {
        let draft = translator_reply_view("你好，请查收", "", "", false, None);
        assert_eq!(draft["kind"], "form");
        assert_eq!(draft["xcastLocalSettings"], true);
        assert_eq!(draft["xcastTranslationReply"], true);
        assert_eq!(draft["fields"][0]["id"], "reply");
        assert_eq!(draft["fields"][0]["kind"], "textarea");
        let draft_ids: Vec<&str> = draft["actions"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|a| a["id"].as_str())
            .collect();
        assert_eq!(draft_ids[0], "translate-reply");

        let done_en = translator_reply_view(
            "好的，谢谢",
            "Sounds good, thank you.",
            "en",
            false,
            None,
        );
        let done_en_ids: Vec<&str> = done_en["actions"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|a| a["id"].as_str())
            .collect();
        assert_eq!(
            done_en_ids,
            vec![
                "copy-reply",
                "paste-reply",
                "translate-to-zh",
                "translate-reply",
                "clear-reply",
                "open-translation",
            ]
        );

        let done_zh = translator_reply_view(
            "Thanks for the update",
            "谢谢你的更新",
            "zh-CN",
            false,
            None,
        );
        let done_zh_ids: Vec<&str> = done_zh["actions"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|a| a["id"].as_str())
            .collect();
        assert_eq!(done_zh_ids[0], "copy-reply");
        assert_eq!(done_zh_ids[2], "translate-to-en");

        let mixed = translator_reply_view(
            "hello 你好",
            "",
            "",
            false,
            Some(ZhEnDetection::Mixed),
        );
        let mixed_ids: Vec<&str> = mixed["actions"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|a| a["id"].as_str())
            .collect();
        assert_eq!(
            mixed_ids,
            vec!["translate-to-en", "translate-to-zh", "open-translation"]
        );
    }

    #[test]
    fn permission_recovery_actions_appear_when_needed() {
        let with_warning = browser_bookmarks_view(
            &[BrowserBookmark {
                id: "bm-1".into(),
                title: "Docs".into(),
                url: "https://example.com".into(),
                browser: "Chrome".into(),
                folder: "Bar".into(),
            }],
            &["Safari bookmarks require Full Disk Access".into()],
        );
        let root_ids: Vec<&str> = with_warning["actions"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|a| a["id"].as_str())
            .collect();
        assert!(root_ids.contains(&"open-full-disk-access"));
        let item_ids: Vec<&str> = with_warning["items"][0]["actions"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|a| a["id"].as_str())
            .collect();
        assert!(item_ids.contains(&"open-full-disk-access"));

        let without_warning = browser_bookmarks_view(&[], &[]);
        let no_fda: Vec<&str> = without_warning["actions"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|a| a["id"].as_str())
            .collect();
        assert!(!no_fda.contains(&"open-full-disk-access"));

        let empty_menu = menu_items_view("Finder", 100, &[]);
        let empty_menu_ids: Vec<&str> = empty_menu["actions"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|a| a["id"].as_str())
            .collect();
        assert!(empty_menu_ids.contains(&"open-accessibility-settings"));

        let populated_menu = menu_items_view(
            "Finder",
            100,
            &[MenuItemRecord {
                id: "1.0".into(),
                title: "New Window".into(),
                path: "File → New Window".into(),
                shortcut: "⌘N".into(),
            }],
        );
        let populated_ids: Vec<&str> = populated_menu["actions"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|a| a["id"].as_str())
            .collect();
        assert!(!populated_ids.contains(&"open-accessibility-settings"));
    }

    #[test]
    fn menu_items_view_with_frecency_ranks_by_score_and_exposes_reset_actions() {
        let items = vec![
            MenuItemRecord {
                id: "1.0".into(),
                title: "New Window".into(),
                path: "File".into(),
                shortcut: "⌘N".into(),
            },
            MenuItemRecord {
                id: "1.1".into(),
                title: "Close Window".into(),
                path: "File".into(),
                shortcut: "⌘W".into(),
            },
            MenuItemRecord {
                id: "2.0".into(),
                title: "Reload Page".into(),
                path: "View → Reload Page".into(),
                shortcut: "⌘R".into(),
            },
            MenuItemRecord {
                id: "2.1".into(),
                title: "Actual Size".into(),
                path: "View".into(),
                shortcut: "⌘0".into(),
            },
        ];

        assert_eq!(menu_item_frecency_key(&items[0]), "File → New Window");
        assert_eq!(menu_item_frecency_key(&items[1]), "File → Close Window");
        assert_eq!(menu_item_frecency_key(&items[2]), "View → Reload Page");

        let mut scores = HashMap::new();
        scores.insert("View → Reload Page".to_owned(), 4.5);
        scores.insert("File → Close Window".to_owned(), 2.0);
        scores.insert("View → Actual Size".to_owned(), f64::NAN);

        let view = menu_items_view_with_frecency("Safari", 42, &items, &scores);
        let rows = view["items"].as_array().unwrap();
        let ordered_titles: Vec<&str> = rows
            .iter()
            .map(|r| r["title"].as_str().unwrap())
            .collect();
        // Ranked by score desc (Reload Page 4.5, Close Window 2.0), then AX order (New Window, Actual Size).
        assert_eq!(
            ordered_titles,
            vec!["Reload Page", "Close Window", "New Window", "Actual Size"]
        );

        let used_actions: Vec<&str> = rows[0]["actions"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|a| a["id"].as_str())
            .collect();
        assert_eq!(rows[0]["used"], true);
        assert_eq!(rows[0]["menuPath"], "View → Reload Page");
        assert!(used_actions.contains(&ACTION_RESET_MENU_ITEM_USAGE));
        assert!(used_actions.contains(&ACTION_RESET_ALL_MENU_USAGE));

        let unused_actions: Vec<&str> = rows[2]["actions"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|a| a["id"].as_str())
            .collect();
        assert_eq!(rows[2]["used"], false);
        assert!(!unused_actions.contains(&ACTION_RESET_MENU_ITEM_USAGE));
        assert!(unused_actions.contains(&ACTION_RESET_ALL_MENU_USAGE));

        let root_actions: Vec<&str> = view["actions"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|a| a["id"].as_str())
            .collect();
        assert!(root_actions.contains(&ACTION_RESET_ALL_MENU_USAGE));

        // Delegated menu_items_view with empty scores preserves AX order and omits reset actions.
        let default_view = menu_items_view("Safari", 42, &items);
        let default_titles: Vec<&str> = default_view["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["title"].as_str().unwrap())
            .collect();
        assert_eq!(
            default_titles,
            vec!["New Window", "Close Window", "Reload Page", "Actual Size"]
        );
        let default_root_actions: Vec<&str> = default_view["actions"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|a| a["id"].as_str())
            .collect();
        assert!(!default_root_actions.contains(&ACTION_RESET_ALL_MENU_USAGE));
    }

    #[test]
    fn dictation_view_with_streaming_exposes_enter_and_bare_esc_shortcuts() {
        let settings = DictationSettings::default();
        let history = DictationHistory::default();

        let streaming = dictation_view_with_streaming(&settings, &history, &[], "hello", true);
        assert_eq!(streaming["xcastDictationStreaming"], true);
        let actions = streaming["actions"].as_array().unwrap();
        let stop = actions
            .iter()
            .find(|a| a["id"] == "dictate-stream-toggle")
            .unwrap();
        assert_eq!(stop["shortcut"], json!({"modifiers": [], "key": "enter"}));
        let cancel = actions
            .iter()
            .find(|a| a["id"] == "dictate-stream-cancel")
            .unwrap();
        assert_eq!(cancel["shortcut"], json!({"modifiers": [], "key": "escape"}));
        let banner = streaming["fields"][4]["text"].as_str().unwrap();
        assert!(banner.contains("Enter"));
        assert!(banner.contains("Esc"));

        let idle = dictation_view_with_streaming(&settings, &history, &[], "", false);
        assert_eq!(idle["xcastDictationStreaming"], false);
        let idle_actions = idle["actions"].as_array().unwrap();
        assert!(idle_actions.iter().all(|a| a.get("shortcut").is_none()));
    }
}
