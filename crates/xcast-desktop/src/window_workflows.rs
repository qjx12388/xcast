use anyhow::{Context as _, Result};
use serde_json::json;
use std::path::Path;
pub use xcast_core::window_layouts::*;

pub fn format_window_error(error: anyhow::Error) -> String {
    let text = error.to_string();
    if text.contains("Accessibility permission") {
        return "Accessibility permission required · enable XCast in System Settings > Privacy & Security > Accessibility".to_owned();
    }
    text
}

pub fn list_windows_and_desktops() -> Result<(Vec<WindowInfo>, Vec<DesktopInfo>)> {
    let windows = parse_windows(&crate::extension::window_management_request("windows", &json!({}))?)?;
    let desktops = parse_desktops(&crate::extension::window_management_request("desktops", &json!({}))?)?;
    Ok((windows, desktops))
}

#[allow(dead_code)]
pub fn apply_preset(
    preset: WindowPreset,
    gaps: WindowGaps,
    undo: &std::sync::Mutex<WindowUndoHistory>,
) -> Result<String> {
    let active = parse_window(&crate::extension::window_management_request("active", &json!({}))?)?;
    let desktops = parse_desktops(&crate::extension::window_management_request("desktops", &json!({}))?)?;
    apply_preset_on_window(&active, &desktops, preset, gaps, undo, None)
}

#[allow(dead_code)]
pub fn apply_preset_with_cycle(
    preset: WindowPreset,
    gaps: WindowGaps,
    undo: &std::sync::Mutex<WindowUndoHistory>,
    cycle: &std::sync::Mutex<WindowCycleState>,
) -> Result<String> {
    let active = parse_window(&crate::extension::window_management_request("active", &json!({}))?)?;
    let desktops = parse_desktops(&crate::extension::window_management_request("desktops", &json!({}))?)?;
    apply_preset_on_window(&active, &desktops, preset, gaps, undo, Some(cycle))
}

pub fn apply_preset_to_window(
    window_id: &str,
    preset: WindowPreset,
    gaps: WindowGaps,
    undo: &std::sync::Mutex<WindowUndoHistory>,
) -> Result<String> {
    let (windows, desktops) = list_windows_and_desktops()?;
    let target_window = windows
        .iter()
        .find(|window| window.id == window_id)
        .context("Selected window is no longer available")?;
    apply_preset_on_window(target_window, &desktops, preset, gaps, undo, None)
}

fn build_set_payload(
    preset: WindowPreset,
    window: &WindowInfo,
    target: &PresetTarget,
) -> serde_json::Value {
    if matches!(preset, WindowPreset::NextDesktop | WindowPreset::PreviousDesktop) {
        if let Some(desktop_id) = &target.desktop_id {
            return json!({
                "id": window.id,
                "desktopId": desktop_id,
            });
        }
    }
    let mut payload = if window.resizable {
        json!({
            "id": window.id,
            "bounds": target.rect.to_json_bounds(),
        })
    } else {
        json!({
            "id": window.id,
            "bounds": {
                "position": { "x": target.rect.x, "y": target.rect.y },
            },
        })
    };
    if let Some(desktop_id) = &target.desktop_id {
        payload["desktopId"] = json!(desktop_id);
    }
    payload
}

fn apply_preset_on_window(
    window: &WindowInfo,
    desktops: &[DesktopInfo],
    preset: WindowPreset,
    gaps: WindowGaps,
    undo: &std::sync::Mutex<WindowUndoHistory>,
    cycle: Option<&std::sync::Mutex<WindowCycleState>>,
) -> Result<String> {
    let (effective_preset, next_cycle) = if let Some(cycle_lock) = cycle {
        let mut candidate = cycle_lock
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default();
        let resolved = candidate.resolve(&window.id, preset);
        (resolved, Some(candidate))
    } else {
        (preset, None)
    };
    let target = compute_preset_target(effective_preset, window, desktops, gaps)?;
    let previous = UndoSnapshot {
        desktop_id: window.desktop_id.clone(),
        bounds: match window.bounds {
            Some(rect) => SavedBounds::Rect(rect),
            None => SavedBounds::Fullscreen,
        },
    };
    let payload = build_set_payload(effective_preset, window, &target);
    crate::extension::window_management_request("set", &payload)?;
    if let (Some(cycle_lock), Some(updated_cycle)) = (cycle, next_cycle) {
        if let Ok(mut guard) = cycle_lock.lock() {
            *guard = updated_cycle;
        }
    }
    if let Ok(mut guard) = undo.lock() {
        guard.record(&window.id, previous);
    }
    Ok(effective_preset
        .title()
        .trim_start_matches("Window: ")
        .to_owned())
}

