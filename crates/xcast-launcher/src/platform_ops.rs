//! Cross-platform local OS adapters for `xcast-launcher` (macOS, Linux X11/Wayland, Windows).
use anyhow::{bail, ensure, Context, Result};
use std::{
    collections::{HashSet, VecDeque},
    fs,
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant, UNIX_EPOCH},
};
pub use xcast_core::{
    auto_quit::is_protected_app,
    focus::{evaluate_app, FocusRuleSet, FocusSession},
    window_layouts::{
        capture_layout, compute_grid_cell_target, compute_preset_target, is_xcast_self_window,
        list_active_displays, list_tileable_app_groups, parse_display_move_query,
        plan_app_window_tiling, plan_layout_apply, plan_move_tiled_windows_to_display,
        resolve_desktop_index, usable_active_desktops, AppMatch, AppTileAssignment, AppTileLayout,
        DesktopInfo, DisplayMoveDirection, GridCellSpec, PinnedTileState, PinnedTileWindow,
        SavedBounds, TileScope, UndoSnapshot, WindowGaps, WindowInfo, WindowLayout, WindowPreset,
        WindowRect, WindowUndoHistory,
    },
};

const MAX_FILE_SEARCH_DEPTH: usize = 4;
const MAX_FILE_SEARCH_VISITED: usize = 3_500;
const MAX_COMMAND_OUTPUT_BYTES: usize = 256 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SystemCommandSpec {
    pub id: &'static str,
    pub title: &'static str,
    pub subtitle: &'static str,
    pub destructive: bool,
    pub capability_note: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalFileEntry {
    pub path: PathBuf,
    pub name: String,
    pub parent: String,
    pub modified_unix: i64,
    pub is_dir: bool,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunTarget {
    LocalPath(PathBuf),
    WebUrl(String),
    ShellCommand(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunCommandOutput {
    pub exit_code: i32,
    pub stdout: String,
    pub stderr: String,
    pub truncated: bool,
    pub timed_out: bool,
}

pub fn open_game_uri(uri: &str) -> Result<()> {
    xcast_core::games::validate_game_launch_uri(uri)?;
    open_target_raw(uri, "Game launcher could not open game URI")
}

pub fn open_web_url(url: &str) -> Result<()> {
    ensure!(
        url.starts_with("https://") || url.starts_with("http://"),
        "Only http:// and https:// URLs can be opened"
    );
    ensure!(
        !url.chars().any(|c| c.is_whitespace() || c.is_control()),
        "URL contains invalid whitespace or control characters"
    );
    open_target_raw(url, "Browser could not open URL")
}

pub fn open_local_path(path: &Path) -> Result<()> {
    let raw = path.to_str().context("Path is not valid UTF-8")?;
    ensure!(!raw.contains('\0') && path.exists(), "Target path does not exist");
    open_target_raw(raw, "OS could not open target path")
}

pub fn reveal_in_file_manager(path: &Path) -> Result<()> {
    let raw = path.to_str().context("Path is not valid UTF-8")?;
    ensure!(!raw.contains('\0') && path.exists(), "Target path does not exist");
    #[cfg(target_os = "macos")]
    {
        let status = Command::new("/usr/bin/open")
            .args(["-R", raw])
            .status()
            .context("Reveal item in Finder")?;
        ensure!(status.success(), "Finder could not reveal item");
        return Ok(());
    }
    #[cfg(target_os = "linux")]
    {
        let dir = if path.is_dir() {
            path
        } else {
            path.parent().unwrap_or(path)
        };
        let status = Command::new("xdg-open")
            .arg(dir)
            .status()
            .context("Reveal item in file manager")?;
        ensure!(status.success(), "File manager could not open parent folder");
        return Ok(());
    }
    #[cfg(target_os = "windows")]
    {
        let arg = if path.is_dir() {
            raw.to_owned()
        } else {
            format!("/select,{raw}")
        };
        Command::new("explorer.exe")
            .arg(arg)
            .spawn()
            .context("Reveal item in Explorer")?;
        return Ok(());
    }
    #[allow(unreachable_code)]
    Ok(())
}

fn open_target_raw(target: &str, err_msg: &str) -> Result<()> {
    #[cfg(target_os = "windows")]
    {
        let _ = err_msg;
        crate::shell_open(target)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let program = if cfg!(target_os = "macos") {
            "/usr/bin/open"
        } else {
            "xdg-open"
        };
        let status = Command::new(program)
            .arg(target)
            .status()
            .with_context(|| format!("Launch {program}"))?;
        ensure!(status.success(), "{err_msg}");
        Ok(())
    }
}

pub fn system_commands() -> Vec<SystemCommandSpec> {
    vec![
        SystemCommandSpec {
            id: "lock-screen",
            title: "Lock Screen",
            subtitle: "Lock the current desktop session",
            destructive: false,
            capability_note: if cfg!(target_os = "linux") {
                "Uses loginctl lock-session (depends on compositor locker)"
            } else if cfg!(target_os = "windows") {
                "Uses user32.dll LockWorkStation"
            } else {
                "Uses macOS System Events / ScreenSaver lock"
            },
        },
        SystemCommandSpec {
            id: "sleep",
            title: "Sleep",
            subtitle: "Suspend this computer to sleep",
            destructive: false,
            capability_note: if cfg!(target_os = "linux") {
                "Uses systemctl suspend"
            } else if cfg!(target_os = "windows") {
                "Uses powrprof.dll SetSuspendState"
            } else {
                "Uses pmset sleepnow"
            },
        },
        SystemCommandSpec {
            id: "toggle-mute",
            title: "Toggle Mute",
            subtitle: "Mute or unmute default audio output",
            destructive: false,
            capability_note: if cfg!(target_os = "linux") {
                "Uses wpctl or pactl default sink mute toggle"
            } else if cfg!(target_os = "windows") {
                "Uses Windows Core Audio IAudioEndpointVolume"
            } else {
                "Uses CoreAudio via osascript"
            },
        },
        SystemCommandSpec {
            id: "volume-up",
            title: "Volume Up",
            subtitle: "Increase output volume by 10%",
            destructive: false,
            capability_note: if cfg!(target_os = "linux") {
                "Uses wpctl or pactl (+10%)"
            } else if cfg!(target_os = "windows") {
                "Uses Windows Core Audio IAudioEndpointVolume"
            } else {
                "Uses CoreAudio via osascript"
            },
        },
        SystemCommandSpec {
            id: "volume-down",
            title: "Volume Down",
            subtitle: "Decrease output volume by 10%",
            destructive: false,
            capability_note: if cfg!(target_os = "linux") {
                "Uses wpctl or pactl (-10%)"
            } else if cfg!(target_os = "windows") {
                "Uses Windows Core Audio IAudioEndpointVolume"
            } else {
                "Uses CoreAudio via osascript"
            },
        },
        SystemCommandSpec {
            id: "media-play-pause",
            title: "Play / Pause Media",
            subtitle: "Toggle media playback",
            destructive: false,
            capability_note: if cfg!(target_os = "linux") {
                "Uses playerctl play-pause (MPRIS)"
            } else if cfg!(target_os = "windows") {
                "Uses Win32 WM_APPCOMMAND_MEDIA_PLAY_PAUSE"
            } else {
                "Controls running Music or Spotify on macOS"
            },
        },
        SystemCommandSpec {
            id: "media-next",
            title: "Next Track",
            subtitle: "Skip to next media track",
            destructive: false,
            capability_note: if cfg!(target_os = "linux") {
                "Uses playerctl next (MPRIS)"
            } else if cfg!(target_os = "windows") {
                "Uses Win32 WM_APPCOMMAND_MEDIA_NEXTTRACK"
            } else {
                "Controls running Music or Spotify on macOS"
            },
        },
        SystemCommandSpec {
            id: "media-previous",
            title: "Previous Track",
            subtitle: "Return to previous media track",
            destructive: false,
            capability_note: if cfg!(target_os = "linux") {
                "Uses playerctl previous (MPRIS)"
            } else if cfg!(target_os = "windows") {
                "Uses Win32 WM_APPCOMMAND_MEDIA_PREVIOUSTRACK"
            } else {
                "Controls running Music or Spotify on macOS"
            },
        },
        SystemCommandSpec {
            id: "quit-all-apps",
            title: "Quit All Applications",
            subtitle: "Politely quit all open applications except XCast and system apps",
            destructive: true,
            capability_note: if cfg!(target_os = "linux") {
                "Politely closes open non-system X11/XWayland application windows"
            } else if cfg!(target_os = "windows") {
                "Politely closes open non-system Win32 application windows"
            } else {
                "Politely quits non-system foreground macOS apps via System Events"
            },
        },
        SystemCommandSpec {
            id: "empty-trash",
            title: "Empty Trash",
            subtitle: "Permanently delete items currently in Trash",
            destructive: true,
            capability_note: if cfg!(target_os = "linux") {
                "Clears ~/.local/share/Trash without following symlinks"
            } else if cfg!(target_os = "windows") {
                "Recycle Bin emptying requires Windows Shell confirmation"
            } else {
                "Empties macOS Trash via Finder"
            },
        },
        SystemCommandSpec {
            id: "log-out",
            title: "Log Out",
            subtitle: "Sign out of the current desktop session",
            destructive: true,
            capability_note: if cfg!(target_os = "linux") {
                "Terminates current logind user session"
            } else if cfg!(target_os = "windows") {
                "Uses shutdown.exe /l"
            } else {
                "Logs out via loginwindow"
            },
        },
        SystemCommandSpec {
            id: "restart",
            title: "Restart",
            subtitle: "Reboot the operating system immediately",
            destructive: true,
            capability_note: "Requires OS confirmation/session privileges",
        },
        SystemCommandSpec {
            id: "shut-down",
            title: "Shut Down",
            subtitle: "Power off the operating system immediately",
            destructive: true,
            capability_note: "Requires OS confirmation/session privileges",
        },
    ]
}

pub fn run_system_command(id: &str) -> Result<String> {
    let spec = system_commands()
        .into_iter()
        .find(|item| item.id == id)
        .context("Unknown system command")?;
    if id == "quit-all-apps" {
        let count = quit_all_applications()?;
        return Ok(format!("Requested quit for {count} application(s)"));
    }
    #[cfg(target_os = "macos")]
    {
        match id {
            "lock-screen" => run_checked("osascript", &["-e", r#"tell application "System Events" to keystroke "q" using {command down, control down}"#])?,
            "sleep" => run_checked("pmset", &["sleepnow"])?,
            "toggle-mute" => run_checked("osascript", &["-e", "set volume output muted (not (output muted of (get volume settings)))"])?,
            "volume-up" => run_checked("osascript", &["-e", "set volume output volume ((output volume of (get volume settings)) + 10)"])?,
            "volume-down" => run_checked("osascript", &["-e", "set volume output volume ((output volume of (get volume settings)) - 10)"])?,
            "media-play-pause" => run_macos_media("playpause")?,
            "media-next" => run_macos_media("next track")?,
            "media-previous" => run_macos_media("previous track")?,
            "empty-trash" => run_checked("osascript", &["-e", r#"tell application "Finder" to empty trash"#])?,
            "log-out" => run_checked("osascript", &["-e", r#"tell application "System Events" to log out"#])?,
            "restart" => run_checked("osascript", &["-e", r#"tell application "System Events" to restart"#])?,
            "shut-down" => run_checked("osascript", &["-e", r#"tell application "System Events" to shut down"#])?,
            _ => bail!("Unsupported command: {id}"),
        }
        return Ok(spec.title.to_owned());
    }
    #[cfg(target_os = "linux")]
    {
        match id {
            "lock-screen" => run_checked("loginctl", &["lock-session"])
                .context("Lock Screen requires loginctl and an active desktop locker")?,
            "sleep" => run_checked("systemctl", &["suspend"])
                .context("Sleep requires systemd/logind suspend privileges")?,
            "toggle-mute" => run_first_available(&[
                ("wpctl", &["set-mute", "@DEFAULT_AUDIO_SINK@", "toggle"]),
                ("pactl", &["set-sink-mute", "@DEFAULT_SINK@", "toggle"]),
            ])
            .context("Volume control requires PipeWire (wpctl) or PulseAudio (pactl)")?,
            "volume-up" => run_first_available(&[
                ("wpctl", &["set-volume", "-l", "1.0", "@DEFAULT_AUDIO_SINK@", "10%+"]),
                ("pactl", &["set-sink-volume", "@DEFAULT_SINK@", "+10%"]),
            ])
            .context("Volume control requires PipeWire (wpctl) or PulseAudio (pactl)")?,
            "volume-down" => run_first_available(&[
                ("wpctl", &["set-volume", "@DEFAULT_AUDIO_SINK@", "10%-"]),
                ("pactl", &["set-sink-volume", "@DEFAULT_SINK@", "-10%"]),
            ])
            .context("Volume control requires PipeWire (wpctl) or PulseAudio (pactl)")?,
            "media-play-pause" => run_checked("playerctl", &["play-pause"])
                .context("Media controls on Linux require playerctl (MPRIS)")?,
            "media-next" => run_checked("playerctl", &["next"])
                .context("Media controls on Linux require playerctl (MPRIS)")?,
            "media-previous" => run_checked("playerctl", &["previous"])
                .context("Media controls on Linux require playerctl (MPRIS)")?,
            "empty-trash" => clear_xdg_trash()?,
            "log-out" => run_checked("loginctl", &["terminate-user", &std::env::var("USER").unwrap_or_default()])
                .context("Log Out requires loginctl user session management")?,
            "restart" => run_checked("systemctl", &["reboot"])?,
            "shut-down" => run_checked("systemctl", &["poweroff"])?,
            _ => bail!("Unsupported command: {id}"),
        }
        return Ok(spec.title.to_owned());
    }
    #[cfg(target_os = "windows")]
    {
        match id {
            "lock-screen" => run_checked("rundll32.exe", &["user32.dll,LockWorkStation"])?,
            "sleep" => run_checked("rundll32.exe", &["powrprof.dll,SetSuspendState", "0,1,0"])?,
            "log-out" => run_checked("shutdown.exe", &["/l"])?,
            "restart" => run_checked("shutdown.exe", &["/r", "/t", "0"])?,
            "shut-down" => run_checked("shutdown.exe", &["/s", "/t", "0"])?,
            "toggle-mute" => win32_audio_control(Win32AudioOp::ToggleMute)?,
            "volume-up" => win32_audio_control(Win32AudioOp::StepVolume(0.10))?,
            "volume-down" => win32_audio_control(Win32AudioOp::StepVolume(-0.10))?,
            "media-play-pause" => win32_media_appcommand(14)?,
            "media-next" => win32_media_appcommand(11)?,
            "media-previous" => win32_media_appcommand(12)?,
            "empty-trash" => {
                bail!("Empty Recycle Bin from launcher is disabled on Windows fallback without confirmation API; use Explorer Recycle Bin.")
            }
            _ => bail!("Unsupported command: {id}"),
        }
        return Ok(spec.title.to_owned());
    }
    #[allow(unreachable_code)]
    Err(anyhow::anyhow!("Unsupported operating system for {}", spec.title))
}

#[cfg(target_os = "macos")]
fn run_macos_media(verb: &str) -> Result<()> {
    let script = format!(
        "if application \"Spotify\" is running then\n\
         \ttell application \"Spotify\" to {verb}\n\
         else if application \"Music\" is running then\n\
         \ttell application \"Music\" to {verb}\n\
         else\n\
         \terror \"Start Music or Spotify to control media on macOS\"\n\
         end if"
    );
    let output = Command::new("osascript")
        .args(["-e", &script])
        .output()
        .context("Run osascript media command")?;
    if !output.status.success() {
        let msg = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        if msg.contains("Start Music or Spotify") {
            bail!("Start Music or Spotify to control media on macOS");
        }
        bail!(
            "{}",
            if msg.is_empty() {
                "Media command failed".to_owned()
            } else {
                msg
            }
        );
    }
    Ok(())
}

#[cfg(target_os = "windows")]
// shortcut: Win32 broadcast WM_APPCOMMAND is compile-checked against windows-sys and runtime-verified only on Windows.
fn win32_media_appcommand(app_command: isize) -> Result<()> {
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW;
    const HWND_BROADCAST: HWND = 0xffffusize as HWND;
    const WM_APPCOMMAND: u32 = 0x0319;
    let lparam = app_command << 16;
    let ok = unsafe { PostMessageW(HWND_BROADCAST, WM_APPCOMMAND, 0, lparam) };
    ensure!(ok != 0, "PostMessageW(WM_APPCOMMAND) failed");
    Ok(())
}

#[allow(dead_code)]
#[derive(Clone, Copy, Debug)]
enum Win32AudioOp {
    ToggleMute,
    StepVolume(f32),
}

#[allow(dead_code)]
fn step_volume_scalar(current: f32, delta: f32) -> f32 {
    let base = if current.is_finite() { current } else { 0.5 };
    let shift = if delta.is_finite() { delta } else { 0.0 };
    (base + shift).clamp(0.0, 1.0)
}

#[cfg(target_os = "windows")]
// shortcut: Windows Core Audio COM path is not runtime-tested on macOS; verify on a Windows host.
fn win32_audio_control(op: Win32AudioOp) -> Result<()> {
    use core::ffi::c_void;
    use windows_sys::core::{GUID, HRESULT, IUnknown_Vtbl};
    use windows_sys::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_APARTMENTTHREADED,
    };

    const S_OK: HRESULT = 0;
    const S_FALSE: HRESULT = 1;
    const RPC_E_CHANGED_MODE: HRESULT = 0x80010106u32 as i32;
    const E_RENDER: u32 = 0;
    const E_CONSOLE: u32 = 0;
    const CLSID_MM_DEVICE_ENUMERATOR: GUID =
        GUID::from_u128(0xbcde0395_e52f_467c_8e3d_c4579291692e);
    const IID_IMM_DEVICE_ENUMERATOR: GUID =
        GUID::from_u128(0xa95664d2_9614_4f35_a746_de8db63617e6);
    const IID_IAUDIO_ENDPOINT_VOLUME: GUID =
        GUID::from_u128(0x5cdf2c82_841e_4546_9722_0cf74078229a);

    #[repr(C)]
    struct IMMDeviceEnumeratorVtbl {
        base: IUnknown_Vtbl,
        enum_audio_endpoints: *const c_void,
        get_default_audio_endpoint: unsafe extern "system" fn(
            this: *mut c_void,
            data_flow: u32,
            role: u32,
            endpoint: *mut *mut c_void,
        ) -> HRESULT,
    }

    #[repr(C)]
    struct IMMDeviceVtbl {
        base: IUnknown_Vtbl,
        activate: unsafe extern "system" fn(
            this: *mut c_void,
            iid: *const GUID,
            cls_ctx: u32,
            activation_params: *mut c_void,
            interface: *mut *mut c_void,
        ) -> HRESULT,
    }

    #[repr(C)]
    struct IAudioEndpointVolumeVtbl {
        base: IUnknown_Vtbl,
        register_control_change_notify: *const c_void,
        unregister_control_change_notify: *const c_void,
        get_channel_count: *const c_void,
        set_master_volume_level: *const c_void,
        set_master_volume_level_scalar: unsafe extern "system" fn(
            this: *mut c_void,
            level: f32,
            event_context: *const GUID,
        ) -> HRESULT,
        get_master_volume_level: *const c_void,
        get_master_volume_level_scalar: unsafe extern "system" fn(
            this: *mut c_void,
            level: *mut f32,
        ) -> HRESULT,
        set_channel_volume_level: *const c_void,
        set_channel_volume_level_scalar: *const c_void,
        get_channel_volume_level: *const c_void,
        get_channel_volume_level_scalar: *const c_void,
        set_mute: unsafe extern "system" fn(
            this: *mut c_void,
            mute: i32,
            event_context: *const GUID,
        ) -> HRESULT,
        get_mute: unsafe extern "system" fn(this: *mut c_void, mute: *mut i32) -> HRESULT,
    }

    struct ComInitGuard(bool);
    impl Drop for ComInitGuard {
        fn drop(&mut self) {
            if self.0 {
                unsafe { CoUninitialize() };
            }
        }
    }

    struct ComPtr(*mut c_void);
    impl ComPtr {
        unsafe fn vtable<T>(&self) -> &T {
            unsafe { &**(self.0 as *const *const T) }
        }
    }
    impl Drop for ComPtr {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    let vtbl = self.vtable::<IUnknown_Vtbl>();
                    (vtbl.Release)(self.0);
                }
            }
        }
    }

    let hr_init = unsafe { CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32) };
    let should_uninit = if hr_init == S_OK || hr_init == S_FALSE {
        true
    } else if hr_init == RPC_E_CHANGED_MODE {
        false
    } else {
        bail!("CoInitializeEx failed (0x{:08x})", hr_init as u32);
    };
    let _com_guard = ComInitGuard(should_uninit);

    let mut raw_enum: *mut c_void = std::ptr::null_mut();
    let hr = unsafe {
        CoCreateInstance(
            &CLSID_MM_DEVICE_ENUMERATOR,
            std::ptr::null_mut(),
            CLSCTX_ALL,
            &IID_IMM_DEVICE_ENUMERATOR,
            &mut raw_enum,
        )
    };
    ensure!(
        hr >= 0 && !raw_enum.is_null(),
        "CoCreateInstance(MMDeviceEnumerator) failed (0x{:08x})",
        hr as u32
    );
    let enumerator = ComPtr(raw_enum);

    let mut raw_device: *mut c_void = std::ptr::null_mut();
    let hr = unsafe {
        (enumerator.vtable::<IMMDeviceEnumeratorVtbl>().get_default_audio_endpoint)(
            enumerator.0,
            E_RENDER,
            E_CONSOLE,
            &mut raw_device,
        )
    };
    ensure!(
        hr >= 0 && !raw_device.is_null(),
        "No default Windows audio output endpoint (0x{:08x})",
        hr as u32
    );
    let device = ComPtr(raw_device);

    let mut raw_volume: *mut c_void = std::ptr::null_mut();
    let hr = unsafe {
        (device.vtable::<IMMDeviceVtbl>().activate)(
            device.0,
            &IID_IAUDIO_ENDPOINT_VOLUME,
            CLSCTX_ALL,
            std::ptr::null_mut(),
            &mut raw_volume,
        )
    };
    ensure!(
        hr >= 0 && !raw_volume.is_null(),
        "Activate(IAudioEndpointVolume) failed (0x{:08x})",
        hr as u32
    );
    let volume = ComPtr(raw_volume);
    let vtbl = unsafe { volume.vtable::<IAudioEndpointVolumeVtbl>() };

    match op {
        Win32AudioOp::ToggleMute => {
            let mut muted: i32 = 0;
            let hr = unsafe { (vtbl.get_mute)(volume.0, &mut muted) };
            ensure!(hr >= 0, "GetMute failed (0x{:08x})", hr as u32);
            let next_mute = if muted == 0 { 1 } else { 0 };
            let hr = unsafe { (vtbl.set_mute)(volume.0, next_mute, std::ptr::null()) };
            ensure!(hr >= 0, "SetMute failed (0x{:08x})", hr as u32);
        }
        Win32AudioOp::StepVolume(delta) => {
            let mut current: f32 = 0.0;
            let hr = unsafe { (vtbl.get_master_volume_level_scalar)(volume.0, &mut current) };
            ensure!(
                hr >= 0,
                "GetMasterVolumeLevelScalar failed (0x{:08x})",
                hr as u32
            );
            let next = step_volume_scalar(current, delta);
            let hr = unsafe {
                (vtbl.set_master_volume_level_scalar)(volume.0, next, std::ptr::null())
            };
            ensure!(
                hr >= 0,
                "SetMasterVolumeLevelScalar failed (0x{:08x})",
                hr as u32
            );
        }
    }
    Ok(())
}

fn run_checked(program: &str, args: &[&str]) -> Result<()> {
    let status = Command::new(program)
        .args(args)
        .status()
        .with_context(|| format!("Run {program}"))?;
    ensure!(status.success(), "{program} exited with status {:?}", status.code());
    Ok(())
}

#[cfg(target_os = "linux")]
fn run_first_available(candidates: &[(&str, &[&str])]) -> Result<()> {
    let mut last_err = anyhow::anyhow!("No compatible utility found");
    for (prog, args) in candidates {
        match Command::new(prog).args(*args).status() {
            Ok(status) if status.success() => return Ok(()),
            Ok(status) => last_err = anyhow::anyhow!("{prog} exited with {:?}", status.code()),
            Err(err) => last_err = err.into(),
        }
    }
    Err(last_err)
}

#[cfg(target_os = "linux")]
fn clear_xdg_trash() -> Result<()> {
    let data_home = std::env::var_os("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .filter(|v| !v.is_empty())
                .map(|h| PathBuf::from(h).join(".local/share"))
        })
        .context("XDG data directory unavailable")?;
    for sub in ["Trash/files", "Trash/info"] {
        let dir = data_home.join(sub);
        if !dir.is_dir() {
            continue;
        }
        for entry in fs::read_dir(&dir)? {
            let entry = entry?;
            let path = entry.path();
            let meta = fs::symlink_metadata(&path)?;
            if meta.file_type().is_symlink() || meta.file_type().is_file() {
                fs::remove_file(&path)?;
            } else if meta.file_type().is_dir() {
                fs::remove_dir_all(&path)?;
            }
        }
    }
    Ok(())
}

pub fn default_file_search_roots() -> Vec<PathBuf> {
    let Some(home) = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
    else {
        return Vec::new();
    };
    let mut roots = Vec::new();
    for name in ["Desktop", "Documents", "Downloads"] {
        let p = home.join(name);
        if p.is_dir() {
            roots.push(p);
        }
    }
    if roots.is_empty() && home.is_dir() {
        roots.push(home);
    }
    roots
}

pub fn search_files_in_roots(
    roots: &[PathBuf],
    query: &str,
    limit: usize,
) -> Vec<LocalFileEntry> {
    let q = query.trim().to_lowercase();
    let terms: Vec<&str> = q.split_whitespace().collect();
    let mut visited = 0usize;
    let mut queue = VecDeque::new();
    for root in roots {
        if root.is_dir() {
            queue.push_back((root.clone(), 0usize));
        }
    }
    let mut matches = Vec::new();
    while let Some((dir, depth)) = queue.pop_front() {
        if visited >= MAX_FILE_SEARCH_VISITED {
            break;
        }
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            if visited >= MAX_FILE_SEARCH_VISITED {
                break;
            }
            visited += 1;
            let path = entry.path();
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            let Some(name) = path.file_name().and_then(|v| v.to_str()).map(str::to_owned) else {
                continue;
            };
            if name.starts_with('.') || matches!(name.as_str(), "node_modules" | "target" | ".git") {
                continue;
            }
            let is_dir = meta.is_dir();
            if is_dir && depth < MAX_FILE_SEARCH_DEPTH {
                queue.push_back((path.clone(), depth + 1));
            }
            let parent = path
                .parent()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default();
            let path_lower = path.to_string_lossy().to_lowercase();
            let name_lower = name.to_lowercase();
            let is_match = if terms.is_empty() {
                !is_dir
            } else {
                terms
                    .iter()
                    .all(|term| name_lower.contains(term) || path_lower.contains(term))
            };
            if !is_match {
                continue;
            }
            let modified_unix = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            matches.push(local_file_entry_from_meta(path, name, parent, modified_unix, &meta));
        }
    }
    sort_file_entries(&mut matches, query, FileSortOrder::Relevance);
    matches.truncate(limit);
    matches
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum FileSortOrder {
    #[default]
    Relevance,
    ModifiedDesc,
    NameAsc,
    SizeDesc,
}

impl FileSortOrder {
    pub fn label(self) -> &'static str {
        match self {
            Self::Relevance => "Relevance",
            Self::ModifiedDesc => "Modified",
            Self::NameAsc => "Name",
            Self::SizeDesc => "Size",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Relevance => Self::ModifiedDesc,
            Self::ModifiedDesc => Self::NameAsc,
            Self::NameAsc => Self::SizeDesc,
            Self::SizeDesc => Self::Relevance,
        }
    }
}

fn local_file_entry_from_meta(
    path: PathBuf,
    name: String,
    parent: String,
    modified_unix: i64,
    meta: &fs::Metadata,
) -> LocalFileEntry {
    LocalFileEntry {
        path,
        name,
        parent,
        modified_unix,
        is_dir: meta.is_dir(),
        size_bytes: meta.len(),
    }
}

pub fn sort_file_entries(entries: &mut [LocalFileEntry], query: &str, sort: FileSortOrder) {
    let q = query.trim().to_lowercase();
    entries.sort_by(|a, b| match sort {
        FileSortOrder::Relevance => {
            if !q.is_empty() {
                let a_exact = a.name.to_lowercase().starts_with(&q);
                let b_exact = b.name.to_lowercase().starts_with(&q);
                b_exact
                    .cmp(&a_exact)
                    .then_with(|| b.modified_unix.cmp(&a.modified_unix))
                    .then_with(|| a.name.cmp(&b.name))
            } else {
                b.modified_unix
                    .cmp(&a.modified_unix)
                    .then_with(|| a.name.cmp(&b.name))
            }
        }
        FileSortOrder::ModifiedDesc => b
            .modified_unix
            .cmp(&a.modified_unix)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())),
        FileSortOrder::NameAsc => b
            .is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())),
        FileSortOrder::SizeDesc => b
            .size_bytes
            .cmp(&a.size_bytes)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())),
    });
}

pub fn search_files_in_roots_sorted(
    roots: &[PathBuf],
    query: &str,
    sort: FileSortOrder,
    limit: usize,
) -> Vec<LocalFileEntry> {
    if sort == FileSortOrder::Relevance {
        return search_files_in_roots(roots, query, limit);
    }
    let mut items = search_files_in_roots(roots, query, limit.saturating_mul(2).max(limit));
    sort_file_entries(&mut items, query, sort);
    items.truncate(limit);
    items
}

pub fn list_directory_entries(
    dir: &Path,
    query: &str,
    sort: FileSortOrder,
    limit: usize,
) -> Result<Vec<LocalFileEntry>> {
    ensure!(dir.is_dir(), "Target folder is unavailable");
    let q = query.trim().to_lowercase();
    let show_dotfiles = q.starts_with('.');
    let terms: Vec<&str> = q.split_whitespace().collect();
    let parent = dir.to_string_lossy().into_owned();
    let mut entries = Vec::new();
    for item in fs::read_dir(dir)?.flatten() {
        let path = item.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|v| v.to_str()).map(str::to_owned) else {
            continue;
        };
        if !show_dotfiles && name.starts_with('.') {
            continue;
        }
        let lower_name = name.to_lowercase();
        if !terms.is_empty() && !terms.iter().all(|term| lower_name.contains(term)) {
            continue;
        }
        let modified_unix = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        entries.push(local_file_entry_from_meta(
            path,
            name,
            parent.clone(),
            modified_unix,
            &meta,
        ));
    }
    sort_file_entries(&mut entries, query, sort);
    entries.truncate(limit);
    Ok(entries)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilePreviewInfo {
    pub name: String,
    pub path: String,
    pub kind: &'static str,
    pub size_label: String,
    pub modified_unix: i64,
    pub readonly: bool,
    pub text_excerpt: Option<String>,
}

fn format_size_label(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = KIB * 1024.0;
    const GIB: f64 = MIB * 1024.0;
    let b = bytes as f64;
    if bytes < 1024 {
        format!("{bytes} B")
    } else if b < MIB {
        format!("{:.1} KB", b / KIB)
    } else if b < GIB {
        format!("{:.1} MB", b / MIB)
    } else {
        format!("{:.2} GB", b / GIB)
    }
}

pub fn inspect_file_preview(path: &Path) -> Result<FilePreviewInfo> {
    let meta = fs::symlink_metadata(path).with_context(|| format!("Inspect {}", path.display()))?;
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .map(str::to_owned)
        .unwrap_or_else(|| path.to_string_lossy().into_owned());
    let modified_unix = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let (kind, text_excerpt) = if meta.file_type().is_symlink() {
        ("Symlink", None)
    } else if meta.is_dir() {
        ("Folder", None)
    } else if meta.is_file() {
        let excerpt = fs::File::open(path).ok().and_then(|file| {
            let mut buf = Vec::new();
            file.take(2048).read_to_end(&mut buf).ok()?;
            if buf.is_empty() || buf.contains(&0) {
                return None;
            }
            let text = std::str::from_utf8(&buf).ok()?.replace('\r', "");
            let trimmed: String = text.chars().take(800).collect();
            (!trimmed.trim().is_empty()).then_some(trimmed)
        });
        ("File", excerpt)
    } else {
        ("Other", None)
    };
    Ok(FilePreviewInfo {
        name,
        path: path.to_string_lossy().into_owned(),
        kind,
        size_label: if meta.is_dir() {
            "--".into()
        } else {
            format_size_label(meta.len())
        },
        modified_unix,
        readonly: meta.permissions().readonly(),
        text_excerpt,
    })
}

pub fn classify_run_target(raw: &str) -> Result<RunTarget> {
    let trimmed = raw.trim();
    ensure!(!trimmed.is_empty(), "Enter a path, URL, or shell command");
    ensure!(!trimmed.contains('\0'), "Command cannot contain NUL bytes");
    if let Some(rest) = trimmed.strip_prefix("~/") {
        if let Some(home) = std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .filter(|v| !v.is_empty())
        {
            let expanded = PathBuf::from(home).join(rest);
            if expanded.exists() {
                return Ok(RunTarget::LocalPath(expanded));
            }
        }
    }
    let as_path = Path::new(trimmed);
    if as_path.is_absolute() && as_path.exists() {
        return Ok(RunTarget::LocalPath(as_path.to_path_buf()));
    }
    if trimmed.starts_with("https://") || trimmed.starts_with("http://") {
        if let Ok(parsed) = url::Url::parse(trimmed) {
            if matches!(parsed.scheme(), "http" | "https") && parsed.host_str().is_some() {
                return Ok(RunTarget::WebUrl(trimmed.to_owned()));
            }
        }
    }
    Ok(RunTarget::ShellCommand(trimmed.to_owned()))
}

fn spawn_bounded_reader<R: Read + Send + 'static>(
    mut reader: R,
) -> thread::JoinHandle<(String, bool)> {
    thread::spawn(move || {
        let mut buf = Vec::new();
        let mut chunk = [0u8; 4096];
        let mut truncated = false;
        while let Ok(n) = reader.read(&mut chunk) {
            if n == 0 {
                break;
            }
            let remaining = MAX_COMMAND_OUTPUT_BYTES.saturating_sub(buf.len());
            if remaining == 0 {
                truncated = true;
            } else {
                let take = remaining.min(n);
                buf.extend_from_slice(&chunk[..take]);
                if take < n {
                    truncated = true;
                }
            }
        }
        (String::from_utf8_lossy(&buf).into_owned(), truncated)
    })
}

