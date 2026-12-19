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
    window_workflows::{
        auto_grid_dimensions, compute_grid_cell_spec_rect, compute_grid_cell_target,
        grid_position_slots_for_layout, is_xcast_self_window, list_active_displays,
        list_tileable_app_groups, parse_display_move_query, parse_grid_position,
        plan_app_window_tiling, plan_move_tiled_windows_to_display, plan_specific_windows_tiling,
        resolve_active_non_xcast_window, resolve_desktop_index,
        resolve_move_tiled_source_desktop_id, usable_active_desktops, AppMatch, AppTileLayout,
        DesktopInfo, GridCellSpec, GridPositionSlot, MoveTiledSourceMode, PinnedTileState,
        TileScope, WindowGaps, WindowInfo,
    },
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

pub fn wrapped_2026_view(summary: &xcast_core::wrapped::WrappedSummary) -> Value {
    let markdown = xcast_core::wrapped::render_wrapped_markdown(summary);
    let top_label = summary
        .top_commands
        .first()
        .map(|c| format!("{} ({}×)", c.title, c.launches))
        .unwrap_or_else(|| i18n::text("None yet"));
    json!({
        "kind": "detail",
        "xcastHost": "wrapped-2026",
        "markdown": markdown,
        "metadata": [
            {"title": i18n::text("Year"), "text": summary.year.to_string()},
            {"title": i18n::text("Total Launches"), "text": summary.total_launches.to_string()},
            {"title": i18n::text("Unique Commands"), "text": summary.unique_commands_used.to_string()},
            {"title": i18n::text("Top Command"), "text": top_label},
            {"title": i18n::text("Notes"), "text": summary.counts.notes.to_string()},
            {"title": i18n::text("Calculations"), "text": summary.counts.calculations.to_string()},
            {"title": i18n::text("AI Chats"), "text": summary.counts.ai_chats.to_string()},
            {"title": i18n::text("Privacy"), "text": i18n::text("100% local · no account")}
        ],
        "actions": [
            {"id": "copy-summary", "title": i18n::text("Copy Wrapped Summary")},
            {"id": "export-svg", "title": i18n::text("Export Wallpaper (SVG)")},
            {"id": "export-png", "title": i18n::text("Export Wallpaper (PNG)")}
        ]
    })
}

pub fn manage_widgets_view(
    config: &xcast_core::widgets::WidgetsConfig,
    discovered: &[crate::extension::DiscoveredExtensionWidget],
    snapshots: &std::collections::HashMap<String, xcast_core::widgets::WidgetSnapshot>,
) -> Value {
    use xcast_core::widgets::{BuiltinWidgetKind, WidgetSource};
    let mut items = Vec::new();
    for slot in &config.slots {
        let state = if slot.enabled { "Shown" } else { "Hidden" };
        let status = match snapshots.get(&slot.id) {
            Some(snap) if snap.is_stale => " · Stale",
            Some(snap) if snap.is_loading => " · Loading",
            Some(_) => " · Ready",
            None => "",
        };
        let configurable = matches!(slot.source, WidgetSource::Builtin { kind } if kind.is_configurable());
        let mut actions = vec![
            json!({"id": "toggle-slot", "title": i18n::text(if slot.enabled { "Hide Widget" } else { "Show Widget" })}),
            json!({"id": "cycle-width", "title": i18n::text("Cycle Width")}),
            json!({"id": "move-up", "title": i18n::text("Move Up")}),
            json!({"id": "move-down", "title": i18n::text("Move Down")}),
            json!({"id": "refresh-slot", "title": i18n::text("Refresh Now")}),
        ];
        if configurable {
            actions.push(json!({"id": "configure-slot", "title": i18n::text("Configure…")}));
        }
        actions.push(json!({"id": "remove-slot", "title": i18n::text("Remove Widget"), "style": "destructive"}));
        let cfg_hint = match &slot.source {
            WidgetSource::Builtin { kind: BuiltinWidgetKind::Weather } => {
                slot.config.get("location").map(|s| format!(" · {s}")).unwrap_or_default()
            }
            WidgetSource::Builtin { kind: BuiltinWidgetKind::FlightTracking } => {
                slot.config.get("flight").map(|s| format!(" · {s}")).unwrap_or_default()
            }
            WidgetSource::Builtin { kind: BuiltinWidgetKind::NextMeeting } => {
                slot.config.get("days").map(|s| format!(" · {s}d")).unwrap_or_default()
            }
            WidgetSource::Builtin { kind: BuiltinWidgetKind::LatestNotes } => {
                slot.config.get("limit").map(|s| format!(" · {s} notes")).unwrap_or_default()
            }
            _ => String::new(),
        };
        items.push(json!({
            "id": format!("slot:{}", slot.id),
            "title": slot.source.display_title(),
            "subtitle": format!("{} · {}{}{}", slot.width.label(), i18n::text(state), status, cfg_hint),
            "section_title": i18n::text("Configured Widgets"),
            "icon": match &slot.source {
                WidgetSource::Builtin { kind } => kind.icon(),
                WidgetSource::Extension { .. } => "app-window-grid-2x2-16",
            },
            "actions": actions
        }));
    }

    items.push(json!({
        "id": "ctrl:toggle-strip",
        "title": i18n::text(if config.show_in_root_search { "Hide Widget Strip in Root Search" } else { "Show Widget Strip in Root Search" }),
        "subtitle": format!("{}/{} {}", config.enabled_count(), xcast_core::widgets::MAX_WIDGET_SLOTS, i18n::text("enabled slots")),
        "section_title": i18n::text("Quick Controls"),
        "icon": "app-window-grid-2x2-16",
        "actions": [{"id": "toggle-strip", "title": i18n::text("Toggle Root Search Widget Strip")}]
    }));
    items.push(json!({
        "id": "ctrl:starter",
        "title": i18n::text("Add Starter Widgets (Notes + AI Usage)"),
        "subtitle": i18n::text("100% local, zero network or account needed"),
        "section_title": i18n::text("Quick Controls"),
        "icon": "stars-16",
        "actions": [{"id": "add-starter", "title": i18n::text("Add Starter Widgets")}]
    }));
    items.push(json!({
        "id": "ctrl:refresh-all",
        "title": i18n::text("Refresh All Widgets"),
        "subtitle": i18n::text("Update all enabled Root Search widgets now"),
        "section_title": i18n::text("Quick Controls"),
        "icon": "arrow-clockwise-16",
        "actions": [{"id": "refresh-all", "title": i18n::text("Refresh All Widgets")}]
    }));

    for kind in BuiltinWidgetKind::all() {
        let already = config.slots.iter().any(|s| s.id == format!("builtin:{}", kind.id()));
        items.push(json!({
            "id": format!("add-builtin:{}", kind.id()),
            "title": i18n::text(kind.title()),
            "subtitle": if already {
                i18n::text("Already added")
            } else {
                format!("{} · {}", i18n::text("Built-in"), kind.default_width().label())
            },
            "section_title": i18n::text("Add Built-In Widget"),
            "icon": kind.icon(),
            "actions": [{"id": "add-builtin", "title": i18n::text("Add Widget")}]
        }));
    }

    for ext in discovered {
        let slot_id = format!("ext:{}:{}", ext.extension_name, ext.widget_name);
        let already = config.slots.iter().any(|s| s.id == slot_id);
        items.push(json!({
            "id": format!("add-ext:{}::{}", ext.extension_dir.to_string_lossy(), ext.widget_name),
            "title": ext.widget_title,
            "subtitle": if already {
                format!("{} · {}", ext.extension_title, i18n::text("Already added"))
            } else {
                format!("{} · {}s", ext.extension_title, ext.interval_seconds)
            },
            "section_title": i18n::text("Add Extension Widget"),
            "icon": ext.icon.as_deref().unwrap_or("app-window-grid-2x2-16"),
            "actions": [{"id": "add-ext", "title": i18n::text("Add Extension Widget")}]
        }));
    }

    json!({
        "kind": "list",
        "xcastHost": "widgets",
        "items": items,
        "actions": [
            {"id": "toggle-strip", "title": i18n::text("Toggle Root Search Widget Strip")},
            {"id": "refresh-all", "title": i18n::text("Refresh All Widgets")}
        ]
    })
}

pub fn configure_widget_form_view(slot: &xcast_core::widgets::WidgetSlot) -> Value {
    use xcast_core::widgets::{BuiltinWidgetKind, WidgetSource};
    let (key, label, default_val, placeholder) = match &slot.source {
        WidgetSource::Builtin { kind: BuiltinWidgetKind::Weather } => {
            ("location", "Location", "San Francisco", "City name, e.g. Tokyo")
        }
        WidgetSource::Builtin { kind: BuiltinWidgetKind::FlightTracking } => {
            ("flight", "Flight Code", "", "e.g. AA100 or UA888")
        }
        WidgetSource::Builtin { kind: BuiltinWidgetKind::NextMeeting } => {
            ("days", "Lookahead Days", "2", "1–14")
        }
        WidgetSource::Builtin { kind: BuiltinWidgetKind::LatestNotes } => {
            ("limit", "Notes to Show", "3", "1–6")
        }
        _ => ("value", "Setting", "", ""),
    };
    let current = slot
        .config
        .get(key)
        .map(String::as_str)
        .unwrap_or(default_val);
    json!({
        "kind": "form",
        "xcastHost": "widgets-config",
        "xcastLocalSettings": true,
        "fields": [
            {
                "id": key,
                "kind": "textfield",
                "title": i18n::text(label),
                "value": current,
                "placeholder": placeholder
            }
        ],
        "actions": [{"id": "save", "title": i18n::text("Save Widget Setting")}]
    })
}

