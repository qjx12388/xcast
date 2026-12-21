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
use std::sync::{
    atomic::{AtomicI32, AtomicUsize, Ordering},
    Mutex,
};

static FRONTMOST_APP_PID: AtomicI32 = AtomicI32::new(0);
static LAST_EXTERNAL_APP_PID: AtomicI32 = AtomicI32::new(0);
static INACTIVE_HIDE_SUPPRESSIONS: AtomicUsize = AtomicUsize::new(0);
#[cfg(target_os = "macos")]
const WINDOW_GUIDES_TITLE: &[u8] = b"XCast Window Guides";

pub fn suppress_window_guides() -> crate::window_guides::WindowGuidesSuppressGuard {
    crate::window_guides::suppress()
}

pub fn start_main_window_drag() {
    #[cfg(target_os = "macos")]
    unsafe {
        let native = main_window();
        if native != nil {
            crate::window_guides::start_drag(native);
        }
    }
}

/// RAII scope preventing auto-hide on transient main-window deactivation.
pub struct InactiveHideScope<'a>(&'a AtomicUsize);

impl<'a> InactiveHideScope<'a> {
    fn new(counter: &'a AtomicUsize) -> Self {
        counter.fetch_add(1, Ordering::AcqRel);
        Self(counter)
    }
}

impl Drop for InactiveHideScope<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

pub type InactiveHideGuard = InactiveHideScope<'static>;

pub fn suppress_inactive_hide() -> InactiveHideGuard {
    InactiveHideScope::new(&INACTIVE_HIDE_SUPPRESSIONS)
}

pub fn is_inactive_hide_suppressed() -> bool {
    INACTIVE_HIDE_SUPPRESSIONS.load(Ordering::Acquire) > 0
}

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
#[derive(Debug, Clone, Copy, PartialEq)]
struct CompactYRestore {
    clamped_x: f64,
    clamped_y: f64,
    restore_y: f64,
}

#[cfg(target_os = "macos")]
static COMPACT_Y_RESTORE: Mutex<Option<CompactYRestore>> = Mutex::new(None);

