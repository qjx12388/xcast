use crate::{
    hyper_key::HyperKeyConfig,
    i18n,
    native_apple::{
        AudioDevice, AudioInputDevice, CalendarEventRecord, CameraDevice, CameraPreferences,
        ContactRecord, MenuItemRecord,
    },
    processes::ProcessRecord,
    screenshots::ScreenshotEntry,
};
use serde_json::{json, Value};
use xcast_core::{
    ai_cli_providers::CliProviderStatus,
    auto_quit::AutoQuitConfig,
    calculator_online::OnlineCalculatorSettings,
    dictation::{DictationHistory, DictationSettings, DictationStyle},
    quicklink_library::QuicklinkPreset,
    translator::{TranslationEntry, TRANSLATION_LANGUAGES},
    BackupScheduleConfig, BackupScheduleFrequency,
};

pub fn translator_form(
    source_lang: &str,
    target_lang: &str,
    input_text: &str,
    result_text: &str,
) -> Value {
    let options: Vec<Value> = TRANSLATION_LANGUAGES
        .iter()
        .map(|l| json!({"value": l.id, "title": format!("{} ({})", l.name, l.native_name)}))
        .collect();
    let target_options: Vec<Value> = TRANSLATION_LANGUAGES
        .iter()
        .filter(|l| l.id != "auto")
        .map(|l| json!({"value": l.id, "title": format!("{} ({})", l.name, l.native_name)}))
        .collect();
    json!({
        "kind": "form",
        "xcastLocalSettings": true,
        "fields": [
            {"id": "source", "kind": "dropdown", "title": i18n::text("Source Language"), "value": source_lang, "options": options},
            {"id": "target", "kind": "dropdown", "title": i18n::text("Target Language"), "value": target_lang, "options": target_options},
            {"id": "text", "kind": "textarea", "title": i18n::text("Text"), "value": input_text, "placeholder": i18n::text("Enter text to translate with your AI provider")},
            {"kind": "description", "title": i18n::text("Translation"), "text": if result_text.is_empty() { i18n::text("Press Enter or choose Translate to run using your active local/BYOK AI profile") } else { result_text.to_owned() }}
        ],
        "actions": [
            {"id": "translate", "title": i18n::text("Translate")},
            {"id": "swap", "title": i18n::text("Swap Languages")},
            {"id": "copy", "title": i18n::text("Copy Translation")},
            {"id": "history", "title": i18n::text("Translation History")}
        ]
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

pub fn dictation_view(
    settings: &DictationSettings,
    history: &DictationHistory,
    audio_inputs: &[AudioInputDevice],
    transcript_preview: &str,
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
    json!({
        "kind": "form",
        "xcastLocalSettings": true,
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
                "title": i18n::text("Transcript / Draft Text"),
                "placeholder": i18n::text("Click Dictate (Speech) or type/paste speech draft to format…"),
                "value": transcript_preview
            },
            {
                "kind": "description",
                "title": i18n::text("Audio Inputs & Recent History"),
                "text": format!("{}: {input_summary}\n\n{history_summary}", i18n::text("Microphones"))
            }
        ],
        "actions": [
            {"id": "dictate-capture", "title": i18n::text("Capture Speech & Format")},
            {"id": "format-only", "title": i18n::text("Format Draft Text")},
            {"id": "copy", "title": i18n::text("Copy Formatted Text")},
            {"id": "save", "title": i18n::text("Save Dictation Settings")},
            {"id": "clear-history", "title": i18n::text("Clear Dictation History")}
        ]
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

pub fn menu_items_view(app_name: &str, pid: u32, items: &[MenuItemRecord]) -> Value {
    let rows: Vec<Value> = items
        .iter()
        .map(|item| {
            let mut accessories = Vec::new();
            if !item.shortcut.is_empty() {
                accessories.push(json!({"text": item.shortcut}));
            }
            json!({
                "id": item.id,
                "pid": pid,
                "expectedTitle": item.title,
                "title": item.title,
                "subtitle": item.path,
                "accessories": accessories,
                "keywords": [item.title, item.path, app_name],
                "actions": [
                    {"id": "trigger-menu-item", "title": i18n::text("Trigger Menu Item")},
                    {"id": "refresh-menu-items", "title": i18n::text("Refresh Menu Items")}
                ]
            })
        })
        .collect();
    json!({
        "kind": "list",
        "xcastMenuItems": true,
        "targetPid": pid,
        "items": rows,
        "empty": i18n::text("No enabled menu items found for target application"),
        "actions": [
            {"id": "refresh-menu-items", "title": i18n::text("Refresh Menu Items")}
        ]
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