pub fn execute_shell_command(command: &str, timeout: Duration) -> Result<RunCommandOutput> {
    ensure!(!command.trim().is_empty(), "Command cannot be empty");
    ensure!(!command.contains('\0'), "Command cannot contain NUL bytes");
    #[cfg(target_os = "windows")]
    let mut cmd = {
        let mut c = Command::new("cmd.exe");
        c.args(["/C", command]);
        c
    };
    #[cfg(not(target_os = "windows"))]
    let mut cmd = {
        let mut c = Command::new("/bin/sh");
        c.args(["-c", command]);
        c
    };
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("Spawn shell command")?;
    let stdout_handle = child.stdout.take().map(spawn_bounded_reader);
    let stderr_handle = child.stderr.take().map(spawn_bounded_reader);
    let started = Instant::now();
    let mut timed_out = false;
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break Some(status);
        }
        if started.elapsed() >= timeout {
            timed_out = true;
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        thread::sleep(Duration::from_millis(20));
    };
    let (stdout, out_trunc) = stdout_handle
        .and_then(|h| h.join().ok())
        .unwrap_or_default();
    let (stderr, err_trunc) = stderr_handle
        .and_then(|h| h.join().ok())
        .unwrap_or_default();
    Ok(RunCommandOutput {
        exit_code: status.and_then(|s| s.code()).unwrap_or(-1),
        stdout,
        stderr,
        truncated: out_trunc || err_trunc,
        timed_out,
    })
}

