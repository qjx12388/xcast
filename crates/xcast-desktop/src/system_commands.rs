use anyhow::{bail, Context, Result};
use std::process::Command;
use xcast_core::{Entry, EntryKind};

#[derive(Clone, Copy)]
pub struct SystemCommandSpec {
    pub id: &'static str,
    pub title: &'static str,
    pub subtitle: &'static str,
    pub destructive: bool,
    pub confirm_title: Option<&'static str>,
    pub confirm_message: Option<&'static str>,
    pub confirm_button: Option<&'static str>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum CommandPlan {
    Single {
        program: &'static str,
        args: &'static [&'static str],
        message: &'static str,
    },
    ToggleHiddenFiles,
    ToggleAppearance,
    ToggleMute,
    AdjustVolume(i32),
    SetVolume(u8),
    ToggleWifi,
    ToggleDnd,
    QuitAllApps,
    ToggleBluetooth,
}

const CATALOG: &[SystemCommandSpec] = &[
    SystemCommandSpec {
        id: "xcast:sys-lock-screen",
        title: "Lock Screen",
        subtitle: "Lock this Mac immediately (requires Accessibility)",
        destructive: false,
        confirm_title: None,
        confirm_message: None,
        confirm_button: None,
    },
    SystemCommandSpec {
        id: "xcast:sys-sleep",
        title: "Sleep",
        subtitle: "Put this Mac to sleep",
        destructive: false,
        confirm_title: None,
        confirm_message: None,
        confirm_button: None,
    },
    SystemCommandSpec {
        id: "xcast:sys-sleep-displays",
        title: "Sleep Displays",
        subtitle: "Turn off displays immediately",
        destructive: false,
        confirm_title: None,
        confirm_message: None,
        confirm_button: None,
    },
    SystemCommandSpec {
        id: "xcast:sys-screen-saver",
        title: "Start Screen Saver",
        subtitle: "Start the macOS screen saver",
        destructive: false,
        confirm_title: None,
        confirm_message: None,
        confirm_button: None,
    },
    SystemCommandSpec {
        id: "xcast:sys-logout",
        title: "Log Out",
        subtitle: "Log out of the current macOS user session",
        destructive: true,
        confirm_title: Some("Log Out?"),
        confirm_message: Some("Log out of your current macOS session? Unsaved work may be lost."),
        confirm_button: Some("Log Out"),
    },
    SystemCommandSpec {
        id: "xcast:sys-restart",
        title: "Restart",
        subtitle: "Restart this Mac",
        destructive: true,
        confirm_title: Some("Restart Mac?"),
        confirm_message: Some("Restart your Mac now? Unsaved work may be lost."),
        confirm_button: Some("Restart"),
    },
    SystemCommandSpec {
        id: "xcast:sys-shutdown",
        title: "Shut Down",
        subtitle: "Shut down this Mac",
        destructive: true,
        confirm_title: Some("Shut Down Mac?"),
        confirm_message: Some("Shut down your Mac now? Unsaved work may be lost."),
        confirm_button: Some("Shut Down"),
    },
    SystemCommandSpec {
        id: "xcast:sys-empty-trash",
        title: "Empty Trash",
        subtitle: "Permanently erase items in the Trash",
        destructive: true,
        confirm_title: Some("Empty Trash?"),
        confirm_message: Some("Permanently erase all items in the Trash? This cannot be undone."),
        confirm_button: Some("Empty Trash"),
    },
    SystemCommandSpec {
        id: "xcast:sys-toggle-hidden-files",
        title: "Toggle Hidden Files",
        subtitle: "Show or hide hidden files in Finder",
        destructive: false,
        confirm_title: None,
        confirm_message: None,
        confirm_button: None,
    },
    SystemCommandSpec {
        id: "xcast:sys-toggle-appearance",
        title: "Toggle System Appearance",
        subtitle: "Switch macOS between Light and Dark Mode",
        destructive: false,
        confirm_title: None,
        confirm_message: None,
        confirm_button: None,
    },
    SystemCommandSpec {
        id: "xcast:sys-toggle-mute",
        title: "Toggle Mute",
        subtitle: "Mute or unmute system output audio",
        destructive: false,
        confirm_title: None,
        confirm_message: None,
        confirm_button: None,
    },
    SystemCommandSpec {
        id: "xcast:sys-volume-up",
        title: "Volume Up",
        subtitle: "Increase system output volume by 10%",
        destructive: false,
        confirm_title: None,
        confirm_message: None,
        confirm_button: None,
    },
    SystemCommandSpec {
        id: "xcast:sys-volume-down",
        title: "Volume Down",
        subtitle: "Decrease system output volume by 10%",
        destructive: false,
        confirm_title: None,
        confirm_message: None,
        confirm_button: None,
    },
    SystemCommandSpec {
        id: "xcast:sys-volume-0",
        title: "Set Volume to 0%",
        subtitle: "Mute system output volume to 0%",
        destructive: false,
        confirm_title: None,
        confirm_message: None,
        confirm_button: None,
    },
    SystemCommandSpec {
        id: "xcast:sys-volume-25",
        title: "Set Volume to 25%",
        subtitle: "Set system output volume to 25%",
        destructive: false,
        confirm_title: None,
        confirm_message: None,
        confirm_button: None,
    },
    SystemCommandSpec {
        id: "xcast:sys-volume-50",
        title: "Set Volume to 50%",
        subtitle: "Set system output volume to 50%",
        destructive: false,
        confirm_title: None,
        confirm_message: None,
        confirm_button: None,
    },
    SystemCommandSpec {
        id: "xcast:sys-volume-75",
        title: "Set Volume to 75%",
        subtitle: "Set system output volume to 75%",
        destructive: false,
        confirm_title: None,
        confirm_message: None,
        confirm_button: None,
    },
    SystemCommandSpec {
        id: "xcast:sys-volume-100",
        title: "Set Volume to 100%",
        subtitle: "Set system output volume to 100%",
        destructive: false,
        confirm_title: None,
        confirm_message: None,
        confirm_button: None,
    },
    SystemCommandSpec {
        id: "xcast:sys-eject-all-disks",
        title: "Eject All Disks",
        subtitle: "Safely eject all ejectable external volumes via Finder",
        destructive: false,
        confirm_title: None,
        confirm_message: None,
        confirm_button: None,
    },
    SystemCommandSpec {
        id: "xcast:sys-media-play-pause",
        title: "Media: Play / Pause",
        subtitle: "Toggle playback in running Music or Spotify app",
        destructive: false,
        confirm_title: None,
        confirm_message: None,
        confirm_button: None,
    },
    SystemCommandSpec {
        id: "xcast:sys-media-next",
        title: "Media: Next Track",
        subtitle: "Skip to the next track in running Music or Spotify app",
        destructive: false,
        confirm_title: None,
        confirm_message: None,
        confirm_button: None,
    },
    SystemCommandSpec {
        id: "xcast:sys-media-previous",
        title: "Media: Previous Track",
        subtitle: "Return to the previous track in running Music or Spotify app",
        destructive: false,
        confirm_title: None,
        confirm_message: None,
        confirm_button: None,
    },
    SystemCommandSpec {
        id: "xcast:sys-toggle-wifi",
        title: "Toggle Wi-Fi",
        subtitle: "Turn macOS Wi-Fi power on or off",
        destructive: false,
        confirm_title: None,
        confirm_message: None,
        confirm_button: None,
    },
    SystemCommandSpec {
        id: "xcast:sys-toggle-dnd",
        title: "Toggle Do Not Disturb",
        subtitle: "Run the 'Toggle Do Not Disturb' Shortcut or Focus toggle",
        destructive: false,
        confirm_title: None,
        confirm_message: None,
        confirm_button: None,
    },
    SystemCommandSpec {
        id: "xcast:sys-quit-all-apps",
        title: "Quit All Applications",
        subtitle: "Gracefully quit all open user applications except XCast and Finder",
        destructive: true,
        confirm_title: Some("Quit All Applications?"),
        confirm_message: Some("Ask all running user applications (except XCast and Finder) to quit gracefully?"),
        confirm_button: Some("Quit All Apps"),
    },
    SystemCommandSpec {
        id: "xcast:sys-toggle-bluetooth",
        title: "Toggle Bluetooth",
        subtitle: "Toggle Bluetooth via blueutil or open macOS Bluetooth Settings",
        destructive: false,
        confirm_title: None,
        confirm_message: None,
        confirm_button: None,
    },
];

