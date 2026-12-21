/// Edge margin (in AppKit points) kept between a snapped launcher window and `visibleFrame`.
pub const ZONE_EDGE_MARGIN_PX: f64 = 24.0;

/// Axis-aligned rectangle in AppKit screen points (`+x` right, `+y` up).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GuideRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// Resolved 3×5 guide layout for the active display.
///
/// Global fields (`screen`, `snap_frame`) use global AppKit screen coordinates.
/// Local fields (`safe_frame`, `active_zone`, `snap_preview`, `vertical_guides`, `horizontal_guides`)
/// are relative to `screen.origin` (`[0..screen.width, 0..screen.height]`).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NineZoneLayout {
    pub screen: GuideRect,
    pub safe_frame: GuideRect,
    pub col: i32,
    pub row: i32,
    pub active_zone: GuideRect,
    pub snap_frame: GuideRect,
    pub snap_preview: GuideRect,
    pub vertical_guides: [f64; 2],
    pub horizontal_guides: [f64; 4],
}

fn rect_is_finite(r: GuideRect) -> bool {
    r.x.is_finite() && r.y.is_finite() && r.width.is_finite() && r.height.is_finite()
}

/// Divides the `24 px`-inset safe area inside `visible_frame` into 15 zones (3×5),
/// selects the active `(col, row)` for `window_frame` (`col`: 0=Left, 1=Center, 2=Right;
/// `row`: 0=Top, 1=Upper-Middle, 2=Center, 3=Lower-Middle, 4=Bottom),
/// and computes the snapped target frame inside that zone.
pub fn compute_nine_zone_layout(
    visible_frame: GuideRect,
    window_frame: GuideRect,
) -> Option<NineZoneLayout> {
    if !rect_is_finite(visible_frame)
        || !rect_is_finite(window_frame)
        || visible_frame.width < 3.0
        || visible_frame.height < 5.0
        || window_frame.width <= 0.0
        || window_frame.height <= 0.0
    {
        return None;
    }

    let vx = visible_frame.x;
    let vy = visible_frame.y;
    let vw = visible_frame.width;
    let vh = visible_frame.height;
    let win_w = window_frame.width;
    let win_h = window_frame.height;

    let margin_x = ZONE_EDGE_MARGIN_PX.min(((vw - win_w) * 0.5).max(0.0));
    let margin_y = ZONE_EDGE_MARGIN_PX.min(((vh - win_h) * 0.5).max(0.0));
    let safe_w = (vw - 2.0 * margin_x).max(0.0);
    let safe_h = (vh - 2.0 * margin_y).max(0.0);
    let safe_frame = GuideRect {
        x: margin_x,
        y: margin_y,
        width: safe_w,
        height: safe_h,
    };

    let min_x = vx + margin_x;
    let max_x = (vx + vw - margin_x - win_w).max(min_x);
    let min_y = vy + margin_y;
    let max_y = (vy + vh - margin_y - win_h).max(min_y);

    let rel_x = if safe_w > 0.0 && win_w < safe_w * (2.0 / 3.0) - 2.0 {
        ((window_frame.x + win_w * 0.5) - min_x) / safe_w
    } else {
        (window_frame.x - min_x) / (max_x - min_x).max(1.0)
    };
    let col: i32 = if rel_x < 1.0 / 3.0 {
        0
    } else if rel_x < 2.0 / 3.0 {
        1
    } else {
        2
    };

    let top_offset = (vy + vh - margin_y) - (window_frame.y + win_h);
    let travel_y = max_y - min_y;
    let row: i32 = if travel_y > 0.0 {
        ((top_offset / travel_y).clamp(0.0, 1.0) * 4.0).round() as i32
    } else {
        0
    };

    let appkit_row = 4 - row;
    let x0 = margin_x + safe_w * (col as f64) / 3.0;
    let x1 = margin_x + safe_w * ((col + 1) as f64) / 3.0;
    let y0 = margin_y + safe_h * (appkit_row as f64) / 5.0;
    let y1 = margin_y + safe_h * ((appkit_row + 1) as f64) / 5.0;
    let active_zone = GuideRect {
        x: x0,
        y: y0,
        width: x1 - x0,
        height: y1 - y0,
    };

    let ideal_x = match col {
        0 => min_x,
        1 => vx + (vw - win_w) * 0.5,
        _ => max_x,
    };
    let snap_x = ideal_x
        .clamp(min_x, max_x)
        .round()
        .clamp(vx, (vx + vw - win_w).max(vx));

    let ideal_y = if row == 2 {
        vy + (vh - win_h) * 0.5
    } else {
        max_y - travel_y * (row as f64) / 4.0
    };
    let snap_y = ideal_y
        .clamp(min_y, max_y)
        .round()
        .clamp(vy, (vy + vh - win_h).max(vy));

    let snap_frame = GuideRect {
        x: snap_x,
        y: snap_y,
        width: win_w,
        height: win_h,
    };
    let snap_preview = GuideRect {
        x: snap_x - vx,
        y: snap_y - vy,
        width: win_w,
        height: win_h,
    };

    Some(NineZoneLayout {
        screen: visible_frame,
        safe_frame,
        col,
        row,
        active_zone,
        snap_frame,
        snap_preview,
        vertical_guides: [margin_x + safe_w / 3.0, margin_x + safe_w * 2.0 / 3.0],
        horizontal_guides: [
            margin_y + safe_h / 5.0,
            margin_y + safe_h * 2.0 / 5.0,
            margin_y + safe_h * 3.0 / 5.0,
            margin_y + safe_h * 4.0 / 5.0,
        ],
    })
}