fn should_restore_desktop(
    snapshot_desktop_id: &str,
    current_desktop_id: Option<&str>,
    desktops: &[DesktopInfo],
) -> bool {
    !snapshot_desktop_id.is_empty()
        && current_desktop_id != Some(snapshot_desktop_id)
        && desktops.iter().any(|desktop| desktop.id == snapshot_desktop_id)
}

pub fn restore_window(undo: &std::sync::Mutex<WindowUndoHistory>) -> Result<String> {
    let live = list_windows_and_desktops().ok();
    let active_id = crate::extension::window_management_request("active", &json!({}))
        .ok()
        .and_then(|value| value["id"].as_str().map(str::to_owned));
    let (window_id, snapshot) = {
        let mut guard = undo
            .lock()
            .map_err(|_| anyhow::anyhow!("Window undo history lock poisoned"))?;
        guard
            .pop(active_id.as_deref())
            .context("No previous window position to restore")?
    };
    let mut payload = json!({
        "id": window_id,
        "bounds": snapshot.bounds.to_json_bounds(),
    });
    if let Some((windows, desktops)) = live.as_ref() {
        let current_desktop_id = windows
            .iter()
            .find(|window| window.id == window_id)
            .map(|window| window.desktop_id.as_str());
        if should_restore_desktop(&snapshot.desktop_id, current_desktop_id, desktops) {
            payload["desktopId"] = json!(snapshot.desktop_id);
        }
    }
    if let Err(error) = crate::extension::window_management_request("set", &payload) {
        if let Ok(mut guard) = undo.lock() {
            guard.record(&window_id, snapshot);
        }
        return Err(error);
    }
    Ok("Restored previous window bounds".to_owned())
}

pub fn focus_window(window_id: &str) -> Result<()> {
    crate::extension::window_management_request("focus", &json!({ "id": window_id }))?;
    Ok(())
}

pub fn capture_current_layout(name: &str, path: &Path) -> Result<WindowLayout> {
    let (windows, desktops) = list_windows_and_desktops()?;
    let layout = capture_layout(name, &windows, &desktops)?;
    let mut layouts = load_layouts_from(path)?;
    upsert_layout(&mut layouts, layout.clone())?;
    save_layouts_to(path, &layouts)?;
    Ok(layout)
}

fn is_safe_launchable_macos_app(app_path: &Path) -> bool {
    let Ok(canonical) = app_path.canonicalize() else {
        return false;
    };
    canonical.extension().and_then(|e| e.to_str()) == Some("app")
        && (canonical.starts_with("/Applications/") || canonical.starts_with("/System/Applications/"))
}