#[cfg(test)]
pub fn catalog() -> &'static [SystemCommandSpec] {
    CATALOG
}

pub fn find(id: &str) -> Option<&'static SystemCommandSpec> {
    CATALOG.iter().find(|spec| spec.id == id)
}

pub fn entries() -> Vec<Entry> {
    CATALOG
        .iter()
        .map(|spec| Entry {
            id: spec.id.into(),
            kind: EntryKind::Command,
            title: spec.title.into(),
            subtitle: spec.subtitle.into(),
            target: String::new(),
        })
        .collect()
}

fn plan_for(id: &str) -> Option<CommandPlan> {
    match id {
        "xcast:sys-lock-screen" => Some(CommandPlan::Single {
            program: "/usr/bin/osascript",
            args: &[
                "-e",
                r#"tell application "System Events" to keystroke "q" using {control down, command down}"#,
            ],
            message: "Screen locked",
        }),
        "xcast:sys-sleep" => Some(CommandPlan::Single {
            program: "/usr/bin/osascript",
            args: &["-e", r#"tell application "System Events" to sleep"#],
            message: "Sleeping Mac…",
        }),
        "xcast:sys-sleep-displays" => Some(CommandPlan::Single {
            program: "/usr/bin/pmset",
            args: &["displaysleepnow"],
            message: "Displays put to sleep",
        }),
        "xcast:sys-screen-saver" => Some(CommandPlan::Single {
            program: "/usr/bin/open",
            args: &["-a", "ScreenSaverEngine"],
            message: "Screen saver started",
        }),
        "xcast:sys-logout" => Some(CommandPlan::Single {
            program: "/usr/bin/osascript",
            args: &["-e", r#"tell application "System Events" to log out"#],
            message: "Logging out…",
        }),
        "xcast:sys-restart" => Some(CommandPlan::Single {
            program: "/usr/bin/osascript",
            args: &["-e", r#"tell application "System Events" to restart"#],
            message: "Restarting Mac…",
        }),
        "xcast:sys-shutdown" => Some(CommandPlan::Single {
            program: "/usr/bin/osascript",
            args: &["-e", r#"tell application "System Events" to shut down"#],
            message: "Shutting down Mac…",
        }),
        "xcast:sys-empty-trash" => Some(CommandPlan::Single {
            program: "/usr/bin/osascript",
            args: &["-e", r#"tell application "Finder" to empty the trash"#],
            message: "Trash emptied",
        }),
        "xcast:sys-toggle-hidden-files" => Some(CommandPlan::ToggleHiddenFiles),
        "xcast:sys-toggle-appearance" => Some(CommandPlan::ToggleAppearance),
        "xcast:sys-toggle-mute" => Some(CommandPlan::ToggleMute),
        "xcast:sys-volume-up" => Some(CommandPlan::AdjustVolume(10)),
        "xcast:sys-volume-down" => Some(CommandPlan::AdjustVolume(-10)),
        "xcast:sys-volume-0" => Some(CommandPlan::SetVolume(0)),
        "xcast:sys-volume-25" => Some(CommandPlan::SetVolume(25)),
        "xcast:sys-volume-50" => Some(CommandPlan::SetVolume(50)),
        "xcast:sys-volume-75" => Some(CommandPlan::SetVolume(75)),
        "xcast:sys-volume-100" => Some(CommandPlan::SetVolume(100)),
        "xcast:sys-eject-all-disks" => Some(CommandPlan::Single {
            program: "/usr/bin/osascript",
            args: &["-e", r#"tell application "Finder" to eject (every disk whose ejectable is true)"#],
            message: "Ejected all removable disks",
        }),
        "xcast:sys-media-play-pause" => Some(CommandPlan::Single {
            program: "/usr/bin/osascript",
            args: &["-e", "if application \"Music\" is running then\ntell application \"Music\" to playpause\nelse if application \"Spotify\" is running then\ntell application \"Spotify\" to playpause\nelse\nerror \"Music or Spotify is not running\"\nend if"],
            message: "Toggled media playback",
        }),
        "xcast:sys-media-next" => Some(CommandPlan::Single {
            program: "/usr/bin/osascript",
            args: &["-e", "if application \"Music\" is running then\ntell application \"Music\" to next track\nelse if application \"Spotify\" is running then\ntell application \"Spotify\" to next track\nelse\nerror \"Music or Spotify is not running\"\nend if"],
            message: "Skipped to next track",
        }),
        "xcast:sys-media-previous" => Some(CommandPlan::Single {
            program: "/usr/bin/osascript",
            args: &["-e", "if application \"Music\" is running then\ntell application \"Music\" to previous track\nelse if application \"Spotify\" is running then\ntell application \"Spotify\" to previous track\nelse\nerror \"Music or Spotify is not running\"\nend if"],
            message: "Returned to previous track",
        }),
        "xcast:sys-toggle-wifi" => Some(CommandPlan::ToggleWifi),
        "xcast:sys-toggle-dnd" => Some(CommandPlan::ToggleDnd),
        "xcast:sys-quit-all-apps" => Some(CommandPlan::QuitAllApps),
        "xcast:sys-toggle-bluetooth" => Some(CommandPlan::ToggleBluetooth),
        _ => None,
    }
}

fn parse_defaults_bool(raw: &str) -> bool {
    matches!(raw.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes")
}

fn clamp_volume(volume: i32) -> u8 {
    volume.clamp(0, 100) as u8
}

fn parse_volume_settings(raw: &str) -> Result<u8> {
    for part in raw.split(',') {
        if let Some(value) = part.trim().strip_prefix("output volume:") {
            let parsed: i32 = value
                .trim()
                .parse()
                .context("Volume level is unavailable on current audio device")?;
            return Ok(clamp_volume(parsed));
        }
    }
    bail!("Volume level is unavailable on current audio device")
}

fn run_checked(program: &str, args: &[&str]) -> Result<String> {
    let output = Command::new(program).args(args).output()?;
    if output.status.success() {
        return Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stderr = stderr.trim();
    if stderr.is_empty() {
        bail!("{program} exited with {}", output.status);
    }
    bail!("{stderr}");
}

fn set_output_volume(level: u8) -> Result<String> {
    let level = level.min(100);
    let script = format!("set volume output volume {level}");
    run_checked("/usr/bin/osascript", &["-e", &script])?;
    Ok(format!("Volume: {level}%"))
}

pub fn execute(id: &str) -> Result<String> {
    let plan = plan_for(id).context("Unknown system command")?;
    match plan {
        CommandPlan::Single {
            program,
            args,
            message,
        } => {
            run_checked(program, args)?;
            Ok(message.to_owned())
        }
        CommandPlan::ToggleHiddenFiles => {
            let current = Command::new("/usr/bin/defaults")
                .args(["read", "com.apple.finder", "AppleShowAllFiles"])
                .output()?;
            let shown = if current.status.success() {
                parse_defaults_bool(&String::from_utf8_lossy(&current.stdout))
            } else {
                false
            };
            let next = !shown;
            run_checked(
                "/usr/bin/defaults",
                &[
                    "write",
                    "com.apple.finder",
                    "AppleShowAllFiles",
                    "-bool",
                    if next { "true" } else { "false" },
                ],
            )?;
            let _ = Command::new("/usr/bin/killall").arg("Finder").output();
            Ok(if next {
                "Hidden files shown in Finder".into()
            } else {
                "Hidden files hidden in Finder".into()
            })
        }
        CommandPlan::ToggleAppearance => {
            let stdout = run_checked(
                "/usr/bin/osascript",
                &[
                    "-e",
                    "tell application \"System Events\" to tell appearance preferences\nset dark mode to not dark mode\nreturn dark mode\nend tell",
                ],
            )?;
            Ok(if stdout == "true" {
                "Dark Mode enabled".into()
            } else {
                "Light Mode enabled".into()
            })
        }
        CommandPlan::ToggleMute => {
            let stdout = run_checked(
                "/usr/bin/osascript",
                &[
                    "-e",
                    "set muted to output muted of (get volume settings)\nset volume output muted (not muted)\nreturn (not muted)",
                ],
            )?;
            Ok(if stdout == "true" {
                "Audio muted".into()
            } else {
                "Audio unmuted".into()
            })
        }
        CommandPlan::AdjustVolume(delta) => {
            let settings = run_checked("/usr/bin/osascript", &["-e", "get volume settings"])?;
            let current = parse_volume_settings(&settings)?;
            set_output_volume(clamp_volume(i32::from(current) + delta))
        }
        CommandPlan::SetVolume(level) => set_output_volume(level),
        CommandPlan::ToggleWifi => {
            let ports = run_checked("/usr/sbin/networksetup", &["-listallhardwareports"])?;
            let iface = detect_wifi_interface(&ports).unwrap_or("en0");
            let state = run_checked("/usr/sbin/networksetup", &["-getairportpower", iface])?;
            let turning_on = state.to_ascii_lowercase().contains("off");
            run_checked(
                "/usr/sbin/networksetup",
                &["-setairportpower", iface, if turning_on { "on" } else { "off" }],
            )?;
            Ok(if turning_on {
                format!("Wi-Fi turned on ({iface})")
            } else {
                format!("Wi-Fi turned off ({iface})")
            })
        }
        CommandPlan::ToggleDnd => {
            let out = Command::new("/usr/bin/shortcuts")
                .args(["run", "Toggle Do Not Disturb"])
                .output()?;
            if out.status.success() {
                Ok("Toggled Do Not Disturb Focus".into())
            } else {
                bail!("Create a macOS Shortcuts workflow named 'Toggle Do Not Disturb' to enable 1-click DND toggling")
            }
        }
        CommandPlan::QuitAllApps => {
            bail!("Quit All Applications must execute on the main UI thread")
        }
        CommandPlan::ToggleBluetooth => {
            let blueutil = ["/opt/homebrew/bin/blueutil", "/usr/local/bin/blueutil"]
                .into_iter()
                .find(|p| std::path::Path::new(p).is_file());
            if let Some(bin) = blueutil {
                let state = run_checked(bin, &["-p"])?;
                let next = if state.trim() == "0" { "1" } else { "0" };
                run_checked(bin, &["-p", next])?;
                Ok(if next == "1" {
                    "Bluetooth turned on".into()
                } else {
                    "Bluetooth turned off".into()
                })
            } else {
                run_checked(
                    "/usr/bin/open",
                    &["x-apple.systempreferences:com.apple.BluetoothSettings"],
                )?;
                Ok("Opened Bluetooth Settings (install blueutil for 1-click toggle)".into())
            }
        }
    }
}

fn detect_wifi_interface(ports_output: &str) -> Option<&str> {
    let mut in_wifi = false;
    for line in ports_output.lines() {
        let trimmed = line.trim();
        if let Some(port) = trimmed.strip_prefix("Hardware Port:") {
            in_wifi = port.to_ascii_lowercase().contains("wi-fi");
        } else if in_wifi {
            if let Some(dev) = trimmed.strip_prefix("Device:") {
                return Some(dev.trim());
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn catalog_ids_are_unique_and_all_have_command_plans() {
        let mut seen = HashSet::new();
        assert!(!catalog().is_empty());
        for spec in catalog() {
            assert!(seen.insert(spec.id), "duplicate id: {}", spec.id);
            assert!(plan_for(spec.id).is_some(), "missing plan: {}", spec.id);
            assert!(!spec.title.is_empty());
            assert!(!spec.subtitle.is_empty());
        }
        assert!(find("xcast:sys-sleep-displays").is_some());
        assert!(find("xcast:nonexistent").is_none());
        assert_eq!(entries().len(), catalog().len());
    }

    #[test]
    fn destructive_commands_require_explicit_confirmation_copy() {
        let expected_destructive: HashSet<&str> = [
            "xcast:sys-logout",
            "xcast:sys-restart",
            "xcast:sys-shutdown",
            "xcast:sys-empty-trash",
            "xcast:sys-quit-all-apps",
        ]
        .into_iter()
        .collect();
        for spec in catalog() {
            if expected_destructive.contains(spec.id) {
                assert!(spec.destructive, "{} must be destructive", spec.id);
                assert!(
                    spec.confirm_title.is_some_and(|s| !s.is_empty()),
                    "{} missing confirm_title",
                    spec.id
                );
                assert!(
                    spec.confirm_message.is_some_and(|s| !s.is_empty()),
                    "{} missing confirm_message",
                    spec.id
                );
                assert!(
                    spec.confirm_button.is_some_and(|s| !s.is_empty()),
                    "{} missing confirm_button",
                    spec.id
                );
            } else {
                assert!(!spec.destructive, "{} should not be destructive", spec.id);
            }
        }
    }

    #[test]
    fn defaults_bool_and_volume_helpers_cover_edges() {
        assert!(parse_defaults_bool("1\n"));
        assert!(parse_defaults_bool(" YES "));
        assert!(parse_defaults_bool("true"));
        assert!(!parse_defaults_bool("0"));
        assert!(!parse_defaults_bool("NO"));
        assert!(!parse_defaults_bool("false"));
        assert!(!parse_defaults_bool(""));

        assert_eq!(clamp_volume(-25), 0);
        assert_eq!(clamp_volume(50), 50);
        assert_eq!(clamp_volume(140), 100);

        assert_eq!(
            parse_volume_settings("output volume:42, input volume:100, alert volume:100, output muted:false")
                .unwrap(),
            42
        );
        assert!(parse_volume_settings("output volume:missing value, output muted:false").is_err());

        assert_eq!(
            detect_wifi_interface("Hardware Port: Thunderbolt\nDevice: en5\n\nHardware Port: Wi-Fi\nDevice: en0\n"),
            Some("en0")
        );
        assert_eq!(
            detect_wifi_interface("Hardware Port: Ethernet\nDevice: en1\n"),
            None
        );
    }
}
