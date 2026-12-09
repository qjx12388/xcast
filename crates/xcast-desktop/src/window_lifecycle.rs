use crate::{
    input::{self, Quit},
    Launcher,
};
#[cfg(target_os = "macos")]
use cocoa::{
    appkit::{
        NSApplication,
        NSApplicationActivationPolicy::{
            NSApplicationActivationPolicyAccessory, NSApplicationActivationPolicyRegular,
        },
        NSWindow, NSWindowButton, NSWindowStyleMask,
    },
    base::{id, nil, BOOL, NO, YES},
    foundation::{NSPoint, NSRect, NSSize, NSString},
};
use gpui::{actions, App, Focusable, KeyBinding, Menu, MenuItem, SystemMenuType, WindowHandle};
#[cfg(target_os = "macos")]
use objc::{class, msg_send, sel, sel_impl};

actions!(
    window_lifecycle,
    [CloseWindow, MinimizeWindow, HideApplication, ShowMainWindow]
);

pub fn menus(cx: &mut App) {
    let t = crate::i18n::text;
    cx.set_menus(vec![
        Menu {
            name: "XCast".into(),
            items: vec![
                MenuItem::os_submenu(t("Services"), SystemMenuType::Services),
                MenuItem::separator(),
                MenuItem::action(t("Hide XCast"), HideApplication),
                MenuItem::separator(),
                MenuItem::action(t("Quit XCast"), Quit),
            ],
        },
        Menu {
            name: t("Edit").into(),
            items: vec![
                MenuItem::action(t("Undo"), input::Undo),
                MenuItem::action(t("Redo"), input::Redo),
                MenuItem::separator(),
                MenuItem::action(t("Cut"), input::Cut),
                MenuItem::action(t("Copy"), input::Copy),
                MenuItem::action(t("Paste"), input::Paste),
                MenuItem::action(t("Select All"), input::SelectAll),
            ],
        },
        Menu {
            name: t("Window").into(),
            items: vec![
                MenuItem::action(t("Close Window"), CloseWindow),
                MenuItem::action(t("Minimize"), MinimizeWindow),
                MenuItem::separator(),
                MenuItem::action(t("Show Main Window"), ShowMainWindow),
            ],
        },
    ]);
}

#[allow(dead_code)]
fn compute_top_anchored_frame(
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    target_height: f64,
) -> Option<(f64, f64, f64, f64)> {
    if !target_height.is_finite() || target_height <= 0.0 {
        return None;
    }
    if (height - target_height).abs() < 0.5 {
        return None;
    }
    let new_y = y + height - target_height;
    Some((x, new_y, width, target_height))
}

#[allow(dead_code)]
pub fn set_launcher_height(height_px: f64) {
    #[cfg(target_os = "macos")]
    unsafe {
        if !height_px.is_finite() || height_px <= 0.0 {
            return;
        }
        let native = main_window();
        if native == nil {
            return;
        }
        let old_frame: NSRect = msg_send![native, frame];
        let Some((x, new_y, width, new_height)) = compute_top_anchored_frame(
            old_frame.origin.x,
            old_frame.origin.y,
            old_frame.size.width,
            old_frame.size.height,
            height_px,
        ) else {
            return;
        };
        let new_frame = NSRect::new(NSPoint::new(x, new_y), NSSize::new(width, new_height));
        let _: () = msg_send![native, setFrame: new_frame display: YES animate: NO];
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = height_px;
    }
}

pub fn apply_dock_visibility(show_in_dock: bool) {
    #[cfg(target_os = "macos")]
    unsafe {
        let app = NSApplication::sharedApplication(nil);
        let policy = if show_in_dock {
            NSApplicationActivationPolicyRegular
        } else {
            NSApplicationActivationPolicyAccessory
        };
        let _ = app.setActivationPolicy_(policy);
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = show_in_dock;
    }
}

pub fn frontmost_app_pid() -> Option<u32> {
    #[cfg(target_os = "macos")]
    unsafe {
        let workspace: id = msg_send![class!(NSWorkspace), sharedWorkspace];
        if workspace == nil {
            return None;
        }
        let app: id = msg_send![workspace, frontmostApplication];
        if app == nil {
            return None;
        }
        let pid: i32 = msg_send![app, processIdentifier];
        let pid = u32::try_from(pid).ok()?;
        (pid != 0 && pid != std::process::id()).then_some(pid)
    }
    #[cfg(not(target_os = "macos"))]
    {
        None
    }
}

pub fn hide_main_window(cx: &mut App) {
    #[cfg(target_os = "macos")]
    unsafe {
        // Order the main launcher NSWindow out before NSApp.hide so AppKit does
        // not record it for restoration if a non-activating HUD popup calls orderFront:.
        let native = main_window();
        if native != nil {
            let _: () = msg_send![native, orderOut: nil];
        }
    }
    cx.hide();
}

