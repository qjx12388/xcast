//! Host-side built-in Root Search widget providers, extension runner glue, and stale cache fallback.

use anyhow::{bail, Context, Result};
use std::path::Path;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};
use xcast_core::ai as core_ai;
use xcast_core::ai_history::{self, History as AiHistory};
use xcast_core::calculator_online::{
    evaluate_online_query, parse_flight_query, OnlineCalculatorSettings,
};
use xcast_core::notes::NoteSort;
use xcast_core::widgets::{
    BuiltinWidgetKind, WidgetActionRef, WidgetContent, WidgetListItem, WidgetSlot, WidgetSnapshot,
    WidgetSource, WidgetStatItem,
};
use xcast_core::Store;

fn now_epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn merge_refresh_result(
    existing: Option<&WidgetSnapshot>,
    slot: &WidgetSlot,
    outcome: Result<WidgetSnapshot>,
) -> WidgetSnapshot {
    match outcome {
        Ok(mut snap) => {
            snap.is_loading = false;
            snap.is_stale = false;
            snap.error = None;
            snap
        }
        Err(err) => {
            let message = err.to_string();
            if let Some(prev) = existing {
                let mut stale = prev.clone();
                stale.is_loading = false;
                stale.is_stale = true;
                stale.error = Some(message);
                stale
            } else {
                WidgetSnapshot {
                    slot_id: slot.id.clone(),
                    title: slot.source.display_title().to_owned(),
                    icon: match &slot.source {
                        WidgetSource::Builtin { kind } => Some(kind.icon().to_owned()),
                        WidgetSource::Extension { .. } => None,
                    },
                    content: WidgetContent::Empty {
                        title: "Refresh Failed".to_owned(),
                        subtitle: Some(message.chars().take(90).collect()),
                    },
                    primary_action: None,
                    is_loading: false,
                    is_stale: true,
                    error: Some(message),
                    updated_at_epoch: now_epoch_secs(),
                }
            }
        }
    }
}

pub fn parse_media_playing_output(raw: &str) -> Option<WidgetContent> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "IDLE" {
        return None;
    }
    let parts: Vec<&str> = trimmed.split('\t').collect();
    if parts.len() < 4 {
        return None;
    }
    let state = parts[0].trim();
    let is_playing = match state {
        "playing" => true,
        "paused" => false,
        _ => return None,
    };
    let title = parts[1].trim();
    if title.is_empty() {
        return None;
    }
    let artist = {
        let a = parts[2].trim();
        (!a.is_empty()).then(|| a.to_owned())
    };
    let position = parts[3].trim().replace(',', ".").parse::<f64>().unwrap_or(0.0).max(0.0);
    let duration = parts
        .get(4)
        .and_then(|s| s.trim().replace(',', ".").parse::<f64>().ok())
        .filter(|d| d.is_finite() && *d > 0.0);
    Some(WidgetContent::Media {
        title: title.to_owned(),
        artist,
        is_playing,
        position,
        duration,
        toggle_action_id: Some("media:toggle".to_owned()),
        next_action_id: Some("media:next".to_owned()),
        prev_action_id: Some("media:prev".to_owned()),
    })
}

fn run_media_query() -> Option<WidgetContent> {
    #[cfg(target_os = "macos")]
    {
        let script = r#"
if application "Music" is running then
    tell application "Music"
        if player state is playing or player state is paused then
            set s to "paused"
            if player state is playing then set s to "playing"
            return s & tab & (name of current track) & tab & (artist of current track) & tab & (player position as string) & tab & (duration of current track as string)
        end if
    end tell
end if
if application "Spotify" is running then
    tell application "Spotify"
        if player state is playing or player state is paused then
            set s to "paused"
            if player state is playing then set s to "playing"
            set dur to ((duration of current track) / 1000.0)
            return s & tab & (name of current track) & tab & (artist of current track) & tab & (player position as string) & tab & (dur as string)
        end if
    end tell
end if
return "IDLE"
"#;
        let output = Command::new("/usr/bin/osascript")
            .args(["-e", script])
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        parse_media_playing_output(&String::from_utf8_lossy(&output.stdout))
    }
    #[cfg(not(target_os = "macos"))]
    {
        None
    }
}