pub fn window_management_capability_note() -> &'static str {
    if cfg!(target_os = "windows") {
        "Uses Win32 EnumWindows and SetWindowPos for non-elevated desktop windows"
    } else if cfg!(target_os = "linux") {
        "Uses X11 wmctrl and xdotool (Wayland compositors require XWayland or native desktop backend)"
    } else {
        "macOS window management runs in xcast-desktop via Accessibility APIs"
    }
}

pub fn is_xcast_window(win: &WindowInfo) -> bool {
    if is_xcast_self_window(win) {
        return true;
    }
    let id = win.bundle_id.trim().to_ascii_lowercase();
    let app = win.app_name.trim().to_ascii_lowercase();
    let title = win.title.trim().to_ascii_lowercase();
    id.starts_with("com.xcast")
        || id.starts_with("dev.xcast")
        || id.starts_with("cc.corrin.xcast")
        || matches!(
            app.as_str(),
            "xcast"
                | "xcast.exe"
                | "xcast-launcher"
                | "xcast-launcher.exe"
                | "xcast-desktop"
                | "xcast-desktop.exe"
        )
        || title == "xcast"
        || title.starts_with("xcast ")
}

#[cfg(target_os = "linux")]
fn validate_x11_window_id(id: &str) -> Result<&str> {
    let trimmed = id.trim();
    ensure!(
        !trimmed.is_empty() && trimmed.len() <= 32,
        "Invalid X11 window identifier"
    );
    if let Some(hex) = trimmed.strip_prefix("0x").or_else(|| trimmed.strip_prefix("0X")) {
        ensure!(
            !hex.is_empty() && hex.bytes().all(|b| b.is_ascii_hexdigit()),
            "Invalid X11 window hex identifier"
        );
    } else {
        ensure!(
            trimmed.bytes().all(|b| b.is_ascii_digit()),
            "Invalid X11 window decimal identifier"
        );
    }
    Ok(trimmed)
}

pub fn parse_wmctrl_windows(output: &str) -> Vec<WindowInfo> {
    let mut windows = Vec::new();
    for line in output.lines() {
        let mut rest = line.trim_start();
        if rest.is_empty() {
            continue;
        }
        let mut cols = Vec::with_capacity(8);
        let mut malformed = false;
        for _ in 0..8 {
            let Some(pos) = rest.find(char::is_whitespace) else {
                malformed = true;
                break;
            };
            cols.push(&rest[..pos]);
            rest = rest[pos..].trim_start();
        }
        if malformed || cols.len() < 8 {
            continue;
        }
        let id = cols[0].trim();
        let valid_id = if let Some(hex) = id.strip_prefix("0x").or_else(|| id.strip_prefix("0X")) {
            !hex.is_empty() && hex.bytes().all(|b| b.is_ascii_hexdigit())
        } else {
            !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit())
        };
        if !valid_id {
            continue;
        }
        let Ok(x) = cols[2].parse::<f64>() else {
            continue;
        };
        let Ok(y) = cols[3].parse::<f64>() else {
            continue;
        };
        let Ok(width) = cols[4].parse::<f64>() else {
            continue;
        };
        let Ok(height) = cols[5].parse::<f64>() else {
            continue;
        };
        if !(x.is_finite() && y.is_finite() && width.is_finite() && height.is_finite())
            || width <= 0.0
            || height <= 0.0
        {
            continue;
        }
        let wm_class = cols[6].trim();
        let app_name = wm_class
            .split('.')
            .rfind(|part| !part.is_empty())
            .unwrap_or(wm_class)
            .to_owned();
        windows.push(WindowInfo {
            id: id.to_owned(),
            active: false,
            title: rest.trim().to_owned(),
            app_name,
            app_path: String::new(),
            bundle_id: wm_class.to_ascii_lowercase(),
            desktop_id: cols[1].to_owned(),
            fullscreen: false,
            positionable: true,
            resizable: true,
            fullscreen_settable: false,
            bounds: Some(WindowRect {
                x,
                y,
                width,
                height,
            }),
        });
    }
    windows
}

fn parse_wh(token: &str) -> Option<(f64, f64)> {
    let (w, h) = token.split_once('x')?;
    let width: f64 = w.parse().ok()?;
    let height: f64 = h.parse().ok()?;
    (width.is_finite() && height.is_finite() && width > 0.0 && height > 0.0)
        .then_some((width, height))
}

fn parse_xy(token: &str) -> Option<(f64, f64)> {
    let (x, y) = token.split_once(',')?;
    let px: f64 = x.parse().ok()?;
    let py: f64 = y.parse().ok()?;
    (px.is_finite() && py.is_finite()).then_some((px, py))
}

pub fn parse_wmctrl_desktops(output: &str) -> Vec<DesktopInfo> {
    let mut desktops = Vec::new();
    for line in output.lines() {
        let tokens: Vec<&str> = line.split_whitespace().collect();
        if tokens.len() < 4 || tokens[0].parse::<i64>().is_err() {
            continue;
        }
        let active = tokens[1] == "*";
        let mut frame = None;
        if let Some(wa_idx) = tokens.iter().position(|t| *t == "WA:") {
            if let (Some((x, y)), Some((width, height))) = (
                tokens.get(wa_idx + 1).and_then(|s| parse_xy(s)),
                tokens.get(wa_idx + 2).and_then(|s| parse_wh(s)),
            ) {
                frame = Some(WindowRect {
                    x,
                    y,
                    width,
                    height,
                });
            }
        }
        if frame.is_none() {
            if let Some(dg_idx) = tokens.iter().position(|t| *t == "DG:") {
                if let Some((width, height)) = tokens.get(dg_idx + 1).and_then(|s| parse_wh(s)) {
                    frame = Some(WindowRect {
                        x: 0.0,
                        y: 0.0,
                        width,
                        height,
                    });
                }
            }
        }
        if let Some(frame) = frame {
            desktops.push(DesktopInfo {
                id: tokens[0].to_owned(),
                screen_id: tokens[0].to_owned(),
                active,
                desktop_type: "normal".to_owned(),
                frame,
            });
        }
    }
    desktops
}

