//! Optional OS system tray integration for keeping `xcast-launcher` accessible
//! in the background. Fails open with an explicit `TrayStatus` if no tray host
//! or desktop watcher is available.
use std::{
    path::Path,
    sync::mpsc::{sync_channel, Receiver},
};

const TRAY_QUEUE_CAPACITY: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayCommand {
    Show,
    Quit,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayStatus {
    pub active: bool,
    pub note: String,
}

pub struct Tray {
    #[cfg(target_os = "linux")]
    _dbus: zbus::blocking::Connection,
    #[cfg(target_os = "windows")]
    _inner: windows::WindowsTray,
}

pub fn start(data_dir: &Path) -> (Option<Tray>, Receiver<TrayCommand>, TrayStatus) {
    let (tx, rx) = sync_channel(TRAY_QUEUE_CAPACITY);
    #[cfg(target_os = "linux")]
    {
        match linux::start_tray(data_dir, tx) {
            Ok(conn) => (
                Some(Tray { _dbus: conn }),
                rx,
                TrayStatus {
                    active: true,
                    note: String::new(),
                },
            ),
            Err(note) => (
                None,
                rx,
                TrayStatus {
                    active: false,
                    note,
                },
            ),
        }
    }
    #[cfg(target_os = "windows")]
    {
        let _ = data_dir;
        match windows::start_tray(tx) {
            Ok(inner) => (
                Some(Tray { _inner: inner }),
                rx,
                TrayStatus {
                    active: true,
                    note: String::new(),
                },
            ),
            Err(note) => (
                None,
                rx,
                TrayStatus {
                    active: false,
                    note,
                },
            ),
        }
    }
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    {
        let _ = (data_dir, tx);
        (
            None,
            rx,
            TrayStatus {
                active: false,
                note: String::new(),
            },
        )
    }
}

#[cfg(any(target_os = "linux", test))]
fn bounded_setup<T: Send + 'static>(
    timeout: std::time::Duration,
    setup: impl FnOnce() -> anyhow::Result<T> + Send + 'static,
) -> std::result::Result<T, String> {
    let (result_tx, result_rx) = sync_channel::<std::result::Result<T, String>>(1);
    std::thread::spawn(move || {
        let _ = result_tx.send(setup().map_err(|error| format!("{error:#}")));
    });
    match result_rx.recv_timeout(timeout) {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(error)) => Err(error),
        Err(_) => Err("Tray setup timed out".into()),
    }
}

#[cfg(any(target_os = "linux", test))]
pub(crate) fn item_bus_name(pid: u32, data_dir: &Path) -> String {
    format!(
        "org.kde.StatusNotifierItem-{pid}-{}",
        crate::instance::profile_id(data_dir)
    )
}

#[cfg(target_os = "linux")]
mod linux {
    use super::{bounded_setup, item_bus_name, TrayCommand};
    use anyhow::{Context, Result};
    use std::{path::Path, sync::mpsc::SyncSender, time::Duration};

    const ITEM_OBJECT_PATH: &str = "/StatusNotifierItem";
    const TRAY_SETUP_TIMEOUT: Duration = Duration::from_secs(2);

    struct StatusNotifierItem {
        commands: SyncSender<TrayCommand>,
    }

    #[zbus::interface(name = "org.kde.StatusNotifierItem")]
    impl StatusNotifierItem {
        #[zbus(property)]
        fn category(&self) -> String {
            "ApplicationStatus".into()
        }

        #[zbus(property)]
        fn id(&self) -> String {
            "cc.corrin.xcast".into()
        }

        #[zbus(property)]
        fn title(&self) -> String {
            "XCast".into()
        }

        #[zbus(property)]
        fn status(&self) -> String {
            "Active".into()
        }

        #[zbus(property)]
        fn icon_name(&self) -> String {
            "cc.corrin.xcast".into()
        }

        #[zbus(property)]
        fn item_is_menu(&self) -> bool {
            false
        }

