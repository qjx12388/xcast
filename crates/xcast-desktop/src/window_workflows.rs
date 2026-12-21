use anyhow::{Context as _, Result};
use serde_json::json;
use std::path::Path;
pub use xcast_core::window_layouts::*;

fn set_window_bounds_request(payload: &serde_json::Value) -> Result<serde_json::Value> {
    let op = if payload.get("allowAppClamping").and_then(|v| v.as_bool()) == Some(true) {
        "set-clamped"
    } else {
        "set"
    };
    crate::extension::window_management_request(op, payload)
}

fn reconcile_clamped_pinned_rect(locked: WindowRect, settled: WindowRect) -> Option<WindowRect> {
    let width_clamped = settled.width > locked.width + PINNED_TILE_DRIFT_TOLERANCE_PX;
    let height_clamped = settled.height > locked.height + PINNED_TILE_DRIFT_TOLERANCE_PX;
    if !width_clamped && !height_clamped {
        return None;
    }
    let mut updated = locked;
    if width_clamped {
        updated.width = settled.width;
        if (settled.x - locked.x).abs() > PINNED_TILE_DRIFT_TOLERANCE_PX {
            updated.x = settled.x;
        }
    }
    if height_clamped {
        updated.height = settled.height;
        if (settled.y - locked.y).abs() > PINNED_TILE_DRIFT_TOLERANCE_PX {
            updated.y = settled.y;
        }
    }
    Some(updated)
}

pub fn format_window_error(error: anyhow::Error) -> String {
    let text = error.to_string();
    if text.contains("Accessibility permission") {
        return "Accessibility permission required · enable XCast in System Settings > Privacy & Security > Accessibility".to_owned();
    }
    text
}

fn parse_windows_and_desktops(
    combined: &serde_json::Value,
) -> Result<(Vec<WindowInfo>, Vec<DesktopInfo>)> {
    let windows = parse_windows(&combined["windows"])?;
    let desktops = parse_desktops(&combined["desktops"])?;
    Ok((windows, desktops))
}

fn parse_active_and_desktops(
    combined: &serde_json::Value,
) -> Result<(WindowInfo, Vec<DesktopInfo>)> {
    let active = parse_window(&combined["active"])?;
    let desktops = parse_desktops(&combined["desktops"])?;
    Ok((active, desktops))
}

fn host_query_payload() -> serde_json::Value {
    match crate::window_lifecycle::frontmost_app_pid()
        .or_else(crate::window_lifecycle::last_external_app_pid)
    {
        Some(pid) => json!({ "preferredActivePid": pid }),
        None => json!({}),
    }
}

pub fn list_windows_and_desktops() -> Result<(Vec<WindowInfo>, Vec<DesktopInfo>)> {
    let combined = crate::extension::window_management_request(
        "windows-and-desktops",
        &host_query_payload(),
    )?;
    parse_windows_and_desktops(&combined)
}

fn active_window_and_desktops() -> Result<(WindowInfo, Vec<DesktopInfo>)> {
    let combined = crate::extension::window_management_request(
        "active-and-desktops",
        &host_query_payload(),
    )?;
    parse_active_and_desktops(&combined)
}

#[allow(dead_code)]
pub fn apply_preset(
    preset: WindowPreset,
    gaps: WindowGaps,
    undo: &std::sync::Mutex<WindowUndoHistory>,
    pinned: Option<&std::sync::Mutex<PinnedTileState>>,
) -> Result<String> {
    let (active, desktops) = active_window_and_desktops()?;
    apply_preset_on_window(&active, &desktops, preset, gaps, undo, None, pinned)
}

#[allow(dead_code)]
pub fn apply_preset_with_cycle(
    preset: WindowPreset,
    gaps: WindowGaps,
    undo: &std::sync::Mutex<WindowUndoHistory>,
    cycle: &std::sync::Mutex<WindowCycleState>,
    pinned: &std::sync::Mutex<PinnedTileState>,
) -> Result<String> {
    let (active, desktops) = active_window_and_desktops()?;
    apply_preset_on_window(&active, &desktops, preset, gaps, undo, Some(cycle), Some(pinned))
}