pub fn apply_layout(
    layout: &WindowLayout,
    gaps: WindowGaps,
    undo: &std::sync::Mutex<WindowUndoHistory>,
) -> Result<(usize, usize)> {
    let (mut windows, mut desktops) = list_windows_and_desktops()?;
    let missing = missing_layout_slots(layout, &windows);
    let mut launched_any = false;
    for slot in missing {
        if !slot.app_path.is_empty()
            && is_safe_launchable_macos_app(Path::new(&slot.app_path))
            && std::process::Command::new("/usr/bin/open")
                .arg(&slot.app_path)
                .status()
                .is_ok_and(|s| s.success())
        {
            launched_any = true;
        }
    }
    if launched_any {
        std::thread::sleep(std::time::Duration::from_millis(600));
        if let Ok((refreshed_windows, refreshed_desktops)) = list_windows_and_desktops() {
            windows = refreshed_windows;
            desktops = refreshed_desktops;
        }
    }

    let planned = plan_layout_apply(layout, &windows, &desktops, gaps);
    let mut moved = 0usize;
    let total = planned.len();
    let mut first_error = None;
    for item in planned {
        let mut payload = json!({
            "id": item.window_id,
            "bounds": item.target.to_json_bounds(),
        });
        if let Some(desktop_id) = &item.desktop_id {
            payload["desktopId"] = json!(desktop_id);
        }
        match crate::extension::window_management_request("set", &payload) {
            Ok(_) => {
                moved += 1;
                if let Ok(mut guard) = undo.lock() {
                    guard.record(&item.window_id, item.previous);
                }
            }
            Err(error) if first_error.is_none() => {
                first_error = Some(error);
            }
            Err(_) => {}
        }
    }
    if moved == 0 {
        if let Some(error) = first_error {
            return Err(error);
        }
    }
    Ok((moved, total))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn desktop(id: &str, x: f64, y: f64, width: f64, height: f64) -> DesktopInfo {
        DesktopInfo {
            id: id.to_owned(),
            screen_id: id.to_owned(),
            active: true,
            desktop_type: "user".to_owned(),
            frame: WindowRect {
                x,
                y,
                width,
                height,
            },
        }
    }

    fn window(
        id: &str,
        app: &str,
        bundle: &str,
        title: &str,
        desktop_id: &str,
        bounds: WindowRect,
    ) -> WindowInfo {
        WindowInfo {
            id: id.to_owned(),
            active: false,
            title: title.to_owned(),
            app_name: app.to_owned(),
            app_path: format!("/Applications/{app}.app"),
            bundle_id: bundle.to_owned(),
            desktop_id: desktop_id.to_owned(),
            fullscreen: false,
            positionable: true,
            resizable: true,
            fullscreen_settable: true,
            bounds: Some(bounds),
        }
    }

    #[test]
    fn presets_cover_all_39_commands_and_lookup_ids() {
        assert_eq!(WindowPreset::ALL.len(), 39);
        let mut ids = HashSet::new();
        for preset in WindowPreset::ALL {
            assert!(ids.insert(preset.id()), "duplicate preset id {}", preset.id());
            assert_eq!(WindowPreset::from_id(preset.id()), Some(*preset));
            assert!(!preset.title().is_empty());
            assert!(!preset.subtitle().is_empty());
        }
        assert_eq!(WindowPreset::from_id("xcast:unknown"), None);
    }

    #[test]
    fn tile_presets_respect_menu_bar_dock_negative_monitor_and_gaps() {
        let displays = vec![
            desktop("space:2", -2560.0, 25.0, 2560.0, 1415.0),
            desktop("space:1", 70.0, 38.0, 1730.0, 1091.0),
        ];
        let win = window(
            "10:1",
            "Notes",
            "com.apple.Notes",
            "Notes",
            "space:2",
            WindowRect {
                x: -2400.0,
                y: 100.0,
                width: 800.0,
                height: 600.0,
            },
        );
        let gaps = WindowGaps {
            outer: 16,
            inner: 12,
        };
        let left = compute_preset_target(WindowPreset::LeftHalf, &win, &displays, gaps).unwrap();
        let right = compute_preset_target(WindowPreset::RightHalf, &win, &displays, gaps).unwrap();
        assert_eq!(left.rect.x, -2544.0);
        assert_eq!(left.rect.y, 41.0);
        assert_eq!(right.rect.x - (left.rect.x + left.rect.width), 12.0);
        assert_eq!(
            (-2560.0 + 2560.0) - (right.rect.x + right.rect.width),
            16.0
        );
        assert_eq!(left.rect.height, 1415.0 - 32.0);

        let tl =
            compute_preset_target(WindowPreset::TopLeftQuarter, &win, &displays, gaps).unwrap();
        let bl =
            compute_preset_target(WindowPreset::BottomLeftQuarter, &win, &displays, gaps).unwrap();
        assert_eq!(bl.rect.y - (tl.rect.y + tl.rect.height), 12.0);
        assert_eq!(tl.rect.x, -2544.0);
        assert_eq!(tl.rect.y, 41.0);

        let max = compute_preset_target(WindowPreset::Maximize, &win, &displays, gaps).unwrap();
        assert_eq!(
            max.rect,
            WindowRect {
                x: -2544.0,
                y: 41.0,
                width: 2560.0 - 32.0,
                height: 1415.0 - 32.0,
            }
        );
    }

    #[test]
    fn sizing_and_display_presets_clamp_and_wrap() {
        let displays = vec![
            desktop("space:2", -2560.0, 25.0, 2560.0, 1415.0),
            desktop("space:1", 70.0, 38.0, 1730.0, 1091.0),
        ];
        let win = window(
            "10:2",
            "Terminal",
            "com.apple.Terminal",
            "zsh",
            "space:1",
            WindowRect {
                x: 200.0,
                y: 120.0,
                width: 1680.0,
                height: 1050.0,
            },
        );
        let gaps = WindowGaps {
            outer: 10,
            inner: 8,
        };
        let larger = compute_preset_target(WindowPreset::MakeLarger, &win, &displays, gaps).unwrap();
        assert!(larger.rect.width <= 1730.0 - 20.0);
        assert!(larger.rect.height <= 1091.0 - 20.0);
        assert!(larger.rect.x >= 80.0 && larger.rect.y >= 48.0);

        let smaller =
            compute_preset_target(WindowPreset::MakeSmaller, &win, &displays, gaps).unwrap();
        assert!(smaller.rect.width < win.bounds.unwrap().width);
        assert!(smaller.rect.height < win.bounds.unwrap().height);

        let next = compute_preset_target(WindowPreset::NextDisplay, &win, &displays, gaps).unwrap();
        assert_eq!(next.desktop_id.as_deref(), Some("space:2"));
        assert!(next.rect.x >= -2550.0 && next.rect.x + next.rect.width <= -10.0);

        let prev =
            compute_preset_target(WindowPreset::PreviousDisplay, &win, &displays, gaps).unwrap();
        assert_eq!(prev.desktop_id.as_deref(), Some("space:2"));

        assert!(
            compute_preset_target(WindowPreset::NextDisplay, &win, &displays[1..], gaps).is_err()
        );

        let mut fullscreen = win.clone();
        fullscreen.fullscreen = true;
        fullscreen.bounds = None;
        assert!(
            compute_preset_target(WindowPreset::LeftHalf, &fullscreen, &displays, gaps).is_err()
        );
    }

    #[test]
    fn undo_history_bounds_stacks_and_restores_latest() {
        let mut history = WindowUndoHistory::default();
        for i in 0..15 {
            history.record(
                "1:1",
                UndoSnapshot {
                    desktop_id: "space:1".into(),
                    bounds: SavedBounds::Rect(WindowRect {
                        x: f64::from(i * 10),
                        y: 40.0,
                        width: 500.0,
                        height: 400.0,
                    }),
                },
            );
        }
        assert_eq!(history.len_for("1:1"), MAX_UNDO_PER_WINDOW);
        let (restored_id, snap) = history.pop(Some("1:1")).unwrap();
        assert_eq!(restored_id, "1:1");
        assert_eq!(
            snap.bounds,
            SavedBounds::Rect(WindowRect {
                x: 140.0,
                y: 40.0,
                width: 500.0,
                height: 400.0,
            })
        );

        for w in 0..80 {
            history.record(
                &format!("9:{w}"),
                UndoSnapshot {
                    desktop_id: "space:1".into(),
                    bounds: SavedBounds::Fullscreen,
                },
            );
        }
        assert_eq!(history.window_count(), MAX_UNDO_WINDOWS);
        let (fallback_id, fallback_snap) = history.pop(Some("999:999")).unwrap();
        assert_eq!(fallback_id, "9:79");
        assert_eq!(fallback_snap.bounds, SavedBounds::Fullscreen);
    }

    #[test]
    fn capture_and_apply_layout_handles_disconnected_monitor_and_duplicate_apps() {
        let two_displays = vec![
            desktop("space:1", 0.0, 25.0, 1600.0, 975.0),
            desktop("space:2", 1600.0, 0.0, 1920.0, 1080.0),
        ];
        let captured_windows = vec![
            window(
                "10:1",
                "Terminal",
                "com.apple.Terminal",
                "Backend",
                "space:1",
                WindowRect {
                    x: 0.0,
                    y: 25.0,
                    width: 800.0,
                    height: 975.0,
                },
            ),
            window(
                "10:2",
                "Terminal",
                "com.apple.Terminal",
                "Frontend",
                "space:2",
                WindowRect {
                    x: 1600.0,
                    y: 0.0,
                    width: 960.0,
                    height: 1080.0,
                },
            ),
        ];
        let layout = capture_layout("Coding", &captured_windows, &two_displays).unwrap();
        assert_eq!(layout.slots.len(), 2);
        assert_eq!(layout.slots[0].display_index, 0);
        assert_eq!(layout.slots[1].display_index, 1);

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("window-layouts.json");
        let mut stored = Vec::new();
        upsert_layout(&mut stored, layout.clone()).unwrap();
        save_layouts_to(&path, &stored).unwrap();
        let reloaded = load_layouts_from(&path).unwrap();
        assert_eq!(reloaded, stored);

        let single_display = vec![desktop("space:9", 0.0, 25.0, 1440.0, 875.0)];
        let current_windows = vec![
            window(
                "20:10",
                "Terminal",
                "com.apple.Terminal",
                "Frontend",
                "space:9",
                WindowRect {
                    x: 100.0,
                    y: 100.0,
                    width: 500.0,
                    height: 500.0,
                },
            ),
            window(
                "20:11",
                "Terminal",
                "com.apple.Terminal",
                "Backend",
                "space:9",
                WindowRect {
                    x: 200.0,
                    y: 200.0,
                    width: 500.0,
                    height: 500.0,
                },
            ),
        ];
        let plan = plan_layout_apply(
            &reloaded[0],
            &current_windows,
            &single_display,
            WindowGaps::default(),
        );
        assert_eq!(plan.len(), 2);
        assert_eq!(plan[0].window_id, "20:11");
        assert_eq!(plan[1].window_id, "20:10");
        assert!(plan
            .iter()
            .all(|item| item.target.width == 720.0 && item.target.height == 875.0));
    }

    #[test]
    fn window_gaps_persist_and_reject_invalid_values() {
        assert!(WindowGaps::parse_input("-1", "0").is_err());
        assert!(WindowGaps::parse_input("65", "0").is_err());
        assert!(WindowGaps::parse_input("abc", "4").is_err());
        let gaps = WindowGaps::parse_input("12", "8").unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("window-gaps.json");
        gaps.save_to(&path).unwrap();
        assert_eq!(WindowGaps::load_from(&path).unwrap(), gaps);
    }

    #[test]
    fn restore_skips_missing_or_unchanged_desktop() {
        let displays = vec![desktop("space:1", 0.0, 25.0, 1440.0, 875.0)];
        assert!(!should_restore_desktop("", Some("space:1"), &displays));
        assert!(!should_restore_desktop("space:1", Some("space:1"), &displays));
        assert!(!should_restore_desktop("space:9", Some("space:1"), &displays));
        let two = vec![
            desktop("space:1", 0.0, 25.0, 1440.0, 875.0),
            desktop("space:2", 1440.0, 0.0, 1920.0, 1080.0),
        ];
        assert!(should_restore_desktop("space:2", Some("space:1"), &two));
        assert!(should_restore_desktop("space:2", None, &two));
    }

    #[test]
    fn set_payload_sends_desktop_only_for_space_moves_and_position_only_for_fixed_size() {
        let mut win = window(
            "10:1",
            "Notes",
            "com.apple.Notes",
            "Notes",
            "space:1",
            WindowRect {
                x: 100.0,
                y: 120.0,
                width: 700.0,
                height: 500.0,
            },
        );
        let space_target = PresetTarget {
            desktop_id: Some("space:2".into()),
            rect: win.bounds.unwrap(),
        };
        let space_payload = build_set_payload(WindowPreset::NextDesktop, &win, &space_target);
        assert_eq!(space_payload["id"], "10:1");
        assert_eq!(space_payload["desktopId"], "space:2");
        assert!(space_payload.get("bounds").is_none());

        win.resizable = false;
        let nudge_target = PresetTarget {
            desktop_id: None,
            rect: WindowRect {
                x: 180.0,
                y: 120.0,
                width: 700.0,
                height: 500.0,
            },
        };
        let nudge_payload = build_set_payload(WindowPreset::MoveRight, &win, &nudge_target);
        assert_eq!(nudge_payload["bounds"]["position"]["x"], 180.0);
        assert!(nudge_payload["bounds"].get("size").is_none());
    }
}
