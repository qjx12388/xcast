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
    base::{id, nil},
};
use gpui::{actions, App, Focusable, KeyBinding, Menu, MenuItem, SystemMenuType, WindowHandle};
#[cfg(target_os = "macos")]
use objc::{msg_send, sel, sel_impl};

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
            launcher.settings_window = None;
            launcher.clipboard_watcher.take();
            launcher.text_expander = Default::default();
            launcher.keep_awake.stop();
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
unsafe fn main_window() -> id {
    let app = NSApplication::sharedApplication(nil);
    let windows: id = msg_send![app, windows];
    let count: usize = msg_send![windows, count];
    for index in 0..count {
        let window: id = msg_send![windows, objectAtIndex: index];
        let title: id = msg_send![window, title];
        let text: *const std::ffi::c_char = msg_send![title, UTF8String];
        if !text.is_null() && std::ffi::CStr::from_ptr(text).to_bytes() == b"XCast" {
            return window;
        }
    }
    nil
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
}