pub fn matching_distraction_windows(
    windows: &[WindowInfo],
    rules: &FocusRuleSet,
) -> Vec<WindowInfo> {
    if !rules.is_effective() {
        return Vec::new();
    }
    windows
        .iter()
        .filter(|win| {
            !is_xcast_window(win)
                && !is_protected_app(&win.bundle_id)
                && !is_protected_app(&win.app_name)
                && evaluate_app(rules, &win.bundle_id, &win.app_name)
        })
        .cloned()
        .collect()
}

pub fn list_windows_and_desktops() -> Result<(Vec<WindowInfo>, Vec<DesktopInfo>)> {
    #[cfg(target_os = "macos")]
    {
        bail!("Native macOS window management is available in xcast-desktop (Accessibility required)");
    }
    #[cfg(target_os = "linux")]
    {
        let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty());
        let win_out = Command::new("wmctrl").args(["-lGx"]).output();
        let Ok(win_out) = win_out else {
            if wayland {
                bail!("Wayland session detected without X11 wmctrl; native window listing requires X11/XWayland");
            }
            bail!("Window management on Linux requires `wmctrl` and `xdotool` (X11)");
        };
        if !win_out.status.success() {
            if wayland {
                bail!("Wayland compositor blocks cross-window introspection; X11 or XWayland session required");
            }
            bail!(
                "wmctrl failed: {}",
                String::from_utf8_lossy(&win_out.stderr).trim()
            );
        }
        let mut windows = parse_wmctrl_windows(&String::from_utf8_lossy(&win_out.stdout));
        if wayland && windows.is_empty() {
            bail!("Wayland compositor blocks native window management; X11 or XWayland session required");
        }
        if let Ok(active_out) = Command::new("xdotool").arg("getactivewindow").output() {
            if active_out.status.success() {
                if let Ok(dec) = String::from_utf8_lossy(&active_out.stdout)
                    .trim()
                    .parse::<u64>()
                {
                    for win in &mut windows {
                        if let Some(hex) =
                            win.id.strip_prefix("0x").or_else(|| win.id.strip_prefix("0X"))
                        {
                            if u64::from_str_radix(hex, 16).ok() == Some(dec) {
                                win.active = true;
                            }
                        } else if win.id.parse::<u64>().ok() == Some(dec) {
                            win.active = true;
                        }
                    }
                }
            }
        }
        let desk_out = Command::new("wmctrl")
            .arg("-d")
            .output()
            .context("List X11 desktops with wmctrl")?;
        let desktops = if desk_out.status.success() {
            parse_wmctrl_desktops(&String::from_utf8_lossy(&desk_out.stdout))
        } else {
            Vec::new()
        };
        return Ok((windows, desktops));
    }
    #[cfg(target_os = "windows")]
    {
        return win32_list_windows_and_desktops();
    }
    #[allow(unreachable_code)]
    Err(anyhow::anyhow!("Window management is unsupported on this OS"))
}

pub fn focus_window(window_id: &str) -> Result<()> {
    #[cfg(target_os = "macos")]
    {
        let _ = window_id;
        bail!("Use xcast-desktop on macOS to focus external application windows");
    }
    #[cfg(target_os = "linux")]
    {
        let id = validate_x11_window_id(window_id)?;
        return run_checked("wmctrl", &["-i", "-a", id]);
    }
    #[cfg(target_os = "windows")]
    {
        return win32_focus_window(window_id);
    }
    #[allow(unreachable_code)]
    Err(anyhow::anyhow!("Unsupported operating system"))
}

fn move_window_rect(window_id: &str, desktop_id: Option<&str>, rect: WindowRect) -> Result<()> {
    let rounded = rect.rounded();
    #[cfg(target_os = "linux")]
    {
        let id = validate_x11_window_id(window_id)?;
        let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty());
        if let Some(desk) = desktop_id {
            if let Ok(idx) = desk.trim().parse::<i64>() {
                if idx >= 0 {
                    let _ = Command::new("wmctrl")
                        .args(["-i", "-r", id, "-t", &idx.to_string()])
                        .status();
                }
            }
        }
        // Clear maximized state best-effort so X11 window managers accept exact tile bounds.
        let _ = Command::new("wmctrl")
            .args(["-i", "-r", id, "-b", "remove,maximized_vert,maximized_horz"])
            .status();
        let geom = format!(
            "0,{},{},{},{}",
            rounded.x as i64,
            rounded.y as i64,
            (rounded.width as i64).max(1),
            (rounded.height as i64).max(1)
        );
        return run_checked("wmctrl", &["-i", "-r", id, "-e", &geom]).map_err(|err| {
            if wayland {
                anyhow::anyhow!(
                    "Wayland compositor rejected X11 window repositioning (X11/XWayland required): {err}"
                )
            } else {
                err
            }
        });
    }
    #[cfg(target_os = "windows")]
    {
        let _ = desktop_id;
        return win32_set_window_rect(window_id, rounded);
    }
    #[cfg(target_os = "macos")]
    {
        let _ = (window_id, desktop_id, rounded);
        bail!("macOS window resizing runs in xcast-desktop");
    }
    #[allow(unreachable_code)]
    Err(anyhow::anyhow!("Unsupported operating system"))
}

pub fn apply_window_preset(
    preset: WindowPreset,
    gaps: WindowGaps,
    undo: &mut WindowUndoHistory,
) -> Result<String> {
    let (windows, desktops) = list_windows_and_desktops()?;
    let target_window = windows
        .iter()
        .find(|w| w.active && !is_xcast_window(w))
        .or_else(|| windows.iter().find(|w| !is_xcast_window(w)))
        .context("No eligible external desktop window found")?;
    let target = compute_preset_target(preset, target_window, &desktops, gaps)?;
    let prev = UndoSnapshot {
        desktop_id: target_window.desktop_id.clone(),
        bounds: match target_window.bounds {
            Some(rect) => SavedBounds::Rect(rect),
            None => SavedBounds::Fullscreen,
        },
    };
    move_window_rect(&target_window.id, target.desktop_id.as_deref(), target.rect)?;
    undo.record(&target_window.id, prev);
    Ok(preset.title().trim_start_matches("Window: ").to_owned())
}

fn restore_desktop_id_for_snapshot<'a>(
    snapshot: &'a UndoSnapshot,
    window_id: &str,
    live: Option<(&[WindowInfo], &[DesktopInfo])>,
) -> Option<&'a str> {
    let target_id = snapshot.desktop_id.trim();
    if target_id.is_empty() {
        return None;
    }
    let Some((windows, desktops)) = live else {
        return Some(target_id);
    };
    let active = usable_active_desktops(desktops);
    let target_desktop = active.iter().find(|d| d.id == target_id)?;
    let current_desktop_id = windows
        .iter()
        .find(|w| w.id == window_id)
        .map(|w| w.desktop_id.trim())
        .filter(|id| !id.is_empty());
    if current_desktop_id == Some(target_id) {
        return None;
    }
    if let Some(cur_id) = current_desktop_id {
        if let Some(cur_desktop) = desktops.iter().find(|d| d.id == cur_id) {
            if !cur_desktop.screen_id.is_empty()
                && !target_desktop.screen_id.is_empty()
                && cur_desktop.screen_id == target_desktop.screen_id
                && cur_desktop.id != target_desktop.id
            {
                return None;
            }
        }
    }
    Some(target_id)
}

pub fn restore_last_window(undo: &mut WindowUndoHistory) -> Result<String> {
    let live = list_windows_and_desktops().ok();
    let active_id = live.as_ref().and_then(|(windows, _)| {
        windows
            .iter()
            .find(|w| w.active && !is_xcast_window(w))
            .map(|w| w.id.clone())
    });
    let (window_id, snapshot) = undo
        .pop(active_id.as_deref())
        .context("No previous window position to restore")?;
    let SavedBounds::Rect(rect) = snapshot.bounds else {
        undo.record(&window_id, snapshot);
        bail!("Cannot restore non-rectangular fullscreen snapshot from fallback backend");
    };
    let desktop_id = restore_desktop_id_for_snapshot(
        &snapshot,
        &window_id,
        live.as_ref()
            .map(|(w, d)| (w.as_slice(), d.as_slice())),
    );
    if let Err(err) = move_window_rect(&window_id, desktop_id, rect) {
        undo.record(&window_id, snapshot);
        return Err(err);
    }
    Ok("Restored previous window position".to_owned())
}

#[allow(clippy::too_many_arguments)]
pub fn tile_app_windows_with<F>(
    windows: &[WindowInfo],
    desktops: &[DesktopInfo],
    target_app: &AppMatch,
    target_desktop_id: Option<&str>,
    scope: TileScope,
    layout: AppTileLayout,
    gaps: WindowGaps,
    undo: &mut WindowUndoHistory,
    pinned: Option<&mut PinnedTileState>,
    mut mover: F,
) -> Result<String>
where
    F: FnMut(&str, Option<&str>, WindowRect) -> Result<()>,
{
    let external: Vec<WindowInfo> = windows
        .iter()
        .filter(|w| !is_xcast_window(w))
        .cloned()
        .collect();
    let plan = plan_app_window_tiling(
        &external,
        desktops,
        target_app,
        target_desktop_id,
        scope,
        layout,
        gaps,
    )?;

    let mut moved_entries: Vec<(String, UndoSnapshot)> = Vec::with_capacity(plan.assignments.len());
    let mut moved_targets: Vec<(&AppTileAssignment, WindowRect)> =
        Vec::with_capacity(plan.assignments.len());
    let mut failed = 0usize;
    let mut first_error: Option<anyhow::Error> = None;

    for assignment in &plan.assignments {
        let effective_rect = if assignment.resizable {
            assignment.target
        } else if let SavedBounds::Rect(prev) = assignment.previous.bounds {
            WindowRect {
                x: assignment.target.x,
                y: assignment.target.y,
                width: prev.width,
                height: prev.height,
            }
        } else {
            assignment.target
        };
        match mover(
            &assignment.window_id,
            assignment.desktop_id.as_deref(),
            effective_rect,
        ) {
            Ok(()) => {
                moved_entries.push((assignment.window_id.clone(), assignment.previous.clone()));
                moved_targets.push((assignment, effective_rect));
            }
            Err(err) => {
                failed += 1;
                if first_error.is_none() {
                    first_error = Some(err);
                }
            }
        }
    }

    if moved_entries.is_empty() {
        if let Some(err) = first_error {
            return Err(err);
        }
        bail!("Could not position any windows for {}", plan.app_name);
    }

    let moved = moved_entries.len();
    let batch_label = format!("{} · {}", plan.app_name, plan.layout.title());
    undo.record_batch(batch_label.clone(), moved_entries);

    if let Some(pinned_state) = pinned {
        let mut pinned_entries = Vec::with_capacity(moved_targets.len());
        for (assignment, effective_rect) in &moved_targets {
            let orig_win = external.iter().find(|w| w.id == assignment.window_id);
            let desktop_id = if !plan.target_desktop_id.is_empty() {
                plan.target_desktop_id.clone()
            } else {
                orig_win.map(|w| w.desktop_id.clone()).unwrap_or_default()
            };
            let app_name = orig_win
                .map(|w| w.app_name.as_str())
                .filter(|n| !n.is_empty())
                .unwrap_or(plan.app_name.as_str())
                .to_owned();
            pinned_entries.push(PinnedTileWindow {
                window_id: assignment.window_id.clone(),
                locked_rect: *effective_rect,
                desktop_id,
                app_name,
            });
        }
        let source_desktop_id = (!plan.target_desktop_id.is_empty())
            .then(|| plan.target_desktop_id.clone());
        pinned_state.set_session_with_layout(
            batch_label,
            Some(plan.layout),
            source_desktop_id,
            pinned_entries,
        );
    }

    let mut notes = Vec::new();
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

    let plural = if moved == 1 { "window" } else { "windows" };
    if notes.is_empty() {
        Ok(format!(
            "Tiled {moved} {} {plural} into {}",
            plan.app_name,
            plan.layout.title()
        ))
    } else {
        Ok(format!(
            "Tiled {moved} {} {plural} into {} ({})",
            plan.app_name,
            plan.layout.title(),
            notes.join(", ")
        ))
    }
}

#[allow(clippy::too_many_arguments)]
pub fn tile_app_windows(
    target_app: &AppMatch,
    target_desktop_id: Option<&str>,
    scope: TileScope,
    layout: AppTileLayout,
    gaps: WindowGaps,
    undo: &mut WindowUndoHistory,
    pinned: Option<&mut PinnedTileState>,
) -> Result<String> {
    let (windows, desktops) = list_windows_and_desktops()?;
    tile_app_windows_with(
        &windows,
        &desktops,
        target_app,
        target_desktop_id,
        scope,
        layout,
        gaps,
        undo,
        pinned,
        move_window_rect,
    )
}

fn display_name_for_desktop(desktops: &[DesktopInfo], desktop_id: &str) -> String {
    let active = list_active_displays(desktops);
    if let Some(idx) = active.iter().position(|d| d.id == desktop_id) {
        format!("Display {}", idx + 1)
    } else {
        "Display".to_owned()
    }
}