        fn activate(&self, _x: i32, _y: i32) {
            let _ = self.commands.try_send(TrayCommand::Show);
        }

        fn secondary_activate(&self, _x: i32, _y: i32) {
            let _ = self.commands.try_send(TrayCommand::Show);
        }

        fn context_menu(&self, _x: i32, _y: i32) {
            let _ = self.commands.try_send(TrayCommand::Show);
        }

        fn scroll(&self, _delta: i32, _orientation: &str) {}
    }

    pub(super) fn start_tray(
        data_dir: &Path,
        commands: SyncSender<TrayCommand>,
    ) -> std::result::Result<zbus::blocking::Connection, String> {
        let name = item_bus_name(std::process::id(), data_dir);
        bounded_setup(TRAY_SETUP_TIMEOUT, move || register_sni(&name, commands)).map_err(|_| {
            // Do not surface noisy D-Bus traces in the footer on bus-less/Xvfb environments.
            "Tray watcher unavailable".to_owned()
        })
    }

    fn register_sni(
        name: &str,
        commands: SyncSender<TrayCommand>,
    ) -> Result<zbus::blocking::Connection> {
        let connection = zbus::blocking::connection::Builder::session()?
            .serve_at(ITEM_OBJECT_PATH, StatusNotifierItem { commands })?
            .build()
            .context("Connect to session D-Bus")?;
        connection
            .request_name(name)
            .context("Request StatusNotifierItem bus name")?;
        let watcher = zbus::blocking::Proxy::new(
            &connection,
            "org.kde.StatusNotifierWatcher",
            "/StatusNotifierWatcher",
            "org.kde.StatusNotifierWatcher",
        )
        .context("Create StatusNotifierWatcher proxy")?;
        let _: () = watcher
            .call("RegisterStatusNotifierItem", &(name,))
            .context("Register StatusNotifierItem")?;
        Ok(connection)
    }
}