pub fn apply_preset_to_window(
    window_id: &str,
    preset: WindowPreset,
    gaps: WindowGaps,
    undo: &std::sync::Mutex<WindowUndoHistory>,
    pinned: &std::sync::Mutex<PinnedTileState>,
) -> Result<String> {
    let (windows, desktops) = list_windows_and_desktops()?;
    let target_window = windows
        .iter()
        .find(|window| window.id == window_id)
        .context("Selected window is no longer available")?;
    apply_preset_on_window(target_window, &desktops, preset, gaps, undo, None, Some(pinned))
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
            "allowAppClamping": true,
        })
    } else {
        json!({
            "id": window.id,
            "bounds": {
                "position": { "x": target.rect.x, "y": target.rect.y },
            },
            "allowAppClamping": true,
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
    pinned: Option<&std::sync::Mutex<PinnedTileState>>,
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
    if let Some(pinned_lock) = pinned {
        if let Ok(mut guard) = pinned_lock.lock() {
            guard.detach_window(&window.id);
        }
    }
    let payload = build_set_payload(effective_preset, window, &target);
    set_window_bounds_request(&payload)?;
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

pub fn restore_window(
    undo: &std::sync::Mutex<WindowUndoHistory>,
    pinned: &std::sync::Mutex<PinnedTileState>,
) -> Result<String> {
    let live = list_windows_and_desktops().ok();
    let active_id = if let Some((windows, _)) = live.as_ref() {
        windows.first().map(|w| w.id.clone())
    } else {
        crate::extension::window_management_request("active", &json!({}))
            .ok()
            .and_then(|value| value["id"].as_str().map(str::to_owned))
    };
    let (window_id, snapshot) = {
        let mut guard = undo
            .lock()
            .map_err(|_| anyhow::anyhow!("Window undo history lock poisoned"))?;
        guard
            .pop(active_id.as_deref())
            .context("No previous window position to restore")?
    };
    if let Ok(mut guard) = pinned.lock() {
        guard.detach_window(&window_id);
    }
    let mut payload = json!({
        "id": window_id,
        "bounds": snapshot.bounds.to_json_bounds(),
        "allowAppClamping": true,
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
    if let Err(error) = set_window_bounds_request(&payload) {
        if let Ok(mut guard) = undo.lock() {
            guard.record(&window_id, snapshot);
        }
        return Err(error);
    }
    Ok("Restored previous window bounds".to_owned())
}

pub fn resolve_active_non_xcast_window<'a>(
    windows: &'a [WindowInfo],
    desktops: &[DesktopInfo],
) -> Option<&'a WindowInfo> {
    let active_desktops = usable_active_desktops(desktops);
    let has_space_ids = desktops.iter().any(|d| d.id.starts_with("space:"));
    let is_on_active_desktop = |window: &&WindowInfo| -> bool {
        if window.desktop_id.is_empty() || active_desktops.is_empty() {
            return true;
        }
        if let Some(desktop) = desktops.iter().find(|d| d.id == window.desktop_id) {
            return desktop.active && desktop.desktop_type != "fullscreen";
        }
        if window.desktop_id.starts_with("space:") && has_space_ids {
            return active_desktops.iter().any(|d| d.id == window.desktop_id);
        }
        true
    };

    windows
        .iter()
        .find(|w| w.active && !is_xcast_self_window(w) && is_on_active_desktop(w))
        .or_else(|| windows.iter().find(|w| w.active && !is_xcast_self_window(w)))
        .or_else(|| {
            windows.iter().find(|w| {
                !is_xcast_self_window(w)
                    && !w.fullscreen
                    && w.positionable
                    && is_on_active_desktop(w)
            })
        })
        .or_else(|| windows.iter().find(|w| !is_xcast_self_window(w)))
}

pub fn resolve_default_tile_target(
    windows: &[WindowInfo],
    desktops: &[DesktopInfo],
    target_app: Option<&AppMatch>,
    target_desktop_id: Option<&str>,
) -> Result<(AppMatch, Option<String>)> {
    let explicit_desktop = target_desktop_id
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map(str::to_owned);
    let active_desktops = usable_active_desktops(desktops);

    match target_app {
        None | Some(AppMatch::ActiveApp) => {
            let source = resolve_active_non_xcast_window(windows, desktops)
                .context("No active application window available to tile")?;
            let resolved_desktop = explicit_desktop.or_else(|| {
                (!active_desktops.is_empty())
                    .then(|| active_desktops[resolve_desktop_index(source, &active_desktops)].id.clone())
            });
            Ok((AppMatch::from_window(source), resolved_desktop))
        }
        Some(explicit_app) => {
            let resolved_desktop = explicit_desktop.or_else(|| {
                if active_desktops.is_empty() {
                    return None;
                }
                if windows.iter().any(|w| w.active && !is_xcast_self_window(w)) {
                    return None;
                }
                windows
                    .iter()
                    .find(|w| {
                        !is_xcast_self_window(w)
                            && explicit_app.matches(w)
                            && !w.fullscreen
                            && w.positionable
                    })
                    .or_else(|| {
                        windows
                            .iter()
                            .find(|w| !is_xcast_self_window(w) && explicit_app.matches(w))
                    })
                    .map(|w| active_desktops[resolve_desktop_index(w, &active_desktops)].id.clone())
            });
            Ok((explicit_app.clone(), resolved_desktop))
        }
    }
}

fn build_bounds_payload(window_id: &str, rect: WindowRect, resizable: bool) -> serde_json::Value {
    if resizable {
        json!({
            "id": window_id,
            "bounds": rect.to_json_bounds(),
            "allowAppClamping": true,
        })
    } else {
        json!({
            "id": window_id,
            "bounds": {
                "position": { "x": rect.x, "y": rect.y },
            },
            "allowAppClamping": true,
        })
    }
}

fn build_tile_assignment_payload(
    assignment: &AppTileAssignment,
    current_desktop_id: Option<&str>,
) -> serde_json::Value {
    let mut payload = build_bounds_payload(
        &assignment.window_id,
        assignment.target,
        assignment.resizable,
    );
    let effective_current = current_desktop_id
        .filter(|id| !id.is_empty())
        .or_else(|| {
            (!assignment.previous.desktop_id.is_empty())
                .then_some(assignment.previous.desktop_id.as_str())
        });
    if let Some(target_desktop_id) = assignment.desktop_id.as_deref().filter(|id| !id.is_empty()) {
        if effective_current != Some(target_desktop_id) {
            payload["desktopId"] = json!(target_desktop_id);
        }
    }
    payload
}

fn build_grid_cell_set_payload(window: &WindowInfo, target: &PresetTarget) -> serde_json::Value {
    let mut payload = build_bounds_payload(&window.id, target.rect, window.resizable);
    if let Some(target_desktop_id) = target.desktop_id.as_deref().filter(|id| !id.is_empty()) {
        if window.desktop_id != target_desktop_id {
            payload["desktopId"] = json!(target_desktop_id);
        }
    }
    payload
}

fn parse_set_response_bounds(response: &serde_json::Value) -> Option<WindowRect> {
    let bounds = response.get("bounds")?;
    let pos = bounds.get("position")?;
    let size = bounds.get("size")?;
    let x = pos.get("x")?.as_f64()?;
    let y = pos.get("y")?.as_f64()?;
    let width = size.get("width")?.as_f64()?;
    let height = size.get("height")?.as_f64()?;
    (x.is_finite() && y.is_finite() && width.is_finite() && height.is_finite() && width > 0.0 && height > 0.0)
        .then_some(WindowRect {
            x,
            y,
            width,
            height,
        })
}

fn format_tile_summary(plan: &AppTilePlan, moved: usize, failed: usize, reflowed_for_min_size: bool) -> String {
    let noun = if moved == 1 { "window" } else { "windows" };
    let mut summary = format!(
        "Tiled {moved} {noun} of {} ({})",
        plan.app_name,
        plan.layout.title()
    );
    let mut notes = Vec::new();
    if plan.wrapped_count > 0 {
        notes.push(format!("{} wrapped", plan.wrapped_count));
    }
    if reflowed_for_min_size {
        notes.push("adjusted for min window size".to_owned());
    }
    if plan.skipped_fullscreen > 0 {
        notes.push(format!("{} fullscreen skipped", plan.skipped_fullscreen));
    }
    if plan.skipped_unpositionable > 0 {
        notes.push(format!(
            "{} unpositionable skipped",
            plan.skipped_unpositionable
        ));
    }
    if failed > 0 {
        notes.push(format!("{failed} failed"));
    }
    if !notes.is_empty() {
        summary.push_str(" · ");
        summary.push_str(&notes.join(", "));
    }
    summary
}

fn raise_window(window_id: &str, activate_app: bool) -> Result<()> {
    crate::extension::window_management_request(
        "raise",
        &json!({ "id": window_id, "activateApp": activate_app }),
    )?;
    Ok(())
}

fn raise_tiled_assignments<F>(assignments: &[AppTileAssignment], mut raiser: F)
where
    F: FnMut(&str, bool) -> Result<()>,
{
    // Surface all tiled windows side-by-side in reverse slot order so Slot 1 ends up frontmost,
    // activating each distinct app once (on its primary/highest-priority tiled window).
    let mut primary_index_per_pid: std::collections::HashSet<usize> =
        std::collections::HashSet::new();
    let mut seen_pids: std::collections::HashSet<&str> = std::collections::HashSet::new();
    for (idx, assignment) in assignments.iter().enumerate() {
        let pid_prefix = assignment.window_id.split(':').next().unwrap_or("");
        if seen_pids.insert(pid_prefix) {
            primary_index_per_pid.insert(idx);
        }
    }
    for (idx, assignment) in assignments.iter().enumerate().rev() {
        let activate_app = primary_index_per_pid.contains(&idx);
        let _ = raiser(&assignment.window_id, activate_app);
    }
}

fn display_label_for_desktop(desktops: &[DesktopInfo], desktop_id: &str) -> String {
    let active = list_active_displays(desktops);
    if let Some(idx) = active.iter().position(|d| d.id == desktop_id) {
        format!("Display {}", idx + 1)
    } else {
        "Display".to_owned()
    }
}

fn format_move_tiled_summary(
    plan: &MoveTiledPlan,
    target_display_name: &str,
    moved: usize,
    failed: usize,
    reflowed_for_min_size: bool,
) -> String {
    let noun = if moved == 1 { "window" } else { "windows" };
    let mut summary = format!(
        "Moved {moved} {noun} to {target_display_name} ({})",
        plan.layout_title
    );
    let mut notes = Vec::new();
    if reflowed_for_min_size {
        notes.push("adjusted for min window size".to_owned());
    }
    if plan.wrapped_count > 0 {
        notes.push(format!("{} wrapped", plan.wrapped_count));
    }
    if plan.skipped_fullscreen > 0 {
        notes.push(format!("{} fullscreen skipped", plan.skipped_fullscreen));
    }
    if plan.skipped_unpositionable > 0 {
        notes.push(format!(
            "{} unpositionable skipped",
            plan.skipped_unpositionable
        ));
    }
    if failed > 0 {
        notes.push(format!("{failed} failed"));
    }
    if !notes.is_empty() {
        summary.push_str(" · ");
        summary.push_str(&notes.join(", "));
    }
    summary
}

fn is_inactive_space_window(
    window: &WindowInfo,
    desktops: &[DesktopInfo],
    active: &[DesktopInfo],
) -> bool {
    let has_any_active = desktops.iter().any(|desktop| {
        desktop.active
            && desktop.desktop_type != "fullscreen"
            && desktop.frame.width > 0.0
            && desktop.frame.height > 0.0
    });
    if window.desktop_id.is_empty() || !has_any_active {
        return false;
    }
    if let Some(found) = desktops.iter().find(|d| d.id == window.desktop_id) {
        return !found.active || found.desktop_type == "fullscreen";
    }
    if window.desktop_id.starts_with("space:")
        && desktops.iter().any(|d| d.id.starts_with("space:"))
    {
        return !active.iter().any(|d| d.id == window.desktop_id);
    }
    false
}

fn window_matches_active_display(
    window: &WindowInfo,
    display: &DesktopInfo,
    desktops: &[DesktopInfo],
    active: &[DesktopInfo],
) -> bool {
    if is_inactive_space_window(window, desktops, active) {
        return false;
    }
    if !window.desktop_id.is_empty() && active.iter().any(|d| d.id == window.desktop_id) {
        return window.desktop_id == display.id;
    }
    !active.is_empty() && active[resolve_desktop_index(window, active)].id == display.id
}

pub fn resolve_move_tiled_source_desktop_id(
    windows: &[WindowInfo],
    desktops: &[DesktopInfo],
    pinned: Option<&PinnedTileState>,
    explicit_source_desktop_id: Option<&str>,
) -> Option<String> {
    let active_displays = list_active_displays(desktops);
    if active_displays.is_empty() {
        return None;
    }
    let active_owned: Vec<DesktopInfo> = active_displays.iter().map(|d| (*d).clone()).collect();
    if let Some(src_id) = explicit_source_desktop_id
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if let Some(found) = active_displays.iter().copied().find(|d| d.id == src_id) {
            return Some(found.id.clone());
        }
    }
    if let Some(pinned_state) = pinned.filter(|state| !state.is_empty()) {
        let live_pinned: Vec<&WindowInfo> = pinned_state
            .entries
            .iter()
            .filter_map(|entry| {
                let id = entry.window_id.trim();
                if id.is_empty() {
                    return None;
                }
                windows
                    .iter()
                    .find(|w| w.id == id && !is_xcast_self_window(w))
            })
            .collect();
        let is_movable_pinned_on = |win: &WindowInfo, desktop: &DesktopInfo| -> bool {
            !win.fullscreen
                && win.positionable
                && window_matches_active_display(win, desktop, desktops, &active_owned)
        };
        if let Some(src) = pinned_state
            .source_desktop_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .and_then(|sid| active_displays.iter().copied().find(|d| d.id == sid))
            .filter(|src| live_pinned.iter().any(|win| is_movable_pinned_on(win, src)))
        {
            return Some(src.id.clone());
        }
        if let Some(src) = live_pinned.iter().find_map(|win| {
            if win.fullscreen
                || !win.positionable
                || is_inactive_space_window(win, desktops, &active_owned)
            {
                return None;
            }
            let candidate = active_displays[resolve_desktop_index(win, &active_owned)];
            is_movable_pinned_on(win, candidate).then_some(candidate)
        }) {
            return Some(src.id.clone());
        }
    }
    if let Some(active_win) = windows.iter().find(|w| {
        w.active
            && !is_xcast_self_window(w)
            && !w.fullscreen
            && !is_inactive_space_window(w, desktops, &active_owned)
    }) {
        return Some(active_displays[resolve_desktop_index(active_win, &active_owned)].id.clone());
    }
    if let Some(with_movable) = active_displays.iter().copied().find(|display| {
        windows.iter().any(|w| {
            !is_xcast_self_window(w)
                && !w.fullscreen
                && w.positionable
                && w.bounds.is_some_and(|r| r.width > 0.0 && r.height > 0.0)
                && window_matches_active_display(w, display, desktops, &active_owned)
        })
    }) {
        return Some(with_movable.id.clone());
    }
    Some(active_displays[0].id.clone())
}

#[allow(clippy::too_many_arguments)]
fn execute_move_tiled_plan_with<M, R>(
    plan: &MoveTiledPlan,
    windows: &[WindowInfo],
    desktops: &[DesktopInfo],
    gaps: WindowGaps,
    undo: &std::sync::Mutex<WindowUndoHistory>,
    pinned: &std::sync::Mutex<PinnedTileState>,
    mut mover: M,
    raiser: R,
) -> Result<String>
where
    M: FnMut(&serde_json::Value) -> Result<serde_json::Value>,
    R: FnMut(&str, bool) -> Result<()>,
{
    // Clear any prior locked tile session BEFORE moving windows so the passive 750ms
    // lock monitor never fights mid-move cross-display repositioning.
    let pinned_snapshot = if let Ok(mut guard) = pinned.lock() {
        let snap = guard.clone();
        guard.clear();
        snap
    } else {
        PinnedTileState::default()
    };

    let mut moved = 0usize;
    let mut failed = 0usize;
    let mut first_error = None;
    let mut moved_undo = Vec::with_capacity(plan.assignments.len());
    let mut moved_assignments: Vec<AppTileAssignment> = Vec::with_capacity(plan.assignments.len());
    let mut settled_rects: std::collections::HashMap<String, WindowRect> =
        std::collections::HashMap::with_capacity(plan.assignments.len());

    for assignment in &plan.assignments {
        let current_desktop_id = windows
            .iter()
            .find(|w| w.id == assignment.window_id)
            .map(|w| w.desktop_id.as_str());
        let payload = build_tile_assignment_payload(assignment, current_desktop_id);
        match mover(&payload) {
            Ok(resp) => {
                moved += 1;
                moved_undo.push((assignment.window_id.clone(), assignment.previous.clone()));
                let settled = parse_set_response_bounds(&resp).unwrap_or(assignment.target);
                settled_rects.insert(assignment.window_id.clone(), settled);
                moved_assignments.push(assignment.clone());
            }
            Err(error) => {
                failed += 1;
                if first_error.is_none() {
                    first_error = Some(error);
                }
            }
        }
    }

    if moved == 0 {
        if plan.preserve_lock && !pinned_snapshot.is_empty() {
            if let Ok(mut guard) = pinned.lock() {
                *guard = pinned_snapshot;
            }
        }
        if let Some(error) = first_error {
            return Err(error);
        }
        anyhow::bail!("No windows could be moved to target display");
    }

    // Only run grid min-size reflow when re-applying an explicit AppTileLayout; unlocked
    // proportional layouts can intentionally overlap and should preserve relative placement.
    let mut reflowed_for_min_size = false;
    if let Some(layout) = plan.layout {
        if let Some(target_desktop) = desktops.iter().find(|d| d.id == plan.target_desktop_id) {
            let moved_plan = AppTilePlan {
                app_name: plan.layout_title.clone(),
                bundle_id: String::new(),
                target_desktop_id: plan.target_desktop_id.clone(),
                target_screen_id: plan.target_screen_id.clone(),
                layout,
                scope: TileScope::AllDisplays,
                assignments: moved_assignments.clone(),
                skipped_fullscreen: plan.skipped_fullscreen,
                skipped_unpositionable: plan.skipped_unpositionable,
                wrapped_count: plan.wrapped_count,
            };
            if let Some(reflowed) = reflow_clamped_tile_assignments(
                &moved_plan,
                &settled_rects,
                target_desktop.frame,
                gaps,
            ) {
                for assignment in &reflowed {
                    let needs_move = settled_rects.get(&assignment.window_id).is_none_or(|cur| {
                        (cur.x - assignment.target.x).abs() > 2.0
                            || (cur.y - assignment.target.y).abs() > 2.0
                            || (assignment.resizable
                                && ((cur.width - assignment.target.width).abs() > 2.0
                                    || (cur.height - assignment.target.height).abs() > 2.0))
                    });
                    if !needs_move {
                        continue;
                    }
                    let payload = build_bounds_payload(
                        &assignment.window_id,
                        assignment.target,
                        assignment.resizable,
                    );
                    if let Ok(resp) = mover(&payload) {
                        let settled = parse_set_response_bounds(&resp).unwrap_or(assignment.target);
                        settled_rects.insert(assignment.window_id.clone(), settled);
                    }
                }
                moved_assignments = reflowed;
                reflowed_for_min_size = true;
            }
        }
    }

    let target_display_name = display_label_for_desktop(desktops, &plan.target_desktop_id);
    let batch_label = format!("{} → {}", plan.layout_title, target_display_name);
    if let Ok(mut guard) = undo.lock() {
        guard.record_batch(batch_label, moved_undo);
    }

    raise_tiled_assignments(&moved_assignments, raiser);

    if plan.preserve_lock {
        let mut pinned_entries = Vec::with_capacity(moved_assignments.len());
        for assignment in &moved_assignments {
            let orig_win = windows.iter().find(|w| w.id == assignment.window_id);
            let locked_rect = settled_rects
                .get(&assignment.window_id)
                .copied()
                .unwrap_or(assignment.target);
            let app_name = orig_win
                .map(|w| w.app_name.as_str())
                .filter(|name| !name.is_empty())
                .or_else(|| {
                    pinned_snapshot
                        .entries
                        .iter()
                        .find(|e| e.window_id == assignment.window_id)
                        .map(|e| e.app_name.as_str())
                })
                .unwrap_or("")
                .to_owned();
            pinned_entries.push(PinnedTileWindow {
                window_id: assignment.window_id.clone(),
                locked_rect,
                desktop_id: plan.target_desktop_id.clone(),
                app_name,
            });
        }
        if let Ok(mut guard) = pinned.lock() {
            guard.set_session_with_layout(
                plan.layout_title.clone(),
                plan.layout,
                Some(plan.target_desktop_id.clone()),
                pinned_entries,
            );
        }
    }

    Ok(format_move_tiled_summary(
        plan,
        &target_display_name,
        moved,
        failed,
        reflowed_for_min_size,
    ))
}

pub fn move_tiled_windows_to_display(
    explicit_source_desktop_id: Option<&str>,
    direction: Option<DisplayMoveDirection>,
    explicit_target_desktop_id: Option<&str>,
    gaps: WindowGaps,
    undo: &std::sync::Mutex<WindowUndoHistory>,
    pinned: &std::sync::Mutex<PinnedTileState>,
) -> Result<String> {
    let (windows, desktops) = list_windows_and_desktops()?;
    let pinned_snapshot = pinned.lock().map(|g| g.clone()).unwrap_or_default();
    let pinned_ref = (!pinned_snapshot.is_empty()).then_some(&pinned_snapshot);
    let plan = plan_move_tiled_windows_to_display(
        &windows,
        &desktops,
        pinned_ref,
        explicit_source_desktop_id,
        direction,
        explicit_target_desktop_id,
        gaps,
    )?;
    execute_move_tiled_plan_with(
        &plan,
        &windows,
        &desktops,
        gaps,
        undo,
        pinned,
        set_window_bounds_request,
        raise_window,
    )
}

pub fn move_tiled_windows_by_query(
    raw_query: &str,
    explicit_source_desktop_id: Option<&str>,
    gaps: WindowGaps,
    undo: &std::sync::Mutex<WindowUndoHistory>,
    pinned: &std::sync::Mutex<PinnedTileState>,
) -> Result<Option<String>> {
    let (windows, desktops) = list_windows_and_desktops()?;
    let pinned_snapshot = pinned.lock().map(|g| g.clone()).unwrap_or_default();
    let pinned_ref = (!pinned_snapshot.is_empty()).then_some(&pinned_snapshot);
    let Some(source_id) = resolve_move_tiled_source_desktop_id(
        &windows,
        &desktops,
        pinned_ref,
        explicit_source_desktop_id,
    ) else {
        return Ok(None);
    };
    let Some(target_desktop_id) = parse_display_move_query(raw_query, &desktops, &source_id) else {
        return Ok(None);
    };
    let plan = plan_move_tiled_windows_to_display(
        &windows,
        &desktops,
        pinned_ref,
        Some(&source_id),
        None,
        Some(&target_desktop_id),
        gaps,
    )?;
    execute_move_tiled_plan_with(
        &plan,
        &windows,
        &desktops,
        gaps,
        undo,
        pinned,
        set_window_bounds_request,
        raise_window,
    )
    .map(Some)
}

fn execute_tile_plan(
    plan: &AppTilePlan,
    windows: &[WindowInfo],
    desktops: &[DesktopInfo],
    gaps: WindowGaps,
    undo: &std::sync::Mutex<WindowUndoHistory>,
    pinned: &std::sync::Mutex<PinnedTileState>,
) -> Result<String> {
    // Clear any prior locked tile session first so the lock monitor never fights re-tiling.
    if let Ok(mut guard) = pinned.lock() {
        guard.clear();
    }

    let mut moved = 0usize;
    let mut failed = 0usize;
    let mut first_error = None;
    let mut moved_undo = Vec::with_capacity(plan.assignments.len());
    let mut moved_assignments: Vec<AppTileAssignment> = Vec::with_capacity(plan.assignments.len());
    let mut settled_rects: std::collections::HashMap<String, WindowRect> =
        std::collections::HashMap::with_capacity(plan.assignments.len());

    for assignment in &plan.assignments {
        let current_desktop_id = windows
            .iter()
            .find(|w| w.id == assignment.window_id)
            .map(|w| w.desktop_id.as_str());
        let payload = build_tile_assignment_payload(assignment, current_desktop_id);
        match set_window_bounds_request(&payload) {
            Ok(resp) => {
                moved += 1;
                moved_undo.push((assignment.window_id.clone(), assignment.previous.clone()));
                let settled = parse_set_response_bounds(&resp).unwrap_or(assignment.target);
                settled_rects.insert(assignment.window_id.clone(), settled);
                moved_assignments.push(assignment.clone());
            }
            Err(error) => {
                failed += 1;
                if first_error.is_none() {
                    first_error = Some(error);
                }
            }
        }
    }

    if moved == 0 {
        if let Some(error) = first_error {
            return Err(error);
        }
        anyhow::bail!("No windows could be tiled");
    }

    // If an app enforced a minimum size (e.g. Chrome ~500px) causing overlap across slots,
    // reflow into clean non-overlapping positions and re-apply only the changed windows.
    let mut reflowed_for_min_size = false;
    if let Some(target_desktop) = desktops.iter().find(|d| d.id == plan.target_desktop_id) {
        let moved_plan = AppTilePlan {
            assignments: moved_assignments.clone(),
            ..plan.clone()
        };
        if let Some(reflowed) =
            reflow_clamped_tile_assignments(&moved_plan, &settled_rects, target_desktop.frame, gaps)
        {
            for assignment in &reflowed {
                let needs_move = settled_rects.get(&assignment.window_id).is_none_or(|cur| {
                    (cur.x - assignment.target.x).abs() > 2.0
                        || (cur.y - assignment.target.y).abs() > 2.0
                        || (assignment.resizable
                            && ((cur.width - assignment.target.width).abs() > 2.0
                                || (cur.height - assignment.target.height).abs() > 2.0))
                });
                if !needs_move {
                    continue;
                }
                let payload = build_bounds_payload(
                    &assignment.window_id,
                    assignment.target,
                    assignment.resizable,
                );
                if let Ok(resp) = set_window_bounds_request(&payload) {
                    let settled = parse_set_response_bounds(&resp).unwrap_or(assignment.target);
                    settled_rects.insert(assignment.window_id.clone(), settled);
                }
            }
            moved_assignments = reflowed;
            reflowed_for_min_size = true;
        }
    }

    let batch_label = format!("{} · {}", plan.app_name, plan.layout.title());
    if let Ok(mut guard) = undo.lock() {
        guard.record_batch(batch_label.clone(), moved_undo);
    }

    raise_tiled_assignments(&moved_assignments, raise_window);

    // Lock actual settled bounds (e.g. Chrome's ~500px min-width or reflowed cells) so the
    // background lock monitor never enters a resize loop against app constraints.
    let mut pinned_entries = Vec::with_capacity(moved_assignments.len());
    for assignment in &moved_assignments {
        let orig_win = windows.iter().find(|w| w.id == assignment.window_id);
        let locked_rect = settled_rects
            .get(&assignment.window_id)
            .copied()
            .unwrap_or(assignment.target);
        let desktop_id = if !plan.target_desktop_id.is_empty() {
            plan.target_desktop_id.clone()
        } else {
            orig_win
                .map(|w| w.desktop_id.clone())
                .unwrap_or_default()
        };
        let app_name = orig_win
            .map(|w| w.app_name.as_str())
            .filter(|name| !name.is_empty())
            .unwrap_or(plan.app_name.as_str())
            .to_owned();
        pinned_entries.push(PinnedTileWindow {
            window_id: assignment.window_id.clone(),
            locked_rect,
            desktop_id,
            app_name,
        });
    }
    if let Ok(mut guard) = pinned.lock() {
        let source_desktop_id = (!plan.target_desktop_id.is_empty())
            .then(|| plan.target_desktop_id.clone());
        guard.set_session_with_layout(
            batch_label,
            Some(plan.layout),
            source_desktop_id,
            pinned_entries,
        );
    }

    Ok(format_tile_summary(plan, moved, failed, reflowed_for_min_size))
}

pub fn tile_app_windows(
    target_app: Option<&AppMatch>,
    target_desktop_id: Option<&str>,
    scope: TileScope,
    layout: AppTileLayout,
    gaps: WindowGaps,
    undo: &std::sync::Mutex<WindowUndoHistory>,
    pinned: &std::sync::Mutex<PinnedTileState>,
) -> Result<String> {
    let (windows, desktops) = list_windows_and_desktops()?;
    let (effective_app, effective_desktop_id) =
        resolve_default_tile_target(&windows, &desktops, target_app, target_desktop_id)?;
    let plan = plan_app_window_tiling(
        &windows,
        &desktops,
        &effective_app,
        effective_desktop_id.as_deref(),
        scope,
        layout,
        gaps,
    )?;
    execute_tile_plan(&plan, &windows, &desktops, gaps, undo, pinned)
}

pub fn tile_specific_windows(
    selected_window_ids: &[String],
    target_desktop_id: Option<&str>,
    layout: AppTileLayout,
    gaps: WindowGaps,
    undo: &std::sync::Mutex<WindowUndoHistory>,
    pinned: &std::sync::Mutex<PinnedTileState>,
) -> Result<String> {
    let (windows, desktops) = list_windows_and_desktops()?;
    let plan = plan_specific_windows_tiling(
        &windows,
        &desktops,
        selected_window_ids,
        target_desktop_id,
        layout,
        gaps,
    )?;
    execute_tile_plan(&plan, &windows, &desktops, gaps, undo, pinned)
}

pub fn unlock_tiled_windows(pinned: &std::sync::Mutex<PinnedTileState>) -> Result<String> {
    let unlocked = pinned
        .lock()
        .map_err(|_| anyhow::anyhow!("Pinned tile state lock poisoned"))?
        .clear();
    if unlocked == 0 {
        Ok("No locked tiled windows".to_owned())
    } else {
        Ok("Unlocked tiled windows".to_owned())
    }
}

#[cfg(target_os = "macos")]
fn can_poll_pinned_tiles() -> bool {
    use core::ffi::c_void;
    #[link(name = "ApplicationServices", kind = "framework")]
    extern "C" {
        fn AXIsProcessTrusted() -> u8;
    }
    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGSessionCopyCurrentDictionary() -> *const c_void;
        fn CGEventSourceButtonState(state_id: i32, button: u32) -> bool;
    }
    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFDictionaryGetValue(dict: *const c_void, key: *const c_void) -> *const c_void;
        fn CFBooleanGetValue(boolean: *const c_void) -> u8;
        fn CFGetTypeID(cf: *const c_void) -> usize;
        fn CFBooleanGetTypeID() -> usize;
        fn CFRelease(cf: *const c_void);
    }
    const K_CG_EVENT_SOURCE_STATE_COMBINED_SESSION_STATE: i32 = 0;
    const K_CG_MOUSE_BUTTON_LEFT: u32 = 0;
    unsafe {
        if AXIsProcessTrusted() == 0 {
            return false;
        }
        // Pause while the user is holding the left mouse button (e.g. mid-drag/resize).
        if CGEventSourceButtonState(
            K_CG_EVENT_SOURCE_STATE_COMBINED_SESSION_STATE,
            K_CG_MOUSE_BUTTON_LEFT,
        ) {
            return false;
        }
        let dict = CGSessionCopyCurrentDictionary();
        if dict.is_null() {
            return false;
        }
        use cocoa::foundation::NSString;
        let key = NSString::alloc(cocoa::base::nil).init_str("CGSSessionScreenIsLocked")
            as *const c_void;
        let locked = if !key.is_null() {
            let value = CFDictionaryGetValue(dict, key);
            let is_locked = !value.is_null()
                && CFGetTypeID(value) == CFBooleanGetTypeID()
                && CFBooleanGetValue(value) != 0;
            CFRelease(key);
            is_locked
        } else {
            false
        };
        CFRelease(dict);
        !locked
    }
}