pub fn run_media_control(action_id: &str) -> Result<()> {
    #[cfg(target_os = "macos")]
    {
        let verb = match action_id {
            "media:toggle" => "playpause",
            "media:next" => "next track",
            "media:prev" => "previous track",
            _ => bail!("unknown media action: {action_id}"),
        };
        let script = format!(
            "if application \"Music\" is running then\n\
               tell application \"Music\" to {verb}\n\
             else if application \"Spotify\" is running then\n\
               tell application \"Spotify\" to {verb}\n\
             else\n\
               error \"Music or Spotify is not running\"\n\
             end if"
        );
        let output = Command::new("/usr/bin/osascript")
            .args(["-e", &script])
            .output()
            .context("run media control")?;
        if !output.status.success() {
            bail!(
                "{}",
                String::from_utf8_lossy(&output.stderr).trim()
            );
        }
        Ok(())
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = action_id;
        bail!("media controls require macOS")
    }
}

fn builtin_notes_snapshot(slot: &WidgetSlot, db_path: &Path) -> Result<WidgetSnapshot> {
    let limit = slot
        .config
        .get("limit")
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(3)
        .clamp(1, 6);
    let store = Store::open(db_path)?;
    let notes = store.list_notes(NoteSort::UpdatedDesc)?;
    let items: Vec<WidgetListItem> = notes
        .into_iter()
        .take(limit)
        .map(|note| {
            let preview = note
                .entry
                .target
                .lines()
                .find(|line| !line.trim().is_empty())
                .map(|line| line.trim().chars().take(48).collect::<String>());
            WidgetListItem {
                title: if note.entry.title.trim().is_empty() {
                    "Untitled Note".to_owned()
                } else {
                    note.entry.title
                },
                subtitle: preview,
                accessory: note.pinned.then(|| "Pinned".to_owned()),
                action: Some(WidgetActionRef {
                    id: "open:xcast:notes".to_owned(),
                    title: "Open Notes".to_owned(),
                }),
            }
        })
        .collect();
    let content = if items.is_empty() {
        WidgetContent::Empty {
            title: "No Notes Yet".to_owned(),
            subtitle: Some("Press Enter to create a note".to_owned()),
        }
    } else {
        WidgetContent::List {
            layout: "rows".to_owned(),
            items,
        }
    };
    Ok(WidgetSnapshot {
        slot_id: slot.id.clone(),
        title: BuiltinWidgetKind::LatestNotes.title().to_owned(),
        icon: Some(BuiltinWidgetKind::LatestNotes.icon().to_owned()),
        content,
        primary_action: Some(WidgetActionRef {
            id: "open:xcast:notes".to_owned(),
            title: "Open Notes".to_owned(),
        }),
        is_loading: false,
        is_stale: false,
        error: None,
        updated_at_epoch: now_epoch_secs(),
    })
}

fn builtin_ai_usage_snapshot(slot: &WidgetSlot) -> WidgetSnapshot {
    let (provider_label, model) = match core_ai::resolve_active_settings() {
        Ok((settings, profile)) => (
            profile
                .map(|p| p.name)
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| settings.protocol.clone()),
            settings.model,
        ),
        Err(_) => ("Not set".to_owned(), "—".to_owned()),
    };
    let history = AiHistory::load(&ai_history::path()).unwrap_or_default();
    let active_chats: Vec<_> = history
        .conversations
        .iter()
        .filter(|chat| !chat.is_trashed())
        .collect();
    let chats = active_chats.len();
    let messages: usize = active_chats.iter().map(|chat| chat.messages.len()).sum();
    WidgetSnapshot {
        slot_id: slot.id.clone(),
        title: BuiltinWidgetKind::AiUsage.title().to_owned(),
        icon: Some(BuiltinWidgetKind::AiUsage.icon().to_owned()),
        content: WidgetContent::Stats {
            items: vec![
                WidgetStatItem {
                    title: provider_label,
                    value: if model.trim().is_empty() {
                        "—".to_owned()
                    } else {
                        model.chars().take(18).collect()
                    },
                    fraction: None,
                    is_stale: false,
                    action: None,
                },
                WidgetStatItem {
                    title: "Chats".to_owned(),
                    value: chats.to_string(),
                    fraction: None,
                    is_stale: false,
                    action: None,
                },
                WidgetStatItem {
                    title: "Messages".to_owned(),
                    value: messages.to_string(),
                    fraction: None,
                    is_stale: false,
                    action: None,
                },
            ],
        },
        primary_action: Some(WidgetActionRef {
            id: "open:xcast:ai-chat".to_owned(),
            title: "Open AI Chat".to_owned(),
        }),
        is_loading: false,
        is_stale: false,
        error: None,
        updated_at_epoch: now_epoch_secs(),
    }
}