pub fn order_notification_front() {
    #[cfg(target_os = "macos")]
    unsafe {
        let notification = window_by_title(b"XCast Notification");
        if notification != nil {
            let _: () = msg_send![notification, orderFront: nil];
        }
    }
}

pub fn show(view: WindowHandle<Launcher>, cx: &mut App) {
    let _ = view.update(cx, |launcher, window, cx| {
        let focus = window.focused(cx).unwrap_or_else(|| {
            let input = if launcher.action_panel_open {
                &launcher.action_input
            } else {
                &launcher.input
            };
            input.read(cx).focus_handle(cx)
        });
        #[cfg(target_os = "macos")]
        unsafe {
            let native = main_window();
            if native != nil {
                let minimized: bool = msg_send![native, isMiniaturized];
                if minimized {
                    let _: () = msg_send![native, deminiaturize: nil];
                }
            }
        }
        cx.activate(true);
        window.activate_window();
        window.focus(&focus);
    });
}

pub fn install(view: WindowHandle<Launcher>, cx: &mut App) {
    #[cfg(target_os = "macos")]
    unsafe {
        let native = main_window();
        if native != nil {
            // GPUI omits this bit for titlebar: None, making miniaturize a no-op.
            native
                .setStyleMask_(native.styleMask() | NSWindowStyleMask::NSMiniaturizableWindowMask);
            // Changing the style recreates traffic lights over our custom search header.
            for kind in [
                NSWindowButton::NSWindowCloseButton,
                NSWindowButton::NSWindowMiniaturizeButton,
                NSWindowButton::NSWindowZoomButton,
            ] {
                let button = native.standardWindowButton_(kind);
                if button != nil {
                    let _: () = msg_send![button, setHidden: true];
                }
            }
        }
        install_activation_observer();
    }
    cx.bind_keys([
        KeyBinding::new("cmd-w", CloseWindow, None),
        KeyBinding::new("cmd-m", MinimizeWindow, None),
        KeyBinding::new("cmd-h", HideApplication, None),
        KeyBinding::new("cmd-q", Quit, None),
    ]);
    cx.on_action(|_: &Quit, cx| cx.quit());
    cx.on_action(|_: &CloseWindow, cx| cx.hide());
    cx.on_action(|_: &HideApplication, cx| cx.hide());
    cx.on_action(move |_: &MinimizeWindow, cx| {
        // Menu dispatch already borrows the window; update it after dispatch returns.
        cx.defer(move |cx| {
            let _ = view.update(cx, |_, window, _| window.minimize_window());
        });
    });
    cx.on_action(move |_: &ShowMainWindow, cx| cx.defer(move |cx| show(view, cx)));
    let _ = view.update(cx, |_, window, cx| {
        window.on_window_should_close(cx, |_, cx| {
            cx.hide();
            false
        });
    });
    cx.on_app_quit(move |cx| {
        let _ = view.update(cx, |launcher, _, _| {
            launcher
                .ai_generation
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            launcher
                .script_generation
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            launcher
                .file_generation
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            if let Some(control) = launcher.extension_control.take() {
                let _ = control.send(serde_json::json!({"type":"close"}));
            }
            for (_, control) in launcher.menu_controls.lock().unwrap().drain() {
                let _ = control.send(serde_json::json!({"type":"close"}));
            }
            launcher.menu_sessions.clear();
            launcher.ai_usage_tray = None;
            launcher.schedule_tray = None;
            launcher.settings_window = None;
            if let Some(handle) = launcher.dictation_stream.take() {
                handle.cancel();
            }
            launcher.clipboard_watcher.take();
            launcher.text_expander = Default::default();
            launcher.keep_awake.stop();
            launcher
                .window_pin_monitor_stop
                .store(true, std::sync::atomic::Ordering::Relaxed);
            if let Ok(mut pinned) = launcher.window_pinned.lock() {
                pinned.clear();
            }
            launcher.hotkeys.take();
        });
        // Allow extension close messages to flush before the native event loop ends.
        async {
            gpui::Timer::after(std::time::Duration::from_millis(300)).await;
        }
    })
    .detach();
    menus(cx);
}

#[cfg(target_os = "macos")]
unsafe fn is_window_titled(window: id, expected: &[u8]) -> bool {
    if window == nil {
        return false;
    }
    let title: id = msg_send![window, title];
    if title == nil {
        return false;
    }
    let text: *const std::ffi::c_char = msg_send![title, UTF8String];
    !text.is_null() && std::ffi::CStr::from_ptr(text).to_bytes() == expected
}

#[cfg(target_os = "macos")]
unsafe fn window_by_title(expected: &[u8]) -> id {
    let app = NSApplication::sharedApplication(nil);
    let windows: id = msg_send![app, windows];
    let count: usize = msg_send![windows, count];
    for index in 0..count {
        let window: id = msg_send![windows, objectAtIndex: index];
        if is_window_titled(window, expected) {
            return window;
        }
    }
    nil
}