#[cfg(not(target_os = "macos"))]
fn can_poll_pinned_tiles() -> bool {
    true
}

fn pinned_entry_matches(current: &PinnedTileWindow, snapshot: &PinnedTileWindow) -> bool {
    current.window_id == snapshot.window_id
        && current.desktop_id == snapshot.desktop_id
        && current.locked_rect == snapshot.locked_rect
}

pub fn enforce_pinned_tiles_once(pinned: &std::sync::Mutex<PinnedTileState>) -> usize {
    if pinned.lock().map(|g| g.is_empty()).unwrap_or(true) {
        return 0;
    }
    if !can_poll_pinned_tiles() {
        return 0;
    }
    let Ok((windows, desktops)) = list_windows_and_desktops() else {
        return 0;
    };
    let drifted = {
        let Ok(mut guard) = pinned.lock() else {
            return 0;
        };
        guard.prune_closed_windows(&windows, &desktops);
        if guard.is_empty() {
            return 0;
        }
        guard.detect_drifted_pinned_windows(&windows, &desktops)
    };
    let mut enforced = 0usize;
    for entry in drifted {
        let still_pinned = pinned
            .lock()
            .map(|g| g.entries.iter().any(|e| pinned_entry_matches(e, &entry)))
            .unwrap_or(false);
        if !still_pinned {
            continue;
        }
        let live_window = windows.iter().find(|w| w.id == entry.window_id);
        let resizable = live_window.is_none_or(|w| w.resizable);
        let mut payload = build_bounds_payload(&entry.window_id, entry.locked_rect, resizable);
        let current_desktop_id = live_window.map(|w| w.desktop_id.as_str());
        if should_restore_batch_desktop(&entry.desktop_id, current_desktop_id, &desktops) {
            let same_screen = current_desktop_id
                .and_then(|cid| desktops.iter().find(|d| d.id == cid))
                .zip(desktops.iter().find(|d| d.id == entry.desktop_id))
                .is_some_and(|(cur, dst)| {
                    !cur.screen_id.is_empty()
                        && !dst.screen_id.is_empty()
                        && cur.screen_id == dst.screen_id
                        && cur.id != dst.id
                });
            if !same_screen {
                payload["desktopId"] = json!(entry.desktop_id);
            }
        }
        if let Ok(resp) = set_window_bounds_request(&payload) {
            enforced += 1;
            // If an app grew its runtime minimum size (e.g. Chrome DevTools), converge
            // locked_rect to the clamped settled dimension instead of looping every 750ms.
            if let Some(settled) = parse_set_response_bounds(&resp) {
                if let Some(adjusted) = reconcile_clamped_pinned_rect(entry.locked_rect, settled) {
                    if let Ok(mut guard) = pinned.lock() {
                        if let Some(pinned_entry) = guard
                            .entries
                            .iter_mut()
                            .find(|e| pinned_entry_matches(e, &entry))
                        {
                            pinned_entry.locked_rect = adjusted;
                        }
                    }
                }
            }
        }
    }
    enforced
}