fn builtin_weather_snapshot(
    slot: &WidgetSlot,
    settings: &OnlineCalculatorSettings,
) -> Result<WidgetSnapshot> {
    if !settings.enabled {
        return Ok(WidgetSnapshot {
            slot_id: slot.id.clone(),
            title: BuiltinWidgetKind::Weather.title().to_owned(),
            icon: Some(BuiltinWidgetKind::Weather.icon().to_owned()),
            content: WidgetContent::Empty {
                title: "Weather (Offline)".to_owned(),
                subtitle: Some("Enable Online Calculator in settings".to_owned()),
            },
            primary_action: Some(WidgetActionRef {
                id: "open:xcast:online-calculator".to_owned(),
                title: "Open Online Calculator Settings".to_owned(),
            }),
            is_loading: false,
            is_stale: false,
            error: None,
            updated_at_epoch: now_epoch_secs(),
        });
    }
    let location = slot
        .config
        .get("location")
        .map(String::as_str)
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("San Francisco");
    let query = format!("= weather in {location}");
    let res = evaluate_online_query(settings, &query)?.context("weather query unavailable")?;
    Ok(WidgetSnapshot {
        slot_id: slot.id.clone(),
        title: BuiltinWidgetKind::Weather.title().to_owned(),
        icon: Some(BuiltinWidgetKind::Weather.icon().to_owned()),
        content: WidgetContent::Status {
            title: res.title,
            subtitle: Some(res.subtitle),
        },
        primary_action: Some(WidgetActionRef {
            id: "open:xcast:online-calculator".to_owned(),
            title: "Online Calculator Settings".to_owned(),
        }),
        is_loading: false,
        is_stale: false,
        error: None,
        updated_at_epoch: now_epoch_secs(),
    })
}

fn builtin_flight_snapshot(
    slot: &WidgetSlot,
    settings: &OnlineCalculatorSettings,
) -> Result<WidgetSnapshot> {
    let flight = slot
        .config
        .get("flight")
        .map(String::as_str)
        .map(str::trim)
        .unwrap_or("");
    if !settings.enabled || flight.is_empty() || parse_flight_query(flight).is_none() {
        let subtitle = if !settings.enabled {
            "Enable Online Calculator in settings"
        } else {
            "Set flight code in Manage Widgets"
        };
        return Ok(WidgetSnapshot {
            slot_id: slot.id.clone(),
            title: BuiltinWidgetKind::FlightTracking.title().to_owned(),
            icon: Some(BuiltinWidgetKind::FlightTracking.icon().to_owned()),
            content: WidgetContent::Empty {
                title: "Flight Tracking".to_owned(),
                subtitle: Some(subtitle.to_owned()),
            },
            primary_action: Some(WidgetActionRef {
                id: "open:xcast:manage-widgets".to_owned(),
                title: "Manage Widgets".to_owned(),
            }),
            is_loading: false,
            is_stale: false,
            error: None,
            updated_at_epoch: now_epoch_secs(),
        });
    }
    let query = format!("= flight {flight}");
    let res = evaluate_online_query(settings, &query)?.context("flight query unavailable")?;
    Ok(WidgetSnapshot {
        slot_id: slot.id.clone(),
        title: BuiltinWidgetKind::FlightTracking.title().to_owned(),
        icon: Some(BuiltinWidgetKind::FlightTracking.icon().to_owned()),
        content: WidgetContent::Status {
            title: res.title,
            subtitle: Some(res.subtitle),
        },
        primary_action: Some(WidgetActionRef {
            id: "open:xcast:manage-widgets".to_owned(),
            title: "Manage Widgets".to_owned(),
        }),
        is_loading: false,
        is_stale: false,
        error: None,
        updated_at_epoch: now_epoch_secs(),
    })
}