fn resolve_launcher_move_source_id(
    windows: &[WindowInfo],
    desktops: &[DesktopInfo],
    pinned: Option<&PinnedTileState>,
) -> Option<String> {
    let active = list_active_displays(desktops);
    if active.is_empty() {
        return None;
    }
    let active_owned: Vec<DesktopInfo> = active.iter().cloned().cloned().collect();
    if let Some(pinned_state) = pinned.filter(|s| !s.is_empty()) {
        if let Some(src_id) = pinned_state
            .source_desktop_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .and_then(|sid| active.iter().copied().find(|d| d.id == sid))
        {
            return Some(src_id.id.clone());
        }
        if let Some(entry_win) = pinned_state
            .entries
            .iter()
            .find_map(|e| windows.iter().find(|w| w.id == e.window_id && !w.fullscreen && w.positionable))
        {
            return Some(active[resolve_desktop_index(entry_win, &active_owned)].id.clone());
        }
    }
    if let Some(active_win) = windows.iter().find(|w| w.active && !w.fullscreen) {
        return Some(active[resolve_desktop_index(active_win, &active_owned)].id.clone());
    }
    if let Some(first_movable) = windows
        .iter()
        .find(|w| !w.fullscreen && w.positionable && w.bounds.is_some())
    {
        return Some(active[resolve_desktop_index(first_movable, &active_owned)].id.clone());
    }
    Some(active[0].id.clone())
}

#[allow(clippy::too_many_arguments)]
pub fn move_tiled_windows_to_display_with<F>(
    windows: &[WindowInfo],
    desktops: &[DesktopInfo],
    explicit_source_desktop_id: Option<&str>,
    direction: Option<DisplayMoveDirection>,
    explicit_target_desktop_id: Option<&str>,
    gaps: WindowGaps,
    undo: &mut WindowUndoHistory,
    pinned: &mut PinnedTileState,
    mut mover: F,
) -> Result<String>
where
    F: FnMut(&str, Option<&str>, WindowRect) -> Result<()>,
{
    let external: Vec<WindowInfo> = windows
        .iter()
        .filter(|w| !is_xcast_window(w))
        .cloned()
        .collect();
    let pinned_snapshot = pinned.clone();
    let pinned_ref = (!pinned_snapshot.is_empty()).then_some(&pinned_snapshot);
    let plan = plan_move_tiled_windows_to_display(
        &external,
        desktops,
        pinned_ref,
        explicit_source_desktop_id,
        direction,
        explicit_target_desktop_id,
        gaps,
    )?;

    pinned.clear();
    let mut moved_entries: Vec<(String, UndoSnapshot)> = Vec::with_capacity(plan.assignments.len());
    let mut moved_targets: Vec<(&AppTileAssignment, WindowRect)> =
        Vec::with_capacity(plan.assignments.len());
    let mut failed = 0usize;
    let mut first_error: Option<anyhow::Error> = None;

    for assignment in &plan.assignments {
        let effective_rect = if assignment.resizable {
            assignment.target
        } else if let SavedBounds::Rect(prev) = assignment.previous.bounds {
            WindowRect {
                x: assignment.target.x,
                y: assignment.target.y,
                width: prev.width,
                height: prev.height,
            }
        } else {
            assignment.target
        };
        match mover(
            &assignment.window_id,
            assignment.desktop_id.as_deref(),
            effective_rect,
        ) {
            Ok(()) => {
                moved_entries.push((assignment.window_id.clone(), assignment.previous.clone()));
                moved_targets.push((assignment, effective_rect));
            }
            Err(err) => {
                failed += 1;
                if first_error.is_none() {
                    first_error = Some(err);
                }
            }
        }
    }

    if moved_entries.is_empty() {
        if plan.preserve_lock && !pinned_snapshot.is_empty() {
            *pinned = pinned_snapshot;
        }
        if let Some(err) = first_error {
            return Err(err);
        }
        bail!("Could not move any tiled windows to target display");
    }

    let moved = moved_entries.len();
    let target_display_name = display_name_for_desktop(desktops, &plan.target_desktop_id);
    let batch_label = format!("{} → {}", plan.layout_title, target_display_name);
    undo.record_batch(batch_label, moved_entries);

    if plan.preserve_lock {
        let mut pinned_entries = Vec::with_capacity(moved_targets.len());
        for (assignment, effective_rect) in &moved_targets {
            let orig_win = external.iter().find(|w| w.id == assignment.window_id);
            let app_name = orig_win
                .map(|w| w.app_name.as_str())
                .filter(|n| !n.is_empty())
                .unwrap_or("")
                .to_owned();
            pinned_entries.push(PinnedTileWindow {
                window_id: assignment.window_id.clone(),
                locked_rect: *effective_rect,
                desktop_id: plan.target_desktop_id.clone(),
                app_name,
            });
        }
        pinned.set_session_with_layout(
            plan.layout_title.clone(),
            plan.layout,
            Some(plan.target_desktop_id.clone()),
            pinned_entries,
        );
    }

    let mut notes = Vec::new();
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

    let plural = if moved == 1 { "window" } else { "windows" };
    if notes.is_empty() {
        Ok(format!(
            "Moved {moved} {plural} to {target_display_name} ({})",
            plan.layout_title
        ))
    } else {
        Ok(format!(
            "Moved {moved} {plural} to {target_display_name} ({}) · {}",
            plan.layout_title,
            notes.join(", ")
        ))
    }
}

pub fn move_tiled_windows_to_display(
    explicit_source_desktop_id: Option<&str>,
    direction: Option<DisplayMoveDirection>,
    explicit_target_desktop_id: Option<&str>,
    gaps: WindowGaps,
    undo: &mut WindowUndoHistory,
    pinned: &mut PinnedTileState,
) -> Result<String> {
    let (windows, desktops) = list_windows_and_desktops()?;
    move_tiled_windows_to_display_with(
        &windows,
        &desktops,
        explicit_source_desktop_id,
        direction,
        explicit_target_desktop_id,
        gaps,
        undo,
        pinned,
        move_window_rect,
    )
}

pub fn move_tiled_windows_by_query(
    raw_query: &str,
    gaps: WindowGaps,
    undo: &mut WindowUndoHistory,
    pinned: &mut PinnedTileState,
) -> Result<String> {
    let (windows, desktops) = list_windows_and_desktops()?;
    let external: Vec<WindowInfo> = windows
        .iter()
        .filter(|w| !is_xcast_window(w))
        .cloned()
        .collect();
    let pinned_ref = (!pinned.is_empty()).then_some(&*pinned);
    let source_id = resolve_launcher_move_source_id(&external, &desktops, pinned_ref)
        .context("No active desktop display available")?;
    let target_id = parse_display_move_query(raw_query, &desktops, &source_id)
        .with_context(|| format!("No matching target display for `{raw_query}`"))?;
    move_tiled_windows_to_display_with(
        &windows,
        &desktops,
        Some(&source_id),
        None,
        Some(&target_id),
        gaps,
        undo,
        pinned,
        move_window_rect,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn apply_grid_cell_with<F>(
    windows: &[WindowInfo],
    desktops: &[DesktopInfo],
    window_id: Option<&str>,
    cell: GridCellSpec,
    slot_label: Option<&str>,
    target_desktop_id: Option<&str>,
    gaps: WindowGaps,
    undo: &mut WindowUndoHistory,
    mut mover: F,
) -> Result<String>
where
    F: FnMut(&str, Option<&str>, WindowRect) -> Result<()>,
{
    let external: Vec<&WindowInfo> = windows.iter().filter(|w| !is_xcast_window(w)).collect();
    let target_window = if let Some(id) = window_id.map(str::trim).filter(|s| !s.is_empty()) {
        external
            .iter()
            .copied()
            .find(|w| w.id == id)
            .context("Selected window is no longer available")?
    } else {
        external
            .iter()
            .copied()
            .find(|w| w.active)
            .or_else(|| external.first().copied())
            .context("No eligible external desktop window found")?
    };

    let target = compute_grid_cell_target(target_window, desktops, gaps, cell, target_desktop_id)?;
    let prev = UndoSnapshot {
        desktop_id: target_window.desktop_id.clone(),
        bounds: match target_window.bounds {
            Some(rect) => SavedBounds::Rect(rect),
            None => SavedBounds::Fullscreen,
        },
    };
    mover(&target_window.id, target.desktop_id.as_deref(), target.rect)?;
    undo.record(&target_window.id, prev);

    let win_label = if !target_window.app_name.trim().is_empty() {
        target_window.app_name.trim()
    } else if !target_window.title.trim().is_empty() {
        target_window.title.trim()
    } else {
        "Window"
    };
    let pos_label = slot_label
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| format!("{}×{} R{}C{}", cell.cols, cell.rows, cell.row + 1, cell.col + 1));
    Ok(format!("Positioned {win_label} → {pos_label}"))
}

pub fn apply_grid_cell_to_window(
    window_id: Option<&str>,
    cell: GridCellSpec,
    slot_label: Option<&str>,
    target_desktop_id: Option<&str>,
    gaps: WindowGaps,
    undo: &mut WindowUndoHistory,
) -> Result<String> {
    let (windows, desktops) = list_windows_and_desktops()?;
    apply_grid_cell_with(
        &windows,
        &desktops,
        window_id,
        cell,
        slot_label,
        target_desktop_id,
        gaps,
        undo,
        move_window_rect,
    )
}

pub fn restore_last_tiled_batch_with<F>(
    live: Option<(&[WindowInfo], &[DesktopInfo])>,
    undo: &mut WindowUndoHistory,
    mut mover: F,
) -> Result<String>
where
    F: FnMut(&str, Option<&str>, WindowRect) -> Result<()>,
{
    let batch = undo
        .pop_batch()
        .context("No tiled window batch to restore")?;
    let total = batch.entries.len();
    let mut restored = 0usize;
    let mut first_error: Option<anyhow::Error> = None;

    for (window_id, snapshot) in &batch.entries {
        let SavedBounds::Rect(rect) = snapshot.bounds else {
            if first_error.is_none() {
                first_error = Some(anyhow::anyhow!(
                    "Cannot restore non-rectangular fullscreen snapshot from fallback backend"
                ));
            }
            continue;
        };
        let desktop_id = restore_desktop_id_for_snapshot(snapshot, window_id, live);
        match mover(window_id, desktop_id, rect) {
            Ok(()) => restored += 1,
            Err(err) => {
                if first_error.is_none() {
                    first_error = Some(err);
                }
            }
        }
    }

    if restored == 0 {
        undo.record_batch(batch.label, batch.entries);
        return Err(
            first_error.unwrap_or_else(|| anyhow::anyhow!("Could not restore last tiled windows"))
        );
    }

    let plural = if restored == 1 { "window" } else { "windows" };
    if restored == total {
        Ok(format!("Restored {restored} {plural} from {}", batch.label))
    } else {
        Ok(format!(
            "Restored {restored}/{total} {plural} from {}",
            batch.label
        ))
    }
}

pub fn restore_last_tiled_batch(undo: &mut WindowUndoHistory) -> Result<String> {
    let live = list_windows_and_desktops().ok();
    restore_last_tiled_batch_with(
        live.as_ref().map(|(w, d)| (w.as_slice(), d.as_slice())),
        undo,
        move_window_rect,
    )
}

pub fn capture_layout_live(name: &str) -> Result<WindowLayout> {
    let (windows, desktops) = list_windows_and_desktops()?;
    let external: Vec<WindowInfo> = windows
        .into_iter()
        .filter(|w| !is_xcast_window(w))
        .collect();
    capture_layout(name, &external, &desktops)
}

pub fn apply_layout_live(layout: &WindowLayout, gaps: WindowGaps) -> Result<String> {
    let (windows, desktops) = list_windows_and_desktops()?;
    let moves = plan_layout_apply(layout, &windows, &desktops, gaps);
    let total = layout.slots.len();
    if moves.is_empty() {
        bail!(
            "No matching open windows found for layout '{}' (0/{total} slots matched)",
            layout.name
        );
    }
    let mut moved = 0usize;
    for mv in moves {
        if move_window_rect(&mv.window_id, mv.desktop_id.as_deref(), mv.target).is_ok() {
            moved += 1;
        }
    }
    Ok(format!(
        "Applied layout '{}': {moved}/{total} windows positioned",
        layout.name
    ))
}

#[derive(Debug, Default)]
pub struct KeepAwakeGuard {
    active: bool,
    #[cfg(not(target_os = "windows"))]
    child: Option<std::process::Child>,
}

impl KeepAwakeGuard {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_active(&self) -> bool {
        self.active
    }

    pub fn enable(&mut self) -> Result<String> {
        if self.active {
            return Ok("Keep Awake is already active".to_owned());
        }
        #[cfg(target_os = "macos")]
        {
            let mut child = Command::new("/usr/bin/caffeinate")
                .args(["-di"])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .context("Start caffeinate to keep display and system awake")?;
            if let Ok(Some(status)) = child.try_wait() {
                bail!("caffeinate exited unexpectedly ({:?})", status.code());
            }
            self.child = Some(child);
            self.active = true;
            return Ok("Keep Awake enabled (caffeinate)".to_owned());
        }
        #[cfg(target_os = "linux")]
        {
            let mut child = Command::new("systemd-inhibit")
                .args([
                    "--what=idle:sleep",
                    "--who=XCast",
                    "--why=Keep Awake",
                    "sleep",
                    "86400",
                ])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .context("Keep Awake on Linux requires systemd-inhibit")?;
            if let Ok(Some(status)) = child.try_wait() {
                bail!("systemd-inhibit exited unexpectedly ({:?})", status.code());
            }
            self.child = Some(child);
            self.active = true;
            return Ok("Keep Awake enabled (systemd-inhibit)".to_owned());
        }
        #[cfg(target_os = "windows")]
        {
            const ES_CONTINUOUS: u32 = 0x8000_0000;
            const ES_SYSTEM_REQUIRED: u32 = 0x0000_0001;
            const ES_DISPLAY_REQUIRED: u32 = 0x0000_0002;
            #[link(name = "kernel32")]
            extern "system" {
                fn SetThreadExecutionState(es_flags: u32) -> u32;
            }
            let prev =
                unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED) };
            ensure!(prev != 0, "SetThreadExecutionState failed");
            self.active = true;
            return Ok("Keep Awake enabled (SetThreadExecutionState)".to_owned());
        }
        #[allow(unreachable_code)]
        Err(anyhow::anyhow!("Keep Awake is unsupported on this OS"))
    }

    pub fn disable(&mut self) -> Result<String> {
        #[cfg(not(target_os = "windows"))]
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        #[cfg(target_os = "windows")]
        if self.active {
            const ES_CONTINUOUS: u32 = 0x8000_0000;
            #[link(name = "kernel32")]
            extern "system" {
                fn SetThreadExecutionState(es_flags: u32) -> u32;
            }
            unsafe {
                SetThreadExecutionState(ES_CONTINUOUS);
            }
        }
        self.active = false;
        Ok("Keep Awake disabled".to_owned())
    }

    pub fn toggle(&mut self) -> Result<(bool, String)> {
        if self.active {
            let msg = self.disable()?;
            Ok((false, msg))
        } else {
            let msg = self.enable()?;
            Ok((true, msg))
        }
    }
}