pub fn apply_grid_cell_to_window(
    window_id: Option<&str>,
    cell: GridCellSpec,
    label: &str,
    target_desktop_id: Option<&str>,
    gaps: WindowGaps,
    undo: &std::sync::Mutex<WindowUndoHistory>,
    pinned: &std::sync::Mutex<PinnedTileState>,
) -> Result<String> {
    let (windows, desktops) = list_windows_and_desktops()?;
    let target_window = match window_id.map(str::trim).filter(|id| !id.is_empty()) {
        Some(id) => windows
            .iter()
            .find(|window| window.id == id)
            .context("Selected window is no longer available")?,
        None => resolve_active_non_xcast_window(&windows, &desktops)
            .context("No active application window available to position")?,
    };
    let target = compute_grid_cell_target(target_window, &desktops, gaps, cell, target_desktop_id)?;
    let previous = UndoSnapshot {
        desktop_id: target_window.desktop_id.clone(),
        bounds: match target_window.bounds {
            Some(rect) => SavedBounds::Rect(rect),
            None => SavedBounds::Fullscreen,
        },
    };
    if let Ok(mut guard) = pinned.lock() {
        guard.detach_window(&target_window.id);
    }
    let payload = build_grid_cell_set_payload(target_window, &target);
    set_window_bounds_request(&payload)?;
    if let Ok(mut guard) = undo.lock() {
        guard.record(&target_window.id, previous);
    }
    let clean_label = label.trim();
    let slot_text = if clean_label.is_empty() {
        format!(
            "{}×{} cell {},{}",
            cell.cols,
            cell.rows,
            cell.row + 1,
            cell.col + 1
        )
    } else {
        clean_label.to_owned()
    };
    if target_window.app_name.trim().is_empty() {
        Ok(slot_text)
    } else {
        Ok(format!("{} · {slot_text}", target_window.app_name.trim()))
    }
}