fn builtin_next_meeting_snapshot(slot: &WidgetSlot) -> Result<WidgetSnapshot> {
    let days = slot
        .config
        .get("days")
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(2)
        .clamp(1, 14);
    let events = crate::native_apple::calendar_upcoming(days)?;
    let content = if let Some(next) = events.into_iter().next() {
        let subtitle = if next.calendar.is_empty() {
            Some(next.start)
        } else {
            Some(format!("{} · {}", next.start, next.calendar))
        };
        WidgetContent::Status {
            title: next.title,
            subtitle,
        }
    } else {
        WidgetContent::Empty {
            title: "No upcoming meetings".to_owned(),
            subtitle: Some(format!("Next {days} day(s) clear")),
        }
    };
    Ok(WidgetSnapshot {
        slot_id: slot.id.clone(),
        title: BuiltinWidgetKind::NextMeeting.title().to_owned(),
        icon: Some(BuiltinWidgetKind::NextMeeting.icon().to_owned()),
        content,
        primary_action: Some(WidgetActionRef {
            id: "open:xcast:calendar".to_owned(),
            title: "Open Calendar".to_owned(),
        }),
        is_loading: false,
        is_stale: false,
        error: None,
        updated_at_epoch: now_epoch_secs(),
    })
}

pub fn refresh_slot(slot: &WidgetSlot, db_path: &Path) -> Result<WidgetSnapshot> {
    match &slot.source {
        WidgetSource::Builtin { kind } => match kind {
            BuiltinWidgetKind::LatestNotes => builtin_notes_snapshot(slot, db_path),
            BuiltinWidgetKind::AiUsage => Ok(builtin_ai_usage_snapshot(slot)),
            BuiltinWidgetKind::NextMeeting => builtin_next_meeting_snapshot(slot),
            BuiltinWidgetKind::Weather => {
                let settings = OnlineCalculatorSettings::load_from(
                    &OnlineCalculatorSettings::default_path(),
                )
                .unwrap_or_default();
                builtin_weather_snapshot(slot, &settings)
            }
            BuiltinWidgetKind::FlightTracking => {
                let settings = OnlineCalculatorSettings::load_from(
                    &OnlineCalculatorSettings::default_path(),
                )
                .unwrap_or_default();
                builtin_flight_snapshot(slot, &settings)
            }
            BuiltinWidgetKind::MediaPlaying => {
                let content = run_media_query().unwrap_or_else(|| WidgetContent::Empty {
                    title: "Nothing Playing".to_owned(),
                    subtitle: Some("Music and Spotify are idle".to_owned()),
                });
                Ok(WidgetSnapshot {
                    slot_id: slot.id.clone(),
                    title: BuiltinWidgetKind::MediaPlaying.title().to_owned(),
                    icon: Some(BuiltinWidgetKind::MediaPlaying.icon().to_owned()),
                    content,
                    primary_action: None,
                    is_loading: false,
                    is_stale: false,
                    error: None,
                    updated_at_epoch: now_epoch_secs(),
                })
            }
        },
        WidgetSource::Extension {
            directory,
            widget_name,
            widget_title,
            ..
        } => {
            let view = crate::extension::run_widget_snapshot(Path::new(directory), widget_name)?;
            WidgetSnapshot::from_extension_view(
                &slot.id,
                widget_title,
                None,
                &view,
                now_epoch_secs(),
            )
            .context("invalid widget snapshot")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use xcast_core::widgets::WidgetWidth;

    #[test]
    fn parse_media_playing_output_handles_playing_paused_idle_and_malformed() {
        assert!(parse_media_playing_output("IDLE").is_none());
        assert!(parse_media_playing_output("").is_none());
        assert!(parse_media_playing_output("broken\tdata").is_none());
        assert!(parse_media_playing_output("stopped\tSong\tArtist\t12\t120").is_none());

        let playing = parse_media_playing_output("playing\tTime\tPink Floyd\t42.5\t413.0").unwrap();
        assert!(matches!(
            playing,
            WidgetContent::Media { title, artist, is_playing: true, position, duration, .. }
            if title == "Time" && artist.as_deref() == Some("Pink Floyd") && (position - 42.5).abs() < 0.01 && duration == Some(413.0)
        ));

        let paused = parse_media_playing_output("paused\tTrack\t\t0\t").unwrap();
        assert!(matches!(
            paused,
            WidgetContent::Media { is_playing: false, artist: None, duration: None, .. }
        ));
    }

    #[test]
    fn merge_refresh_result_preserves_previous_snapshot_as_stale_on_error() {
        let slot = WidgetSlot::builtin(BuiltinWidgetKind::Weather, WidgetWidth::Quarter, true);
        let prev = WidgetSnapshot {
            slot_id: slot.id.clone(),
            title: "Weather".to_owned(),
            icon: Some("cloud-sun-16".to_owned()),
            content: WidgetContent::Status {
                title: "21°C".to_owned(),
                subtitle: Some("Sunny".to_owned()),
            },
            primary_action: None,
            is_loading: false,
            is_stale: false,
            error: None,
            updated_at_epoch: 100,
        };
        let stale = merge_refresh_result(Some(&prev), &slot, Err(anyhow::anyhow!("offline")));
        assert!(stale.is_stale);
        assert_eq!(stale.error.as_deref(), Some("offline"));
        assert!(matches!(stale.content, WidgetContent::Status { title, .. } if title == "21°C"));

        let empty_err = merge_refresh_result(None, &slot, Err(anyhow::anyhow!("boom")));
        assert!(empty_err.is_stale);
        assert!(matches!(empty_err.content, WidgetContent::Empty { title, .. } if title == "Refresh Failed"));
    }

    #[test]
    fn weather_and_flight_stay_offline_when_online_calculator_disabled() {
        let settings = OnlineCalculatorSettings {
            enabled: false,
            ..Default::default()
        };
        let weather = builtin_weather_snapshot(
            &WidgetSlot::builtin(BuiltinWidgetKind::Weather, WidgetWidth::Quarter, true),
            &settings,
        )
        .unwrap();
        assert!(matches!(weather.content, WidgetContent::Empty { title, .. } if title.contains("Offline")));

        let flight = builtin_flight_snapshot(
            &WidgetSlot::builtin(BuiltinWidgetKind::FlightTracking, WidgetWidth::Quarter, true),
            &settings,
        )
        .unwrap();
        assert!(matches!(flight.content, WidgetContent::Empty { title, .. } if title == "Flight Tracking"));
    }

    #[test]
    fn latest_notes_snapshot_reads_local_sqlite_store() {
        let dir = std::env::temp_dir().join(format!("xcast-notes-widget-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("xcast.db");
        let store = Store::open(&db).unwrap();
        store.save_note_record(None, "First Note", "Hello world", Some(false)).unwrap();
        let mut slot = WidgetSlot::builtin(BuiltinWidgetKind::LatestNotes, WidgetWidth::Half, true);
        slot.config.insert("limit".to_owned(), "2".to_owned());
        let snap = builtin_notes_snapshot(&slot, &db).unwrap();
        assert!(matches!(snap.content, WidgetContent::List { items, .. } if items.len() == 1 && items[0].title == "First Note"));
        let _ = std::fs::remove_dir_all(dir);
    }
}