#[cfg(target_os = "macos")]
unsafe fn main_window() -> id {
    window_by_title(b"XCast")
}

#[cfg(target_os = "macos")]
unsafe fn restore_main_window_if_no_normal_window_visible() {
    let app = NSApplication::sharedApplication(nil);
    let windows: id = msg_send![app, windows];
    let count: usize = msg_send![windows, count];
    let mut main = nil;
    for index in 0..count {
        let window: id = msg_send![windows, objectAtIndex: index];
        if is_window_titled(window, b"XCast") {
            main = window;
        }
        let visible: BOOL = msg_send![window, isVisible];
        if visible != YES {
            continue;
        }
        let level: isize = msg_send![window, level];
        // NSNormalWindowLevel is 0; ignore floating HUD popups so direct app
        // activation (Cmd+Tab / AppleScript activate) restores the ordered-out launcher.
        if level == 0 && !is_window_titled(window, b"XCast Notification") {
            return;
        }
    }
    if main != nil {
        let minimized: BOOL = msg_send![main, isMiniaturized];
        if minimized != YES {
            let _: () = msg_send![main, makeKeyAndOrderFront: nil];
        }
    }
}

#[cfg(target_os = "macos")]
unsafe fn install_activation_observer() {
    use objc::{
        declare::ClassDecl,
        runtime::{Class, Object, Sel},
    };
    use std::sync::Once;

    static INSTALL: Once = Once::new();
    INSTALL.call_once(|| {
        extern "C" fn did_become_active(_: &Object, _: Sel, _: id) {
            unsafe {
                restore_main_window_if_no_normal_window_visible();
            }
        }

        let cls: *const Class = if let Some(existing) = Class::get("XCastActivationObserver") {
            existing
        } else if let Some(mut decl) = ClassDecl::new("XCastActivationObserver", class!(NSObject)) {
            decl.add_method(
                sel!(applicationDidBecomeActive:),
                did_become_active as extern "C" fn(&Object, Sel, id),
            );
            decl.register()
        } else {
            return;
        };

        let observer: id = msg_send![cls, new];
        if observer == nil {
            return;
        }
        let center: id = msg_send![class!(NSNotificationCenter), defaultCenter];
        let app = NSApplication::sharedApplication(nil);
        let name = NSString::alloc(nil).init_str("NSApplicationDidBecomeActiveNotification");
        let _: () = msg_send![
            center,
            addObserver: observer
            selector: sel!(applicationDidBecomeActive:)
            name: name
            object: app
        ];
        let _: () = msg_send![name, release];
    });
}

pub fn reserved(key: &gpui::Keystroke) -> bool {
    key.modifiers.platform
        && !key.modifiers.shift
        && !key.modifiers.alt
        && !key.modifiers.control
        && matches!(key.key.as_str(), "w" | "m" | "h" | "q")
}

#[cfg(test)]
mod tests {
    #[test]
    fn lifecycle_shortcuts_take_precedence_over_extensions() {
        for key in ["cmd-w", "cmd-m", "cmd-h", "cmd-q"] {
            assert!(super::reserved(&gpui::Keystroke::parse(key).unwrap()));
        }
        for key in ["w", "cmd-shift-w", "cmd-alt-m", "cmd-comma", "ctrl-q"] {
            assert!(!super::reserved(&gpui::Keystroke::parse(key).unwrap()));
        }
    }

    #[test]
    fn launcher_height_keeps_top_edge_anchored_and_skips_subpixel_noops() {
        // Shrink from 520 to 68 -> top edge remains at y + h = 300 + 520 = 820.
        let compact = super::compute_top_anchored_frame(400.0, 300.0, 750.0, 520.0, 68.0).unwrap();
        assert_eq!(compact, (400.0, 752.0, 750.0, 68.0));
        assert_eq!(compact.1 + compact.3, 300.0 + 520.0);

        // Expand back from 68 to 520 -> restores exact original origin.
        let expanded =
            super::compute_top_anchored_frame(compact.0, compact.1, compact.2, compact.3, 520.0)
                .unwrap();
        assert_eq!(expanded, (400.0, 300.0, 750.0, 520.0));

        // Differences under 0.5 px are skipped as no-ops; invalid values are ignored.
        assert_eq!(
            super::compute_top_anchored_frame(400.0, 300.0, 750.0, 520.0, 520.49),
            None
        );
        assert_eq!(
            super::compute_top_anchored_frame(400.0, 300.0, 750.0, 520.0, 519.6),
            None
        );
        assert_eq!(
            super::compute_top_anchored_frame(400.0, 300.0, 750.0, 520.0, 0.0),
            None
        );
        assert_eq!(
            super::compute_top_anchored_frame(400.0, 300.0, 750.0, 520.0, f64::NAN),
            None
        );
    }
}
