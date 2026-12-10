//! Shared command registry, inline argument dispatch, and picker filtering helpers
//! for Tile App Windows and Position Window on Display in `xcast-launcher`.

use std::collections::HashSet;
use xcast_core::window_layouts::{
    grid_position_slots_for_layout, parse_grid_position, AppTileLayout, DesktopInfo, GridCellSpec,
    GridPositionSlot, TileScope,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowCommandSpec {
    pub id: &'static str,
    pub title: &'static str,
    pub subtitle: &'static str,
}

/// Built-in Window Tiling & Grid Positioning commands matching `xcast-desktop` IDs.
pub const BUILTIN_WINDOW_TILING_COMMANDS: &[WindowCommandSpec] = &[
    WindowCommandSpec {
        id: "xcast:tile-app-windows",
        title: "Tile App Windows",
        subtitle: "Tile all windows of an application into a grid, master+stack, or cascade",
    },
    WindowCommandSpec {
        id: "xcast:tile-app-auto",
        title: "Tile App Windows: Auto Grid",
        subtitle: "Automatically tile all windows of the active application",
    },
    WindowCommandSpec {
        id: "xcast:tile-app-halves",
        title: "Tile App Windows: Halves",
        subtitle: "Tile active application windows into left and right halves (2×1)",
    },
    WindowCommandSpec {
        id: "xcast:tile-app-quarters",
        title: "Tile App Windows: Quarters",
        subtitle: "Tile active application windows into 4 equal quarters (2×2)",
    },
    WindowCommandSpec {
        id: "xcast:tile-app-thirds",
        title: "Tile App Windows: Thirds",
        subtitle: "Tile active application windows into 3 side-by-side columns (3×1)",
    },
    WindowCommandSpec {
        id: "xcast:tile-app-sixths",
        title: "Tile App Windows: Sixths",
        subtitle: "Tile active application windows into 6 tiles (3×2)",
    },
    WindowCommandSpec {
        id: "xcast:tile-app-eighths",
        title: "Tile App Windows: Eighths",
        subtitle: "Tile active application windows into 8 tiles (4×2)",
    },
    WindowCommandSpec {
        id: "xcast:tile-app-tenths",
        title: "Tile App Windows: Tenths",
        subtitle: "Tile active application windows into 10 tiles (5×2)",
    },
    WindowCommandSpec {
        id: "xcast:win-restore-batch",
        title: "Window: Restore Last Tiled Windows",
        subtitle: "Undo the most recent same-app window tiling batch",
    },
    WindowCommandSpec {
        id: "xcast:position-window",
        title: "Position Window on Display",
        subtitle: "Place a window in any grid cell (halves, quarters, sixths, eighths, tenths, or custom CxR)",
    },
    WindowCommandSpec {
        id: "xcast:move-tiled-next-display",
        title: "Move Tiled Windows to Next Display",
        subtitle: "Move tiled windows and their layout to the next active display",
    },
    WindowCommandSpec {
        id: "xcast:move-tiled-prev-display",
        title: "Move Tiled Windows to Previous Display",
        subtitle: "Move tiled windows and their layout to the previous active display",
    },
    WindowCommandSpec {
        id: "xcast:move-tiled-to-display",
        title: "Move Tiled Windows to Display",
        subtitle: "Choose a target display to move tiled windows and their layout",
    },
];

/// Fixed grid layout families shown in the Position Window on Display picker.
pub const GRID_POSITION_FAMILIES: &[AppTileLayout] = &[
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

/// Maps direct quick-tile command IDs to their corresponding [`AppTileLayout`].
pub fn quick_tile_layout_for_command_id(id: &str) -> Option<AppTileLayout> {
    match id {
        "xcast:tile-app-auto" => Some(AppTileLayout::AutoGrid),
        "xcast:tile-app-halves" => Some(AppTileLayout::HalvesHorizontal),
        "xcast:tile-app-quarters" => Some(AppTileLayout::Quarters),
        "xcast:tile-app-thirds" => Some(AppTileLayout::ThirdsHorizontal),
        "xcast:tile-app-sixths" => Some(AppTileLayout::Sixths),
        "xcast:tile-app-eighths" => Some(AppTileLayout::Eighths),
        "xcast:tile-app-tenths" => Some(AppTileLayout::Tenths),
        _ => None,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InlineWindowCommand {
    TileApp {
        layout: AppTileLayout,
        scope: TileScope,
        raw_arg: String,
    },
    PositionWindow {
        layout: AppTileLayout,
        cell: GridCellSpec,
        slot_label: String,
        raw_arg: String,
    },
}

fn normalize_text(raw: &str) -> String {
    raw.trim()
        .to_lowercase()
        .replace('×', "x")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Parses an inline `Tile App Windows` argument (e.g. `"quarters"`, `"4x2"`, `"master 2/3"`,
/// `"6x2"`, `"quarters all"`, `"eighths all displays"`).
pub fn parse_inline_tile_arg(raw: &str) -> Option<(AppTileLayout, TileScope)> {
    let normalized = normalize_text(raw);
    if normalized.is_empty() {
        return None;
    }
    if let Some(layout) = AppTileLayout::parse(&normalized) {
        return Some((layout, TileScope::ActiveDisplay));
    }

    for (suffix, scope) in [
        (" all displays", TileScope::AllDisplays),
        (" all-displays", TileScope::AllDisplays),
        (" every display", TileScope::AllDisplays),
        (" gather", TileScope::AllDisplays),
        (" all", TileScope::AllDisplays),
        (" active display", TileScope::ActiveDisplay),
        (" active-display", TileScope::ActiveDisplay),
        (" current display", TileScope::ActiveDisplay),
        (" current-display", TileScope::ActiveDisplay),
        (" current", TileScope::ActiveDisplay),
    ] {
        if let Some(rest) = normalized.strip_suffix(suffix) {
            if let Some(layout) = AppTileLayout::parse(rest.trim()) {
                return Some((layout, scope));
            }
        }
    }
    None
}

/// Parses an inline `Position Window on Display` slot argument (e.g. `"eighths 3"`,
/// `"tenths 10"`, `"4x2 2,3"`, `"quarters 1"`, `"bottom-right quarter"`).
pub fn parse_inline_position_arg(raw: &str) -> Option<(AppTileLayout, GridCellSpec, String)> {
    parse_grid_position(raw)
}

fn strip_command_prefix<'a>(query: &'a str, prefix: &str) -> Option<&'a str> {
    let prefix = prefix.trim();
    if prefix.is_empty() || query.len() <= prefix.len() {
        return None;
    }
    let head = query.get(..prefix.len())?;
    if !head.eq_ignore_ascii_case(prefix) {
        return None;
    }
    let rest = query.get(prefix.len()..)?;
    if !rest.starts_with(char::is_whitespace) {
        return None;
    }
    let trimmed = rest.trim();
    (!trimmed.is_empty()).then_some(trimmed)
}

/// Resolves an inline Root Search query for `Tile App Windows` or `Position Window on Display`.
pub fn resolve_inline_root_window_command(
    query: &str,
    tile_enabled: bool,
    tile_alias: Option<&str>,
    position_enabled: bool,
    position_alias: Option<&str>,
) -> Option<InlineWindowCommand> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return None;
    }

    if tile_enabled {
        let mut prefixes: Vec<&str> = Vec::with_capacity(5);
        if let Some(alias) = tile_alias.map(str::trim).filter(|a| !a.is_empty()) {
            prefixes.push(alias);
        }
        prefixes.extend([
            "tile app windows",
            "tile windows",
            "tile app",
            "tile",
        ]);
        for prefix in prefixes {
            if let Some(rest) = strip_command_prefix(trimmed, prefix) {
                if let Some((layout, scope)) = parse_inline_tile_arg(rest) {
                    return Some(InlineWindowCommand::TileApp {
                        layout,
                        scope,
                        raw_arg: rest.to_owned(),
                    });
                }
            }
        }
    }

    if position_enabled {
        let mut prefixes: Vec<&str> = Vec::with_capacity(8);
        if let Some(alias) = position_alias.map(str::trim).filter(|a| !a.is_empty()) {
            prefixes.push(alias);
        }
        prefixes.extend([
            "position window on display",
            "position window",
            "position",
            "pos",
            "grid position",
            "grid",
            "snap",
        ]);
        for prefix in prefixes {
            if let Some(rest) = strip_command_prefix(trimmed, prefix) {
                if let Some((layout, cell, slot_label)) = parse_inline_position_arg(rest) {
                    return Some(InlineWindowCommand::PositionWindow {
                        layout,
                        cell,
                        slot_label,
                        raw_arg: rest.to_owned(),
                    });
                }
            }
        }

        // Also support bare concise slot queries directly in Root Search
        // (e.g. "eighths 3", "tenths 10", "4x2 2,3", "quarters 1").
        if let Some((layout, cell, slot_label)) = parse_inline_position_arg(trimmed) {
            return Some(InlineWindowCommand::PositionWindow {
                layout,
                cell,
                slot_label,
                raw_arg: trimmed.to_owned(),
            });
        }
    }

    None
}

/// Resolves an inline Root Search query for `Move Tiled Windows to Display`
/// (e.g. `"move tiled next"`, `"move tiled prev"`, `"move tiled 2"`, `"move layout 2560x1440"`).
pub fn resolve_inline_move_tiled_query(
    query: &str,
    enabled: bool,
    alias: Option<&str>,
) -> Option<String> {
    if !enabled {
        return None;
    }
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut prefixes: Vec<&str> = Vec::with_capacity(6);
    if let Some(alias) = alias.map(str::trim).filter(|a| !a.is_empty()) {
        prefixes.push(alias);
    }
    prefixes.extend([
        "move tiled windows to display",
        "move tiled windows",
        "move tiled to",
        "move tiled",
        "move layout",
    ]);
    for prefix in prefixes {
        if trimmed.eq_ignore_ascii_case(prefix) {
            return None;
        }
        if let Some(rest) = strip_command_prefix(trimmed, prefix) {
            let stripped_to = if rest.eq_ignore_ascii_case("to") {
                ""
            } else if rest
                .get(..3)
                .is_some_and(|head| head.eq_ignore_ascii_case("to "))
            {
                rest[3..].trim()
            } else {
                rest
            };
            return (!stripped_to.is_empty()).then(|| stripped_to.to_owned());
        }
    }
    None
}

/// Filters built-in tile layouts for the interactive `Tile App Windows` picker,
/// surfacing live custom `CxR` grids (e.g. `6x2`, `4x4`, `3x5`) at the top.
pub fn filter_tile_layouts(query: &str) -> Vec<AppTileLayout> {
    let normalized = normalize_text(query);
    if normalized.is_empty() {
        return AppTileLayout::BUILTIN_ALL.to_vec();
    }

    let mut out = Vec::new();
    let mut seen = HashSet::new();

    if let Some((parsed, _)) = parse_inline_tile_arg(&normalized) {
        if seen.insert(parsed) {
            out.push(parsed);
        }
    }

    let tokens: Vec<&str> = normalized.split_whitespace().collect();
    for &layout in AppTileLayout::BUILTIN_ALL {
        if seen.contains(&layout) {
            continue;
        }
        let haystack = normalize_text(&format!(
            "{} {} {} {}",
            layout.title(),
            layout.subtitle(),
            layout.id(),
            layout.keywords().join(" "),
        ));
        if tokens.iter().all(|tok| haystack.contains(tok)) && seen.insert(layout) {
            out.push(layout);
        }
    }

    out
}

/// Whether the interactive `Tile App Windows` picker should display the
/// `Restore Last Tiled Windows` row for the current filter query.
pub fn should_show_restore_batch_row(query: &str, batch_count: usize) -> bool {
    if batch_count == 0 {
        return false;
    }
    let normalized = normalize_text(query);
    if normalized.is_empty() {
        return true;
    }
    let haystack = "restore last tiled windows undo batch revert";
    normalized
        .split_whitespace()
        .all(|tok| haystack.contains(tok))
}

/// Filters grid cells for the interactive `Position Window on Display` picker.
///
/// Supports direct slot queries (`"eighths 3"`, `"tenths 10"`, `"4x2 2,3"`),
/// live custom grid dimensions (`"6x2"`, `"4x4"`, `"custom 3x5"`), and fuzzy
/// token matching across layout names, coordinates (`r2c3`), and labels.
pub fn filter_grid_position_slots(
    query: &str,
    family: Option<AppTileLayout>,
) -> Vec<GridPositionSlot> {
    let normalized = normalize_text(query);
    let mut out: Vec<GridPositionSlot> = Vec::new();
    let mut seen: HashSet<(AppTileLayout, GridCellSpec)> = HashSet::new();

    if !normalized.is_empty() {
        if let Some((layout, cell, _)) = parse_grid_position(&normalized) {
            if let Some(slot) = grid_position_slots_for_layout(layout)
                .into_iter()
                .find(|s| s.cell == cell)
            {
                if seen.insert((slot.layout, slot.cell)) {
                    out.push(slot);
                }
            }
        }

        if let Some(parsed_layout) = AppTileLayout::parse(&normalized) {
            if parsed_layout.grid_dimensions().is_some() {
                for slot in grid_position_slots_for_layout(parsed_layout) {
                    if seen.insert((slot.layout, slot.cell)) {
                        out.push(slot);
                    }
                }
            }
        }
    }

    let families: Vec<AppTileLayout> = match family {
        Some(f) => vec![f],
        None => GRID_POSITION_FAMILIES.to_vec(),
    };
    let tokens: Vec<&str> = normalized.split_whitespace().collect();

    for layout in families {
        for slot in grid_position_slots_for_layout(layout) {
            if seen.contains(&(slot.layout, slot.cell)) {
                continue;
            }
            if tokens.is_empty() {
                seen.insert((slot.layout, slot.cell));
                out.push(slot);
                continue;
            }
            let haystack = normalize_text(&format!(
                "{} {} {} {} {}x{} r{}c{} #{} {}",
                slot.label,
                slot.short_label,
                slot.layout.title(),
                slot.layout.id(),
                slot.cell.cols,
                slot.cell.rows,
                slot.cell.row + 1,
                slot.cell.col + 1,
                slot.index + 1,
                slot.keywords.join(" "),
            ));
            if tokens.iter().all(|tok| haystack.contains(tok))
                && seen.insert((slot.layout, slot.cell))
            {
                out.push(slot);
            }
        }
    }

    out
}

/// Formats a concise human-readable display label (e.g. `Display 1/2 (2560×1440)`).
pub fn format_display_label(desktop: &DesktopInfo, index: usize, total: usize) -> String {
    format!(
        "Display {}/{} ({}×{})",
        index + 1,
        total.max(1),
        desktop.frame.width.round() as i64,
        desktop.frame.height.round() as i64
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use xcast_core::window_layouts::WindowRect;

    #[test]
    fn builtin_window_tiling_commands_match_desktop_ids() {
        let ids: Vec<&str> = BUILTIN_WINDOW_TILING_COMMANDS.iter().map(|c| c.id).collect();
        for expected in [
            "xcast:tile-app-windows",
            "xcast:tile-app-auto",
            "xcast:tile-app-halves",
            "xcast:tile-app-quarters",
            "xcast:tile-app-thirds",
            "xcast:tile-app-sixths",
            "xcast:tile-app-eighths",
            "xcast:tile-app-tenths",
            "xcast:win-restore-batch",
            "xcast:position-window",
            "xcast:move-tiled-next-display",
            "xcast:move-tiled-prev-display",
            "xcast:move-tiled-to-display",
        ] {
            assert!(ids.contains(&expected), "missing built-in command {expected}");
        }
        assert_eq!(ids.len(), 13);

        assert_eq!(
            quick_tile_layout_for_command_id("xcast:tile-app-auto"),
            Some(AppTileLayout::AutoGrid)
        );
        assert_eq!(
            quick_tile_layout_for_command_id("xcast:tile-app-halves"),
            Some(AppTileLayout::HalvesHorizontal)
        );
        assert_eq!(
            quick_tile_layout_for_command_id("xcast:tile-app-quarters"),
            Some(AppTileLayout::Quarters)
        );
        assert_eq!(
            quick_tile_layout_for_command_id("xcast:tile-app-thirds"),
            Some(AppTileLayout::ThirdsHorizontal)
        );
        assert_eq!(
            quick_tile_layout_for_command_id("xcast:tile-app-sixths"),
            Some(AppTileLayout::Sixths)
        );
        assert_eq!(
            quick_tile_layout_for_command_id("xcast:tile-app-eighths"),
            Some(AppTileLayout::Eighths)
        );
        assert_eq!(
            quick_tile_layout_for_command_id("xcast:tile-app-tenths"),
            Some(AppTileLayout::Tenths)
        );
        assert_eq!(quick_tile_layout_for_command_id("xcast:tile-app-windows"), None);
    }

    #[test]
    fn inline_root_dispatch_resolves_tile_and_position_queries_and_aliases() {
        assert_eq!(
            resolve_inline_root_window_command("tile quarters", true, None, true, None),
            Some(InlineWindowCommand::TileApp {
                layout: AppTileLayout::Quarters,
                scope: TileScope::ActiveDisplay,
                raw_arg: "quarters".into(),
            })
        );
        assert_eq!(
            resolve_inline_root_window_command(
                "tile app windows 6x2 all displays",
                true,
                None,
                true,
                None
            ),
            Some(InlineWindowCommand::TileApp {
                layout: AppTileLayout::CustomGrid { cols: 6, rows: 2 },
                scope: TileScope::AllDisplays,
                raw_arg: "6x2 all displays".into(),
            })
        );
        assert_eq!(
            resolve_inline_root_window_command("tw master 2/3", true, Some("tw"), true, None),
            Some(InlineWindowCommand::TileApp {
                layout: AppTileLayout::MasterStackTwoThirds,
                scope: TileScope::ActiveDisplay,
                raw_arg: "master 2/3".into(),
            })
        );

        let pos_eighths =
            resolve_inline_root_window_command("position eighths 3", true, None, true, None)
                .expect("position eighths 3");
        match pos_eighths {
            InlineWindowCommand::PositionWindow { layout, cell, .. } => {
                assert_eq!(layout, AppTileLayout::Eighths);
                assert_eq!(cell, GridCellSpec::new(4, 2, 2, 0).unwrap());
            }
            other => panic!("unexpected variant: {other:?}"),
        }

        let bare_tenths =
            resolve_inline_root_window_command("tenths 10", true, None, true, None)
                .expect("bare tenths 10");
        match bare_tenths {
            InlineWindowCommand::PositionWindow { layout, cell, .. } => {
                assert_eq!(layout, AppTileLayout::Tenths);
                assert_eq!(cell, GridCellSpec::new(5, 2, 4, 1).unwrap());
            }
            other => panic!("unexpected variant: {other:?}"),
        }

        let bare_coord =
            resolve_inline_root_window_command("4x2 2,3", true, None, true, None)
                .expect("bare 4x2 2,3");
        match bare_coord {
            InlineWindowCommand::PositionWindow { layout, cell, .. } => {
                assert_eq!(layout, AppTileLayout::Eighths);
                assert_eq!(cell, GridCellSpec::new(4, 2, 2, 1).unwrap());
            }
            other => panic!("unexpected variant: {other:?}"),
        }

        let alias_pos =
            resolve_inline_root_window_command("pw 5x2 7", true, None, true, Some("pw"))
                .expect("alias pw 5x2 7");
        match alias_pos {
            InlineWindowCommand::PositionWindow { layout, cell, .. } => {
                assert_eq!(layout, AppTileLayout::Tenths);
                assert_eq!(cell, GridCellSpec::new(5, 2, 1, 1).unwrap());
            }
            other => panic!("unexpected variant: {other:?}"),
        }

        // Disabled commands must not emit inline dispatch results.
        assert_eq!(
            resolve_inline_root_window_command("tile quarters", false, None, true, None),
            None
        );
        assert_eq!(
            resolve_inline_root_window_command("eighths 3", true, None, false, None),
            None
        );
        // Bare command titles without arguments open the interactive picker instead of inline dispatch.
        assert_eq!(
            resolve_inline_root_window_command("tile app windows", true, None, true, None),
            None
        );
        assert_eq!(
            resolve_inline_root_window_command("position window", true, None, true, None),
            None
        );
    }

    #[test]
    fn tile_picker_filtering_supports_live_custom_cxr_and_restore_row() {
        let all = filter_tile_layouts("");
        assert_eq!(all.len(), AppTileLayout::BUILTIN_ALL.len());
        assert_eq!(all[0], AppTileLayout::AutoGrid);

        let custom = filter_tile_layouts("6x2");
        assert_eq!(custom.first().copied(), Some(AppTileLayout::CustomGrid { cols: 6, rows: 2 }));

        let canonical_dim = filter_tile_layouts("4x2");
        assert_eq!(canonical_dim.first().copied(), Some(AppTileLayout::Eighths));

        let master = filter_tile_layouts("master 2/3");
        assert_eq!(master.first().copied(), Some(AppTileLayout::MasterStackTwoThirds));

        assert!(!should_show_restore_batch_row("", 0));
        assert!(should_show_restore_batch_row("", 1));
        assert!(should_show_restore_batch_row("restore", 2));
        assert!(!should_show_restore_batch_row("quarters", 2));
    }

    #[test]
    fn position_picker_filtering_surfaces_exact_slots_custom_grids_and_family_filter() {
        let all = filter_grid_position_slots("", None);
        assert!(all.len() > 80);

        let quarters_only = filter_grid_position_slots("", Some(AppTileLayout::Quarters));
        assert_eq!(quarters_only.len(), 4);
        assert!(quarters_only.iter().all(|s| s.layout == AppTileLayout::Quarters));

        let exact = filter_grid_position_slots("4x2 2,3", None);
        assert!(!exact.is_empty());
        assert_eq!(exact[0].layout, AppTileLayout::Eighths);
        assert_eq!(exact[0].cell, GridCellSpec::new(4, 2, 2, 1).unwrap());

        let custom_grid = filter_grid_position_slots("6x2", None);
        assert_eq!(custom_grid.len(), 12);
        assert!(custom_grid
            .iter()
            .all(|s| s.layout == AppTileLayout::CustomGrid { cols: 6, rows: 2 }));

        let custom_slot = filter_grid_position_slots("6x2 11", None);
        assert!(!custom_slot.is_empty());
        assert_eq!(
            custom_slot[0].layout,
            AppTileLayout::CustomGrid { cols: 6, rows: 2 }
        );
        assert_eq!(custom_slot[0].cell, GridCellSpec::new(6, 2, 4, 1).unwrap());

        let d = DesktopInfo {
            id: "0".into(),
            screen_id: "0".into(),
            active: true,
            desktop_type: "normal".into(),
            frame: WindowRect {
                x: 0.0,
                y: 0.0,
                width: 2560.0,
                height: 1440.0,
            },
        };
        assert_eq!(format_display_label(&d, 0, 2), "Display 1/2 (2560×1440)");
    }

    #[test]
    fn inline_move_tiled_query_resolves_prefixes_aliases_and_disabled_guard() {
        assert_eq!(
            resolve_inline_move_tiled_query("move tiled next", true, None),
            Some("next".to_owned())
        );
        assert_eq!(
            resolve_inline_move_tiled_query("move tiled windows to prev", true, None),
            Some("prev".to_owned())
        );
        assert_eq!(
            resolve_inline_move_tiled_query("move layout 2560x1440", true, None),
            Some("2560x1440".to_owned())
        );
        assert_eq!(
            resolve_inline_move_tiled_query("mt 2", true, Some("mt")),
            Some("2".to_owned())
        );
        assert_eq!(
            resolve_inline_move_tiled_query("move tiled next", false, None),
            None
        );
        assert_eq!(
            resolve_inline_move_tiled_query("move tiled windows", true, None),
            None
        );
    }
}