pub fn import_mcp_servers_view(sources: &[xcast_core::mcp::McpImportSource]) -> Value {
    let mut items = Vec::new();
    for (s_idx, src) in sources.iter().enumerate() {
        for (idx, srv) in src.servers.iter().enumerate() {
            let target = srv
                .command
                .as_deref()
                .or(srv.url.as_deref())
                .unwrap_or("");
            items.push(json!({
                "id": format!("import:{s_idx}:{idx}"),
                "title": srv.name,
                "subtitle": format!("{} · {} · {}", src.label, srv.transport, target),
                "section_title": format!("{} ({})", src.label, src.path.display()),
                "icon": "download-16",
                "actions": [
                    {"id": "import-one", "title": i18n::text("Import Server")},
                    {"id": "import-all", "title": i18n::text("Import All Discovered Servers")}
                ]
            }));
        }
    }
    json!({
        "kind": "list",
        "xcastHost": "mcp-import",
        "items": items,
        "empty": i18n::text("No importable MCP server configs found in Claude Desktop, Cursor, Windsurf, or Codex."),
        "actions": [
            {"id": "import-all", "title": i18n::text("Import All Discovered Servers")}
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
                "id": "rewrite_level",
                "kind": "dropdown",
                "title": i18n::text("Rewrite Level"),
                "value": settings.rewrite_level.id(),
                "options": [
                    {"value": "none", "title": i18n::text("None (Raw)")},
                    {"value": "light", "title": i18n::text("Light")},
                    {"value": "strong", "title": i18n::text("Strong")}
                ]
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

const POSITION_GRID_LAYOUTS: &[AppTileLayout] = &[
    AppTileLayout::HalvesHorizontal,
    AppTileLayout::HalvesVertical,
    AppTileLayout::Quarters,
    AppTileLayout::ThirdsHorizontal,
    AppTileLayout::ThirdsVertical,
    AppTileLayout::FourthsHorizontal,
    AppTileLayout::FifthsHorizontal,
    AppTileLayout::Sixths,
    AppTileLayout::SixthsVertical,
    AppTileLayout::Eighths,
    AppTileLayout::EighthsVertical,
    AppTileLayout::Ninths,
    AppTileLayout::Tenths,
    AppTileLayout::TenthsVertical,
    AppTileLayout::Twelfths,
    AppTileLayout::TwelfthsVertical,
];

fn normalize_filter_text(raw: &str) -> String {
    raw.trim().to_lowercase().replace('×', "x")
}

fn tokens_match_haystack(query: &str, haystack: &str) -> bool {
    let norm_query = normalize_filter_text(query);
    if norm_query.is_empty() {
        return true;
    }
    let norm_haystack = normalize_filter_text(haystack);
    norm_query
        .split_whitespace()
        .all(|token| norm_haystack.contains(token))
}

fn format_display_name(index: usize) -> String {
    format!("{} {}", i18n::text("Display"), index + 1)
}

fn format_display_resolution(desktop: &DesktopInfo) -> String {
    format!(
        "{}×{}",
        desktop.frame.width.round() as i64,
        desktop.frame.height.round() as i64
    )
}

fn resolve_picker_desktop<'a>(
    windows: &[WindowInfo],
    desktops: &[DesktopInfo],
    active_desktops: &'a [DesktopInfo],
    target_desktop_id: Option<&str>,
    preferred_window: Option<&WindowInfo>,
) -> Option<(usize, &'a DesktopInfo)> {
    if active_desktops.is_empty() {
        return None;
    }
    if let Some(tid) = target_desktop_id.map(str::trim).filter(|s| !s.is_empty()) {
        if let Some((idx, desktop)) = active_desktops
            .iter()
            .enumerate()
            .find(|(_, d)| d.id == tid)
        {
            return Some((idx, desktop));
        }
    }
    if let Some(win) = preferred_window {
        let idx = resolve_desktop_index(win, active_desktops);
        return Some((idx, &active_desktops[idx]));
    }
    if let Some(win) = resolve_active_non_xcast_window(windows, desktops) {
        let idx = resolve_desktop_index(win, active_desktops);
        return Some((idx, &active_desktops[idx]));
    }
    Some((0, &active_desktops[0]))
}

fn render_grid_ascii_preview(cell: GridCellSpec) -> String {
    let mut lines = Vec::with_capacity(usize::from(cell.rows));
    for r in 0..cell.rows {
        let mut row_cells = Vec::with_capacity(usize::from(cell.cols));
        for c in 0..cell.cols {
            let active = c >= cell.col
                && c < cell.col.saturating_add(cell.col_span)
                && r >= cell.row
                && r < cell.row.saturating_add(cell.row_span);
            row_cells.push(if active { "[■]" } else { "[·]" });
        }
        lines.push(row_cells.join(" "));
    }
    format!("```text\n{}\n```", lines.join("\n"))
}

fn layout_badge_label(layout: AppTileLayout, window_count: usize) -> String {
    match layout {
        AppTileLayout::AutoGrid => {
            if window_count == 0 {
                i18n::text("Auto")
            } else {
                let (c, r) = auto_grid_dimensions(window_count);
                format!("{c}×{r}")
            }
        }
        AppTileLayout::MasterStackHalf => "1/2".to_owned(),
        AppTileLayout::MasterStackTwoThirds => "2/3".to_owned(),
        AppTileLayout::Cascade => i18n::text("Cascade"),
        _ => layout
            .grid_dimensions()
            .map(|(c, r)| format!("{c}×{r}"))
            .unwrap_or_else(|| layout.id()),
    }
}

pub fn window_switcher_view(
    windows: &[WindowInfo],
    desktops: &[DesktopInfo],
    selected_tile_ids: &[String],
) -> Value {
    let active_desktops = usable_active_desktops(desktops);
    let selectable_selected_ids: Vec<&str> = selected_tile_ids
        .iter()
        .map(String::as_str)
        .filter(|id| {
            windows.iter().any(|w| {
                w.id == *id && window_is_selectable_for_tiling(w, desktops, &active_desktops)
            })
        })
        .collect();
    let selected_count = selectable_selected_ids.len();
    let tile_selected_title = format!(
        "{} ({selected_count})…",
        i18n::text("Tile Selected Windows")
    );

    let items = windows
        .iter()
        .map(|window| {
            let title = if window.title.trim().is_empty() {
                window.app_name.clone()
            } else {
                window.title.clone()
            };
            let display_idx = active_desktops
                .iter()
                .position(|d| !window.desktop_id.is_empty() && d.id == window.desktop_id)
                .unwrap_or_else(|| {
                    if active_desktops.is_empty() {
                        0
                    } else {
                        resolve_desktop_index(window, &active_desktops)
                    }
                });
            let bounds_label = match window.bounds {
                Some(rect) => format!(
                    "{}×{}",
                    rect.width.round() as i64,
                    rect.height.round() as i64
                ),
                None => i18n::text("Fullscreen"),
            };
            let display_text = format!("{} · {bounds_label}", format_display_name(display_idx));
            let subtitle = if window.app_name.trim().is_empty() {
                display_text
            } else {
                format!("{} · {display_text}", window.app_name)
            };

            let app_label = if !window.app_name.trim().is_empty() {
                window.app_name.trim()
            } else {
                window.bundle_id.trim()
            };
            let can_select_for_tile =
                window_is_selectable_for_tiling(window, desktops, &active_desktops);
            let tile_pos = can_select_for_tile
                .then(|| selectable_selected_ids.iter().position(|id| *id == window.id))
                .flatten();

            let mut actions = vec![
                json!({"id": "focus", "title": i18n::text("Switch to Window")}),
                json!({"id": "position-grid", "title": i18n::text("Position on Grid…")}),
            ];
            if can_select_for_tile {
                actions.push(json!({
                    "id": "toggle-tile-select",
                    "title": i18n::text("Toggle Tile Selection"),
                }));
            }
            if !is_xcast_self_window(window) && selected_count > 0 {
                actions.push(json!({
                    "id": "tile-selected",
                    "title": tile_selected_title,
                }));
            }
            if !is_xcast_self_window(window) && !app_label.is_empty() {
                let tile_title = format!(
                    "{} \"{app_label}\" {}",
                    i18n::text("Tile All"),
                    i18n::text("Windows…")
                );
                actions.push(json!({"id": "tile-app", "title": tile_title}));
            }
            actions.extend([
                json!({"id": "tile:xcast:win-left-half", "title": i18n::text("Window: Left Half")}),
                json!({"id": "tile:xcast:win-right-half", "title": i18n::text("Window: Right Half")}),
                json!({"id": "tile:xcast:win-maximize", "title": i18n::text("Window: Maximize")}),
                json!({"id": "tile:xcast:win-center", "title": i18n::text("Window: Center")}),
                json!({"id": "tile:xcast:win-next-display", "title": i18n::text("Window: Next Display")}),
                json!({"id": "refresh", "title": i18n::text("Refresh Window List")}),
            ]);

            let mut row = json!({
                "id": window.id,
                "windowId": window.id,
                "appName": window.app_name,
                "bundleId": window.bundle_id,
                "desktopId": window.desktop_id,
                "title": title,
                "subtitle": subtitle,
                "canSelectForTile": can_select_for_tile,
                "isSelectedForTile": tile_pos.is_some(),
                "keywords": [window.app_name, window.bundle_id, window.title],
                "actions": actions,
            });
            if let Some(pos) = tile_pos {
                let badge = if selected_count > 1 {
                    format!("✓ Tile #{}", pos + 1)
                } else {
                    "✓ Tile".to_owned()
                };
                row["accessories"] = json!([{"text": badge}]);
            }
            if !window.app_path.trim().is_empty() {
                row["icon_file_path"] = json!(window.app_path);
                row["icon_fallback"] = json!("app-window-16");
                row["icon_mask"] = json!("roundedRectangle");
            } else if let Some(icon) = crate::resolve_quicklink_icon(Some("app-window-16")) {
                row["icon_path"] = json!(icon);
            }
            row
        })
        .collect::<Vec<_>>();

    let mut top_actions = Vec::new();
    if selected_count > 0 {
        top_actions.push(json!({
            "id": "tile-selected",
            "title": tile_selected_title,
        }));
    }
    top_actions.push(json!({"id": "refresh", "title": i18n::text("Refresh Window List")}));

    json!({
        "kind": "list",
        "xcastWindowSwitcher": true,
        "items": items,
        "empty": i18n::text("No open windows found"),
        "actions": top_actions,
    })
}

fn format_window_display_name(window: &WindowInfo, active_desktops: &[DesktopInfo]) -> String {
    if active_desktops.is_empty() {
        return i18n::text("Display");
    }
    let idx = active_desktops
        .iter()
        .position(|d| !window.desktop_id.is_empty() && d.id == window.desktop_id)
        .unwrap_or_else(|| resolve_desktop_index(window, active_desktops));
    format_display_name(idx)
}

fn window_is_selectable_for_tiling(
    window: &WindowInfo,
    desktops: &[DesktopInfo],
    active_desktops: &[DesktopInfo],
) -> bool {
    if is_xcast_self_window(window) || window.fullscreen || !window.positionable {
        return false;
    }
    if !window.desktop_id.is_empty() && !active_desktops.is_empty() {
        if let Some(d) = desktops.iter().find(|d| d.id == window.desktop_id) {
            if !d.active || d.desktop_type == "fullscreen" {
                return false;
            }
        }
    }
    true
}

pub fn default_selectable_tile_window_ids(
    windows: &[WindowInfo],
    desktops: &[DesktopInfo],
    selected_app: Option<&AppMatch>,
    target_desktop_id: Option<&str>,
    scope: TileScope,
) -> Vec<String> {
    let active_desktops = usable_active_desktops(desktops);
    let preferred_window = match selected_app {
        Some(app) if !matches!(app, AppMatch::ActiveApp) => windows
            .iter()
            .find(|w| !is_xcast_self_window(w) && app.matches(w) && w.active)
            .or_else(|| {
                windows.iter().find(|w| {
                    !is_xcast_self_window(w) && app.matches(w) && !w.fullscreen && w.positionable
                })
            }),
        _ => resolve_active_non_xcast_window(windows, desktops),
    };
    let resolved_desktop = resolve_picker_desktop(
        windows,
        desktops,
        &active_desktops,
        target_desktop_id,
        preferred_window,
    );
    let resolved_desktop_id = resolved_desktop.map(|(_, d)| d.id.as_str());
    let effective_match = match selected_app {
        Some(app) if !matches!(app, AppMatch::ActiveApp) => Some(app.clone()),
        _ => preferred_window.map(AppMatch::from_window),
    };
    if let Some(app) = effective_match.as_ref() {
        if let Ok(plan) = plan_app_window_tiling(
            windows,
            desktops,
            app,
            resolved_desktop_id,
            scope,
            AppTileLayout::AutoGrid,
            WindowGaps::default(),
        ) {
            return plan.assignments.into_iter().map(|a| a.window_id).collect();
        }
    }
    windows
        .iter()
        .filter(|w| window_is_selectable_for_tiling(w, desktops, &active_desktops))
        .map(|w| w.id.clone())
        .collect()
}

#[allow(clippy::too_many_arguments)]
pub fn select_tile_windows_view(
    windows: &[WindowInfo],
    desktops: &[DesktopInfo],
    selected_app: Option<&AppMatch>,
    target_desktop_id: Option<&str>,
    selected_window_ids: &[String],
    show_all_apps: bool,
    query: &str,
) -> Value {
    let active_desktops = usable_active_desktops(desktops);
    let preferred_window = match selected_app {
        Some(app) if !matches!(app, AppMatch::ActiveApp) => windows
            .iter()
            .find(|w| !is_xcast_self_window(w) && app.matches(w) && w.active)
            .or_else(|| {
                windows.iter().find(|w| {
                    !is_xcast_self_window(w) && app.matches(w) && !w.fullscreen && w.positionable
                })
            })
            .or_else(|| windows.iter().find(|w| !is_xcast_self_window(w) && app.matches(w))),
        _ => resolve_active_non_xcast_window(windows, desktops),
    };
    let resolved_desktop = resolve_picker_desktop(
        windows,
        desktops,
        &active_desktops,
        target_desktop_id,
        preferred_window,
    );
    let display_label = resolved_desktop
        .map(|(idx, _)| format_display_name(idx))
        .unwrap_or_else(|| i18n::text("Display"));

    let effective_match = match selected_app {
        Some(app) if !matches!(app, AppMatch::ActiveApp) => Some(app.clone()),
        _ => preferred_window.map(AppMatch::from_window),
    };
    let app_label = preferred_window
        .map(|w| {
            if !w.app_name.trim().is_empty() {
                w.app_name.trim().to_owned()
            } else {
                w.bundle_id.trim().to_owned()
            }
        })
        .or_else(|| effective_match.as_ref().map(AppMatch::describe))
        .unwrap_or_default();

    let all_candidates: Vec<&WindowInfo> = windows
        .iter()
        .filter(|w| window_is_selectable_for_tiling(w, desktops, &active_desktops))
        .collect();
    let visible_candidates: Vec<&WindowInfo> = if show_all_apps || effective_match.is_none() {
        all_candidates.clone()
    } else if let Some(app) = effective_match.as_ref() {
        all_candidates
            .iter()
            .copied()
            .filter(|w| app.matches(w) || selected_window_ids.iter().any(|id| id == &w.id))
            .collect()
    } else {
        all_candidates.clone()
    };

    // Order selected windows first in exact slot priority order, followed by unselected candidates.
    let mut ordered_candidates: Vec<&WindowInfo> = Vec::with_capacity(visible_candidates.len());
    for sel_id in selected_window_ids {
        if let Some(win) = visible_candidates.iter().copied().find(|w| w.id == *sel_id) {
            if !ordered_candidates.iter().any(|w| w.id == win.id) {
                ordered_candidates.push(win);
            }
        }
    }
    for win in &visible_candidates {
        if !ordered_candidates.iter().any(|existing| existing.id == win.id) {
            ordered_candidates.push(*win);
        }
    }

    let selected_live_ids: Vec<&str> = selected_window_ids
        .iter()
        .map(String::as_str)
        .filter(|id| all_candidates.iter().any(|w| w.id == *id))
        .collect();
    let selected_count = selected_live_ids.len();
    let total_visible = ordered_candidates.len();

    let toggle_apps_title = if show_all_apps {
        if app_label.is_empty() {
            i18n::text("Show Only Active App")
        } else {
            format!("{} {app_label}", i18n::text("Show Only"))
        }
    } else {
        i18n::text("Show All Apps")
    };

    let scope_mode_label = if show_all_apps {
        i18n::text("All Apps")
    } else if app_label.is_empty() {
        i18n::text("Active App")
    } else {
        app_label.clone()
    };
    let subtitle = format!(
        "{} ({selected_count}/{total_visible}) · {scope_mode_label} · {display_label}",
        i18n::text("Select Windows to Tile")
    );

    let trimmed_query = query.trim();
    let mut items: Vec<Value> = Vec::with_capacity(ordered_candidates.len() + 1);
    for win in &ordered_candidates {
        let app_name = if !win.app_name.trim().is_empty() {
            win.app_name.trim()
        } else {
            win.bundle_id.trim()
        };
        let win_title = if win.title.trim().is_empty() {
            i18n::text("Untitled Window")
        } else {
            win.title.trim().to_owned()
        };
        let win_display = format_window_display_name(win, &active_desktops);
        let selected_pos = selected_live_ids.iter().position(|id| *id == win.id);
        let row_title = if let Some(pos) = selected_pos {
            format!("[✓] #{} · {app_name} — {win_title} ({win_display})", pos + 1)
        } else {
            format!("[ ] {app_name} — {win_title} ({win_display})")
        };
        let bounds_text = win
            .bounds
            .map(|r| format!("{}×{}", r.width.round() as i64, r.height.round() as i64))
            .unwrap_or_default();

        if !trimmed_query.is_empty() {
            let haystack = format!(
                "{row_title} {app_name} {} {win_title} {win_display}",
                win.bundle_id
            );
            if !tokens_match_haystack(trimmed_query, &haystack) {
                continue;
            }
        }

        let mut actions = vec![
            json!({
                "id": "toggle",
                "title": if selected_pos.is_some() {
                    i18n::text("Deselect Window")
                } else {
                    i18n::text("Select Window")
                },
            }),
            json!({
                "id": "done",
                "title": i18n::text("Done — Choose Layout"),
            }),
        ];
        if let Some(pos) = selected_pos {
            if pos > 0 {
                actions.push(json!({"id": "move-up", "title": i18n::text("Move Up")}));
            }
            if pos + 1 < selected_count {
                actions.push(json!({"id": "move-down", "title": i18n::text("Move Down")}));
            }
        }
        actions.extend([
            json!({"id": "select-all", "title": i18n::text("Select All")}),
            json!({"id": "select-none", "title": i18n::text("Select None")}),
            json!({"id": "toggle-all-apps", "title": toggle_apps_title}),
        ]);

        let mut row = json!({
            "id": format!("win:{}", win.id),
            "windowId": win.id,
            "isSelected": selected_pos.is_some(),
            "title": row_title,
            "subtitle": bounds_text,
            "keywords": [win.app_name, win.bundle_id, win.title, win_display],
            "actions": actions,
        });
        if let Some(pos) = selected_pos {
            row["accessories"] = json!([{"text": format!("#{}", pos + 1)}]);
        }
        if !win.app_path.trim().is_empty() {
            row["icon_file_path"] = json!(win.app_path);
            row["icon_fallback"] = json!("app-window-16");
            row["icon_mask"] = json!("roundedRectangle");
        } else if let Some(icon) = crate::resolve_quicklink_icon(Some("app-window-16")) {
            row["icon_path"] = json!(icon);
        }
        items.push(row);
    }

    let done_title = format!(
        "{} ({selected_count} {})",
        i18n::text("Done — Choose Layout"),
        i18n::text("selected")
    );
    if trimmed_query.is_empty()
        || tokens_match_haystack(trimmed_query, "done choose layout confirm apply")
    {
        let mut done_row = json!({
            "id": "done",
            "title": done_title,
            "subtitle": i18n::text("Return to Tile App Windows with selected windows"),
            "actions": [
                {"id": "done", "title": i18n::text("Done — Choose Layout")},
                {"id": "select-all", "title": i18n::text("Select All")},
                {"id": "select-none", "title": i18n::text("Select None")},
                {"id": "toggle-all-apps", "title": toggle_apps_title},
            ],
        });
        if let Some(icon) = crate::resolve_quicklink_icon(Some("checkmark-16")) {
            done_row["icon_path"] = json!(icon);
        }
        items.push(done_row);
    }

    json!({
        "kind": "list",
        "xcastSelectTileWindows": true,
        "subtitle": subtitle,
        "showAllApps": show_all_apps,
        "selectedCount": selected_count,
        "totalCount": total_visible,
        "visibleWindowIds": ordered_candidates.iter().map(|w| w.id.as_str()).collect::<Vec<_>>(),
        "items": items,
        "empty": i18n::text("No tileable windows match your filter"),
        "actions": [
            {"id": "done", "title": i18n::text("Done — Choose Layout")},
            {"id": "select-all", "title": i18n::text("Select All")},
            {"id": "select-none", "title": i18n::text("Select None")},
            {"id": "toggle-all-apps", "title": toggle_apps_title},
        ],
    })
}

#[allow(clippy::too_many_arguments)]
pub fn tile_app_windows_view(
    windows: &[WindowInfo],
    desktops: &[DesktopInfo],
    selected_app: Option<&AppMatch>,
    target_desktop_id: Option<&str>,
    scope: TileScope,
    gaps: WindowGaps,
    undo_batch_count: usize,
    pinned_tile_count: usize,
    selected_window_ids: Option<&[String]>,
    query: &str,
) -> Value {
    let active_desktops = usable_active_desktops(desktops);

    let preferred_window = match selected_app {
        Some(app) if !matches!(app, AppMatch::ActiveApp) => windows
            .iter()
            .find(|w| !is_xcast_self_window(w) && app.matches(w) && w.active)
            .or_else(|| {
                windows
                    .iter()
                    .find(|w| !is_xcast_self_window(w) && app.matches(w) && !w.fullscreen && w.positionable)
            })
            .or_else(|| windows.iter().find(|w| !is_xcast_self_window(w) && app.matches(w))),
        _ => resolve_active_non_xcast_window(windows, desktops),
    };

    let resolved_desktop = resolve_picker_desktop(
        windows,
        desktops,
        &active_desktops,
        target_desktop_id,
        preferred_window,
    );
    let resolved_desktop_id = resolved_desktop.map(|(_, d)| d.id.as_str());
    let display_label = resolved_desktop
        .map(|(idx, _)| format_display_name(idx))
        .unwrap_or_else(|| i18n::text("Display"));
    let display_detail = resolved_desktop
        .map(|(idx, d)| format!("{} ({})", format_display_name(idx), format_display_resolution(d)))
        .unwrap_or_else(|| display_label.clone());

    let groups = list_tileable_app_groups(windows, desktops, resolved_desktop_id);

    let effective_match = match selected_app {
        Some(app) if !matches!(app, AppMatch::ActiveApp) => Some(app.clone()),
        _ => preferred_window
            .map(AppMatch::from_window)
            .or_else(|| groups.first().map(AppMatch::from_group)),
    };

    let matched_group = effective_match.as_ref().and_then(|app| {
        groups.iter().find(|group| {
            let probe = WindowInfo {
                id: String::new(),
                active: false,
                title: String::new(),
                app_name: group.app_name.clone(),
                app_path: String::new(),
                bundle_id: group.bundle_id.clone(),
                desktop_id: String::new(),
                fullscreen: false,
                positionable: true,
                resizable: true,
                fullscreen_settable: false,
                bounds: None,
            };
            app.matches(&probe)
        })
    });

    let (target_app_name, target_bundle_id, on_display_count, total_count) =
        if let Some(group) = matched_group {
            (
                group.display_name.clone(),
                group.bundle_id.clone(),
                group.on_target_display_count,
                group.total_window_count,
            )
        } else if let Some(win) = preferred_window {
            let name = if !win.app_name.trim().is_empty() {
                win.app_name.trim().to_owned()
            } else {
                win.bundle_id.trim().to_owned()
            };
            (name, win.bundle_id.clone(), 0, 0)
        } else {
            (String::new(), String::new(), 0, 0)
        };

    let custom_selected_ids: Option<&[String]> =
        selected_window_ids.filter(|ids| !ids.is_empty());
    let custom_live_windows: Vec<&WindowInfo> = custom_selected_ids
        .map(|ids| {
            ids.iter()
                .filter_map(|id| {
                    windows.iter().find(|w| {
                        w.id == *id && window_is_selectable_for_tiling(w, desktops, &active_desktops)
                    })
                })
                .collect()
        })
        .unwrap_or_default();

    let scope_label = match scope {
        TileScope::ActiveDisplay => i18n::text("Active Display"),
        TileScope::AllDisplays => i18n::text("All Displays"),
    };

    let all_tileable_count = windows
        .iter()
        .filter(|w| window_is_selectable_for_tiling(w, desktops, &active_desktops))
        .count();
    let (selection_selected_count, selection_total_count) = if custom_selected_ids.is_some() {
        let same_app = !target_app_name.is_empty()
            && custom_live_windows.iter().all(|w| {
                effective_match
                    .as_ref()
                    .is_some_and(|app| app.matches(w))
            });
        let denom = if same_app && total_count > 0 {
            total_count.max(custom_live_windows.len())
        } else {
            all_tileable_count.max(custom_live_windows.len())
        };
        (custom_live_windows.len(), denom)
    } else {
        let count = match scope {
            TileScope::ActiveDisplay => on_display_count,
            TileScope::AllDisplays => total_count,
        };
        (count, total_count.max(count))
    };

    let subtitle = if custom_selected_ids.is_some() {
        format!(
            "{} · {selection_selected_count}/{selection_total_count} {} · {display_label}",
            i18n::text("Selected Windows"),
            i18n::text("selected")
        )
    } else if target_app_name.is_empty() {
        format!(
            "{} · {display_label} · {scope_label}",
            i18n::text("No active application")
        )
    } else {
        format!(
            "{target_app_name} · {on_display_count}/{total_count} {} · {display_label} · {scope_label}",
            i18n::text("windows")
        )
    };

    let toggle_scope_title = match scope {
        TileScope::ActiveDisplay => i18n::text("Toggle Scope: Gather All Displays"),
        TileScope::AllDisplays => i18n::text("Toggle Scope: Active Display"),
    };

    let mut secondary_actions = vec![
        json!({
            "id": "select-windows",
            "title": i18n::text("Select Windows to Tile…"),
        }),
        json!({
            "id": "toggle-scope",
            "title": toggle_scope_title,
        }),
    ];
    if custom_selected_ids.is_some() {
        secondary_actions.push(json!({
            "id": "clear-selection",
            "title": i18n::text("Use All App Windows"),
        }));
    }
    if pinned_tile_count > 0 {
        secondary_actions.push(json!({
            "id": "unlock-tiles",
            "title": i18n::text("Unlock Tiled Windows"),
        }));
    }
    if undo_batch_count > 0 {
        secondary_actions.push(json!({
            "id": "restore-batch",
            "title": i18n::text("Restore Last Tiled Windows"),
        }));
    }
    secondary_actions.push(json!({
        "id": "configure-gaps",
        "title": i18n::text("Configure Window Gaps"),
    }));
    secondary_actions.push(json!({
        "id": "refresh",
        "title": i18n::text("Refresh Windows"),
    }));

    let switch_app_section = i18n::text("Switch Application");
    for (idx, group) in groups.iter().enumerate() {
        let is_selected = (!target_bundle_id.is_empty()
            && group.bundle_id.eq_ignore_ascii_case(&target_bundle_id))
            || (target_bundle_id.is_empty()
                && !target_app_name.is_empty()
                && group.display_name.eq_ignore_ascii_case(&target_app_name));
        let mark = if is_selected { " ✓" } else { "" };
        secondary_actions.push(json!({
            "id": format!("switch-app:{idx}"),
            "title": format!(
                "{} ({}/{}){mark}",
                group.display_name,
                group.on_target_display_count,
                group.total_window_count
            ),
            "section_title": switch_app_section,
            "appBundleId": group.bundle_id,
            "appName": group.app_name,
        }));
    }

    if active_desktops.len() > 1 {
        secondary_actions.push(json!({
            "id": "move-tiled-next-display",
            "title": i18n::text("Move Tiled Windows to Next Display"),
        }));
        secondary_actions.push(json!({
            "id": "move-tiled-to-display",
            "title": i18n::text("Move Tiled Windows to Display…"),
        }));
        let switch_display_section = i18n::text("Switch Target Display");
        for (idx, desktop) in active_desktops.iter().enumerate() {
            let is_selected = resolved_desktop_id == Some(desktop.id.as_str());
            let mark = if is_selected { " ✓" } else { "" };
            secondary_actions.push(json!({
                "id": format!("switch-display:{}", desktop.id),
                "title": format!(
                    "{} ({}){mark}",
                    format_display_name(idx),
                    format_display_resolution(desktop)
                ),
                "section_title": switch_display_section,
            }));
        }
    }

    let trimmed_query = query.trim();
    let parsed_query_layout = if trimmed_query.is_empty() {
        None
    } else {
        AppTileLayout::parse(trimmed_query)
    };

    let mut layouts_to_show: Vec<(AppTileLayout, bool)> = Vec::new();
    if let Some(parsed) = parsed_query_layout {
        let is_custom = matches!(parsed, AppTileLayout::CustomGrid { .. });
        layouts_to_show.push((parsed, is_custom));
    }

    for &layout in AppTileLayout::BUILTIN_ALL {
        if parsed_query_layout == Some(layout) {
            continue;
        }
        if trimmed_query.is_empty() {
            layouts_to_show.push((layout, false));
            continue;
        }
        let haystack = format!(
            "{} {} {} {}",
            layout.title(),
            layout.subtitle(),
            layout.id(),
            layout.keywords().join(" ")
        );
        if tokens_match_haystack(trimmed_query, &haystack) {
            layouts_to_show.push((layout, false));
        }
    }

    let grid_2x2_icon = crate::resolve_quicklink_icon(Some("app-window-grid-2x2-16"));
    let grid_3x3_icon = crate::resolve_quicklink_icon(Some("app-window-grid-3x3-16"));
    let check_list_icon = crate::resolve_quicklink_icon(Some("check-list-16"));
    let gaps_text = format!("{}px / {}px", gaps.outer, gaps.inner);

    let mut items: Vec<Value> = Vec::with_capacity(layouts_to_show.len() + 1);
    if trimmed_query.is_empty()
        || tokens_match_haystack(trimmed_query, "select windows choose pick subset reorder")
    {
        let select_title = format!(
            "{} ({selection_selected_count}/{selection_total_count} {})…",
            i18n::text("Select Windows"),
            i18n::text("selected")
        );
        let select_subtitle = if custom_selected_ids.is_some() {
            i18n::text("Custom window selection & slot order")
        } else {
            i18n::text("Choose specific windows & slot order")
        };
        let preview_ids: Vec<String> = if let Some(ids) = custom_selected_ids {
            ids.to_vec()
        } else {
            default_selectable_tile_window_ids(
                windows,
                desktops,
                effective_match.as_ref(),
                resolved_desktop_id,
                scope,
            )
        };
        let mut select_md = format!(
            "### {}\n\n{}\n",
            i18n::text("Select Windows to Tile"),
            i18n::text("Toggle individual windows, reorder slot priority, or combine windows across apps.")
        );
        if !preview_ids.is_empty() {
            select_md.push_str(&format!("\n#### {}\n", i18n::text("Currently Targeted")));
            for (idx, wid) in preview_ids.iter().enumerate() {
                if let Some(w) = windows.iter().find(|w| w.id == *wid) {
                    let title = if w.title.trim().is_empty() {
                        w.app_name.trim()
                    } else {
                        w.title.trim()
                    };
                    select_md.push_str(&format!(
                        "- **#{}**: {} — {}\n",
                        idx + 1,
                        w.app_name.trim(),
                        title
                    ));
                }
            }
        }
        let mut select_actions = vec![json!({
            "id": "select-windows",
            "title": i18n::text("Select Windows to Tile…"),
        })];
        for action in &secondary_actions {
            if action["id"] != "select-windows" {
                select_actions.push(action.clone());
            }
        }
        let mut select_item = json!({
            "id": "select-windows",
            "isSelectWindowsRow": true,
            "title": select_title,
            "subtitle": select_subtitle,
            "accessories": [{"text": format!("{selection_selected_count}/{selection_total_count}")}],
            "keywords": ["select", "windows", "choose", "pick", "subset", "reorder"],
            "actions": select_actions,
            "detail": {
                "markdown": select_md,
                "metadata": [
                    {"title": i18n::text("Selected"), "text": format!("{selection_selected_count}/{selection_total_count}")},
                    {"title": i18n::text("Display"), "text": display_detail},
                    {"title": i18n::text("Scope"), "text": scope_label},
                    {"title": i18n::text("Gaps"), "text": gaps_text},
                ],
            },
        });
        if let Some(path) = check_list_icon.as_deref() {
            select_item["icon_path"] = json!(path);
        }
        items.push(select_item);
    }

    items.extend(layouts_to_show.into_iter().map(|(layout, is_custom)| {
        let plan_result = if let Some(ids) = custom_selected_ids {
            Some(plan_specific_windows_tiling(
                windows,
                desktops,
                ids,
                resolved_desktop_id,
                layout,
                gaps,
            ))
        } else {
            effective_match.as_ref().map(|app| {
                plan_app_window_tiling(
                    windows,
                    desktops,
                    app,
                    resolved_desktop_id,
                    scope,
                    layout,
                    gaps,
                )
            })
        };

        let (detail_md, mut metadata, badge_count) = match plan_result {
            Some(Ok(plan)) => {
                let mut md = format!("### {}\n\n{}\n", layout.title(), layout.subtitle());
                if layout == AppTileLayout::AutoGrid {
                    let (cols, rows) = auto_grid_dimensions(plan.assignments.len());
                    md.push_str(&format!(
                        "\n{} {cols}×{rows}\n",
                        i18n::text("Selected Grid:")
                    ));
                }
                md.push_str(&format!("\n#### {}\n", i18n::text("Planned Slot Assignments")));
                for assignment in &plan.assignments {
                    let base_title = if assignment.window_title.trim().is_empty() {
                        plan.app_name.as_str()
                    } else {
                        assignment.window_title.as_str()
                    };
                    let win_title = if plan.bundle_id.is_empty() {
                        windows
                            .iter()
                            .find(|w| w.id == assignment.window_id)
                            .filter(|w| !w.app_name.trim().is_empty())
                            .map(|w| format!("{} — {base_title}", w.app_name.trim()))
                            .unwrap_or_else(|| base_title.to_owned())
                    } else {
                        base_title.to_owned()
                    };
                    let wrap_tag = if assignment.wrapped {
                        format!(" [{}]", i18n::text("Wrapped"))
                    } else {
                        String::new()
                    };
                    let gather_tag = if assignment.desktop_id.is_some() {
                        format!(" [{}]", i18n::text("Gather"))
                    } else {
                        String::new()
                    };
                    md.push_str(&format!(
                        "- **{} {}**: {} ({}){wrap_tag}{gather_tag}\n",
                        i18n::text("Slot"),
                        assignment.slot_index + 1,
                        win_title,
                        assignment.slot_label
                    ));
                }
                let mut warning_parts = Vec::new();
                if plan.wrapped_count > 0 {
                    warning_parts.push(format!(
                        "{}: {}",
                        i18n::text("Wrapped"),
                        plan.wrapped_count
                    ));
                }
                if plan.skipped_fullscreen > 0 {
                    warning_parts.push(format!(
                        "{}: {}",
                        i18n::text("Fullscreen Skipped"),
                        plan.skipped_fullscreen
                    ));
                }
                if plan.skipped_unpositionable > 0 {
                    warning_parts.push(format!(
                        "{}: {}",
                        i18n::text("Unpositionable Skipped"),
                        plan.skipped_unpositionable
                    ));
                }
                if !warning_parts.is_empty() {
                    md.push_str(&format!("\n> {}\n", warning_parts.join(" · ")));
                }

                let mut meta = vec![
                    json!({"title": i18n::text("Application"), "text": plan.app_name}),
                    json!({"title": i18n::text("Windows"), "text": format!("{}", plan.assignments.len())}),
                    json!({"title": i18n::text("Display"), "text": display_detail}),
                    json!({"title": i18n::text("Scope"), "text": scope_label}),
                    json!({"title": i18n::text("Gaps"), "text": gaps_text}),
                ];
                if plan.wrapped_count > 0 {
                    meta.push(json!({
                        "title": i18n::text("Wrapped"),
                        "text": format!("{}", plan.wrapped_count),
                    }));
                }
                if plan.skipped_fullscreen > 0 {
                    meta.push(json!({
                        "title": i18n::text("Fullscreen Skipped"),
                        "text": format!("{}", plan.skipped_fullscreen),
                    }));
                }
                if plan.skipped_unpositionable > 0 {
                    meta.push(json!({
                        "title": i18n::text("Unpositionable Skipped"),
                        "text": format!("{}", plan.skipped_unpositionable),
                    }));
                }
                (md, meta, plan.assignments.len())
            }
            Some(Err(err)) => {
                let md = format!("### {}\n\n{}\n\n> {}", layout.title(), layout.subtitle(), err);
                let meta = vec![
                    json!({"title": i18n::text("Application"), "text": if target_app_name.is_empty() { i18n::text("None") } else { target_app_name.clone() }}),
                    json!({"title": i18n::text("Display"), "text": display_detail}),
                    json!({"title": i18n::text("Scope"), "text": scope_label}),
                    json!({"title": i18n::text("Gaps"), "text": gaps_text}),
                ];
                (md, meta, 0)
            }
            None => {
                let md = format!(
                    "### {}\n\n{}\n\n> {}",
                    layout.title(),
                    layout.subtitle(),
                    i18n::text("No tileable application windows available")
                );
                let meta = vec![
                    json!({"title": i18n::text("Display"), "text": display_detail}),
                    json!({"title": i18n::text("Scope"), "text": scope_label}),
                    json!({"title": i18n::text("Gaps"), "text": gaps_text}),
                ];
                (md, meta, 0)
            }
        };

        if is_custom {
            metadata.push(json!({
                "title": i18n::text("Type"),
                "text": i18n::text("Custom Grid"),
            }));
        }

        let mut actions = vec![json!({
            "id": "apply",
            "title": i18n::text("Apply Layout"),
        })];
        actions.extend(secondary_actions.iter().cloned());

        let icon_path = match layout.grid_dimensions() {
            Some((cols, rows)) if cols >= 3 || rows >= 3 => grid_3x3_icon.as_deref(),
            _ => grid_2x2_icon.as_deref(),
        };

        let mut item = json!({
            "id": layout.id(),
            "layoutId": layout.id(),
            "layout": layout,
            "isCustomGrid": is_custom,
            "title": layout.title(),
            "subtitle": layout.subtitle(),
            "accessories": [{"text": layout_badge_label(layout, badge_count)}],
            "keywords": layout.keywords(),
            "actions": actions,
            "detail": {
                "markdown": detail_md,
                "metadata": metadata,
            },
        });
        if let Some(path) = icon_path {
            item["icon_path"] = json!(path);
        }
        item
    }));

    json!({
        "kind": "list",
        "xcastTileAppWindows": true,
        "isShowingDetail": true,
        "subtitle": subtitle,
        "scope": scope.id(),
        "targetDesktopId": resolved_desktop_id,
        "targetAppName": target_app_name,
        "targetAppBundleId": target_bundle_id,
        "undoBatchCount": undo_batch_count,
        "pinnedTileCount": pinned_tile_count,
        "hasCustomSelection": custom_selected_ids.is_some(),
        "items": items,
        "empty": i18n::text("No matching tiling layouts. Type a grid such as 4x2, 5x2, or 3x4."),
        "actions": secondary_actions,
    })
}

pub fn move_tiled_display_view(
    windows: &[WindowInfo],
    desktops: &[DesktopInfo],
    pinned: Option<&PinnedTileState>,
    source_desktop_id: Option<&str>,
    gaps: WindowGaps,
    undo_batch_count: usize,
    query: &str,
) -> Value {
    let active_displays = list_active_displays(desktops);
    let pinned_ref = pinned.filter(|state| !state.is_empty());
    let pinned_count = pinned_ref.map_or(0, PinnedTileState::len);

    if active_displays.len() < 2 {
        let mut actions = Vec::new();
        if pinned_count > 0 {
            actions.push(json!({
                "id": "unlock-tiles",
                "title": i18n::text("Unlock Tiled Windows"),
            }));
        }
        if undo_batch_count > 0 {
            actions.push(json!({
                "id": "restore-batch",
                "title": i18n::text("Restore Last Tiled Windows"),
            }));
        }
        actions.push(json!({
            "id": "refresh",
            "title": i18n::text("Refresh Windows"),
        }));
        return json!({
            "kind": "list",
            "xcastMoveTiledDisplay": true,
            "isShowingDetail": true,
            "subtitle": i18n::text("Requires at least two active displays"),
            "undoBatchCount": undo_batch_count,
            "pinnedTileCount": pinned_count,
            "items": [],
            "empty": i18n::text("Connect a second active display to move tiled windows"),
            "actions": actions,
        });
    }

    let resolved_source_id = resolve_move_tiled_source_desktop_id(
        windows,
        desktops,
        pinned_ref,
        source_desktop_id,
    )
    .unwrap_or_else(|| active_displays[0].id.clone());
    let source_idx = active_displays
        .iter()
        .position(|d| d.id == resolved_source_id)
        .unwrap_or(0);
    let source_desktop = active_displays[source_idx];

    let mut secondary_actions = Vec::new();
    if pinned_count > 0 {
        secondary_actions.push(json!({
            "id": "unlock-tiles",
            "title": i18n::text("Unlock Tiled Windows"),
        }));
    }
    if undo_batch_count > 0 {
        secondary_actions.push(json!({
            "id": "restore-batch",
            "title": i18n::text("Restore Last Tiled Windows"),
        }));
    }
    secondary_actions.push(json!({
        "id": "refresh",
        "title": i18n::text("Refresh Windows"),
    }));
    let switch_source_section = i18n::text("Switch Source Display");
    for (idx, desktop) in active_displays.iter().enumerate() {
        let mark = if idx == source_idx { " ✓" } else { "" };
        secondary_actions.push(json!({
            "id": format!("switch-source:{}", desktop.id),
            "title": format!(
                "{} ({}){mark}",
                format_display_name(idx),
                format_display_resolution(desktop)
            ),
            "section_title": switch_source_section,
        }));
    }

    let monitor_icon = crate::resolve_quicklink_icon(Some("monitor-16"));
    let total = active_displays.len();
    let next_idx = (source_idx + 1) % total;
    let prev_idx = (source_idx + total - 1) % total;
    let trimmed_query = query.trim();
    let exact_query_target = if trimmed_query.is_empty() {
        None
    } else {
        parse_display_move_query(trimmed_query, desktops, &source_desktop.id)
    };

    let mut items = Vec::with_capacity(total.saturating_sub(1));
    let mut source_mode_pinned = false;

    for offset in 1..total {
        let target_idx = (source_idx + offset) % total;
        let target = active_displays[target_idx];
        let direction_label = if target_idx == next_idx {
            Some(i18n::text("Next Display"))
        } else if target_idx == prev_idx {
            Some(i18n::text("Previous Display"))
        } else {
            None
        };

        let title = format!(
            "{} ({})",
            format_display_name(target_idx),
            format_display_resolution(target)
        );
        let plan_result = plan_move_tiled_windows_to_display(
            windows,
            desktops,
            pinned_ref,
            Some(&source_desktop.id),
            None,
            Some(&target.id),
            gaps,
        );

        let (subtitle, accessories, detail_md, metadata, searchable_extra) = match plan_result {
            Ok(plan) => {
                if matches!(plan.source_mode, MoveTiledSourceMode::PinnedLayout { .. }) {
                    source_mode_pinned = true;
                }
                let count = plan.assignments.len();
                let win_word = i18n::text(if count == 1 { "window" } else { "windows" });
                let lock_suffix = if plan.preserve_lock {
                    format!(" ({})", i18n::text("Locked"))
                } else {
                    String::new()
                };
                let subtitle = if let Some(dir) = direction_label.as_deref() {
                    format!("{dir} · {count} {win_word} · {}{lock_suffix}", plan.layout_title)
                } else {
                    format!("{count} {win_word} · {}{lock_suffix}", plan.layout_title)
                };
                let mut acc = Vec::new();
                if total > 2 {
                    if let Some(dir) = direction_label.as_deref() {
                        acc.push(json!({"text": dir}));
                    }
                }
                acc.push(json!({"text": format!("{count} {win_word}")}));

                let mut md = format!(
                    "### {} → {}\n\n",
                    format_display_name(source_idx),
                    format_display_name(target_idx)
                );
                let mode_text = match &plan.source_mode {
                    MoveTiledSourceMode::PinnedLayout { .. } => {
                        format!("{} ({})", i18n::text("Pinned Layout"), plan.layout_title)
                    }
                    MoveTiledSourceMode::DisplayProportional => {
                        i18n::text("Proportional Display Layout")
                    }
                };
                md.push_str(&format!("**{}:** {mode_text}\n\n", i18n::text("Mode")));
                md.push_str(&format!("#### {}\n", i18n::text("Planned Window Positions")));
                for assignment in &plan.assignments {
                    let base_title = if assignment.window_title.trim().is_empty() {
                        windows
                            .iter()
                            .find(|w| w.id == assignment.window_id)
                            .map(|w| w.app_name.trim())
                            .filter(|s| !s.is_empty())
                            .unwrap_or("Window")
                    } else {
                        assignment.window_title.as_str()
                    };
                    let app_prefix = windows
                        .iter()
                        .find(|w| w.id == assignment.window_id)
                        .map(|w| w.app_name.trim())
                        .filter(|s| !s.is_empty() && *s != base_title)
                        .map(|app| format!("{app} — "))
                        .unwrap_or_default();
                    md.push_str(&format!(
                        "- **{}**: {app_prefix}{base_title} → `({}, {}, {}×{})`\n",
                        assignment.slot_label,
                        assignment.target.x.round() as i64,
                        assignment.target.y.round() as i64,
                        assignment.target.width.round() as i64,
                        assignment.target.height.round() as i64,
                    ));
                }
                let mut warnings = Vec::new();
                if plan.skipped_fullscreen > 0 {
                    warnings.push(format!(
                        "{}: {}",
                        i18n::text("Fullscreen Skipped"),
                        plan.skipped_fullscreen
                    ));
                }
                if plan.skipped_unpositionable > 0 {
                    warnings.push(format!(
                        "{}: {}",
                        i18n::text("Unpositionable Skipped"),
                        plan.skipped_unpositionable
                    ));
                }
                if !warnings.is_empty() {
                    md.push_str(&format!("\n> {}\n", warnings.join(" · ")));
                }
                let meta = vec![
                    json!({
                        "title": i18n::text("Source"),
                        "text": format!(
                            "{} ({})",
                            format_display_name(source_idx),
                            format_display_resolution(source_desktop)
                        )
                    }),
                    json!({
                        "title": i18n::text("Target"),
                        "text": title.clone()
                    }),
                    json!({
                        "title": i18n::text("Windows"),
                        "text": format!("{count}")
                    }),
                    json!({
                        "title": i18n::text("Layout"),
                        "text": plan.layout_title.clone()
                    }),
                    json!({
                        "title": i18n::text("Lock"),
                        "text": if plan.preserve_lock {
                            i18n::text("Preserve & Transfer")
                        } else {
                            i18n::text("Unlocked")
                        }
                    }),
                ];
                (subtitle, json!(acc), md, meta, plan.layout_title)
            }
            Err(err) => {
                let err_str = err.to_string();
                let acc = direction_label
                    .as_deref()
                    .map(|dir| json!([{"text": dir}]))
                    .unwrap_or_else(|| json!([]));
                let md = format!(
                    "### {} → {}\n\n> {err_str}",
                    format_display_name(source_idx),
                    format_display_name(target_idx)
                );
                let meta = vec![
                    json!({
                        "title": i18n::text("Source"),
                        "text": format!(
                            "{} ({})",
                            format_display_name(source_idx),
                            format_display_resolution(source_desktop)
                        )
                    }),
                    json!({
                        "title": i18n::text("Target"),
                        "text": title.clone()
                    }),
                ];
                (err_str, acc, md, meta, String::new())
            }
        };

        let is_exact = exact_query_target.as_deref() == Some(target.id.as_str());
        let dir_keywords = if target_idx == next_idx && target_idx == prev_idx {
            "next previous prev other"
        } else if target_idx == next_idx {
            "next other"
        } else if target_idx == prev_idx {
            "previous prev"
        } else {
            ""
        };
        let haystack = format!(
            "{title} {subtitle} {} {} {} display {} {dir_keywords} {searchable_extra}",
            target.id,
            target.screen_id,
            format_display_resolution(target),
            target_idx + 1,
        );
        if !trimmed_query.is_empty() && !is_exact && !tokens_match_haystack(trimmed_query, &haystack) {
            continue;
        }

        let mut actions = vec![json!({
            "id": "move-to-target",
            "title": i18n::text("Move Tiled Windows Here"),
        })];
        actions.extend(secondary_actions.iter().cloned());

        let mut item = json!({
            "id": format!("target:{}", target.id),
            "targetDesktopId": target.id,
            "sourceDesktopId": source_desktop.id,
            "exactMatch": is_exact,
            "title": title,
            "subtitle": subtitle,
            "accessories": accessories,
            "keywords": [
                target.id,
                target.screen_id,
                format_display_resolution(target),
                format!("display {}", target_idx + 1),
                dir_keywords,
            ],
            "actions": actions,
            "detail": {
                "markdown": detail_md,
                "metadata": metadata,
            },
        });
        if let Some(path) = monitor_icon.as_deref() {
            item["icon_path"] = json!(path);
        }
        if is_exact {
            items.insert(0, item);
        } else {
            items.push(item);
        }
    }

    let mode_badge = if source_mode_pinned {
        i18n::text("Pinned Layout")
    } else {
        i18n::text("Display Layout")
    };
    let view_subtitle = format!(
        "{}: {} ({}) · {mode_badge}",
        i18n::text("Source"),
        format_display_name(source_idx),
        format_display_resolution(source_desktop),
    );

    json!({
        "kind": "list",
        "xcastMoveTiledDisplay": true,
        "isShowingDetail": true,
        "subtitle": view_subtitle,
        "sourceDesktopId": source_desktop.id,
        "undoBatchCount": undo_batch_count,
        "pinnedTileCount": pinned_count,
        "items": items,
        "empty": i18n::text("No matching target display"),
        "actions": secondary_actions,
    })
}

fn position_slot_row_title(slot: &GridPositionSlot) -> String {
    let slot_num = slot.index + 1;
    let r = slot.cell.row + 1;
    let c = slot.cell.col + 1;
    match slot.layout {
        AppTileLayout::FourthsHorizontal => format!("Fourth #{slot_num} · C{c}"),
        AppTileLayout::FifthsHorizontal => format!("Fifth #{slot_num} · C{c}"),
        AppTileLayout::SixthsVertical => format!("Sixth #{slot_num} · R{r} C{c}"),
        AppTileLayout::Eighths | AppTileLayout::EighthsVertical => {
            format!("Eighth #{slot_num} · R{r} C{c}")
        }
        AppTileLayout::Tenths | AppTileLayout::TenthsVertical => {
            format!("Tenth #{slot_num} · R{r} C{c}")
        }
        AppTileLayout::Twelfths | AppTileLayout::TwelfthsVertical => {
            format!("Twelfth #{slot_num} · R{r} C{c}")
        }
        AppTileLayout::CustomGrid { cols, rows } => {
            if cols == 1 && rows == 1 {
                slot.label.clone()
            } else if rows == 1 {
                format!("{cols}×1 #{slot_num} · C{c}")
            } else if cols == 1 {
                format!("1×{rows} #{slot_num} · R{r}")
            } else {
                format!("{cols}×{rows} #{slot_num} · R{r} C{c}")
            }
        }
        _ => slot.label.clone(),
    }
}

pub fn position_window_view(
    windows: &[WindowInfo],
    desktops: &[DesktopInfo],
    selected_window_id: Option<&str>,
    target_desktop_id: Option<&str>,
    gaps: WindowGaps,
    query: &str,
) -> Value {
    let active_desktops = usable_active_desktops(desktops);

    let target_window = selected_window_id
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .and_then(|id| windows.iter().find(|w| w.id == id))
        .or_else(|| resolve_active_non_xcast_window(windows, desktops));

    let resolved_desktop = resolve_picker_desktop(
        windows,
        desktops,
        &active_desktops,
        target_desktop_id,
        target_window,
    );
    let resolved_desktop_id = resolved_desktop.map(|(_, d)| d.id.as_str());
    let display_label = resolved_desktop
        .map(|(idx, _)| format_display_name(idx))
        .unwrap_or_else(|| i18n::text("Display"));
    let display_detail = resolved_desktop
        .map(|(idx, d)| format!("{} ({})", format_display_name(idx), format_display_resolution(d)))
        .unwrap_or_else(|| display_label.clone());

    let target_window_label = match target_window {
        Some(win) => {
            let app = if !win.app_name.trim().is_empty() {
                win.app_name.trim()
            } else {
                win.bundle_id.trim()
            };
            let title = if win.title.trim().is_empty() {
                i18n::text("Untitled Window")
            } else {
                win.title.trim().to_owned()
            };
            if app.is_empty() {
                title
            } else {
                format!("{app} — {title}")
            }
        }
        None => i18n::text("No active window"),
    };

    let subtitle = format!("{target_window_label} · {display_label}");

    let mut secondary_actions = vec![
        json!({"id": "configure-gaps", "title": i18n::text("Configure Window Gaps")}),
        json!({"id": "refresh", "title": i18n::text("Refresh Windows")}),
    ];

    if active_desktops.len() > 1 {
        secondary_actions.push(json!({
            "id": "move-tiled-next-display",
            "title": i18n::text("Move Tiled Windows to Next Display"),
        }));
        secondary_actions.push(json!({
            "id": "move-tiled-to-display",
            "title": i18n::text("Move Tiled Windows to Display…"),
        }));
        let switch_display_section = i18n::text("Switch Target Display");
        for (idx, desktop) in active_desktops.iter().enumerate() {
            let is_selected = resolved_desktop_id == Some(desktop.id.as_str());
            let mark = if is_selected { " ✓" } else { "" };
            secondary_actions.push(json!({
                "id": format!("switch-display:{}", desktop.id),
                "title": format!(
                    "{} ({}){mark}",
                    format_display_name(idx),
                    format_display_resolution(desktop)
                ),
                "section_title": switch_display_section,
            }));
        }
    }

    let non_xcast_windows: Vec<&WindowInfo> = windows
        .iter()
        .filter(|w| !is_xcast_self_window(w) && !w.fullscreen && w.positionable)
        .collect();
    if non_xcast_windows.len() > 1 {
        let switch_window_section = i18n::text("Switch Target Window");
        for win in non_xcast_windows.iter().take(12) {
            let is_selected = target_window.is_some_and(|tw| tw.id == win.id);
            let mark = if is_selected { " ✓" } else { "" };
            let app = if !win.app_name.trim().is_empty() {
                win.app_name.trim()
            } else {
                win.bundle_id.trim()
            };
            let title = if win.title.trim().is_empty() {
                app.to_owned()
            } else if app.is_empty() {
                win.title.trim().to_owned()
            } else {
                format!("{app} — {}", win.title.trim())
            };
            secondary_actions.push(json!({
                "id": format!("switch-window:{}", win.id),
                "title": format!("{title}{mark}"),
                "section_title": switch_window_section,
            }));
        }
    }

    let trimmed_query = query.trim();
    let parsed_exact = if trimmed_query.is_empty() {
        None
    } else {
        parse_grid_position(trimmed_query)
    };
    let parsed_custom_layout = if trimmed_query.is_empty() || parsed_exact.is_some() {
        None
    } else {
        AppTileLayout::parse(trimmed_query)
            .filter(|layout| matches!(layout, AppTileLayout::CustomGrid { .. }))
    };

    let grid_2x2_icon = crate::resolve_quicklink_icon(Some("app-window-grid-2x2-16"));
    let grid_3x3_icon = crate::resolve_quicklink_icon(Some("app-window-grid-3x3-16"));
    let gaps_text = format!("{}px / {}px", gaps.outer, gaps.inner);
    let target_window_id = target_window.map(|w| w.id.as_str());

    let build_slot_item = |section_idx: usize,
                           section_title: String,
                           slot: &GridPositionSlot,
                           exact_match: bool|
     -> Value {
        let computed_rect = if let Some(win) = target_window {
            compute_grid_cell_target(win, desktops, gaps, slot.cell, resolved_desktop_id)
                .map(|target| target.rect)
                .or_else(|_| {
                    resolved_desktop
                        .map(|(_, d)| compute_grid_cell_spec_rect(d.frame, gaps, slot.cell))
                        .unwrap_or_else(|| anyhow::bail!("No active desktop display available"))
                })
        } else {
            resolved_desktop
                .map(|(_, d)| compute_grid_cell_spec_rect(d.frame, gaps, slot.cell))
                .unwrap_or_else(|| anyhow::bail!("No active desktop display available"))
        };

        let bounds_summary = match &computed_rect {
            Ok(rect) => format!(
                "{}, {} · {}×{}",
                rect.x.round() as i64,
                rect.y.round() as i64,
                rect.width.round() as i64,
                rect.height.round() as i64
            ),
            Err(err) => err.to_string(),
        };
        let row_title = position_slot_row_title(slot);
        let row_subtitle = match &computed_rect {
            Ok(rect) if exact_match => format!(
                "{}×{} · {}×{}",
                slot.cell.cols,
                slot.cell.rows,
                rect.width.round() as i64,
                rect.height.round() as i64
            ),
            Ok(rect) => format!(
                "{}×{}",
                rect.width.round() as i64,
                rect.height.round() as i64
            ),
            Err(_) => slot.layout.title(),
        };

        let grid_preview = render_grid_ascii_preview(slot.cell);
        let detail_md = format!(
            "### {}\n\n{}\n\n{grid_preview}\n\n- **{}:** {target_window_label}\n- **{}:** {bounds_summary}",
            slot.label,
            slot.layout.title(),
            i18n::text("Target Window"),
            i18n::text("Target Bounds")
        );

        let metadata = vec![
            json!({"title": i18n::text("Window"), "text": target_window_label}),
            json!({"title": i18n::text("Grid"), "text": format!("{}×{}", slot.cell.cols, slot.cell.rows)}),
            json!({"title": i18n::text("Position"), "text": format!("R{}/{} · C{}/{}", slot.cell.row + 1, slot.cell.rows, slot.cell.col + 1, slot.cell.cols)}),
            json!({"title": i18n::text("Display"), "text": display_detail}),
            json!({"title": i18n::text("Bounds"), "text": bounds_summary}),
            json!({"title": i18n::text("Gaps"), "text": gaps_text}),
        ];

        let mut actions = vec![json!({
            "id": "apply-cell",
            "title": i18n::text("Position Window"),
        })];
        actions.extend(secondary_actions.iter().cloned());

        let icon_path = if slot.cell.cols >= 3 || slot.cell.rows >= 3 {
            grid_3x3_icon.as_deref()
        } else {
            grid_2x2_icon.as_deref()
        };

        let mut item = json!({
            "id": slot.id,
            "section": section_idx,
            "sectionTitle": section_title,
            "title": row_title,
            "subtitle": row_subtitle,
            "exactMatch": exact_match,
            "slotLabel": slot.label,
            "cell": slot.cell,
            "windowId": target_window_id,
            "targetDesktopId": resolved_desktop_id,
            "accessories": [{"text": slot.short_label}],
            "keywords": slot.keywords,
            "actions": actions,
            "detail": {
                "markdown": detail_md,
                "metadata": metadata,
            },
        });
        if let Some(path) = icon_path {
            item["icon_path"] = json!(path);
        }
        item
    };

    let mut items = Vec::new();
    let mut section_idx = 0usize;

    if let Some((parsed_layout, parsed_cell, parsed_label)) = &parsed_exact {
        let slot = GridPositionSlot {
            id: format!(
                "grid:exact:{}x{}:{},{}",
                parsed_cell.cols, parsed_cell.rows, parsed_cell.row, parsed_cell.col
            ),
            layout: *parsed_layout,
            cell: *parsed_cell,
            index: parsed_cell.slot_index(),
            label: parsed_label.clone(),
            short_label: format!("R{}C{}", parsed_cell.row + 1, parsed_cell.col + 1),
            keywords: vec![trimmed_query.to_owned()],
        };
        items.push(build_slot_item(
            section_idx,
            i18n::text("Exact Match"),
            &slot,
            true,
        ));
        section_idx += 1;
    }

    if let Some(custom_layout) = parsed_custom_layout {
        let custom_slots = grid_position_slots_for_layout(custom_layout);
        if !custom_slots.is_empty() {
            let title = custom_layout.title();
            for slot in &custom_slots {
                items.push(build_slot_item(section_idx, title.clone(), slot, false));
            }
            section_idx += 1;
        }
    }

    for &layout in POSITION_GRID_LAYOUTS {
        let layout_title = layout.title();
        let slots = grid_position_slots_for_layout(layout);
        let mut added_in_section = false;
        for slot in &slots {
            if let Some((exact_layout, exact_cell, _)) = &parsed_exact {
                if *exact_layout == layout && *exact_cell == slot.cell {
                    continue;
                }
            }
            if !trimmed_query.is_empty() {
                let haystack = format!(
                    "{} {} {} {} {} {}x{} {},{} #{}",
                    layout_title,
                    position_slot_row_title(slot),
                    slot.label,
                    slot.short_label,
                    slot.keywords.join(" "),
                    slot.cell.cols,
                    slot.cell.rows,
                    slot.cell.row + 1,
                    slot.cell.col + 1,
                    slot.index + 1,
                );
                if !tokens_match_haystack(trimmed_query, &haystack) {
                    continue;
                }
            }
            items.push(build_slot_item(
                section_idx,
                layout_title.clone(),
                slot,
                false,
            ));
            added_in_section = true;
        }
        if added_in_section {
            section_idx += 1;
        }
    }

    json!({
        "kind": "list",
        "xcastPositionWindow": true,
        "isShowingDetail": true,
        "subtitle": subtitle,
        "targetWindowId": target_window_id,
        "targetDesktopId": resolved_desktop_id,
        "items": items,
        "empty": i18n::text("No matching grid slots. Try queries like quarters 1, eighths 3, tenths 10, or 4x2 2,3."),
        "actions": secondary_actions,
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
        let banner = streaming["fields"][5]["text"].as_str().unwrap();
        assert!(banner.contains("Enter"));
        assert!(banner.contains("Esc"));

        let idle = dictation_view_with_streaming(&settings, &history, &[], "", false);
        assert_eq!(idle["xcastDictationStreaming"], false);
        let idle_actions = idle["actions"].as_array().unwrap();
        assert!(idle_actions.iter().all(|a| a.get("shortcut").is_none()));
    }

    fn sample_desktop(id: &str, x: f64, width: f64, height: f64) -> DesktopInfo {
        DesktopInfo {
            id: id.to_owned(),
            screen_id: id.to_owned(),
            active: true,
            desktop_type: "user".to_owned(),
            frame: xcast_core::window_layouts::WindowRect {
                x,
                y: 25.0,
                width,
                height,
            },
        }
    }

    fn sample_window(
        id: &str,
        app: &str,
        bundle: &str,
        title: &str,
        desktop_id: &str,
        active: bool,
        fullscreen: bool,
    ) -> WindowInfo {
        WindowInfo {
            id: id.to_owned(),
            active,
            title: title.to_owned(),
            app_name: app.to_owned(),
            app_path: format!("/Applications/{app}.app"),
            bundle_id: bundle.to_owned(),
            desktop_id: desktop_id.to_owned(),
            fullscreen,
            positionable: true,
            resizable: true,
            fullscreen_settable: true,
            bounds: (!fullscreen).then_some(xcast_core::window_layouts::WindowRect {
                x: 100.0,
                y: 100.0,
                width: 800.0,
                height: 600.0,
            }),
        }
    }

    #[test]
    fn tile_app_windows_view_lists_builtin_layouts_prepends_custom_grid_and_previews_slots() {
        let desktops = vec![
            sample_desktop("space:1", 0.0, 1440.0, 875.0),
            sample_desktop("space:2", 1440.0, 1920.0, 1055.0),
        ];
        let windows = vec![
            sample_window("1:1", "XCast", "dev.xcast.desktop", "XCast", "space:1", true, false),
            sample_window("2:1", "Safari", "com.apple.Safari", "Docs", "space:1", false, false),
            sample_window("2:2", "Safari", "com.apple.Safari", "API", "space:1", false, false),
            sample_window("2:3", "Safari", "com.apple.Safari", "Video", "space:1", false, true),
            sample_window("2:4", "Safari", "com.apple.Safari", "Mail", "space:2", false, false),
            sample_window("3:1", "Terminal", "com.apple.Terminal", "zsh", "space:1", false, false),
        ];

        let view = tile_app_windows_view(
            &windows,
            &desktops,
            None,
            None,
            TileScope::ActiveDisplay,
            WindowGaps { outer: 8, inner: 4 },
            1,
            2,
            None,
            "",
        );
        assert_eq!(view["kind"], "list");
        assert_eq!(view["xcastTileAppWindows"], true);
        assert_eq!(view["isShowingDetail"], true);
        let subtitle = view["subtitle"].as_str().unwrap();
        assert!(subtitle.contains("Safari"));
        assert!(subtitle.contains("2/3"));
        assert!(subtitle.contains("Display 1"));
        assert!(subtitle.contains("Active Display"));

        let items = view["items"].as_array().unwrap();
        // Top row is "Select Windows (2/3 selected)…" followed by all built-in layouts
        assert_eq!(items.len(), AppTileLayout::BUILTIN_ALL.len() + 1);
        assert_eq!(items[0]["id"], "select-windows");
        assert!(items[0]["title"].as_str().unwrap().contains("2/3"));
        let first_layout = &items[1];
        let first_detail = first_layout["detail"]["markdown"].as_str().unwrap();
        assert!(first_detail.contains("Slot 1"));
        assert!(first_detail.contains("Docs"));
        assert!(first_detail.contains("Slot 2"));
        assert!(first_detail.contains("API"));
        assert!(first_detail.contains("Fullscreen Skipped: 1"));

        let first_actions: Vec<&str> = first_layout["actions"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|a| a["id"].as_str())
            .collect();
        assert_eq!(first_actions[0], "apply");
        assert!(first_actions.contains(&"select-windows"));
        assert!(first_actions.contains(&"toggle-scope"));
        assert!(first_actions.contains(&"unlock-tiles"));
        assert!(first_actions.contains(&"restore-batch"));
        assert!(first_actions.contains(&"configure-gaps"));
        assert!(first_actions.iter().any(|id| id.starts_with("switch-app:")));
        assert!(first_actions.contains(&"switch-display:space:2"));

        // When undo_batch_count == 0 and pinned_tile_count == 0, Restore & Unlock are hidden
        let no_undo = tile_app_windows_view(
            &windows,
            &desktops,
            None,
            None,
            TileScope::AllDisplays,
            WindowGaps::default(),
            0,
            0,
            None,
            "6x2",
        );
        assert!(no_undo["subtitle"].as_str().unwrap().contains("All Displays"));
        let custom_items = no_undo["items"].as_array().unwrap();
        assert_eq!(custom_items[0]["id"], "custom-6x2");
        assert_eq!(custom_items[0]["isCustomGrid"], true);
        let no_undo_actions: Vec<&str> = custom_items[0]["actions"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|a| a["id"].as_str())
            .collect();
        assert!(!no_undo_actions.contains(&"restore-batch"));
        assert!(!no_undo_actions.contains(&"unlock-tiles"));

        // Builtin dimensions like "4x2" promote Eighths to index 0 without duplication
        let eighths_query = tile_app_windows_view(
            &windows,
            &desktops,
            None,
            None,
            TileScope::ActiveDisplay,
            WindowGaps::default(),
            0,
            0,
            None,
            "4x2",
        );
        let eighths_items = eighths_query["items"].as_array().unwrap();
        assert_eq!(eighths_items[0]["id"], "eighths");
        assert_eq!(
            eighths_items
                .iter()
                .filter(|item| item["id"] == "eighths")
                .count(),
            1
        );

        // Custom selected window IDs lock layout previews to exact user-chosen order across apps
        let custom_ids = vec!["3:1".to_owned(), "2:2".to_owned()];
        let selected_view = tile_app_windows_view(
            &windows,
            &desktops,
            None,
            None,
            TileScope::ActiveDisplay,
            WindowGaps::default(),
            0,
            0,
            Some(&custom_ids),
            "",
        );
        assert_eq!(selected_view["hasCustomSelection"], true);
        assert!(selected_view["subtitle"]
            .as_str()
            .unwrap()
            .contains("Selected Windows"));
        let selected_layout_md = selected_view["items"][1]["detail"]["markdown"]
            .as_str()
            .unwrap();
        assert!(selected_layout_md.contains("Terminal — zsh"));
        assert!(selected_layout_md.contains("Safari — API"));
    }

    #[test]
    fn select_tile_windows_view_displays_priority_badges_and_controls() {
        let desktops = vec![
            sample_desktop("space:1", 0.0, 1440.0, 875.0),
            sample_desktop("space:2", 1440.0, 1920.0, 1055.0),
        ];
        let windows = vec![
            sample_window("1:1", "XCast", "dev.xcast.desktop", "XCast", "space:1", true, false),
            sample_window("2:1", "Safari", "com.apple.Safari", "Docs", "space:1", false, false),
            sample_window("2:2", "Safari", "com.apple.Safari", "API", "space:1", false, false),
            sample_window("3:1", "Terminal", "com.apple.Terminal", "zsh", "space:2", false, false),
        ];
        let selected = vec!["2:2".to_owned(), "3:1".to_owned()];
        let view = select_tile_windows_view(&windows, &desktops, None, None, &selected, true, "");
        assert_eq!(view["xcastSelectTileWindows"], true);
        assert_eq!(view["selectedCount"], 2);
        let items = view["items"].as_array().unwrap();
        // Selected rows appear first in priority order (#1 then #2), then unselected, then Done row
        assert!(items[0]["title"]
            .as_str()
            .unwrap()
            .starts_with("[✓] #1 · Safari — API"));
        assert!(items[1]["title"]
            .as_str()
            .unwrap()
            .starts_with("[✓] #2 · Terminal — zsh"));
        assert!(items[2]["title"]
            .as_str()
            .unwrap()
            .starts_with("[ ] Safari — Docs"));
        assert_eq!(items[3]["id"], "done");

        let first_actions: Vec<&str> = items[0]["actions"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|a| a["id"].as_str())
            .collect();
        assert_eq!(first_actions[0], "toggle");
        assert!(first_actions.contains(&"done"));
        assert!(first_actions.contains(&"move-down"));
        assert!(!first_actions.contains(&"move-up"));
        assert!(first_actions.contains(&"select-all"));
        assert!(first_actions.contains(&"select-none"));
        assert!(first_actions.contains(&"toggle-all-apps"));

        let second_actions: Vec<&str> = items[1]["actions"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|a| a["id"].as_str())
            .collect();
        assert!(second_actions.contains(&"move-up"));
        assert!(!second_actions.contains(&"move-down"));
    }

    #[test]
    fn position_window_view_covers_all_grids_and_parses_live_custom_queries() {
        let desktops = vec![
            sample_desktop("space:1", 0.0, 1600.0, 900.0),
            sample_desktop("space:2", 1600.0, 1920.0, 1080.0),
        ];
        let windows = vec![
            sample_window("1:1", "XCast", "dev.xcast.desktop", "XCast", "space:1", true, false),
            sample_window("2:1", "Safari", "com.apple.Safari", "Docs", "space:1", false, false),
        ];

        let all_view = position_window_view(
            &windows,
            &desktops,
            Some("2:1"),
            None,
            WindowGaps::default(),
            "",
        );
        assert_eq!(all_view["kind"], "list");
        assert_eq!(all_view["xcastPositionWindow"], true);
        assert_eq!(all_view["isShowingDetail"], true);
        assert!(all_view["subtitle"]
            .as_str()
            .unwrap()
            .contains("Safari — Docs"));

        let sections: std::collections::HashSet<&str> = all_view["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|item| item["sectionTitle"].as_str())
            .collect();
        for expected in [
            "Halves (Left / Right)",
            "Quarters (2×2)",
            "Thirds (3 Columns)",
            "Fourths (4 Columns)",
            "Fifths (5 Columns)",
            "Sixths (3×2)",
            "Eighths (4×2)",
            "Ninths (3×3)",
            "Tenths (5×2)",
            "Twelfths (4×3)",
        ] {
            assert!(sections.contains(expected), "missing grid section {expected}");
        }

        // Custom query "4x2 2,3" parses immediately to row 2, col 3 (0-indexed row=1, col=2)
        let exact = position_window_view(
            &windows,
            &desktops,
            Some("2:1"),
            None,
            WindowGaps::default(),
            "4x2 2,3",
        );
        let first = &exact["items"][0];
        assert_eq!(first["exactMatch"], true);
        let cell: GridCellSpec = serde_json::from_value(first["cell"].clone()).unwrap();
        assert_eq!(cell.cols, 4);
        assert_eq!(cell.rows, 2);
        assert_eq!(cell.row, 1);
        assert_eq!(cell.col, 2);

        // Switch target display action is present when multiple displays exist
        let actions: Vec<&str> = first["actions"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|a| a["id"].as_str())
            .collect();
        assert_eq!(actions[0], "apply-cell");
        assert!(actions.contains(&"switch-display:space:2"));

        // "tenths 10" parses to slot 10 (5x2 row=1, col=4)
        let tenths = position_window_view(
            &windows,
            &desktops,
            Some("2:1"),
            None,
            WindowGaps::default(),
            "tenths 10",
        );
        let tenths_cell: GridCellSpec =
            serde_json::from_value(tenths["items"][0]["cell"].clone()).unwrap();
        assert_eq!((tenths_cell.cols, tenths_cell.rows, tenths_cell.row, tenths_cell.col), (5, 2, 1, 4));
        assert_eq!(tenths["items"][0]["title"], "Tenth #10 · R2 C5");

        // Concise row titles put the distinct slot name first so narrow detail-list panes never
        // truncate consecutive rows to identical "Top Row · Col" prefixes.
        let all_items = all_view["items"].as_array().unwrap();
        let tenth_titles: Vec<&str> = all_items
            .iter()
            .filter(|item| item["sectionTitle"] == "Tenths (5×2)")
            .filter_map(|item| item["title"].as_str())
            .collect();
        assert_eq!(tenth_titles.first().copied(), Some("Tenth #1 · R1 C1"));
        assert_eq!(tenth_titles.get(1).copied(), Some("Tenth #2 · R1 C2"));
        assert!(tenth_titles.iter().all(|t| !t.starts_with("Top Row")));

        let eighth_titles: Vec<&str> = all_items
            .iter()
            .filter(|item| item["sectionTitle"] == "Eighths (4×2)")
            .filter_map(|item| item["title"].as_str())
            .collect();
        assert_eq!(eighth_titles.get(2).copied(), Some("Eighth #3 · R1 C3"));

        let quarter_titles: Vec<&str> = all_items
            .iter()
            .filter(|item| item["sectionTitle"] == "Quarters (2×2)")
            .filter_map(|item| item["title"].as_str())
            .collect();
        assert_eq!(quarter_titles.first().copied(), Some("Top-Left Quarter"));
    }

    #[test]
    fn window_switcher_view_exposes_position_on_grid_and_tile_all_app_windows() {
        let desktops = vec![sample_desktop("space:1", 0.0, 1440.0, 875.0)];
        let windows = vec![
            sample_window("2:1", "Safari", "com.apple.Safari", "Docs", "space:1", true, false),
            sample_window("1:1", "XCast", "dev.xcast.desktop", "XCast", "space:1", false, false),
            sample_window("2:2", "Safari", "com.apple.Safari", "Fullscreen", "space:1", false, true),
        ];

        let view = window_switcher_view(&windows, &desktops, &[]);
        assert_eq!(view["xcastWindowSwitcher"], true);
        let safari_actions = view["items"][0]["actions"].as_array().unwrap();
        let safari_ids: Vec<&str> = safari_actions
            .iter()
            .filter_map(|a| a["id"].as_str())
            .collect();
        assert!(safari_ids.contains(&"position-grid"));
        assert!(safari_ids.contains(&"toggle-tile-select"));
        assert!(!safari_ids.contains(&"tile-selected"));
        assert!(safari_ids.contains(&"tile-app"));
        let tile_action = safari_actions
            .iter()
            .find(|a| a["id"] == "tile-app")
            .unwrap();
        assert_eq!(tile_action["title"], "Tile All \"Safari\" Windows…");

        // Marked window shows "✓ Tile" badge and exposes "Tile Selected Windows (1)…"
        let marked_view =
            window_switcher_view(&windows, &desktops, &["2:1".to_owned(), "2:2".to_owned()]);
        assert_eq!(marked_view["items"][0]["accessories"][0]["text"], "✓ Tile");
        // Fullscreen window cannot be toggled for tiling and does not get a tile badge
        assert_eq!(marked_view["items"][2]["canSelectForTile"], false);
        assert!(marked_view["items"][2].get("accessories").is_none());
        let fs_actions: Vec<&str> = marked_view["items"][2]["actions"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|a| a["id"].as_str())
            .collect();
        assert!(!fs_actions.contains(&"toggle-tile-select"));
        let marked_actions: Vec<&str> = marked_view["items"][0]["actions"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|a| a["id"].as_str())
            .collect();
        assert!(marked_actions.contains(&"tile-selected"));

        // XCast self window should not offer Tile All "XCast" Windows… or Toggle Tile Selection
        let xcast_ids: Vec<&str> = view["items"][1]["actions"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|a| a["id"].as_str())
            .collect();
        assert!(!xcast_ids.contains(&"tile-app"));
        assert!(!xcast_ids.contains(&"toggle-tile-select"));
    }

    #[test]
    fn move_tiled_display_view_handles_single_dual_negative_x_and_query_filtering() {
        let single_desktop = vec![sample_desktop("space:1", 0.0, 1800.0, 1084.0)];
        let windows_one = vec![sample_window(
            "2:1",
            "Chrome",
            "com.google.Chrome",
            "Tab",
            "space:1",
            true,
            false,
        )];
        let single_view = move_tiled_display_view(
            &windows_one,
            &single_desktop,
            None,
            None,
            WindowGaps::default(),
            0,
            "",
        );
        assert_eq!(single_view["xcastMoveTiledDisplay"], true);
        assert_eq!(single_view["items"].as_array().unwrap().len(), 0);
        assert!(single_view["empty"]
            .as_str()
            .unwrap()
            .contains("Connect a second active display"));

        // Dual displays with negative X (-2560, 0) and active pinned Quarters session.
        let dual_desktops = vec![
            sample_desktop("space:2", -2560.0, 2560.0, 1440.0),
            sample_desktop("space:1", 0.0, 1800.0, 1084.0),
        ];
        let mut windows = Vec::new();
        let mut entries = Vec::new();
        for i in 1..=4 {
            let wid = format!("20:{i}");
            let rect = xcast_core::window_layouts::WindowRect {
                x: f64::from((i - 1) % 2) * 900.0,
                y: 25.0 + f64::from((i - 1) / 2) * 542.0,
                width: 900.0,
                height: 542.0,
            };
            let mut win = sample_window(
                &wid,
                "Chrome",
                "com.google.Chrome",
                &format!("Tab {i}"),
                "space:1",
                i == 1,
                false,
            );
            win.bounds = Some(rect);
            windows.push(win);
            entries.push(xcast_core::window_layouts::PinnedTileWindow {
                window_id: wid,
                locked_rect: rect,
                desktop_id: "space:1".to_owned(),
                app_name: "Chrome".to_owned(),
            });
        }
        let mut pinned = PinnedTileState::default();
        pinned.set_session_with_layout(
            "Chrome · Quarters (2×2)",
            Some(AppTileLayout::Quarters),
            Some("space:1".to_owned()),
            entries,
        );

        let pinned_view = move_tiled_display_view(
            &windows,
            &dual_desktops,
            Some(&pinned),
            None,
            WindowGaps::default(),
            1,
            "",
        );
        assert_eq!(pinned_view["sourceDesktopId"], "space:1");
        assert!(pinned_view["subtitle"]
            .as_str()
            .unwrap()
            .contains("Pinned Layout"));
        let items = pinned_view["items"].as_array().unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0]["targetDesktopId"], "space:2");
        assert!(items[0]["subtitle"].as_str().unwrap().contains("Locked"));
        let md = items[0]["detail"]["markdown"].as_str().unwrap();
        assert!(md.contains("(-2560,"));

        // Query filtering by "next" and "2560".
        let q_next = move_tiled_display_view(
            &windows,
            &dual_desktops,
            Some(&pinned),
            None,
            WindowGaps::default(),
            1,
            "next",
        );
        assert_eq!(q_next["items"].as_array().unwrap().len(), 1);
        let q_res = move_tiled_display_view(
            &windows,
            &dual_desktops,
            None,
            None,
            WindowGaps::default(),
            0,
            "2560",
        );
        assert_eq!(q_res["items"].as_array().unwrap().len(), 1);
        assert!(q_res["items"][0]["subtitle"]
            .as_str()
            .unwrap()
            .contains("Display Layout"));

        // tile_app_windows_view exposes move-tiled actions when > 1 active display exists.
        let tile_view = tile_app_windows_view(
            &windows,
            &dual_desktops,
            None,
            None,
            TileScope::ActiveDisplay,
            WindowGaps::default(),
            0,
            pinned.len(),
            None,
            "",
        );
        let tile_action_ids: Vec<&str> = tile_view["actions"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|a| a["id"].as_str())
            .collect();
        assert!(tile_action_ids.contains(&"move-tiled-next-display"));
        assert!(tile_action_ids.contains(&"move-tiled-to-display"));
    }
}