#[cfg(target_os = "macos")]
type ComputeNineZoneFn =
    extern "C" fn(visible: GuideRect, window: GuideRect, out: *mut NineZoneLayout) -> i32;

#[cfg(target_os = "macos")]
extern "C" fn compute_nine_zone_layout_ffi(
    visible: GuideRect,
    window: GuideRect,
    out: *mut NineZoneLayout,
) -> i32 {
    if out.is_null() {
        return 0;
    }
    let Some(layout) = compute_nine_zone_layout(visible, window) else {
        return 0;
    };
    unsafe {
        out.write(layout);
    }
    1
}

#[cfg(target_os = "macos")]
extern "C" {
    fn xcast_window_guides_install(
        main_window: *mut std::ffi::c_void,
        compute_fn: ComputeNineZoneFn,
    );
    fn xcast_window_guides_set_suppressed(suppressed: bool);
    fn xcast_window_guides_hide();
    fn xcast_window_guides_start_drag(main_window: *mut std::ffi::c_void);
}

/// RAII guard preventing programmatic frame updates from triggering the 9-zone drag overlay.
pub struct WindowGuidesSuppressGuard(());

impl Drop for WindowGuidesSuppressGuard {
    fn drop(&mut self) {
        #[cfg(target_os = "macos")]
        unsafe {
            xcast_window_guides_set_suppressed(false);
        }
    }
}

pub fn suppress() -> WindowGuidesSuppressGuard {
    #[cfg(target_os = "macos")]
    unsafe {
        xcast_window_guides_set_suppressed(true);
    }
    WindowGuidesSuppressGuard(())
}

#[cfg(target_os = "macos")]
pub unsafe fn install(main_window: cocoa::base::id) {
    if !main_window.is_null() {
        xcast_window_guides_install(
            main_window as *mut std::ffi::c_void,
            compute_nine_zone_layout_ffi,
        );
    }
}

pub fn hide() {
    #[cfg(target_os = "macos")]
    unsafe {
        xcast_window_guides_hide();
    }
}