fn should_restore_batch_desktop(
    snapshot_desktop_id: &str,
    current_desktop_id: Option<&str>,
    desktops: &[DesktopInfo],
) -> bool {
    should_restore_desktop(snapshot_desktop_id, current_desktop_id, desktops)
        && desktops.iter().any(|desktop| {
            desktop.id == snapshot_desktop_id
                && desktop.active
                && desktop.desktop_type != "fullscreen"
        })
}

fn build_batch_restore_payload(
    window_id: &str,
    snapshot: &UndoSnapshot,
    live_window: Option<&WindowInfo>,
    desktops: Option<&[DesktopInfo]>,
) -> serde_json::Value {
    let resizable = live_window.is_none_or(|window| window.resizable);
    let mut payload = match snapshot.bounds {
        SavedBounds::Rect(rect) => build_bounds_payload(window_id, rect, resizable),
        SavedBounds::Fullscreen => json!({
            "id": window_id,
            "bounds": snapshot.bounds.to_json_bounds(),
        }),
    };
    if let Some(desktops) = desktops {
        let current_desktop_id = live_window.map(|window| window.desktop_id.as_str());
        if should_restore_batch_desktop(&snapshot.desktop_id, current_desktop_id, desktops) {
            payload["desktopId"] = json!(snapshot.desktop_id);
        }
    }
    payload
}