impl Drop for KeepAwakeGuard {
    fn drop(&mut self) {
        let _ = self.disable();
    }
}

pub fn enforce_focus_windows(session: &FocusSession) -> Result<usize> {
    if session.is_paused() || !session.rules.is_effective() {
        return Ok(0);
    }
    let Ok((windows, _)) = list_windows_and_desktops() else {
        return Ok(0);
    };
    let targets = matching_distraction_windows(&windows, &session.rules);
    let mut minimized = 0usize;
    let mut seen = HashSet::new();
    for win in targets {
        if !seen.insert(win.id.clone()) {
            continue;
        }
        if minimize_window(&win.id).is_ok() {
            minimized += 1;
        }
    }
    Ok(minimized)
}

fn minimize_window(window_id: &str) -> Result<()> {
    #[cfg(target_os = "linux")]
    {
        let id = validate_x11_window_id(window_id)?;
        return run_checked("xdotool", &["windowminimize", id]);
    }
    #[cfg(target_os = "windows")]
    {
        return win32_minimize_window(window_id);
    }
    #[cfg(target_os = "macos")]
    {
        let _ = window_id;
        return Ok(());
    }
    #[allow(unreachable_code)]
    Ok(())
}

pub fn running_app_ids_and_frontmost() -> Result<(Vec<String>, Option<String>)> {
    let (windows, _) = list_windows_and_desktops()?;
    let mut running = Vec::new();
    let mut frontmost = None;
    for win in windows {
        if is_xcast_window(&win) {
            continue;
        }
        let id = if !win.bundle_id.is_empty() {
            win.bundle_id
        } else {
            win.app_name
        };
        if id.is_empty() {
            continue;
        }
        if win.active && frontmost.is_none() {
            frontmost = Some(id.clone());
        }
        if !running.iter().any(|existing: &String| existing.eq_ignore_ascii_case(&id)) {
            running.push(id);
        }
    }
    Ok((running, frontmost))
}

pub fn polite_quit_apps(app_ids: &[String]) -> usize {
    if app_ids.is_empty() {
        return 0;
    }
    let Ok((windows, _)) = list_windows_and_desktops() else {
        return 0;
    };
    let mut closed_ids = HashSet::new();
    for win in windows {
        if is_xcast_window(&win)
            || is_protected_app(&win.bundle_id)
            || is_protected_app(&win.app_name)
        {
            continue;
        }
        let matches = app_ids.iter().any(|target| {
            let t = target.trim();
            !t.is_empty()
                && (win.bundle_id.eq_ignore_ascii_case(t) || win.app_name.eq_ignore_ascii_case(t))
        });
        if matches && close_window_politely(&win.id).is_ok() {
            closed_ids.insert(win.bundle_id.to_ascii_lowercase());
        }
    }
    closed_ids.len()
}

fn close_window_politely(window_id: &str) -> Result<()> {
    #[cfg(target_os = "linux")]
    {
        let id = validate_x11_window_id(window_id)?;
        return run_checked("wmctrl", &["-i", "-c", id]);
    }
    #[cfg(target_os = "windows")]
    {
        return win32_close_window(window_id);
    }
    #[cfg(target_os = "macos")]
    {
        let _ = window_id;
        return Ok(());
    }
    #[allow(unreachable_code)]
    Ok(())
}

#[cfg(target_os = "windows")]
fn win32_parse_hwnd(id: &str) -> Result<windows_sys::Win32::Foundation::HWND> {
    let raw: isize = id.trim().parse().context("Invalid Win32 window handle")?;
    ensure!(raw != 0, "Null Win32 window handle");
    Ok(raw as windows_sys::Win32::Foundation::HWND)
}

#[cfg(target_os = "windows")]
fn win32_list_windows_and_desktops() -> Result<(Vec<WindowInfo>, Vec<DesktopInfo>)> {
    use windows_sys::core::BOOL;
    use windows_sys::Win32::Foundation::{CloseHandle, HWND, LPARAM, RECT};
    use windows_sys::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetForegroundWindow, GetWindowRect, GetWindowTextLengthW, GetWindowTextW,
        GetWindowThreadProcessId, IsIconic, IsWindowVisible, SystemParametersInfoW,
        SPI_GETWORKAREA,
    };

    struct CollectCtx {
        foreground: HWND,
        windows: Vec<WindowInfo>,
    }

    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        if IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 {
            return 1;
        }
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return 1;
        }
        let mut buf = vec![0u16; (len as usize) + 1];
        let copied = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        if copied <= 0 {
            return 1;
        }
        let title = String::from_utf16_lossy(&buf[..copied as usize]);
        let mut rect = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        if GetWindowRect(hwnd, &mut rect) == 0 {
            return 1;
        }
        let width = (rect.right - rect.left) as f64;
        let height = (rect.bottom - rect.top) as f64;
        if width <= 1.0 || height <= 1.0 {
            return 1;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        let mut app_path = String::new();
        let mut app_name = String::new();
        if pid != 0 {
            let proc_handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if !proc_handle.is_null() {
                let mut path_buf = vec![0u16; 1024];
                let mut size = path_buf.len() as u32;
                if QueryFullProcessImageNameW(proc_handle, 0, path_buf.as_mut_ptr(), &mut size)
                    != 0
                {
                    app_path = String::from_utf16_lossy(&path_buf[..size as usize]);
                    app_name = Path::new(&app_path)
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("")
                        .to_owned();
                }
                CloseHandle(proc_handle);
            }
        }
        let ctx = &mut *(lparam as *mut CollectCtx);
        let bundle_id = app_name.to_ascii_lowercase();
        ctx.windows.push(WindowInfo {
            id: (hwnd as isize).to_string(),
            active: hwnd == ctx.foreground,
            title,
            app_name,
            app_path,
            bundle_id,
            desktop_id: "0".to_owned(),
            fullscreen: false,
            positionable: true,
            resizable: true,
            fullscreen_settable: false,
            bounds: Some(WindowRect {
                x: rect.left as f64,
                y: rect.top as f64,
                width,
                height,
            }),
        });
        1
    }

    let foreground = unsafe { GetForegroundWindow() };
    let mut ctx = CollectCtx {
        foreground,
        windows: Vec::new(),
    };
    unsafe {
        EnumWindows(Some(enum_proc), &mut ctx as *mut CollectCtx as LPARAM);
    }

    let mut work = RECT {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1040,
    };
    unsafe {
        SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut work as *mut RECT as *mut _, 0);
    }
    let desktop = DesktopInfo {
        id: "0".to_owned(),
        screen_id: "0".to_owned(),
        active: true,
        desktop_type: "normal".to_owned(),
        frame: WindowRect {
            x: work.left as f64,
            y: work.top as f64,
            width: ((work.right - work.left) as f64).max(320.0),
            height: ((work.bottom - work.top) as f64).max(240.0),
        },
    };
    Ok((ctx.windows, vec![desktop]))
}

#[cfg(target_os = "windows")]
fn win32_focus_window(window_id: &str) -> Result<()> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        IsIconic, SetForegroundWindow, ShowWindow, SW_RESTORE,
    };
    let hwnd = win32_parse_hwnd(window_id)?;
    unsafe {
        if IsIconic(hwnd) != 0 {
            ShowWindow(hwnd, SW_RESTORE);
        }
        ensure!(SetForegroundWindow(hwnd) != 0, "Could not focus Win32 window");
    }
    Ok(())
}

#[cfg(target_os = "windows")]
fn win32_set_window_rect(window_id: &str, rect: WindowRect) -> Result<()> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        IsIconic, SetWindowPos, ShowWindow, SWP_NOACTIVATE, SWP_NOZORDER, SW_RESTORE,
    };
    let hwnd = win32_parse_hwnd(window_id)?;
    unsafe {
        if IsIconic(hwnd) != 0 {
            ShowWindow(hwnd, SW_RESTORE);
        }
        let ok = SetWindowPos(
            hwnd,
            std::ptr::null_mut(),
            rect.x as i32,
            rect.y as i32,
            (rect.width as i32).max(1),
            (rect.height as i32).max(1),
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
        ensure!(ok != 0, "SetWindowPos failed for target window");
    }
    Ok(())
}

#[cfg(target_os = "windows")]
fn win32_minimize_window(window_id: &str) -> Result<()> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_MINIMIZE};
    let hwnd = win32_parse_hwnd(window_id)?;
    unsafe {
        ShowWindow(hwnd, SW_MINIMIZE);
    }
    Ok(())
}

#[cfg(target_os = "windows")]
fn win32_close_window(window_id: &str) -> Result<()> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};
    let hwnd = win32_parse_hwnd(window_id)?;
    unsafe {
        ensure!(PostMessageW(hwnd, WM_CLOSE, 0, 0) != 0, "PostMessageW(WM_CLOSE) failed");
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProcessEntry {
    pub pid: u32,
    pub cpu_percent: f32,
    pub rss_kib: u64,
    pub name: String,
    pub command: String,
}

pub fn is_protected_process(pid: u32, name: &str) -> bool {
    if pid <= 1 || pid == std::process::id() {
        return true;
    }
    let base = name
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(name)
        .trim()
        .to_ascii_lowercase();
    let trimmed = base
        .strip_suffix(".exe")
        .or_else(|| base.strip_suffix(".app"))
        .unwrap_or(&base);
    matches!(
        trimmed,
        "kernel_task"
            | "launchd"
            | "windowserver"
            | "loginwindow"
            | "finder"
            | "dock"
            | "systemuiserver"
            | "mds"
            | "mds_stores"
            | "coreaudiod"
            | "configd"
            | "opendirectoryd"
            | "securityd"
            | "trustd"
            | "systemd"
            | "init"
            | "dbus-daemon"
            | "xorg"
            | "xwayland"
            | "gnome-shell"
            | "kwin_wayland"
            | "kwin_x11"
            | "sway"
            | "hyprland"
            | "pipewire"
            | "pulseaudio"
            | "system"
            | "registry"
            | "smss"
            | "csrss"
            | "wininit"
            | "services"
            | "lsass"
            | "winlogon"
            | "dwm"
            | "explorer"
            | "xcast"
            | "xcast-desktop"
            | "xcast-launcher"
    )
}

pub fn parse_ps_output(raw: &str, max_rows: usize) -> Vec<ProcessEntry> {
    let limit = max_rows.clamp(1, 300);
    let mut rows = Vec::new();
    for line in raw.lines() {
        let rest = line.trim_start();
        if rest.is_empty() {
            continue;
        }
        let Some(p1) = rest.find(char::is_whitespace) else {
            continue;
        };
        let Ok(pid) = rest[..p1].parse::<u32>() else {
            continue;
        };
        if pid == 0 {
            continue;
        }
        let rest = rest[p1..].trim_start();
        let Some(p2) = rest.find(char::is_whitespace) else {
            continue;
        };
        let Ok(cpu_percent) = rest[..p2].parse::<f32>() else {
            continue;
        };
        let rest = rest[p2..].trim_start();
        let Some(p3) = rest.find(char::is_whitespace) else {
            continue;
        };
        let Ok(rss_kib) = rest[..p3].parse::<u64>() else {
            continue;
        };
        let command = rest[p3..].trim().to_owned();
        if command.is_empty() {
            continue;
        }
        let name = command
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(&command)
            .to_owned();
        rows.push(ProcessEntry {
            pid,
            cpu_percent: if cpu_percent.is_finite() { cpu_percent } else { 0.0 },
            rss_kib,
            name,
            command,
        });
    }
    rows.sort_by(|a, b| {
        b.cpu_percent
            .total_cmp(&a.cpu_percent)
            .then_with(|| b.rss_kib.cmp(&a.rss_kib))
            .then_with(|| a.pid.cmp(&b.pid))
    });
    rows.truncate(limit);
    rows
}

fn parse_csv_fields(line: &str) -> Vec<String> {
    let mut fields = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    let mut chars = line.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '"' {
            if in_quotes && chars.peek() == Some(&'"') {
                cur.push('"');
                chars.next();
            } else {
                in_quotes = !in_quotes;
            }
        } else if ch == ',' && !in_quotes {
            fields.push(cur.trim().to_owned());
            cur.clear();
        } else {
            cur.push(ch);
        }
    }
    fields.push(cur.trim().to_owned());
    fields
}

pub fn parse_tasklist_csv(raw: &str, max_rows: usize) -> Vec<ProcessEntry> {
    let limit = max_rows.clamp(1, 300);
    let mut rows = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let cols = parse_csv_fields(trimmed);
        if cols.len() < 5 {
            continue;
        }
        let Ok(pid) = cols[1].parse::<u32>() else {
            continue;
        };
        if pid == 0 || cols[0].is_empty() {
            continue;
        }
        let mem_digits: String = cols[4].chars().filter(|c| c.is_ascii_digit()).collect();
        let rss_kib = mem_digits.parse::<u64>().unwrap_or(0);
        rows.push(ProcessEntry {
            pid,
            cpu_percent: 0.0,
            rss_kib,
            name: cols[0].clone(),
            command: cols[0].clone(),
        });
    }
    rows.sort_by(|a, b| b.rss_kib.cmp(&a.rss_kib).then_with(|| a.pid.cmp(&b.pid)));
    rows.truncate(limit);
    rows
}