#[cfg(target_os = "windows")]
mod windows {
    use super::TrayCommand;
    use std::{
        ffi::c_void,
        ptr::{null, null_mut},
        sync::{
            mpsc::{sync_channel, SyncSender},
            Mutex, OnceLock,
        },
        thread::{self, JoinHandle},
        time::Duration,
    };
    use windows_sys::{
        core::PCWSTR,
        Win32::{
            Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM},
            UI::{
                Shell::{
                    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE,
                    NOTIFYICONDATAW,
                },
                WindowsAndMessaging::{
                    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu,
                    DestroyWindow, DispatchMessageW, GetCursorPos, GetMessageW, LoadIconW,
                    PostMessageW, PostQuitMessage, SetForegroundWindow, TrackPopupMenu, HCURSOR,
                    HICON, IDI_APPLICATION, MF_SEPARATOR, MF_STRING, MSG, TPM_NONOTIFY,
                    TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_APP, WM_CONTEXTMENU, WM_DESTROY,
                    WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_RBUTTONUP, WNDPROC,
                },
            },
        },
    };

    // Mirrors Win32 `WNDCLASSW` without enabling `windows-sys`'s `Win32_Graphics_Gdi`
    // feature (which gates `WNDCLASSW` and `RegisterClassW` solely for `HBRUSH`).
    #[repr(C)]
    struct TrayWndClassW {
        style: u32,
        lpfn_wnd_proc: WNDPROC,
        cb_cls_extra: i32,
        cb_wnd_extra: i32,
        h_instance: HINSTANCE,
        h_icon: HICON,
        h_cursor: HCURSOR,
        hbr_background: *mut c_void,
        lpsz_menu_name: PCWSTR,
        lpsz_class_name: PCWSTR,
    }

    #[link(name = "user32")]
    extern "system" {
        fn RegisterClassW(lpwndclass: *const TrayWndClassW) -> u16;
    }

    const WM_TRAY_CALLBACK: u32 = WM_APP + 1;
    const WM_TRAY_SHUTDOWN: u32 = WM_APP + 2;
    const TRAY_ICON_ID: u32 = 1;
    const MENU_SHOW: usize = 1;
    const MENU_QUIT: usize = 2;

    static TRAY_SENDER: OnceLock<Mutex<Option<SyncSender<TrayCommand>>>> = OnceLock::new();

    fn sender_slot() -> &'static Mutex<Option<SyncSender<TrayCommand>>> {
        TRAY_SENDER.get_or_init(|| Mutex::new(None))
    }

    pub(super) struct WindowsTray {
        hwnd: isize,
        worker: Option<JoinHandle<()>>,
    }

    impl Drop for WindowsTray {
        fn drop(&mut self) {
            if let Ok(mut slot) = sender_slot().lock() {
                *slot = None;
            }
            if self.hwnd != 0 {
                // SAFETY: `self.hwnd` was created on `self.worker` and handles `WM_TRAY_SHUTDOWN`
                // by removing the icon, destroying the window, and ending its message loop.
                unsafe {
                    PostMessageW(self.hwnd as HWND, WM_TRAY_SHUTDOWN, 0, 0);
                }
            }
            if let Some(worker) = self.worker.take() {
                let _ = worker.join();
            }
        }
    }

    fn wide(value: &str) -> Vec<u16> {
        value.encode_utf16().chain(Some(0)).collect()
    }

    fn emit(command: TrayCommand) {
        if let Ok(slot) = sender_slot().lock() {
            if let Some(sender) = slot.as_ref() {
                let _ = sender.try_send(command);
            }
        }
    }

    unsafe fn notify_data(hwnd: HWND, with_details: bool) -> NOTIFYICONDATAW {
        let mut data: NOTIFYICONDATAW = std::mem::zeroed();
        data.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        data.hWnd = hwnd;
        data.uID = TRAY_ICON_ID;
        if with_details {
            data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
            data.uCallbackMessage = WM_TRAY_CALLBACK;
            data.hIcon = LoadIconW(null_mut(), IDI_APPLICATION);
            let tip = wide("XCast");
            let count = tip.len().min(data.szTip.len());
            data.szTip[..count].copy_from_slice(&tip[..count]);
        }
        data
    }

    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_TRAY_CALLBACK => {
                let event = lparam as u32;
                if matches!(event, WM_LBUTTONUP | WM_LBUTTONDBLCLK) {
                    emit(TrayCommand::Show);
                } else if matches!(event, WM_RBUTTONUP | WM_CONTEXTMENU) {
                    let menu = CreatePopupMenu();
                    if !menu.is_null() {
                        let show_label = wide("Show XCast");
                        let quit_label = wide("Quit XCast");
                        AppendMenuW(menu, MF_STRING, MENU_SHOW, show_label.as_ptr());
                        AppendMenuW(menu, MF_SEPARATOR, 0, null());
                        AppendMenuW(menu, MF_STRING, MENU_QUIT, quit_label.as_ptr());
                        let mut pt = POINT { x: 0, y: 0 };
                        GetCursorPos(&mut pt);
                        SetForegroundWindow(hwnd);
                        let chosen = TrackPopupMenu(
                            menu,
                            TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY,
                            pt.x,
                            pt.y,
                            0,
                            hwnd,
                            null(),
                        );
                        DestroyMenu(menu);
                        if chosen as usize == MENU_SHOW {
                            emit(TrayCommand::Show);
                        } else if chosen as usize == MENU_QUIT {
                            emit(TrayCommand::Quit);
                        }
                    }
                }
                0
            }
            WM_TRAY_SHUTDOWN => {
                let nid = notify_data(hwnd, false);
                Shell_NotifyIconW(NIM_DELETE, &nid);
                DestroyWindow(hwnd);
                0
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }

    pub(super) fn start_tray(
        commands: SyncSender<TrayCommand>,
    ) -> std::result::Result<WindowsTray, String> {
        {
            let mut slot = sender_slot()
                .lock()
                .map_err(|_| "Tray lock poisoned".to_owned())?;
            *slot = Some(commands);
        }
        let (ready_tx, ready_rx) = sync_channel::<std::result::Result<isize, String>>(1);
        let worker = thread::spawn(move || {
            let class_name = wide("XCastTrayMessageWindow");
            // SAFETY: all pointers outlive the Win32 calls on this dedicated message-loop thread.
            unsafe {
                let wc = TrayWndClassW {
                    style: 0,
                    lpfn_wnd_proc: Some(wnd_proc),
                    cb_cls_extra: 0,
                    cb_wnd_extra: 0,
                    h_instance: null_mut(),
                    h_icon: null_mut(),
                    h_cursor: null_mut(),
                    hbr_background: null_mut(),
                    lpsz_menu_name: null(),
                    lpsz_class_name: class_name.as_ptr(),
                };
                let _ = RegisterClassW(&wc);
                let hwnd = CreateWindowExW(
                    0,
                    class_name.as_ptr(),
                    class_name.as_ptr(),
                    0,
                    0,
                    0,
                    0,
                    0,
                    null_mut(),
                    null_mut(),
                    null_mut(),
                    null(),
                );
                if hwnd.is_null() {
                    let _ = ready_tx.send(Err("Tray window unavailable".into()));
                    return;
                }
                let nid = notify_data(hwnd, true);
                if Shell_NotifyIconW(NIM_ADD, &nid) == 0 {
                    DestroyWindow(hwnd);
                    let _ = ready_tx.send(Err("Tray icon registration failed".into()));
                    return;
                }
                let _ = ready_tx.send(Ok(hwnd as isize));
                let mut msg: MSG = std::mem::zeroed();
                while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                    DispatchMessageW(&msg);
                }
            }
        });
        match ready_rx.recv_timeout(Duration::from_secs(2)) {
            Ok(Ok(hwnd)) => Ok(WindowsTray {
                hwnd,
                worker: Some(worker),
            }),
            Ok(Err(error)) => {
                if let Ok(mut slot) = sender_slot().lock() {
                    *slot = None;
                }
                let _ = worker.join();
                Err(error)
            }
            Err(_) => {
                if let Ok(mut slot) = sender_slot().lock() {
                    *slot = None;
                }
                Err("Tray setup timed out".into())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn tray_bus_name_is_valid_and_profile_specific() {
        let first = tempfile::tempdir().unwrap();
        let second = tempfile::tempdir().unwrap();
        let a = item_bus_name(42, first.path());
        let b = item_bus_name(42, second.path());
        assert!(a.starts_with("org.kde.StatusNotifierItem-42-"));
        assert_ne!(a, b);
        assert!(a.split('.').all(|part| {
            !part.is_empty()
                && !part.as_bytes()[0].is_ascii_digit()
                && part
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
        }));
    }

    #[test]
    fn bounded_setup_times_out_and_surfaces_errors_without_blocking() {
        let started = Instant::now();
        let timed_out: std::result::Result<(), String> =
            bounded_setup(Duration::from_millis(50), || {
                std::thread::sleep(Duration::from_secs(5));
                Ok(())
            });
        assert_eq!(timed_out.unwrap_err(), "Tray setup timed out");
        assert!(started.elapsed() < Duration::from_secs(1));

        let failed: std::result::Result<(), String> =
            bounded_setup(Duration::from_secs(1), || anyhow::bail!("no watcher"));
        assert!(failed.unwrap_err().contains("no watcher"));

        let ok = bounded_setup(Duration::from_secs(1), || Ok(7usize)).unwrap();
        assert_eq!(ok, 7);
    }

    #[test]
    fn start_never_panics_in_headless_test_environment() {
        let dir = tempfile::tempdir().unwrap();
        let (_tray, _rx, status) = start(dir.path());
        if !status.active {
            // macOS leaves note empty; Linux reports unavailability gracefully.
            assert!(cfg!(target_os = "macos") || !status.note.is_empty());
        }
    }
}