pub fn restore_last_tiled_batch(
    undo: &std::sync::Mutex<WindowUndoHistory>,
    pinned: &std::sync::Mutex<PinnedTileState>,
) -> Result<String> {
    // Clear active locked tile proportions FIRST so the background monitor never fights restore.
    if let Ok(mut guard) = pinned.lock() {
        guard.clear();
    }
    let live = list_windows_and_desktops().ok();
    let batch = {
        let mut guard = undo
            .lock()
            .map_err(|_| anyhow::anyhow!("Window undo history lock poisoned"))?;
        guard
            .pop_batch()
            .context("No tiled window batch to restore")?
    };

    let mut restored = 0usize;
    let mut missing = 0usize;
    let mut failed = 0usize;
    let mut first_error = None;

    for (window_id, snapshot) in &batch.entries {
        let (live_window, desktops) = match live.as_ref() {
            Some((windows, desktops)) => {
                let Some(found) = windows.iter().find(|window| window.id == *window_id) else {
                    missing += 1;
                    continue;
                };
                (Some(found), Some(desktops.as_slice()))
            }
            None => (None, None),
        };
        let payload = build_batch_restore_payload(window_id, snapshot, live_window, desktops);
        match set_window_bounds_request(&payload) {
            Ok(_) => restored += 1,
            Err(error) => {
                failed += 1;
                if first_error.is_none() {
                    first_error = Some(error);
                }
            }
        }
    }

    if restored == 0 {
        if let Some(error) = first_error {
            if let Ok(mut guard) = undo.lock() {
                guard.record_batch(batch.label, batch.entries);
            }
            return Err(error);
        }
        anyhow::bail!("No windows from \"{}\" are still open", batch.label);
    }

    let noun = if restored == 1 { "window" } else { "windows" };
    let mut summary = format!("Restored {restored} {noun} ({})", batch.label);
    let mut notes = Vec::new();
    if missing > 0 {
        notes.push(format!("{missing} closed"));
    }
    if failed > 0 {
        notes.push(format!("{failed} failed"));
    }
    if !notes.is_empty() {
        summary.push_str(" · ");
        summary.push_str(&notes.join(", "));
    }
    Ok(summary)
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
    pinned: &std::sync::Mutex<PinnedTileState>,
) -> Result<(usize, usize)> {
    if let Ok(mut guard) = pinned.lock() {
        guard.clear();
    }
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
            "allowAppClamping": true,
        });
        if let Some(desktop_id) = &item.desktop_id {
            payload["desktopId"] = json!(desktop_id);
        }
        match set_window_bounds_request(&payload) {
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
        assert!(space_payload.get("allowAppClamping").is_none());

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
        assert_eq!(nudge_payload["allowAppClamping"], true);
    }

    #[test]
    fn resolve_active_non_xcast_window_skips_xcast_and_prefers_active_user_space() {
        let displays = vec![
            desktop("space:1", 0.0, 25.0, 1440.0, 875.0),
            DesktopInfo {
                id: "space:inactive".to_owned(),
                screen_id: "space:1".to_owned(),
                active: false,
                desktop_type: "user".to_owned(),
                frame: WindowRect {
                    x: 0.0,
                    y: 25.0,
                    width: 1440.0,
                    height: 875.0,
                },
            },
            desktop("space:2", 1440.0, 0.0, 1920.0, 1080.0),
        ];

        let mut xcast_win = window(
            "1:1",
            "XCast",
            "dev.xcast.desktop",
            "XCast",
            "space:2",
            WindowRect {
                x: 1600.0,
                y: 200.0,
                width: 750.0,
                height: 520.0,
            },
        );
        xcast_win.active = true;

        let mut inactive_notes = window(
            "2:1",
            "Notes",
            "com.apple.Notes",
            "Off-Space",
            "space:inactive",
            WindowRect {
                x: 50.0,
                y: 50.0,
                width: 600.0,
                height: 400.0,
            },
        );
        inactive_notes.active = false;

        let safari_win = window(
            "3:1",
            "Safari",
            "com.apple.Safari",
            "Docs",
            "space:1",
            WindowRect {
                x: 100.0,
                y: 100.0,
                width: 900.0,
                height: 700.0,
            },
        );

        let only_xcast = vec![xcast_win.clone()];
        assert!(resolve_active_non_xcast_window(&only_xcast, &displays).is_none());
        assert!(resolve_default_tile_target(&only_xcast, &displays, None, None).is_err());

        // When XCast is active on space:2, fallback picks Safari on active space:1 (skipping XCast & inactive space)
        let windows = vec![xcast_win.clone(), inactive_notes.clone(), safari_win.clone()];
        let picked = resolve_active_non_xcast_window(&windows, &displays).unwrap();
        assert_eq!(picked.id, "3:1");

        let (app_match, resolved_desktop) =
            resolve_default_tile_target(&windows, &displays, None, None).unwrap();
        assert_eq!(
            app_match,
            AppMatch::BundleOrName {
                bundle_id: "com.apple.Safari".to_owned(),
                app_name: "Safari".to_owned(),
            }
        );
        // Must resolve Safari's display (space:1), NOT XCast's display (space:2)
        assert_eq!(resolved_desktop.as_deref(), Some("space:1"));

        // When a non-XCast window IS active, it wins even if another window comes first
        let mut active_terminal = window(
            "4:1",
            "Terminal",
            "com.apple.Terminal",
            "zsh",
            "space:2",
            WindowRect {
                x: 1500.0,
                y: 100.0,
                width: 800.0,
                height: 600.0,
            },
        );
        active_terminal.active = true;
        let windows_with_active = vec![xcast_win, safari_win, active_terminal];
        let picked_active =
            resolve_active_non_xcast_window(&windows_with_active, &displays).unwrap();
        assert_eq!(picked_active.id, "4:1");
    }

    #[test]
    fn tile_and_grid_payloads_honor_resizable_and_only_send_changed_desktop_id() {
        let target_rect = WindowRect {
            x: 10.0,
            y: 35.0,
            width: 700.0,
            height: 800.0,
        };
        let same_space_assignment = AppTileAssignment {
            window_id: "10:1".to_owned(),
            window_title: "Editor".to_owned(),
            slot_index: 0,
            slot_label: "Left Half".to_owned(),
            desktop_id: Some("space:1".to_owned()),
            previous: UndoSnapshot {
                desktop_id: "space:1".to_owned(),
                bounds: SavedBounds::Rect(target_rect),
            },
            target: target_rect,
            resizable: true,
            wrapped: false,
        };
        let same_payload = build_tile_assignment_payload(&same_space_assignment, Some("space:1"));
        assert_eq!(same_payload["id"], "10:1");
        assert_eq!(same_payload["bounds"]["size"]["width"], 700.0);
        assert_eq!(same_payload["allowAppClamping"], true);
        assert!(same_payload.get("desktopId").is_none());

        let mut cross_display = same_space_assignment;
        cross_display.desktop_id = Some("space:2".to_owned());
        cross_display.resizable = false;
        let cross_payload = build_tile_assignment_payload(&cross_display, Some("space:1"));
        assert_eq!(cross_payload["desktopId"], "space:2");
        assert_eq!(cross_payload["bounds"]["position"]["x"], 10.0);
        assert!(cross_payload["bounds"].get("size").is_none());

        let mut win = window(
            "12:3",
            "Notes",
            "com.apple.Notes",
            "Todo",
            "space:1",
            target_rect,
        );
        let unchanged_target = PresetTarget {
            desktop_id: Some("space:1".to_owned()),
            rect: target_rect,
        };
        let unchanged_grid_payload = build_grid_cell_set_payload(&win, &unchanged_target);
        assert!(unchanged_grid_payload.get("desktopId").is_none());
        assert_eq!(unchanged_grid_payload["bounds"]["size"]["height"], 800.0);

        win.resizable = false;
        let moved_target = PresetTarget {
            desktop_id: Some("space:2".to_owned()),
            rect: target_rect,
        };
        let moved_grid_payload = build_grid_cell_set_payload(&win, &moved_target);
        assert_eq!(moved_grid_payload["desktopId"], "space:2");
        assert!(moved_grid_payload["bounds"].get("size").is_none());
    }

    #[test]
    fn batch_restore_payload_skips_inactive_or_missing_spaces_and_respects_resizable() {
        let desktops = vec![
            desktop("space:1", 0.0, 25.0, 1440.0, 875.0),
            desktop("space:2", 1440.0, 0.0, 1920.0, 1080.0),
            DesktopInfo {
                id: "space:inactive".to_owned(),
                screen_id: "space:1".to_owned(),
                active: false,
                desktop_type: "user".to_owned(),
                frame: WindowRect {
                    x: 0.0,
                    y: 25.0,
                    width: 1440.0,
                    height: 875.0,
                },
            },
            DesktopInfo {
                id: "space:fs".to_owned(),
                screen_id: "space:1".to_owned(),
                active: true,
                desktop_type: "fullscreen".to_owned(),
                frame: WindowRect {
                    x: 0.0,
                    y: 0.0,
                    width: 1440.0,
                    height: 900.0,
                },
            },
        ];
        let rect = WindowRect {
            x: 100.0,
            y: 120.0,
            width: 800.0,
            height: 600.0,
        };
        let mut live_win = window("5:1", "Safari", "com.apple.Safari", "Home", "space:1", rect);

        // Restoring to another active display emits desktopId
        let active_snap = UndoSnapshot {
            desktop_id: "space:2".to_owned(),
            bounds: SavedBounds::Rect(rect),
        };
        let active_payload =
            build_batch_restore_payload("5:1", &active_snap, Some(&live_win), Some(&desktops));
        assert_eq!(active_payload["desktopId"], "space:2");
        assert_eq!(active_payload["bounds"]["size"]["width"], 800.0);
        assert_eq!(active_payload["allowAppClamping"], true);

        // Inactive Space must NOT emit desktopId
        let inactive_snap = UndoSnapshot {
            desktop_id: "space:inactive".to_owned(),
            bounds: SavedBounds::Rect(rect),
        };
        let inactive_payload =
            build_batch_restore_payload("5:1", &inactive_snap, Some(&live_win), Some(&desktops));
        assert!(inactive_payload.get("desktopId").is_none());

        // Fullscreen Space must NOT emit desktopId
        let fs_snap = UndoSnapshot {
            desktop_id: "space:fs".to_owned(),
            bounds: SavedBounds::Rect(rect),
        };
        let fs_payload =
            build_batch_restore_payload("5:1", &fs_snap, Some(&live_win), Some(&desktops));
        assert!(fs_payload.get("desktopId").is_none());

        // Fixed-size window restores position only
        live_win.resizable = false;
        let fixed_payload =
            build_batch_restore_payload("5:1", &active_snap, Some(&live_win), Some(&desktops));
        assert_eq!(fixed_payload["bounds"]["position"]["x"], 100.0);
        assert!(fixed_payload["bounds"].get("size").is_none());
    }

    #[test]
    fn format_tile_summary_reports_counts_and_notes() {
        let plan = AppTilePlan {
            app_name: "Terminal".to_owned(),
            bundle_id: "com.apple.Terminal".to_owned(),
            target_desktop_id: "space:1".to_owned(),
            target_screen_id: "screen:1".to_owned(),
            layout: AppTileLayout::Quarters,
            scope: TileScope::ActiveDisplay,
            assignments: Vec::new(),
            skipped_fullscreen: 1,
            skipped_unpositionable: 0,
            wrapped_count: 2,
        };
        assert_eq!(
            format_tile_summary(&plan, 6, 0, false),
            "Tiled 6 windows of Terminal (Quarters (2×2)) · 2 wrapped, 1 fullscreen skipped"
        );
        let clean_plan = AppTilePlan {
            skipped_fullscreen: 0,
            wrapped_count: 0,
            ..plan
        };
        assert_eq!(
            format_tile_summary(&clean_plan, 1, 1, false),
            "Tiled 1 window of Terminal (Quarters (2×2)) · 1 failed"
        );
        assert_eq!(
            format_tile_summary(&clean_plan, 3, 0, true),
            "Tiled 3 windows of Terminal (Quarters (2×2)) · adjusted for min window size"
        );
        let parsed = parse_set_response_bounds(&json!({
            "bounds": { "position": { "x": 12.0, "y": 51.0 }, "size": { "width": 500.0, "height": 542.0 } }
        }))
        .unwrap();
        assert_eq!(
            parsed,
            WindowRect {
                x: 12.0,
                y: 51.0,
                width: 500.0,
                height: 542.0
            }
        );
        let pinned = std::sync::Mutex::new(PinnedTileState::default());
        assert_eq!(unlock_tiled_windows(&pinned).unwrap(), "No locked tiled windows");
        pinned.lock().unwrap().set_session(
            "Chrome · Halves",
            vec![PinnedTileWindow {
                window_id: "1:1".to_owned(),
                locked_rect: parsed,
                desktop_id: "space:1".to_owned(),
                app_name: "Chrome".to_owned(),
            }],
        );
        assert_eq!(unlock_tiled_windows(&pinned).unwrap(), "Unlocked tiled windows");
        assert!(pinned.lock().unwrap().is_empty());

        // Runtime min-size growth (e.g. Chrome DevTools raising min-width from 500 -> 650px)
        // updates locked_rect on the clamped axis so monitor converges instead of looping.
        let locked = WindowRect {
            x: 1300.0,
            y: 39.0,
            width: 500.0,
            height: 542.0,
        };
        let exact_settled = locked;
        assert_eq!(reconcile_clamped_pinned_rect(locked, exact_settled), None);
        let devtools_settled = WindowRect {
            x: 1150.0,
            y: 39.0,
            width: 650.0,
            height: 542.0,
        };
        assert_eq!(
            reconcile_clamped_pinned_rect(locked, devtools_settled),
            Some(devtools_settled)
        );
    }

    #[test]
    fn execute_move_tiled_plan_clears_lock_before_move_and_transfers_on_success() {
        let desktops = vec![
            desktop("space:2", -2560.0, 0.0, 2560.0, 1440.0),
            desktop("space:1", 0.0, 39.0, 1800.0, 1084.0),
        ];
        let mut windows = Vec::new();
        let mut entries = Vec::new();
        for i in 1..=4 {
            let wid = format!("{}:{i}", 100 + (i % 2));
            let rect = WindowRect {
                x: f64::from((i - 1) % 2) * 900.0,
                y: 39.0 + f64::from((i - 1) / 2) * 542.0,
                width: 900.0,
                height: 542.0,
            };
            let mut w = window(&wid, "Chrome", "com.google.Chrome", &format!("Win {i}"), "space:1", rect);
            w.active = i == 1;
            windows.push(w);
            entries.push(PinnedTileWindow {
                window_id: wid,
                locked_rect: rect,
                desktop_id: "space:1".to_owned(),
                app_name: "Chrome".to_owned(),
            });
        }
        let pinned = std::sync::Mutex::new(PinnedTileState::default());
        pinned.lock().unwrap().set_session_with_layout(
            "Chrome · Quarters (2×2)",
            Some(AppTileLayout::Quarters),
            Some("space:1".to_owned()),
            entries,
        );
        let plan = plan_move_tiled_windows_to_display(
            &windows,
            &desktops,
            Some(&pinned.lock().unwrap()),
            None,
            Some(DisplayMoveDirection::Next),
            None,
            WindowGaps::default(),
        )
        .unwrap();
        assert_eq!(plan.target_desktop_id, "space:2");
        assert!(plan.preserve_lock);

        let undo = std::sync::Mutex::new(WindowUndoHistory::default());
        let mut moved_payloads = Vec::new();
        let mut raised_calls = Vec::new();
        let summary = execute_move_tiled_plan_with(
            &plan,
            &windows,
            &desktops,
            WindowGaps::default(),
            &undo,
            &pinned,
            |payload| {
                // Critical anti-race invariant: pinned lock must be cleared BEFORE any move!
                assert!(
                    pinned.lock().unwrap().is_empty(),
                    "pinned lock must be cleared before issuing window moves"
                );
                moved_payloads.push(payload.clone());
                Ok(json!({ "bounds": payload["bounds"] }))
            },
            |id, activate| {
                raised_calls.push((id.to_owned(), activate));
                Ok(())
            },
        )
        .unwrap();

        assert_eq!(
            summary,
            "Moved 4 windows to Display 1 (Chrome · Quarters (2×2))"
        );
        assert_eq!(moved_payloads.len(), 4);
        assert!(moved_payloads
            .iter()
            .all(|p| p["desktopId"] == "space:2" && p["allowAppClamping"] == true));

        // Raised in reverse slot order, activating each distinct PID once on its lowest slot index.
        assert_eq!(
            raised_calls,
            vec![
                ("100:4".to_owned(), false),
                ("101:3".to_owned(), false),
                ("100:2".to_owned(), true),
                ("101:1".to_owned(), true),
            ]
        );

        let transferred = pinned.lock().unwrap().clone();
        assert_eq!(transferred.layout, Some(AppTileLayout::Quarters));
        assert_eq!(transferred.source_desktop_id.as_deref(), Some("space:2"));
        assert_eq!(transferred.entries.len(), 4);
        assert!(transferred
            .entries
            .iter()
            .all(|e| e.desktop_id == "space:2" && e.locked_rect.x >= -2560.0 && e.locked_rect.x < 0.0));

        let batch = undo.lock().unwrap().pop_batch().unwrap();
        assert_eq!(batch.entries.len(), 4);
        assert!(batch
            .entries
            .iter()
            .all(|(_, snap)| snap.desktop_id == "space:1"));
    }

    #[test]
    fn execute_move_tiled_plan_restores_lock_when_all_moves_fail() {
        let desktops = vec![
            desktop("space:1", 0.0, 39.0, 1800.0, 1084.0),
            desktop("space:2", -2560.0, 0.0, 2560.0, 1440.0),
        ];
        let rect = WindowRect {
            x: 0.0,
            y: 39.0,
            width: 900.0,
            height: 1084.0,
        };
        let windows = vec![
            window("10:1", "Safari", "com.apple.Safari", "One", "space:1", rect),
            window("10:2", "Safari", "com.apple.Safari", "Two", "space:1", rect),
        ];
        let pinned = std::sync::Mutex::new(PinnedTileState::default());
        pinned.lock().unwrap().set_session_with_layout(
            "Safari · Halves",
            Some(AppTileLayout::HalvesHorizontal),
            Some("space:1".to_owned()),
            vec![
                PinnedTileWindow {
                    window_id: "10:1".to_owned(),
                    locked_rect: rect,
                    desktop_id: "space:1".to_owned(),
                    app_name: "Safari".to_owned(),
                },
                PinnedTileWindow {
                    window_id: "10:2".to_owned(),
                    locked_rect: rect,
                    desktop_id: "space:1".to_owned(),
                    app_name: "Safari".to_owned(),
                },
            ],
        );
        let original_pinned = pinned.lock().unwrap().clone();
        let plan = plan_move_tiled_windows_to_display(
            &windows,
            &desktops,
            Some(&original_pinned),
            None,
            Some(DisplayMoveDirection::Next),
            None,
            WindowGaps::default(),
        )
        .unwrap();
        let undo = std::sync::Mutex::new(WindowUndoHistory::default());
        let err = execute_move_tiled_plan_with(
            &plan,
            &windows,
            &desktops,
            WindowGaps::default(),
            &undo,
            &pinned,
            |_| anyhow::bail!("AX failure"),
            |_, _| Ok(()),
        )
        .unwrap_err();
        assert!(err.to_string().contains("AX failure"));
        assert_eq!(*pinned.lock().unwrap(), original_pinned);
        assert_eq!(undo.lock().unwrap().batch_count(), 0);
    }

    #[test]
    fn execute_move_tiled_plan_reflows_min_size_clamped_windows_and_handles_unlocked_move() {
        let desktops = vec![
            desktop("space:2", -2560.0, 0.0, 2560.0, 1440.0),
            desktop("space:1", 0.0, 39.0, 1800.0, 1084.0),
        ];
        let mut windows = Vec::new();
        let mut entries = Vec::new();
        for i in 1..=4 {
            let wid = format!("200:{i}");
            let rect = WindowRect {
                x: -2560.0 + f64::from(i - 1) * 640.0,
                y: 0.0,
                width: 640.0,
                height: 720.0,
            };
            windows.push(window(&wid, "Chrome", "com.google.Chrome", &format!("Tab {i}"), "space:2", rect));
            entries.push(PinnedTileWindow {
                window_id: wid,
                locked_rect: rect,
                desktop_id: "space:2".to_owned(),
                app_name: "Chrome".to_owned(),
            });
        }
        let pinned = std::sync::Mutex::new(PinnedTileState::default());
        pinned.lock().unwrap().set_session_with_layout(
            "Chrome · Eighths (4×2)",
            Some(AppTileLayout::Eighths),
            Some("space:2".to_owned()),
            entries,
        );
        let plan = plan_move_tiled_windows_to_display(
            &windows,
            &desktops,
            Some(&pinned.lock().unwrap()),
            None,
            Some(DisplayMoveDirection::Next),
            None,
            WindowGaps::default(),
        )
        .unwrap();
        let undo = std::sync::Mutex::new(WindowUndoHistory::default());
        let summary = execute_move_tiled_plan_with(
            &plan,
            &windows,
            &desktops,
            WindowGaps::default(),
            &undo,
            &pinned,
            |payload| {
                // Simulate Chrome enforcing minWidth=500 on 1800px display where Eighths requests 450px.
                let mut bounds = payload["bounds"].clone();
                if let Some(w) = bounds["size"]["width"].as_f64() {
                    if w < 500.0 {
                        bounds["size"]["width"] = json!(500.0);
                    }
                }
                Ok(json!({ "bounds": bounds }))
            },
            |_, _| Ok(()),
        )
        .unwrap();
        assert!(summary.contains("adjusted for min window size"));
        let locked = pinned.lock().unwrap().clone();
        assert_eq!(locked.entries.len(), 4);
        assert_eq!(locked.source_desktop_id.as_deref(), Some("space:1"));
        for i in 0..locked.entries.len() {
            assert!(locked.entries[i].locked_rect.width >= 500.0);
            for j in (i + 1)..locked.entries.len() {
                assert_eq!(
                    locked.entries[i]
                        .locked_rect
                        .overlap_area(&locked.entries[j].locked_rect),
                    0.0
                );
            }
        }

        // Unlocked proportional move leaves PinnedTileState empty.
        pinned.lock().unwrap().clear();
        let unlocked_plan = plan_move_tiled_windows_to_display(
            &windows,
            &desktops,
            None,
            Some("space:2"),
            None,
            Some("space:1"),
            WindowGaps::default(),
        )
        .unwrap();
        assert!(!unlocked_plan.preserve_lock);
        let unlocked_summary = execute_move_tiled_plan_with(
            &unlocked_plan,
            &windows,
            &desktops,
            WindowGaps::default(),
            &undo,
            &pinned,
            |payload| Ok(json!({ "bounds": payload["bounds"] })),
            |_, _| Ok(()),
        )
        .unwrap();
        assert!(unlocked_summary.contains("Moved 4 windows to Display 2 (Display Layout)"));
        assert!(pinned.lock().unwrap().is_empty());
    }

    #[test]
    fn combined_window_management_payloads_parse_windows_active_and_desktops() {
        let desktops_json = json!([
            {
                "id": "space:1",
                "screenId": "screen:1",
                "active": true,
                "size": { "width": 1440.0, "height": 900.0 },
                "frame": { "x": 0.0, "y": 0.0, "width": 1440.0, "height": 900.0 },
                "visibleFrame": { "x": 0.0, "y": 25.0, "width": 1440.0, "height": 875.0 },
                "type": "user"
            }
        ]);
        let win_json = json!({
            "id": "100:1",
            "active": true,
            "desktopId": "space:1",
            "positionable": true,
            "resizable": true,
            "bounds": {
                "position": { "x": 0.0, "y": 25.0 },
                "size": { "width": 720.0, "height": 875.0 }
            },
            "application": { "name": "Safari", "bundleId": "com.apple.Safari" }
        });
        let (windows, desktops) = parse_windows_and_desktops(&json!({
            "windows": [win_json],
            "desktops": desktops_json,
        }))
        .unwrap();
        assert_eq!(windows.len(), 1);
        assert_eq!(windows[0].id, "100:1");
        assert_eq!(desktops.len(), 1);
        assert_eq!(desktops[0].id, "space:1");

        let (active, active_desktops) = parse_active_and_desktops(&json!({
            "active": win_json,
            "desktops": desktops_json,
        }))
        .unwrap();
        assert_eq!(active.id, "100:1");
        assert_eq!(active_desktops.len(), 1);
        assert_eq!(active_desktops[0].id, "space:1");
    }

    #[test]
    fn pinned_entry_matches_rejects_stale_snapshot_after_cross_display_repin() {
        let orig = PinnedTileWindow {
            window_id: "100:1".into(),
            locked_rect: WindowRect {
                x: 0.0,
                y: 39.0,
                width: 900.0,
                height: 1084.0,
            },
            desktop_id: "space:5".into(),
            app_name: "Chrome".into(),
        };
        assert!(pinned_entry_matches(&orig, &orig));

        let mut moved_desktop = orig.clone();
        moved_desktop.desktop_id = "space:257".into();
        assert!(!pinned_entry_matches(&moved_desktop, &orig));

        let mut moved_rect = orig.clone();
        moved_rect.locked_rect.x = -2560.0;
        assert!(!pinned_entry_matches(&moved_rect, &orig));
    }
}