pub fn list_processes() -> Result<Vec<ProcessEntry>> {
    #[cfg(not(target_os = "windows"))]
    {
        let out = Command::new("/bin/ps")
            .args(["-axo", "pid=,pcpu=,rss=,comm="])
            .output()
            .context("Run /bin/ps")?;
        ensure!(out.status.success(), "/bin/ps failed");
        Ok(parse_ps_output(&String::from_utf8_lossy(&out.stdout), 300))
    }
    #[cfg(target_os = "windows")]
    {
        let out = Command::new("tasklist.exe")
            .args(["/FO", "CSV", "/NH"])
            .output()
            .context("Run tasklist.exe")?;
        ensure!(out.status.success(), "tasklist.exe failed");
        Ok(parse_tasklist_csv(&String::from_utf8_lossy(&out.stdout), 300))
    }
}

pub fn signal_process(pid: u32, name: &str, force: bool) -> Result<()> {
    ensure!(
        !is_protected_process(pid, name),
        "Protected system process cannot be terminated"
    );
    let pid_s = pid.to_string();
    #[cfg(not(target_os = "windows"))]
    {
        // macOS BSD /bin/kill rejects `--`; pass signal flag then numeric PID directly.
        let sig = if force { "-KILL" } else { "-TERM" };
        let status = Command::new("/bin/kill")
            .args([sig, &pid_s])
            .status()
            .with_context(|| format!("Signal PID {pid} with {sig}"))?;
        ensure!(status.success(), "Failed to send {sig} to PID {pid}");
        Ok(())
    }
    #[cfg(target_os = "windows")]
    {
        let mut args = vec!["/PID", pid_s.as_str()];
        if force {
            args.push("/F");
        }
        let status = Command::new("taskkill.exe")
            .args(&args)
            .status()
            .with_context(|| format!("Run taskkill.exe on PID {pid}"))?;
        ensure!(status.success(), "taskkill.exe failed for PID {pid}");
        Ok(())
    }
}

pub fn quit_application_by_entry(title: &str, target: &str, force: bool) -> Result<String> {
    let mut candidates = Vec::new();
    let mut push_candidate = |raw: &str| {
        let lower = raw.trim().to_ascii_lowercase();
        let clean = lower
            .strip_suffix(".exe")
            .or_else(|| lower.strip_suffix(".app"))
            .or_else(|| lower.strip_suffix(".desktop"))
            .unwrap_or(&lower)
            .to_owned();
        for item in [lower, clean] {
            if !item.is_empty() && !candidates.contains(&item) {
                candidates.push(item);
            }
        }
    };
    push_candidate(title);
    let target_path = Path::new(target);
    if let Some(name) = target_path.file_name().and_then(|s| s.to_str()) {
        push_candidate(name);
    }
    if let Some(stem) = target_path.file_stem().and_then(|s| s.to_str()) {
        push_candidate(stem);
    }
    ensure!(
        !candidates.is_empty()
            && !candidates
                .iter()
                .any(|c| is_protected_app(c) || is_protected_process(2, c)),
        "Protected or XCast application cannot be terminated"
    );

    if !force {
        let closed = polite_quit_apps(&candidates);
        if closed > 0 {
            return Ok(format!("Requested quit for {title}"));
        }
    }

    let procs = list_processes()?;
    let matching: Vec<_> = procs
        .into_iter()
        .filter(|proc| {
            let lower = proc.name.to_ascii_lowercase();
            let clean = lower.strip_suffix(".exe").unwrap_or(&lower);
            !is_protected_process(proc.pid, &proc.name)
                && candidates.iter().any(|c| c == &lower || c == clean)
        })
        .collect();
    ensure!(!matching.is_empty(), "{title} is not currently running");

    let mut signaled = 0usize;
    let mut last_err = None;
    for proc in matching {
        match signal_process(proc.pid, &proc.name, force) {
            Ok(()) => signaled += 1,
            Err(err) => last_err = Some(err),
        }
    }
    if signaled == 0 {
        return Err(last_err.unwrap_or_else(|| anyhow::anyhow!("Could not signal {title}")));
    }
    Ok(format!(
        "{} {title} ({signaled} process{})",
        if force { "Force-quit" } else { "Quit" },
        if signaled == 1 { "" } else { "es" }
    ))
}