#[allow(dead_code)]
fn compute_top_anchored_frame(
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    target_height: f64,
    visible_y_bounds: Option<(f64, f64)>,
    restore: &mut Option<CompactYRestore>,
) -> Option<(f64, f64, f64, f64)> {
    if !target_height.is_finite() || target_height <= 0.0 {
        return None;
    }
    if (height - target_height).abs() < 0.5 {
        return None;
    }

    let prev_restore = restore.take();
    let restoring = target_height < height
        && prev_restore.is_some_and(|r| {
            (x - r.clamped_x).abs() < 1.0 && (y - r.clamped_y).abs() < 1.0
        });
    let ideal_y = if restoring {
        prev_restore.unwrap().restore_y
    } else {
        y + height - target_height
    };

    let new_y = match visible_y_bounds {
        Some((vis_min_y, vis_max_y))
            if vis_min_y.is_finite() && vis_max_y.is_finite() && vis_max_y > vis_min_y =>
        {
            let max_y = vis_max_y - target_height;
            if max_y < vis_min_y {
                // Keep the search bar below the menu bar on ultra-short displays.
                max_y
            } else {
                let preferred_min_y = y
                    .min(vis_min_y + crate::window_guides::ZONE_EDGE_MARGIN_PX)
                    .max(vis_min_y);
                let min_y = preferred_min_y.min(max_y);
                ideal_y.clamp(min_y, max_y)
            }
        }
        _ => ideal_y,
    };

    if target_height > height && (new_y - ideal_y).abs() >= 0.5 {
        *restore = Some(CompactYRestore {
            clamped_x: x,
            clamped_y: new_y,
            restore_y: y,
        });
    }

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
        let mut screen: id = msg_send![native, screen];
        if screen == nil {
            screen = msg_send![class!(NSScreen), mainScreen];
        }
        let visible_y_bounds = if screen != nil {
            let vis: NSRect = msg_send![screen, visibleFrame];
            Some((vis.origin.y, vis.origin.y + vis.size.height))
        } else {
            None
        };
        let frame_update = {
            let mut restore = COMPACT_Y_RESTORE
                .lock()
                .unwrap_or_else(|err| err.into_inner());
            compute_top_anchored_frame(
                old_frame.origin.x,
                old_frame.origin.y,
                old_frame.size.width,
                old_frame.size.height,
                height_px,
                visible_y_bounds,
                &mut restore,
            )
        };
        let Some((x, new_y, width, new_height)) = frame_update else {
            return;
        };
        let new_frame = NSRect::new(NSPoint::new(x, new_y), NSSize::new(width, new_height));
        let _suppress = crate::window_guides::suppress();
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

fn filter_external_pid(raw_pid: i32, self_pid: u32) -> Option<u32> {
    let pid = u32::try_from(raw_pid).ok()?;
    (pid != 0 && pid != self_pid).then_some(pid)
}

fn record_frontmost_pid_into(
    frontmost: &AtomicI32,
    last_external: &AtomicI32,
    raw_pid: i32,
    self_pid: u32,
) {
    let clamped = raw_pid.max(0);
    frontmost.store(clamped, Ordering::Release);
    if let Some(external) = filter_external_pid(clamped, self_pid) {
        last_external.store(external as i32, Ordering::Release);
    }
}

fn clear_terminated_pid_in(frontmost: &AtomicI32, last_external: &AtomicI32, pid: i32) {
    if pid > 0 {
        let _ = frontmost.compare_exchange(pid, 0, Ordering::AcqRel, Ordering::Acquire);
        let _ = last_external.compare_exchange(pid, 0, Ordering::AcqRel, Ordering::Acquire);
    }
}

#[cfg(target_os = "macos")]
fn record_frontmost_pid(raw_pid: i32) {
    record_frontmost_pid_into(
        &FRONTMOST_APP_PID,
        &LAST_EXTERNAL_APP_PID,
        raw_pid,
        std::process::id(),
    );
}

#[cfg(target_os = "macos")]
fn clear_terminated_pid(pid: i32) {
    clear_terminated_pid_in(&FRONTMOST_APP_PID, &LAST_EXTERNAL_APP_PID, pid);
}

#[cfg(target_os = "macos")]
unsafe fn query_frontmost_pid_uncached() -> i32 {
    let workspace: id = msg_send![class!(NSWorkspace), sharedWorkspace];
    if workspace == nil {
        return 0;
    }
    let app: id = msg_send![workspace, frontmostApplication];
    if app == nil {
        return 0;
    }
    let pid: i32 = msg_send![app, processIdentifier];
    pid.max(0)
}

#[cfg(target_os = "macos")]
unsafe fn notification_app_pid(notification: id) -> Option<i32> {
    if notification == nil {
        return None;
    }
    let user_info: id = msg_send![notification, userInfo];
    if user_info == nil {
        return None;
    }
    let key = NSString::alloc(nil).init_str("NSWorkspaceApplicationKey");
    let app: id = msg_send![user_info, objectForKey: key];
    let _: () = msg_send![key, release];
    if app == nil {
        return None;
    }
    let pid: i32 = msg_send![app, processIdentifier];
    Some(pid)
}

/// Ensures the one-time `NSWorkspaceDidActivateApplicationNotification` observer
/// is installed and seeded so `frontmost_app_pid()` can read an `AtomicI32` with zero IPC.
pub fn ensure_frontmost_observer() {
    #[cfg(target_os = "macos")]
    unsafe {
        use objc::{
            declare::ClassDecl,
            runtime::{Class, Object, Sel},
        };
        use std::sync::Once;

        static INSTALL: Once = Once::new();
        INSTALL.call_once(|| {
            extern "C" fn workspace_did_activate(_: &Object, _: Sel, notification: id) {
                unsafe {
                    let pid = notification_app_pid(notification)
                        .unwrap_or_else(|| query_frontmost_pid_uncached());
                    record_frontmost_pid(pid);
                }
            }

            extern "C" fn workspace_did_terminate(_: &Object, _: Sel, notification: id) {
                unsafe {
                    if let Some(pid) = notification_app_pid(notification) {
                        clear_terminated_pid(pid);
                    }
                }
            }

            let cls: *const Class = if let Some(existing) = Class::get("XCastFrontmostAppObserver")
            {
                existing
            } else if let Some(mut decl) =
                ClassDecl::new("XCastFrontmostAppObserver", class!(NSObject))
            {
                decl.add_method(
                    sel!(workspaceDidActivateApplication:),
                    workspace_did_activate as extern "C" fn(&Object, Sel, id),
                );
                decl.add_method(
                    sel!(workspaceDidTerminateApplication:),
                    workspace_did_terminate as extern "C" fn(&Object, Sel, id),
                );
                decl.register()
            } else {
                record_frontmost_pid(query_frontmost_pid_uncached());
                return;
            };

            let observer: id = msg_send![cls, new];
            let workspace: id = msg_send![class!(NSWorkspace), sharedWorkspace];
            if observer != nil && workspace != nil {
                let center: id = msg_send![workspace, notificationCenter];
                if center != nil {
                    let activate_name = NSString::alloc(nil)
                        .init_str("NSWorkspaceDidActivateApplicationNotification");
                    let _: () = msg_send![
                        center,
                        addObserver: observer
                        selector: sel!(workspaceDidActivateApplication:)
                        name: activate_name
                        object: nil
                    ];
                    let _: () = msg_send![activate_name, release];

                    let terminate_name = NSString::alloc(nil)
                        .init_str("NSWorkspaceDidTerminateApplicationNotification");
                    let _: () = msg_send![
                        center,
                        addObserver: observer
                        selector: sel!(workspaceDidTerminateApplication:)
                        name: terminate_name
                        object: nil
                    ];
                    let _: () = msg_send![terminate_name, release];
                }
            }
            // Seed once after subscribing so no activation between seed and subscribe is lost.
            record_frontmost_pid(query_frontmost_pid_uncached());
        });
    }
}

pub fn frontmost_app_pid() -> Option<u32> {
    #[cfg(target_os = "macos")]
    {
        ensure_frontmost_observer();
        filter_external_pid(FRONTMOST_APP_PID.load(Ordering::Acquire), std::process::id())
    }
    #[cfg(not(target_os = "macos"))]
    {
        None
    }
}

/// Returns the most recently observed non-XCast frontmost application PID without IPC.
/// Remains available even while XCast itself is active, until that app terminates.
pub fn last_external_app_pid() -> Option<u32> {
    #[cfg(target_os = "macos")]
    {
        ensure_frontmost_observer();
        filter_external_pid(
            LAST_EXTERNAL_APP_PID.load(Ordering::Acquire),
            std::process::id(),
        )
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
        crate::window_guides::hide();
        let native = main_window();
        if native != nil {
            let _: () = msg_send![native, orderOut: nil];
        }
    }
    cx.hide();
}

pub fn has_blocking_auxiliary_window() -> bool {
    #[cfg(target_os = "macos")]
    unsafe {
        let app = NSApplication::sharedApplication(nil);
        let modal: id = msg_send![app, modalWindow];
        if modal != nil {
            return true;
        }
        let key_window: id = msg_send![app, keyWindow];
        if is_window_titled(key_window, b"XCast Notification") {
            return true;
        }
        let windows: id = msg_send![app, windows];
        let count: usize = msg_send![windows, count];
        for idx in 0..count {
            let win: id = msg_send![windows, objectAtIndex: idx];
            let sheet: id = msg_send![win, attachedSheet];
            if sheet != nil {
                return true;
            }
            let visible: BOOL = msg_send![win, isVisible];
            if visible == YES {
                let is_save_panel: BOOL = msg_send![win, isKindOfClass: class!(NSSavePanel)];
                if is_save_panel == YES {
                    return true;
                }
            }
        }
        false
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

pub fn hide_main_window_if_inactive() {
    #[cfg(target_os = "macos")]
    unsafe {
        let app = NSApplication::sharedApplication(nil);
        let hidden: BOOL = msg_send![app, isHidden];
        if hidden == YES {
            return;
        }
        let native = main_window();
        if native == nil {
            return;
        }
        let is_key: BOOL = msg_send![native, isKeyWindow];
        let visible: BOOL = msg_send![native, isVisible];
        let minimized: BOOL = msg_send![native, isMiniaturized];
        // Re-check live AppKit state because GPUI dispatches deactivation async.
        if is_key != YES && visible == YES && minimized != YES {
            crate::window_guides::hide();
            let _: () = msg_send![native, orderOut: nil];
        }
    }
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
            crate::window_guides::install(native);
        }
        ensure_frontmost_observer();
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
        // NSNormalWindowLevel is 0; ignore floating HUD popups and guide overlay so direct
        // app activation (Cmd+Tab / AppleScript activate) restores the ordered-out launcher.
        if level == 0
            && !is_window_titled(window, b"XCast Notification")
            && !is_window_titled(window, WINDOW_GUIDES_TITLE)
        {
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
                record_frontmost_pid(std::process::id() as i32);
                restore_main_window_if_no_normal_window_visible();
            }
        }

        extern "C" fn did_resign_active(_: &Object, _: Sel, _: id) {
            unsafe {
                let pid = query_frontmost_pid_uncached();
                if pid != 0 {
                    record_frontmost_pid(pid);
                }
            }
        }

        let cls: *const Class = if let Some(existing) = Class::get("XCastActivationObserver") {
            existing
        } else if let Some(mut decl) = ClassDecl::new("XCastActivationObserver", class!(NSObject)) {
            decl.add_method(
                sel!(applicationDidBecomeActive:),
                did_become_active as extern "C" fn(&Object, Sel, id),
            );
            decl.add_method(
                sel!(applicationDidResignActive:),
                did_resign_active as extern "C" fn(&Object, Sel, id),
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
        let resign_name = NSString::alloc(nil).init_str("NSApplicationDidResignActiveNotification");
        let _: () = msg_send![
            center,
            addObserver: observer
            selector: sel!(applicationDidResignActive:)
            name: resign_name
            object: app
        ];
        let _: () = msg_send![resign_name, release];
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
    fn frontmost_pid_filtering_and_tracking_handle_self_activation_and_termination() {
        let self_pid = std::process::id();
        assert_eq!(super::filter_external_pid(0, self_pid), None);
        assert_eq!(super::filter_external_pid(-1, self_pid), None);
        assert_eq!(super::filter_external_pid(self_pid as i32, self_pid), None);
        let other_pid = if self_pid == 4242 { 4243 } else { 4242 };
        assert_eq!(
            super::filter_external_pid(other_pid as i32, self_pid),
            Some(other_pid)
        );

        // Record an external app, then XCast activating, then external app terminating.
        let frontmost = super::AtomicI32::new(0);
        let last_external = super::AtomicI32::new(0);
        super::record_frontmost_pid_into(&frontmost, &last_external, other_pid as i32, self_pid);
        assert_eq!(
            super::filter_external_pid(frontmost.load(super::Ordering::Acquire), self_pid),
            Some(other_pid)
        );
        assert_eq!(
            super::filter_external_pid(last_external.load(super::Ordering::Acquire), self_pid),
            Some(other_pid)
        );

        super::record_frontmost_pid_into(&frontmost, &last_external, self_pid as i32, self_pid);
        assert_eq!(
            super::filter_external_pid(frontmost.load(super::Ordering::Acquire), self_pid),
            None
        );
        assert_eq!(
            super::filter_external_pid(last_external.load(super::Ordering::Acquire), self_pid),
            Some(other_pid)
        );

        super::clear_terminated_pid_in(&frontmost, &last_external, other_pid as i32);
        assert_eq!(
            super::filter_external_pid(last_external.load(super::Ordering::Acquire), self_pid),
            None
        );
    }

    #[test]
    fn launcher_height_keeps_top_edge_anchored_and_skips_subpixel_noops() {
        let visible = Some((46.0, 1410.0));
        let mut restore = None;

        // Shrink from 520 to 68 -> top edge remains at y + h = 300 + 520 = 820.
        let compact =
            super::compute_top_anchored_frame(400.0, 300.0, 750.0, 520.0, 68.0, visible, &mut restore)
                .unwrap();
        assert_eq!(compact, (400.0, 752.0, 750.0, 68.0));
        assert_eq!(compact.1 + compact.3, 300.0 + 520.0);
        assert_eq!(restore, None);

        // Expand back from 68 to 520 -> restores exact original origin.
        let expanded = super::compute_top_anchored_frame(
            compact.0,
            compact.1,
            compact.2,
            compact.3,
            520.0,
            visible,
            &mut restore,
        )
        .unwrap();
        assert_eq!(expanded, (400.0, 300.0, 750.0, 520.0));
        assert_eq!(restore, None);

        // Differences under 0.5 px are skipped as no-ops; invalid values are ignored.
        assert_eq!(
            super::compute_top_anchored_frame(400.0, 300.0, 750.0, 520.0, 520.49, visible, &mut restore),
            None
        );
        assert_eq!(
            super::compute_top_anchored_frame(400.0, 300.0, 750.0, 520.0, 519.6, visible, &mut restore),
            None
        );
        assert_eq!(
            super::compute_top_anchored_frame(400.0, 300.0, 750.0, 520.0, 0.0, visible, &mut restore),
            None
        );
        assert_eq!(
            super::compute_top_anchored_frame(400.0, 300.0, 750.0, 520.0, f64::NAN, visible, &mut restore),
            None
        );
    }

    #[test]
    fn launcher_height_clamps_compact_expand_and_restores_bottom_anchor() {
        let visible = Some((46.0, 1410.0));

        // Bottom-snapped (y=70, 24 px above Dock) expands upward and keeps 24 px bottom margin.
        let mut restore = None;
        let expanded =
            super::compute_top_anchored_frame(905.0, 70.0, 750.0, 68.0, 520.0, visible, &mut restore)
                .unwrap();
        assert_eq!(expanded, (905.0, 70.0, 750.0, 520.0));
        assert!(restore.is_some());

        // Repeated no-op render call at target height must preserve restore anchor.
        assert_eq!(
            super::compute_top_anchored_frame(905.0, 70.0, 750.0, 520.0, 520.0, visible, &mut restore),
            None
        );
        assert!(restore.is_some());

        let collapsed =
            super::compute_top_anchored_frame(905.0, 70.0, 750.0, 520.0, 68.0, visible, &mut restore)
                .unwrap();
        assert_eq!(collapsed, (905.0, 70.0, 750.0, 68.0));
        assert_eq!(restore, None);

        // Lower-Middle snapped (y=382) clamps expansion to y=70 and restores y=382 on collapse.
        let expanded =
            super::compute_top_anchored_frame(905.0, 382.0, 750.0, 68.0, 520.0, visible, &mut restore)
                .unwrap();
        assert_eq!(expanded, (905.0, 70.0, 750.0, 520.0));
        let collapsed =
            super::compute_top_anchored_frame(905.0, 70.0, 750.0, 520.0, 68.0, visible, &mut restore)
                .unwrap();
        assert_eq!(collapsed, (905.0, 382.0, 750.0, 68.0));
        assert_eq!(restore, None);

        // Dragging the expanded window (>= 1 px) invalidates restore and anchors to new top edge.
        let expanded =
            super::compute_top_anchored_frame(905.0, 70.0, 750.0, 68.0, 520.0, visible, &mut restore)
                .unwrap();
        assert_eq!(expanded, (905.0, 70.0, 750.0, 520.0));
        let collapsed =
            super::compute_top_anchored_frame(24.0, 836.0, 750.0, 520.0, 68.0, visible, &mut restore)
                .unwrap();
        assert_eq!(collapsed, (24.0, 1288.0, 750.0, 68.0));
        assert_eq!(restore, None);

        // Free-placed near Dock (y=50, 4 px above Dock) keeps 4 px gap on expand and collapse.
        let expanded =
            super::compute_top_anchored_frame(905.0, 50.0, 750.0, 68.0, 520.0, visible, &mut restore)
                .unwrap();
        assert_eq!(expanded, (905.0, 50.0, 750.0, 520.0));
        let collapsed =
            super::compute_top_anchored_frame(905.0, 50.0, 750.0, 520.0, 68.0, visible, &mut restore)
                .unwrap();
        assert_eq!(collapsed, (905.0, 50.0, 750.0, 68.0));

        // Ultra-short display pins top edge to vis_max_y (446.0).
        let short_visible = Some((46.0, 446.0));
        let expanded = super::compute_top_anchored_frame(
            905.0,
            70.0,
            750.0,
            68.0,
            520.0,
            short_visible,
            &mut restore,
        )
        .unwrap();
        assert_eq!(expanded, (905.0, -74.0, 750.0, 520.0));
        assert_eq!(expanded.1 + expanded.3, 446.0);
    }

    #[test]
    fn inactive_hide_scope_tracks_nesting_and_unwinds_on_panic() {
        let counter = super::AtomicUsize::new(0);
        assert_eq!(counter.load(super::Ordering::Acquire), 0);

        {
            let _outer = super::InactiveHideScope::new(&counter);
            assert_eq!(counter.load(super::Ordering::Acquire), 1);
            {
                let _inner = super::InactiveHideScope::new(&counter);
                assert_eq!(counter.load(super::Ordering::Acquire), 2);
            }
            assert_eq!(counter.load(super::Ordering::Acquire), 1);

            let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let _panic_scope = super::InactiveHideScope::new(&counter);
                assert_eq!(counter.load(super::Ordering::Acquire), 2);
                panic!("unwind check");
            }));
            assert!(panicked.is_err());
            assert_eq!(counter.load(super::Ordering::Acquire), 1);
        }

        assert_eq!(counter.load(super::Ordering::Acquire), 0);
    }
}