#[cfg(target_os = "macos")]
pub unsafe fn start_drag(main_window: cocoa::base::id) {
    if !main_window.is_null() {
        xcast_window_guides_start_drag(main_window as *mut std::ffi::c_void);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn assert_approx(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < 1e-6,
            "expected {expected}, got {actual}"
        );
    }

    fn window_in_zone(screen: GuideRect, col: i32, row: i32, win_w: f64, win_h: f64) -> GuideRect {
        let margin_x = ZONE_EDGE_MARGIN_PX.min(((screen.width - win_w) * 0.5).max(0.0));
        let margin_y = ZONE_EDGE_MARGIN_PX.min(((screen.height - win_h) * 0.5).max(0.0));
        let safe_w = (screen.width - 2.0 * margin_x).max(0.0);
        let cx = screen.x + margin_x + (col as f64 + 0.5) * (safe_w / 3.0);
        let min_y = screen.y + margin_y;
        let max_y = (screen.y + screen.height - margin_y - win_h).max(min_y);
        let y = max_y - (max_y - min_y) * (row as f64) / 4.0;
        GuideRect {
            x: cx - win_w * 0.5,
            y,
            width: win_w,
            height: win_h,
        }
    }

    #[test]
    fn fifteen_zones_map_correctly_on_macbook_and_external_displays() {
        for screen in [
            GuideRect {
                x: 0.0,
                y: 25.0,
                width: 1512.0,
                height: 900.0,
            },
            GuideRect {
                x: 0.0,
                y: 0.0,
                width: 2560.0,
                height: 1410.0,
            },
        ] {
            let win_w = 750.0;
            let win_h = 520.0;
            let margin_x = ZONE_EDGE_MARGIN_PX;
            let margin_y = ZONE_EDGE_MARGIN_PX;
            let safe_w = screen.width - 2.0 * margin_x;
            let safe_h = screen.height - 2.0 * margin_y;
            let mut origins = HashSet::new();

            for row in 0..5 {
                for col in 0..3 {
                    let win = window_in_zone(screen, col, row, win_w, win_h);
                    let layout = compute_nine_zone_layout(screen, win).expect("layout");
                    assert_eq!((layout.col, layout.row), (col, row));
                    assert_approx(layout.safe_frame.x, margin_x);
                    assert_approx(layout.safe_frame.y, margin_y);
                    assert_approx(layout.safe_frame.width, safe_w);
                    assert_approx(layout.safe_frame.height, safe_h);
                    assert_approx(layout.vertical_guides[0], margin_x + safe_w / 3.0);
                    assert_approx(layout.vertical_guides[1], margin_x + safe_w * 2.0 / 3.0);
                    for i in 0..4 {
                        assert_approx(
                            layout.horizontal_guides[i],
                            margin_y + safe_h * ((i + 1) as f64) / 5.0,
                        );
                    }

                    // Top row (0) must sit in the upper fifth of AppKit local safe-area coordinates.
                    let appkit_row = 4 - row;
                    assert_approx(
                        layout.active_zone.x,
                        margin_x + safe_w * (col as f64) / 3.0,
                    );
                    assert_approx(
                        layout.active_zone.y,
                        margin_y + safe_h * (appkit_row as f64) / 5.0,
                    );
                    assert_approx(layout.active_zone.width, safe_w / 3.0);
                    assert_approx(layout.active_zone.height, safe_h / 5.0);

                    // Strict containment within visible_frame.
                    let sf = layout.snap_frame;
                    assert!(sf.x >= screen.x);
                    assert!(sf.y >= screen.y);
                    assert!(sf.x + sf.width <= screen.x + screen.width);
                    assert!(sf.y + sf.height <= screen.y + screen.height);
                    assert_approx(sf.width, win_w);
                    assert_approx(sf.height, win_h);
                    assert_approx(layout.snap_preview.x, sf.x - screen.x);
                    assert_approx(layout.snap_preview.y, sf.y - screen.y);

                    // Outer zones hug the uniform 24 px safe-area edge margin.
                    if col == 0 {
                        assert_approx(sf.x - screen.x, margin_x);
                    } else if col == 2 {
                        assert_approx((screen.x + screen.width) - (sf.x + sf.width), margin_x);
                    }
                    if row == 0 {
                        assert_approx((screen.y + screen.height) - (sf.y + sf.height), margin_y);
                    } else if row == 4 {
                        assert_approx(sf.y - screen.y, margin_y);
                    }

                    // Round-trip idempotence: snapping a snapped frame keeps the same zone and origin.
                    let roundtrip = compute_nine_zone_layout(screen, sf).expect("roundtrip");
                    assert_eq!((roundtrip.col, roundtrip.row), (col, row));
                    assert_approx(roundtrip.snap_frame.x, sf.x);
                    assert_approx(roundtrip.snap_frame.y, sf.y);

                    origins.insert((sf.x as i64, sf.y as i64));
                }
            }
            assert_eq!(origins.len(), 15, "all 15 snap positions must be distinct");

            // Verify symmetry for Top/Bottom and Upper-Middle/Lower-Middle rows.
            let tl = compute_nine_zone_layout(screen, window_in_zone(screen, 0, 0, win_w, win_h))
                .unwrap()
                .snap_frame;
            let tr = compute_nine_zone_layout(screen, window_in_zone(screen, 2, 0, win_w, win_h))
                .unwrap()
                .snap_frame;
            let bl = compute_nine_zone_layout(screen, window_in_zone(screen, 0, 4, win_w, win_h))
                .unwrap()
                .snap_frame;
            assert_approx(tl.x - screen.x, ZONE_EDGE_MARGIN_PX);
            assert_approx(
                (screen.x + screen.width) - (tr.x + tr.width),
                ZONE_EDGE_MARGIN_PX,
            );
            assert_approx(
                (screen.y + screen.height) - (tl.y + tl.height),
                ZONE_EDGE_MARGIN_PX,
            );
            assert_approx(bl.y - screen.y, ZONE_EDGE_MARGIN_PX);

            let top_mid =
                compute_nine_zone_layout(screen, window_in_zone(screen, 1, 0, win_w, win_h))
                    .unwrap()
                    .snap_frame;
            let upper_mid =
                compute_nine_zone_layout(screen, window_in_zone(screen, 1, 1, win_w, win_h))
                    .unwrap()
                    .snap_frame;
            let center =
                compute_nine_zone_layout(screen, window_in_zone(screen, 1, 2, win_w, win_h))
                    .unwrap()
                    .snap_frame;
            let lower_mid =
                compute_nine_zone_layout(screen, window_in_zone(screen, 1, 3, win_w, win_h))
                    .unwrap()
                    .snap_frame;
            let bottom_mid =
                compute_nine_zone_layout(screen, window_in_zone(screen, 1, 4, win_w, win_h))
                    .unwrap()
                    .snap_frame;

            // Middle cell must center exactly.
            assert_approx(center.x, (screen.x + (screen.width - win_w) * 0.5).round());
            assert_approx(center.y, (screen.y + (screen.height - win_h) * 0.5).round());

            // Upper-Middle sits midway between Top and Center; symmetric with Lower-Middle.
            assert!(((top_mid.y + center.y) * 0.5 - upper_mid.y).abs() <= 1.0);
            assert!(((bottom_mid.y + center.y) * 0.5 - lower_mid.y).abs() <= 1.0);
            assert!(((upper_mid.y - center.y) - (center.y - lower_mid.y)).abs() <= 1.0);
        }
    }

    #[test]
    fn small_display_spacious_window_reaches_all_five_rows() {
        let screen = GuideRect {
            x: 0.0,
            y: 0.0,
            width: 1280.0,
            height: 740.0,
        };
        let win_w = 900.0;
        let win_h = 600.0; // > 2/3 of safe_h and > 2/3 of safe_w

        let mut ys = Vec::new();
        for row in 0..5 {
            let win = window_in_zone(screen, row.min(2), row, win_w, win_h);
            let layout = compute_nine_zone_layout(screen, win).unwrap();
            assert_eq!(layout.row, row);
            let sf = layout.snap_frame;
            assert!(sf.x >= screen.x);
            assert!(sf.y >= screen.y);
            assert!(sf.x + sf.width <= screen.x + screen.width);
            assert!(sf.y + sf.height <= screen.y + screen.height);
            let roundtrip = compute_nine_zone_layout(screen, sf).unwrap();
            assert_eq!((roundtrip.col, roundtrip.row), (layout.col, layout.row));
            assert_approx(roundtrip.snap_frame.x, sf.x);
            assert_approx(roundtrip.snap_frame.y, sf.y);
            ys.push(sf.y);
        }
        assert!(ys.windows(2).all(|w| w[0] > w[1]), "rows must descend monotonically: {ys:?}");
    }

    #[test]
    fn compact_launcher_snaps_cleanly_across_rows() {
        let screen = GuideRect {
            x: 0.0,
            y: 0.0,
            width: 1512.0,
            height: 900.0,
        };
        for row in 0..5 {
            let win = window_in_zone(screen, 1, row, 750.0, 68.0);
            let layout = compute_nine_zone_layout(screen, win).unwrap();
            assert_eq!((layout.col, layout.row), (1, row));
            assert_approx(layout.snap_frame.x, (1512.0 - 750.0) * 0.5);
            assert!(layout.snap_frame.y >= screen.y);
            assert!(layout.snap_frame.y + layout.snap_frame.height <= screen.y + screen.height);
            let roundtrip = compute_nine_zone_layout(screen, layout.snap_frame).unwrap();
            assert_eq!((roundtrip.col, roundtrip.row), (1, row));
        }
    }

    #[test]
    fn multi_display_negative_origin_keeps_local_overlay_coords() {
        let screen = GuideRect {
            x: -1920.0,
            y: -200.0,
            width: 1920.0,
            height: 1055.0,
        };
        let win = window_in_zone(screen, 0, 4, 750.0, 475.0);
        let layout = compute_nine_zone_layout(screen, win).unwrap();
        assert_eq!((layout.col, layout.row), (0, 4));
        assert_approx(layout.safe_frame.x, ZONE_EDGE_MARGIN_PX);
        assert_approx(layout.safe_frame.y, ZONE_EDGE_MARGIN_PX);
        assert_approx(layout.active_zone.x, ZONE_EDGE_MARGIN_PX);
        assert_approx(layout.active_zone.y, ZONE_EDGE_MARGIN_PX);
        assert_approx(layout.snap_frame.x - screen.x, ZONE_EDGE_MARGIN_PX);
        assert_approx(layout.snap_frame.y - screen.y, ZONE_EDGE_MARGIN_PX);
        assert!(layout.snap_frame.x + layout.snap_frame.width <= screen.x + screen.width);
        assert!(layout.snap_frame.y + layout.snap_frame.height <= screen.y + screen.height);
        assert_approx(layout.snap_preview.x, layout.snap_frame.x - screen.x);
        assert_approx(layout.snap_preview.y, layout.snap_frame.y - screen.y);
        assert!(layout.snap_preview.x >= 0.0 && layout.snap_preview.y >= 0.0);
        assert!(
            layout.vertical_guides[0] > ZONE_EDGE_MARGIN_PX
                && layout.vertical_guides[1] < screen.width - ZONE_EDGE_MARGIN_PX
        );
        assert!(
            layout.horizontal_guides[0] > ZONE_EDGE_MARGIN_PX
                && layout.horizontal_guides[3] < screen.height - ZONE_EDGE_MARGIN_PX
        );
        let roundtrip = compute_nine_zone_layout(screen, layout.snap_frame).unwrap();
        assert_eq!((roundtrip.col, roundtrip.row), (0, 4));
    }

    #[test]
    fn degenerate_and_oversized_inputs_behave_safely() {
        let valid_screen = GuideRect {
            x: 0.0,
            y: 0.0,
            width: 1440.0,
            height: 900.0,
        };
        let valid_win = GuideRect {
            x: 100.0,
            y: 100.0,
            width: 750.0,
            height: 475.0,
        };

        assert!(compute_nine_zone_layout(
            GuideRect {
                width: 0.0,
                ..valid_screen
            },
            valid_win
        )
        .is_none());
        assert!(compute_nine_zone_layout(
            GuideRect {
                height: 4.0,
                ..valid_screen
            },
            valid_win
        )
        .is_none());
        assert!(compute_nine_zone_layout(
            GuideRect {
                x: f64::NAN,
                ..valid_screen
            },
            valid_win
        )
        .is_none());
        assert!(compute_nine_zone_layout(
            valid_screen,
            GuideRect {
                width: 0.0,
                ..valid_win
            }
        )
        .is_none());
        assert!(compute_nine_zone_layout(
            valid_screen,
            GuideRect {
                height: -10.0,
                ..valid_win
            }
        )
        .is_none());

        // Window larger than screen clamps cleanly to screen origin.
        let oversized = compute_nine_zone_layout(
            GuideRect {
                x: 10.0,
                y: 20.0,
                width: 600.0,
                height: 400.0,
            },
            GuideRect {
                x: 50.0,
                y: 50.0,
                width: 800.0,
                height: 600.0,
            },
        )
        .unwrap();
        assert_approx(oversized.snap_frame.x, 10.0);
        assert_approx(oversized.snap_frame.y, 20.0);
    }

    #[test]
    fn overlay_view_does_not_override_nsview_layout_selector() {
        let source = include_str!("window_guides_native.m");
        assert!(
            !source.lines().any(|line| {
                let trimmed = line.trim();
                trimmed.starts_with("@property") && trimmed.ends_with(" layout;")
            }),
            "XCastNineZoneOverlayView must not declare a `layout` property that collides with -[NSView layout]"
        );
        assert!(source.contains("@property(nonatomic, assign) XCastNineZoneLayout guideLayout;"));
    }
}