pub fn quit_all_applications() -> Result<usize> {
    #[cfg(target_os = "macos")]
    {
        let out = Command::new("osascript")
            .args([
                "-e",
                r#"tell application "System Events" to get name of every application process whose background only is false"#,
            ])
            .output()
            .context("List running macOS applications via System Events")?;
        ensure!(
            out.status.success(),
            "Listing running apps requires macOS Automation permission for System Events"
        );
        let raw = String::from_utf8_lossy(&out.stdout);
        let mut quit_count = 0usize;
        for part in raw.split(',') {
            let name = part.trim();
            if name.is_empty()
                || name.contains('"')
                || name.contains('\\')
                || name.chars().any(char::is_control)
                || is_protected_app(name)
                || is_protected_process(2, name)
            {
                continue;
            }
            let script = format!("tell application \"{name}\" to quit");
            if Command::new("osascript")
                .args(["-e", &script])
                .status()
                .is_ok_and(|s| s.success())
            {
                quit_count += 1;
            }
        }
        Ok(quit_count)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let (windows, _) = list_windows_and_desktops()?;
        let mut ids = Vec::new();
        for win in windows {
            if is_xcast_window(&win)
                || is_protected_app(&win.bundle_id)
                || is_protected_app(&win.app_name)
                || is_protected_process(2, &win.bundle_id)
                || is_protected_process(2, &win.app_name)
            {
                continue;
            }
            let id = if !win.bundle_id.is_empty() {
                win.bundle_id
            } else {
                win.app_name
            };
            if !id.is_empty() && !ids.iter().any(|existing: &String| existing.eq_ignore_ascii_case(&id)) {
                ids.push(id);
            }
        }
        Ok(polite_quit_apps(&ids))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_uri_rejects_untrusted_schemes_and_system_commands_mark_destructive_items() {
        assert!(open_game_uri("file:///bin/sh").is_err());
        assert!(open_game_uri("steam://rungameid/123;rm").is_err());
        let cmds = system_commands();
        assert!(cmds.iter().any(|c| c.id == "lock-screen" && !c.destructive));
        assert!(cmds.iter().any(|c| c.id == "media-play-pause" && !c.destructive));
        assert!(cmds.iter().any(|c| c.id == "media-next" && !c.destructive));
        assert!(cmds.iter().any(|c| c.id == "media-previous" && !c.destructive));
        assert!(cmds.iter().any(|c| c.id == "quit-all-apps" && c.destructive));
        assert!(cmds.iter().any(|c| c.id == "restart" && c.destructive));
        assert!(cmds.iter().any(|c| c.id == "empty-trash" && c.destructive));
    }

    #[test]
    fn process_parsers_and_protection_guard_handle_unix_and_windows_output() {
        assert!(is_protected_process(0, "anything"));
        assert!(is_protected_process(1, "launchd"));
        assert!(is_protected_process(std::process::id(), "custom"));
        for sys_name in [
            "/System/Library/CoreServices/WindowServer",
            "/usr/lib/systemd/systemd",
            "C:\\Windows\\explorer.exe",
            "Finder",
            "xcast-launcher",
        ] {
            assert!(is_protected_process(999, sys_name), "{sys_name}");
        }
        assert!(!is_protected_process(4321, "firefox"));

        let ps_raw = "\
  101  2.5  20480 /usr/bin/python3
  202 18.0 102400 /Applications/Google Chrome.app/Contents/MacOS/Google Chrome Helper
    0  0.0      0 kernel
  invalid line
";
        let ps_rows = parse_ps_output(ps_raw, 10);
        assert_eq!(ps_rows.len(), 2);
        assert_eq!(ps_rows[0].pid, 202);
        assert_eq!(ps_rows[0].name, "Google Chrome Helper");
        assert_eq!(ps_rows[1].pid, 101);
        assert_eq!(ps_rows[1].name, "python3");

        let csv_raw = "\
\"System Idle Process\",\"0\",\"Services\",\"0\",\"8 K\"
\"notepad.exe\",\"4120\",\"Console\",\"1\",\"14,200 K\"
\"firefox.exe\",\"5100\",\"Console\",\"1\",\"420,100 K\"
";
        let win_rows = parse_tasklist_csv(csv_raw, 10);
        assert_eq!(win_rows.len(), 2);
        assert_eq!(win_rows[0].name, "firefox.exe");
        assert_eq!(win_rows[0].rss_kib, 420_100);
        assert_eq!(win_rows[1].pid, 4120);
        assert_eq!(win_rows[1].rss_kib, 14_200);
    }

    #[test]
    fn file_folder_browse_sort_and_preview_respect_symlinks_and_order() {
        let dir = tempfile::tempdir().unwrap();
        let sub = dir.path().join("alpha-folder");
        fs::create_dir_all(&sub).unwrap();
        let small = dir.path().join("beta.txt");
        let big = dir.path().join("alpha.bin");
        fs::write(&small, "hello preview line\nsecond line").unwrap();
        fs::write(&big, vec![0u8, 1, 2, 3, 4, 5, 6, 7, 8, 9]).unwrap();
        fs::write(dir.path().join(".hidden"), "secret").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&small, dir.path().join("link-to-beta.txt")).unwrap();

        let by_name =
            list_directory_entries(dir.path(), "", FileSortOrder::NameAsc, 50).unwrap();
        assert_eq!(by_name[0].name, "alpha-folder");
        assert!(by_name[0].is_dir);
        assert!(!by_name.iter().any(|e| e.name.starts_with('.')));
        assert!(!by_name.iter().any(|e| e.name == "link-to-beta.txt"));

        let by_size =
            list_directory_entries(dir.path(), "", FileSortOrder::SizeDesc, 50).unwrap();
        let small_idx = by_size.iter().position(|e| e.name == "beta.txt").unwrap();
        assert!(small_idx < by_size.len());
        let big_entry = by_size.iter().find(|e| e.name == "alpha.bin").unwrap();
        assert_eq!(big_entry.size_bytes, 10);

        let text_prev = inspect_file_preview(&small).unwrap();
        assert_eq!(text_prev.kind, "File");
        assert!(text_prev
            .text_excerpt
            .as_deref()
            .is_some_and(|s| s.contains("hello preview line")));

        let bin_prev = inspect_file_preview(&big).unwrap();
        assert_eq!(bin_prev.kind, "File");
        assert_eq!(bin_prev.text_excerpt, None);

        let dir_prev = inspect_file_preview(&sub).unwrap();
        assert_eq!(dir_prev.kind, "Folder");
        assert_eq!(dir_prev.size_label, "--");

        #[cfg(unix)]
        {
            let link_prev = inspect_file_preview(&dir.path().join("link-to-beta.txt")).unwrap();
            assert_eq!(link_prev.kind, "Symlink");
            assert_eq!(link_prev.text_excerpt, None);
        }
    }

    #[test]
    fn file_search_filters_hidden_and_ranks_recent_matches() {
        let dir = tempfile::tempdir().unwrap();
        let notes_dir = dir.path().join("Documents");
        let hidden_dir = dir.path().join(".git");
        fs::create_dir_all(&notes_dir).unwrap();
        fs::create_dir_all(&hidden_dir).unwrap();
        fs::write(notes_dir.join("roadmap-notes.md"), "alpha").unwrap();
        fs::write(notes_dir.join("budget.csv"), "1,2").unwrap();
        fs::write(hidden_dir.join("roadmap-secret.txt"), "hidden").unwrap();

        let all = search_files_in_roots(&[dir.path().to_path_buf()], "", 20);
        assert_eq!(all.len(), 2);
        assert!(!all.iter().any(|f| f.name.contains("secret")));

        let matching = search_files_in_roots(&[dir.path().to_path_buf()], "roadmap", 20);
        assert_eq!(matching.len(), 1);
        assert_eq!(matching[0].name, "roadmap-notes.md");
    }

    #[test]
    fn run_target_classifies_urls_paths_and_shell_and_executes_bounded_commands() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("hello.txt");
        fs::write(&file, "hi").unwrap();

        assert_eq!(
            classify_run_target(&file.to_string_lossy()).unwrap(),
            RunTarget::LocalPath(file)
        );
        assert_eq!(
            classify_run_target("https://example.test/docs").unwrap(),
            RunTarget::WebUrl("https://example.test/docs".into())
        );
        assert_eq!(
            classify_run_target("echo hello").unwrap(),
            RunTarget::ShellCommand("echo hello".into())
        );

        let ok = execute_shell_command("echo xcast_test_ok", Duration::from_secs(5)).unwrap();
        assert_eq!(ok.exit_code, 0);
        assert!(!ok.timed_out);
        assert!(ok.stdout.contains("xcast_test_ok"));

        #[cfg(target_os = "windows")]
        let slow_cmd = "ping -n 4 127.0.0.1 >nul 2>&1";
        #[cfg(not(target_os = "windows"))]
        let slow_cmd = "sleep 2";
        let timed = execute_shell_command(slow_cmd, Duration::from_millis(80)).unwrap();
        assert!(timed.timed_out);
    }

    #[test]
    fn wmctrl_parsers_extract_valid_rows_and_ignore_malformed_lines() {
        let win_out = "\
0x04000003  0 100  50   1280 720  code.Code             myhost   Visual Studio Code — main.rs
malformed row without enough columns
0x05000001 -1 0    0    -10  500  bad.Width             myhost   Invalid width
not_hex     0 10   10   800  600  bad.Id                myhost   Invalid ID
0x06000007  1 200  120  900  650  firefox.Firefox       myhost   Docs
";
        let windows = parse_wmctrl_windows(win_out);
        assert_eq!(windows.len(), 2);
        assert_eq!(windows[0].id, "0x04000003");
        assert_eq!(windows[0].app_name, "Code");
        assert_eq!(windows[0].bundle_id, "code.code");
        assert_eq!(windows[0].title, "Visual Studio Code — main.rs");
        assert_eq!(
            windows[0].bounds,
            Some(WindowRect {
                x: 100.0,
                y: 50.0,
                width: 1280.0,
                height: 720.0
            })
        );
        assert_eq!(windows[1].desktop_id, "1");
        assert_eq!(windows[1].app_name, "Firefox");

        let desk_out = "\
0  * DG: 2560x1440  VP: 0,0  WA: 0,32 2560x1408  Workspace 1
1  - DG: 1920x1080  VP: N/A  WA: N/A  Workspace 2
bad line
";
        let desktops = parse_wmctrl_desktops(desk_out);
        assert_eq!(desktops.len(), 2);
        assert!(desktops[0].active);
        assert_eq!(
            desktops[0].frame,
            WindowRect {
                x: 0.0,
                y: 32.0,
                width: 2560.0,
                height: 1408.0
            }
        );
        assert!(!desktops[1].active);
        assert_eq!(desktops[1].frame.width, 1920.0);
    }

    #[test]
    fn focus_distraction_matcher_excludes_xcast_and_protected_apps() {
        let windows = vec![
            WindowInfo {
                id: "1".into(),
                active: false,
                title: "XCast".into(),
                app_name: "XCast".into(),
                app_path: String::new(),
                bundle_id: "cc.corrin.xcast".into(),
                desktop_id: "0".into(),
                fullscreen: false,
                positionable: true,
                resizable: true,
                fullscreen_settable: false,
                bounds: None,
            },
            WindowInfo {
                id: "2".into(),
                active: false,
                title: "Finder".into(),
                app_name: "Finder".into(),
                app_path: String::new(),
                bundle_id: "com.apple.finder".into(),
                desktop_id: "0".into(),
                fullscreen: false,
                positionable: true,
                resizable: true,
                fullscreen_settable: false,
                bounds: None,
            },
            WindowInfo {
                id: "3".into(),
                active: false,
                title: "Discord".into(),
                app_name: "Discord".into(),
                app_path: String::new(),
                bundle_id: "com.hnc.Discord".into(),
                desktop_id: "0".into(),
                fullscreen: false,
                positionable: true,
                resizable: true,
                fullscreen_settable: false,
                bounds: None,
            },
        ];
        let rules = FocusRuleSet {
            mode: xcast_core::focus::FocusMode::Block,
            categories: vec!["messaging".into()],
            apps: Vec::new(),
            domains: Vec::new(),
        };
        let matched = matching_distraction_windows(&windows, &rules);
        assert_eq!(matched.len(), 1);
        assert_eq!(matched[0].id, "3");
    }

    #[test]
    fn keep_awake_guard_starts_inactive_and_disable_is_idempotent() {
        let mut guard = KeepAwakeGuard::new();
        assert!(!guard.is_active());
        assert!(guard.disable().is_ok());
        assert!(!guard.is_active());
    }

    #[test]
    fn step_volume_scalar_clamps_bounds_and_handles_nan() {
        assert!((step_volume_scalar(0.0, -0.1) - 0.0).abs() < f32::EPSILON);
        assert!((step_volume_scalar(1.0, 0.1) - 1.0).abs() < f32::EPSILON);
        assert!((step_volume_scalar(0.5, 0.1) - 0.6).abs() < 1e-6);
        assert!((step_volume_scalar(0.5, -0.1) - 0.4).abs() < 1e-6);
        assert!((step_volume_scalar(f32::NAN, 0.1) - 0.6).abs() < 1e-6);
        assert!((step_volume_scalar(0.5, f32::NAN) - 0.5).abs() < f32::EPSILON);
    }

    #[test]
    fn tile_app_windows_grid_cell_and_batch_undo_exclude_xcast_and_restore_cleanly() {
        let desktops = vec![
            DesktopInfo {
                id: "0".into(),
                screen_id: "screen-0".into(),
                active: true,
                desktop_type: "normal".into(),
                frame: WindowRect {
                    x: 0.0,
                    y: 0.0,
                    width: 1920.0,
                    height: 1080.0,
                },
            },
            DesktopInfo {
                id: "1".into(),
                screen_id: "screen-1".into(),
                active: true,
                desktop_type: "normal".into(),
                frame: WindowRect {
                    x: 1920.0,
                    y: 0.0,
                    width: 1920.0,
                    height: 1080.0,
                },
            },
        ];
        let mk_win = |id: &str, app: &str, bundle: &str, active: bool, desk: &str, x: f64| WindowInfo {
            id: id.into(),
            active,
            title: format!("{app} Window {id}"),
            app_name: app.into(),
            app_path: String::new(),
            bundle_id: bundle.into(),
            desktop_id: desk.into(),
            fullscreen: false,
            positionable: true,
            resizable: true,
            fullscreen_settable: false,
            bounds: Some(WindowRect {
                x,
                y: 40.0,
                width: 800.0,
                height: 600.0,
            }),
        };
        let windows = vec![
            mk_win("0x1", "XCast", "dev.xcast.launcher", true, "0", 10.0),
            mk_win("0x2", "xcast-launcher.exe", "xcast-launcher.exe", false, "0", 20.0),
            mk_win("0x10", "Code", "code.code", true, "0", 50.0),
            mk_win("0x11", "Code", "code.code", false, "0", 300.0),
            mk_win("0x12", "Code", "code.code", false, "1", 2000.0),
            mk_win("0x20", "Firefox", "firefox.firefox", false, "0", 100.0),
        ];

        assert!(is_xcast_window(&windows[0]));
        assert!(is_xcast_window(&windows[1]));
        assert!(!is_xcast_window(&windows[2]));

        let mut undo = WindowUndoHistory::default();
        let mut moves: Vec<(String, Option<String>, WindowRect)> = Vec::new();
        let msg = tile_app_windows_with(
            &windows,
            &desktops,
            &AppMatch::ActiveApp,
            Some("0"),
            TileScope::ActiveDisplay,
            AppTileLayout::HalvesHorizontal,
            WindowGaps::default(),
            &mut undo,
            None,
            |id, desk, rect| {
                moves.push((id.to_owned(), desk.map(str::to_owned), rect));
                Ok(())
            },
        )
        .expect("tile active app on active display");
        assert!(msg.contains("Tiled 2 Code windows"));
        assert_eq!(moves.len(), 2);
        assert_eq!(moves[0].0, "0x10");
        assert_eq!(moves[0].1, None);
        assert_eq!(moves[0].2, WindowRect { x: 0.0, y: 0.0, width: 960.0, height: 1080.0 });
        assert_eq!(moves[1].0, "0x11");
        assert_eq!(moves[1].2, WindowRect { x: 960.0, y: 0.0, width: 960.0, height: 1080.0 });
        assert_eq!(undo.batch_count(), 1);
        assert_eq!(undo.window_count(), 2);

        // Batch restore rolls back both windows and clears the batch.
        let mut restores: Vec<(String, Option<String>, WindowRect)> = Vec::new();
        let restore_msg = restore_last_tiled_batch_with(
            Some((&windows, &desktops)),
            &mut undo,
            |id, desk, rect| {
                restores.push((id.to_owned(), desk.map(str::to_owned), rect));
                Ok(())
            },
        )
        .expect("restore last tiled batch");
        assert!(restore_msg.contains("Restored 2 windows"));
        assert_eq!(restores.len(), 2);
        assert_eq!(restores[0].0, "0x10");
        assert_eq!(restores[0].1, None); // already on desktop 0 -> no unnecessary desktop switch
        assert_eq!(restores[0].2.x, 50.0);
        assert_eq!(undo.batch_count(), 0);
        assert_eq!(undo.window_count(), 0);

        // Individual grid positioning targets a specific window (e.g. Firefox) on display 1 (eighths cell #3).
        let mut pos_moves: Vec<(String, Option<String>, WindowRect)> = Vec::new();
        let cell = GridCellSpec::new(4, 2, 2, 0).unwrap();
        let pos_msg = apply_grid_cell_with(
            &windows,
            &desktops,
            Some("0x20"),
            cell,
            Some("Top Row · Col 3/4 (Eighth #3)"),
            Some("1"),
            WindowGaps::default(),
            &mut undo,
            |id, desk, rect| {
                pos_moves.push((id.to_owned(), desk.map(str::to_owned), rect));
                Ok(())
            },
        )
        .expect("position Firefox on display 1");
        assert!(pos_msg.contains("Firefox"));
        assert_eq!(pos_moves.len(), 1);
        assert_eq!(pos_moves[0].0, "0x20");
        assert_eq!(pos_moves[0].1.as_deref(), Some("1"));
        assert_eq!(
            pos_moves[0].2,
            WindowRect {
                x: 1920.0 + 960.0,
                y: 0.0,
                width: 480.0,
                height: 540.0,
            }
        );
        assert_eq!(undo.len_for("0x20"), 1);

        // Failed batch restore must re-record the batch so undo state is not lost.
        tile_app_windows_with(
            &windows,
            &desktops,
            &AppMatch::AppName("Code".into()),
            Some("0"),
            TileScope::AllDisplays,
            AppTileLayout::ThirdsHorizontal,
            WindowGaps::default(),
            &mut undo,
            None,
            |_, _, _| Ok(()),
        )
        .expect("tile across all displays");
        assert_eq!(undo.batch_count(), 1);
        let failed = restore_last_tiled_batch_with(
            Some((&windows, &desktops)),
            &mut undo,
            |_, _, _| bail!("simulated compositor error"),
        );
        assert!(failed.is_err());
        assert_eq!(undo.batch_count(), 1, "failed restore must preserve undo batch");
    }

    #[test]
    fn move_tiled_windows_to_display_replans_pinned_layout_transfers_lock_and_undoes() {
        let desktops = vec![
            DesktopInfo {
                id: "0".into(),
                screen_id: "screen-0".into(),
                active: true,
                desktop_type: "normal".into(),
                frame: WindowRect {
                    x: 0.0,
                    y: 0.0,
                    width: 1920.0,
                    height: 1080.0,
                },
            },
            DesktopInfo {
                id: "1".into(),
                screen_id: "screen-1".into(),
                active: true,
                desktop_type: "normal".into(),
                frame: WindowRect {
                    x: 1920.0,
                    y: 0.0,
                    width: 2560.0,
                    height: 1440.0,
                },
            },
        ];
        let mk_win = |id: &str, active: bool, x: f64| WindowInfo {
            id: id.into(),
            active,
            title: format!("Win {id}"),
            app_name: "Code".into(),
            app_path: String::new(),
            bundle_id: "code.code".into(),
            desktop_id: "0".into(),
            fullscreen: false,
            positionable: true,
            resizable: true,
            fullscreen_settable: false,
            bounds: Some(WindowRect {
                x,
                y: 40.0,
                width: 600.0,
                height: 500.0,
            }),
        };
        let mut windows = vec![
            mk_win("0x10", true, 50.0),
            mk_win("0x11", false, 960.0),
        ];
        let mut undo = WindowUndoHistory::default();
        let mut pinned = PinnedTileState::default();

        tile_app_windows_with(
            &windows,
            &desktops,
            &AppMatch::ActiveApp,
            Some("0"),
            TileScope::ActiveDisplay,
            AppTileLayout::HalvesHorizontal,
            WindowGaps::default(),
            &mut undo,
            Some(&mut pinned),
            |_, _, _| Ok(()),
        )
        .unwrap();
        assert_eq!(pinned.layout, Some(AppTileLayout::HalvesHorizontal));
        assert_eq!(pinned.source_desktop_id.as_deref(), Some("0"));
        assert_eq!(pinned.len(), 2);

        // Update live window bounds to match Display 0 halves before moving to Display 1.
        windows[0].bounds = Some(WindowRect {
            x: 0.0,
            y: 0.0,
            width: 960.0,
            height: 1080.0,
        });
        windows[1].bounds = Some(WindowRect {
            x: 960.0,
            y: 0.0,
            width: 960.0,
            height: 1080.0,
        });

        let mut moved = Vec::new();
        let move_msg = move_tiled_windows_to_display_with(
            &windows,
            &desktops,
            None,
            Some(DisplayMoveDirection::Next),
            None,
            WindowGaps::default(),
            &mut undo,
            &mut pinned,
            |id, desk, rect| {
                moved.push((id.to_owned(), desk.map(str::to_owned), rect));
                Ok(())
            },
        )
        .unwrap();
        assert!(move_msg.contains("Moved 2 windows to Display 2"));
        assert_eq!(moved.len(), 2);
        assert_eq!(moved[0].1.as_deref(), Some("1"));
        assert_eq!(
            moved[0].2,
            WindowRect {
                x: 1920.0,
                y: 0.0,
                width: 1280.0,
                height: 1440.0,
            }
        );
        assert_eq!(
            moved[1].2,
            WindowRect {
                x: 3200.0,
                y: 0.0,
                width: 1280.0,
                height: 1440.0,
            }
        );
        assert_eq!(pinned.source_desktop_id.as_deref(), Some("1"));
        assert_eq!(pinned.layout, Some(AppTileLayout::HalvesHorizontal));

        // Batch undo returns both windows back to Display 0.
        let mut restored = Vec::new();
        restore_last_tiled_batch_with(
            Some((&windows, &desktops)),
            &mut undo,
            |id, desk, rect| {
                restored.push((id.to_owned(), desk.map(str::to_owned), rect));
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(restored.len(), 2);
        assert!(restored.iter().all(|(_, _, r)| r.x < 1920.0));

        // Unlocked proportional move leaves pinned empty.
        pinned.clear();
        let mut unlocked_moves = Vec::new();
        let unlocked_msg = move_tiled_windows_to_display_with(
            &windows,
            &desktops,
            Some("0"),
            None,
            Some("1"),
            WindowGaps::default(),
            &mut undo,
            &mut pinned,
            |id, desk, rect| {
                unlocked_moves.push((id.to_owned(), desk.map(str::to_owned), rect));
                Ok(())
            },
        )
        .unwrap();
        assert!(unlocked_msg.contains("Moved 2 windows to Display 2 (Display Layout)"));
        assert!(pinned.is_empty());
        assert_eq!(unlocked_moves[0].2.width, 1280.0);
    }
}
