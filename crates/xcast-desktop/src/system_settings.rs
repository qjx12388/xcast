//! Curated macOS System Settings panes opened via validated `x-apple.systempreferences:` URLs.

use anyhow::{bail, ensure, Context, Result};
use std::process::Command;
use xcast_core::{Entry, EntryKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SystemSettingsPane {
    pub id: &'static str,
    pub title: &'static str,
    pub subtitle: &'static str,
    pub url: &'static str,
    pub keywords: &'static [&'static str],
}

const CATALOG: &[SystemSettingsPane] = &[
    SystemSettingsPane {
        id: "xcast:settings-wifi",
        title: "Wi-Fi Settings",
        subtitle: "System Settings · Manage Wi-Fi networks and wireless connections",
        url: "x-apple.systempreferences:com.apple.wifi-settings-extension",
        keywords: &["wifi", "wi-fi", "wireless", "internet", "network"],
    },
    SystemSettingsPane {
        id: "xcast:settings-bluetooth",
        title: "Bluetooth Settings",
        subtitle: "System Settings · Pair and manage Bluetooth devices",
        url: "x-apple.systempreferences:com.apple.BluetoothSettings",
        keywords: &["bluetooth", "airpods", "headphones", "devices"],
    },
    SystemSettingsPane {
        id: "xcast:settings-network",
        title: "Network Settings",
        subtitle: "System Settings · Configure Ethernet, VPN, DNS, and firewall",
        url: "x-apple.systempreferences:com.apple.Network-Settings.extension",
        keywords: &["network", "vpn", "dns", "ethernet", "proxy", "firewall"],
    },
    SystemSettingsPane {
        id: "xcast:settings-sound",
        title: "Sound Settings",
        subtitle: "System Settings · Audio output, microphone input, and alert effects",
        url: "x-apple.systempreferences:com.apple.Sound-Settings.extension",
        keywords: &["sound", "audio", "volume", "speakers", "microphone"],
    },
    SystemSettingsPane {
        id: "xcast:settings-displays",
        title: "Displays Settings",
        subtitle: "System Settings · Resolution, arrangement, True Tone, and Night Shift",
        url: "x-apple.systempreferences:com.apple.Displays-Settings.extension",
        keywords: &["displays", "monitor", "screen", "resolution", "brightness", "night shift"],
    },
    SystemSettingsPane {
        id: "xcast:settings-wallpaper",
        title: "Wallpaper Settings",
        subtitle: "System Settings · Desktop wallpaper and screen saver",
        url: "x-apple.systempreferences:com.apple.Wallpaper-Settings.extension",
        keywords: &["wallpaper", "background", "desktop", "screen saver"],
    },
    SystemSettingsPane {
        id: "xcast:settings-appearance",
        title: "Appearance Settings",
        subtitle: "System Settings · Light/Dark mode, accent color, and scroll bars",
        url: "x-apple.systempreferences:com.apple.Appearance-Settings.extension",
        keywords: &["appearance", "dark mode", "light mode", "theme", "accent"],
    },
    SystemSettingsPane {
        id: "xcast:settings-accessibility",
        title: "Accessibility Settings",
        subtitle: "System Settings · Vision, motor, hearing, and VoiceOver options",
        url: "x-apple.systempreferences:com.apple.Accessibility-Settings.extension",
        keywords: &["accessibility", "voiceover", "zoom", "display", "captions"],
    },
    SystemSettingsPane {
        id: "xcast:settings-privacy",
        title: "Privacy & Security Settings",
        subtitle: "System Settings · App permissions, Full Disk Access, and FileVault",
        url: "x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension",
        keywords: &["privacy", "security", "permissions", "full disk access", "tcc", "filevault"],
    },
    SystemSettingsPane {
        id: "xcast:settings-privacy-accessibility",
        title: "Privacy: Accessibility Permissions",
        subtitle: "Privacy & Security · Allow apps to control your Mac (Translator, Window Management, Text Expansion)",
        url: PrivacyPermission::Accessibility.url(),
        keywords: &["privacy", "accessibility", "permissions", "tcc", "device control", "xcast", "control"],
    },
    SystemSettingsPane {
        id: "xcast:settings-privacy-full-disk-access",
        title: "Privacy: Full Disk Access",
        subtitle: "Privacy & Security · Allow apps to read protected files and Safari bookmarks",
        url: PrivacyPermission::FullDiskAccess.url(),
        keywords: &["privacy", "full disk access", "permissions", "tcc", "safari", "bookmarks", "disk"],
    },
    SystemSettingsPane {
        id: "xcast:settings-privacy-screen-recording",
        title: "Privacy: Screen Recording",
        subtitle: "Privacy & Security · Allow apps to capture screen content and OCR",
        url: PrivacyPermission::ScreenRecording.url(),
        keywords: &["privacy", "screen recording", "screen capture", "permissions", "tcc", "ocr", "screenshot"],
    },
    SystemSettingsPane {
        id: "xcast:settings-privacy-input-monitoring",
        title: "Privacy: Input Monitoring",
        subtitle: "Privacy & Security · Allow apps to listen for global keyboard snippets",
        url: PrivacyPermission::InputMonitoring.url(),
        keywords: &["privacy", "input monitoring", "keyboard", "permissions", "tcc", "text expansion", "snippets"],
    },
    SystemSettingsPane {
        id: "xcast:settings-battery",
        title: "Battery Settings",
        subtitle: "System Settings · Low Power Mode, battery health, and energy usage",
        url: "x-apple.systempreferences:com.apple.Battery-Settings.extension",
        keywords: &["battery", "power", "low power mode", "energy", "charging"],
    },
    SystemSettingsPane {
        id: "xcast:settings-keyboard",
        title: "Keyboard Settings",
        subtitle: "System Settings · Key repeat, shortcuts, text replacements, and dictation",
        url: "x-apple.systempreferences:com.apple.Keyboard-Settings.extension",
        keywords: &["keyboard", "shortcuts", "input sources", "dictation", "typing"],
    },
    SystemSettingsPane {
        id: "xcast:settings-trackpad",
        title: "Trackpad Settings",
        subtitle: "System Settings · Point & click, scroll direction, and gestures",
        url: "x-apple.systempreferences:com.apple.Trackpad-Settings.extension",
        keywords: &["trackpad", "gestures", "touchpad", "scroll", "tap to click"],
    },
    SystemSettingsPane {
        id: "xcast:settings-mouse",
        title: "Mouse Settings",
        subtitle: "System Settings · Tracking speed, scrolling, and secondary click",
        url: "x-apple.systempreferences:com.apple.Mouse-Settings.extension",
        keywords: &["mouse", "pointer", "scroll", "tracking"],
    },
    SystemSettingsPane {
        id: "xcast:settings-notifications",
        title: "Notifications Settings",
        subtitle: "System Settings · App alerts, banners, badges, and summaries",
        url: "x-apple.systempreferences:com.apple.Notifications-Settings.extension",
        keywords: &["notifications", "alerts", "banners", "badges"],
    },
    SystemSettingsPane {
        id: "xcast:settings-focus",
        title: "Focus Settings",
        subtitle: "System Settings · Do Not Disturb and custom Focus schedules",
        url: "x-apple.systempreferences:com.apple.Focus-Settings.extension",
        keywords: &["focus", "do not disturb", "dnd", "silence"],
    },
    SystemSettingsPane {
        id: "xcast:settings-control-center",
        title: "Control Center Settings",
        subtitle: "System Settings · Menu bar modules and Control Center toggles",
        url: "x-apple.systempreferences:com.apple.ControlCenter-Settings.extension",
        keywords: &["control center", "menu bar", "clock", "siri"],
    },
    SystemSettingsPane {
        id: "xcast:settings-desktop-dock",
        title: "Desktop & Dock Settings",
        subtitle: "System Settings · Dock size, auto-hide, Stage Manager, and hot corners",
        url: "x-apple.systempreferences:com.apple.Desktop-Settings.extension",
        keywords: &["desktop", "dock", "stage manager", "mission control", "hot corners"],
    },
    SystemSettingsPane {
        id: "xcast:settings-lock-screen",
        title: "Lock Screen Settings",
        subtitle: "System Settings · Screen saver delay, display sleep, and password prompt",
        url: "x-apple.systempreferences:com.apple.Lock-Screen-Settings.extension",
        keywords: &["lock screen", "screen saver", "sleep", "password"],
    },
    SystemSettingsPane {
        id: "xcast:settings-touch-id",
        title: "Touch ID & Password Settings",
        subtitle: "System Settings · Fingerprints, Apple Watch unlock, and login password",
        url: "x-apple.systempreferences:com.apple.Touch-ID-Settings.extension",
        keywords: &["touch id", "password", "fingerprint", "biometrics", "unlock"],
    },
    SystemSettingsPane {
        id: "xcast:settings-users-groups",
        title: "Users & Groups Settings",
        subtitle: "System Settings · User accounts, admin privileges, and login options",
        url: "x-apple.systempreferences:com.apple.Users-Groups-Settings.extension",
        keywords: &["users", "groups", "accounts", "admin", "login"],
    },
    SystemSettingsPane {
        id: "xcast:settings-general",
        title: "General Settings",
        subtitle: "System Settings · About this Mac, AirDrop, Time Machine, and Transfer",
        url: "x-apple.systempreferences:com.apple.systempreferences.GeneralSettings",
        keywords: &["general", "about", "airdrop", "handoff", "time machine"],
    },
    SystemSettingsPane {
        id: "xcast:settings-software-update",
        title: "Software Update Settings",
        subtitle: "System Settings · Check for macOS updates and automatic upgrades",
        url: "x-apple.systempreferences:com.apple.Software-Update-Settings.extension",
        keywords: &["software update", "macos", "upgrade", "patch"],
    },
    SystemSettingsPane {
        id: "xcast:settings-storage",
        title: "Storage Settings",
        subtitle: "System Settings · Disk usage breakdown and storage optimization",
        url: "x-apple.systempreferences:com.apple.settings.Storage",
        keywords: &["storage", "disk", "space", "ssd", "cleanup"],
    },
    SystemSettingsPane {
        id: "xcast:settings-sharing",
        title: "Sharing Settings",
        subtitle: "System Settings · File Sharing, Remote Login (SSH), and Screen Sharing",
        url: "x-apple.systempreferences:com.apple.Sharing-Settings.extension",
        keywords: &["sharing", "ssh", "remote login", "screen sharing", "hostname"],
    },
    SystemSettingsPane {
        id: "xcast:settings-login-items",
        title: "Login Items & Extensions Settings",
        subtitle: "System Settings · Apps opened at login and background agents",
        url: "x-apple.systempreferences:com.apple.LoginItems-Settings.extension",
        keywords: &["login items", "startup", "background", "launch", "extensions"],
    },
    SystemSettingsPane {
        id: "xcast:settings-date-time",
        title: "Date & Time Settings",
        subtitle: "System Settings · Time zone, 24-hour clock, and automatic time sync",
        url: "x-apple.systempreferences:com.apple.Date-Time-Settings.extension",
        keywords: &["date", "time", "timezone", "clock", "ntp"],
    },
    SystemSettingsPane {
        id: "xcast:settings-language-region",
        title: "Language & Region Settings",
        subtitle: "System Settings · Preferred languages, calendar, and number formats",
        url: "x-apple.systempreferences:com.apple.Localization-Settings.extension",
        keywords: &["language", "region", "locale", "currency", "temperature"],
    },
    SystemSettingsPane {
        id: "xcast:settings-printers-scanners",
        title: "Printers & Scanners Settings",
        subtitle: "System Settings · Add printers, manage print queues, and scanners",
        url: "x-apple.systempreferences:com.apple.Print-Scan-Settings.extension",
        keywords: &["printers", "scanners", "print", "airprint", "queue"],
    },
];

#[allow(dead_code)]
pub fn catalog() -> &'static [SystemSettingsPane] {
    CATALOG
}

pub fn find(id: &str) -> Option<&'static SystemSettingsPane> {
    CATALOG.iter().find(|pane| pane.id == id)
}

#[allow(dead_code)]
pub fn icon_for(id: &str) -> &'static str {
    match id {
        "xcast:settings-wifi" => "wifi-16",
        "xcast:settings-bluetooth" => "bluetooth-16",
        "xcast:settings-network" => "network-16",
        "xcast:settings-sound" => "speaker-up-16",
        "xcast:settings-displays" => "monitor-16",
        "xcast:settings-wallpaper" => "image-16",
        "xcast:settings-appearance" => "contrast-16",
        "xcast:settings-accessibility" => "person-circle-16",
        "xcast:settings-privacy" => "shield-01-16",
        "xcast:settings-privacy-accessibility" => "key-16",
        "xcast:settings-privacy-full-disk-access" => "hard-drive-16",
        "xcast:settings-privacy-screen-recording" => "eye-16",
        "xcast:settings-privacy-input-monitoring" => "keyboard-16",
        "xcast:settings-battery" => "battery-16",
        "xcast:settings-keyboard" => "keyboard-16",
        "xcast:settings-trackpad" => "devices-16",
        "xcast:settings-mouse" => "mouse-16",
        "xcast:settings-notifications" => "bell-16",
        "xcast:settings-focus" => "moon-16",
        "xcast:settings-control-center" => "switch-16",
        "xcast:settings-desktop-dock" => "desktop-16",
        "xcast:settings-lock-screen" => "lock-16",
        "xcast:settings-touch-id" => "fingerprint-16",
        "xcast:settings-users-groups" => "two-people-16",
        "xcast:settings-general" => "cog-16",
        "xcast:settings-software-update" => "download-16",
        "xcast:settings-storage" => "hard-drive-16",
        "xcast:settings-sharing" => "upload-16",
        "xcast:settings-login-items" => "rocket-16",
        "xcast:settings-date-time" => "clock-16",
        "xcast:settings-language-region" => "globe-01-16",
        "xcast:settings-printers-scanners" => "print-16",
        _ => "cog-16",
    }
}

pub fn entries() -> Vec<Entry> {
    CATALOG
        .iter()
        .map(|pane| Entry {
            id: pane.id.into(),
            kind: EntryKind::Command,
            title: pane.title.into(),
            subtitle: pane.subtitle.into(),
            target: pane.url.into(),
        })
        .collect()
}

pub fn validate_preferences_url(url: &str) -> Result<&str> {
    let trimmed = url.trim();
    let suffix = trimmed
        .strip_prefix("x-apple.systempreferences:")
        .context("System Settings URL must use x-apple.systempreferences: scheme")?;
    ensure!(
        !suffix.is_empty() && suffix.len() <= 160,
        "System Settings URL target is empty or too long"
    );
    ensure!(
        suffix.bytes().all(|b| {
            b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_' | b'?' | b'=' | b'&' | b'/' | b':')
        }),
        "System Settings URL contains disallowed characters"
    );
    Ok(trimmed)
}

pub const PRIVACY_ACCESSIBILITY_URL: &str =
    "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrivacyPermission {
    Accessibility,
    InputMonitoring,
    FullDiskAccess,
    Contacts,
    Calendars,
    Reminders,
    Microphone,
    SpeechRecognition,
    ScreenRecording,
}

impl PrivacyPermission {
    pub const ALL: &'static [PrivacyPermission] = &[
        PrivacyPermission::Accessibility,
        PrivacyPermission::InputMonitoring,
        PrivacyPermission::FullDiskAccess,
        PrivacyPermission::Contacts,
        PrivacyPermission::Calendars,
        PrivacyPermission::Reminders,
        PrivacyPermission::Microphone,
        PrivacyPermission::SpeechRecognition,
        PrivacyPermission::ScreenRecording,
    ];

    pub const fn url(self) -> &'static str {
        match self {
            Self::Accessibility => PRIVACY_ACCESSIBILITY_URL,
            Self::InputMonitoring => {
                "x-apple.systempreferences:com.apple.preference.security?Privacy_ListenEvent"
            }
            Self::FullDiskAccess => {
                "x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles"
            }
            Self::Contacts => {
                "x-apple.systempreferences:com.apple.preference.security?Privacy_Contacts"
            }
            Self::Calendars => {
                "x-apple.systempreferences:com.apple.preference.security?Privacy_Calendars"
            }
            Self::Reminders => {
                "x-apple.systempreferences:com.apple.preference.security?Privacy_Reminders"
            }
            Self::Microphone => {
                "x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone"
            }
            Self::SpeechRecognition => {
                "x-apple.systempreferences:com.apple.preference.security?Privacy_SpeechRecognition"
            }
            Self::ScreenRecording => {
                "x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture"
            }
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Accessibility => "Accessibility",
            Self::InputMonitoring => "Input Monitoring",
            Self::FullDiskAccess => "Full Disk Access",
            Self::Contacts => "Contacts",
            Self::Calendars => "Calendars",
            Self::Reminders => "Reminders",
            Self::Microphone => "Microphone",
            Self::SpeechRecognition => "Speech Recognition",
            Self::ScreenRecording => "Screen Recording",
        }
    }

    pub const fn description(self) -> &'static str {
        match self {
            Self::Accessibility => {
                "Translator selection capture, Window Management, Menu Items, and Text Expansion"
            }
            Self::InputMonitoring => "Global snippet trigger listener for Text Expansion",
            Self::FullDiskAccess => "Safari bookmarks and protected local macOS databases",
            Self::Contacts => "Search Contacts and Create Contact commands",
            Self::Calendars => "My Schedule upcoming events and meeting countdown",
            Self::Reminders => "View, complete, and create macOS Reminders",
            Self::Microphone => "Dictate voice capture",
            Self::SpeechRecognition => "On-device speech-to-text transcription",
            Self::ScreenRecording => "AI screenshot capture and OCR",
        }
    }
}

pub fn open_url(url: &str) -> Result<()> {
    let valid = validate_preferences_url(url)?;
    let output = Command::new("/usr/bin/open").arg(valid).output()?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let msg = stderr.trim();
        if msg.is_empty() {
            bail!("Failed to open System Settings ({})", output.status);
        }
        bail!("Failed to open System Settings: {msg}");
    }
    Ok(())
}

pub fn open_privacy_settings(permission: PrivacyPermission) -> Result<()> {
    open_url(permission.url())
}

pub fn detect_permission_from_error(msg: &str) -> Option<PrivacyPermission> {
    let lower = msg.to_ascii_lowercase();
    let is_osascript_accessibility_denial = lower.contains("not allowed to send keystrokes")
        || lower.contains("not allowed assistive access")
        || ((lower.contains("system events") || lower.contains("keystroke") || lower.contains("paste"))
            && (lower.contains("(1002)")
                || lower.contains("(-1719)")
                || lower.contains("(-25211)")));
    let has_denial_signal = is_osascript_accessibility_denial
        || lower.contains("permission")
        || lower.contains("denied")
        || lower.contains("not granted")
        || lower.contains("full disk access")
        || lower.contains("input monitoring")
        || lower.contains("listen event")
        || lower.contains("screen recording")
        || lower.contains("enable xcast")
        || lower.contains("system settings")
        || (lower.contains("accessibility")
            && (lower.contains("required") || lower.contains("disabled")));
    if !has_denial_signal {
        return None;
    }
    if lower.contains("full disk access") {
        Some(PrivacyPermission::FullDiskAccess)
    } else if lower.contains("input monitoring") || lower.contains("listen event") {
        Some(PrivacyPermission::InputMonitoring)
    } else if lower.contains("screen recording")
        || (lower.contains("screen capture")
            && (lower.contains("permission") || lower.contains("denied") || lower.contains("access")))
    {
        Some(PrivacyPermission::ScreenRecording)
    } else if is_osascript_accessibility_denial
        || (lower.contains("accessibility")
            && (lower.contains("permission")
                || lower.contains("denied")
                || lower.contains("required")
                || lower.contains("disabled")
                || lower.contains("enable xcast")))
    {
        Some(PrivacyPermission::Accessibility)
    } else if lower.contains("contacts")
        && (lower.contains("permission") || lower.contains("denied") || lower.contains("not granted"))
    {
        Some(PrivacyPermission::Contacts)
    } else if lower.contains("calendar")
        && (lower.contains("permission") || lower.contains("denied") || lower.contains("not granted"))
    {
        Some(PrivacyPermission::Calendars)
    } else if lower.contains("reminder")
        && (lower.contains("permission") || lower.contains("denied") || lower.contains("not granted"))
    {
        Some(PrivacyPermission::Reminders)
    } else if lower.contains("microphone")
        && (lower.contains("permission") || lower.contains("denied") || lower.contains("not granted"))
    {
        Some(PrivacyPermission::Microphone)
    } else if lower.contains("speech")
        && (lower.contains("permission") || lower.contains("denied") || lower.contains("not granted"))
    {
        Some(PrivacyPermission::SpeechRecognition)
    } else {
        None
    }
}

pub fn execute(id: &str) -> Result<String> {
    let pane = find(id).context("Unknown System Settings pane")?;
    open_url(pane.url)?;
    Ok(format!("Opened {}", pane.title))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn catalog_contains_32_unique_validated_panes() {
        assert_eq!(catalog().len(), 32);
        assert_eq!(entries().len(), 32);
        let mut ids = HashSet::new();
        let mut urls = HashSet::new();
        for pane in catalog() {
            assert!(ids.insert(pane.id), "duplicate pane id: {}", pane.id);
            assert!(urls.insert(pane.url), "duplicate pane url: {}", pane.url);
            assert!(!pane.title.is_empty());
            assert!(!pane.subtitle.is_empty());
            assert!(
                validate_preferences_url(pane.url).is_ok(),
                "invalid url: {}",
                pane.url
            );
        }
        assert!(find("xcast:settings-wifi").is_some());
        assert_eq!(
            find("xcast:settings-privacy-accessibility").map(|p| p.url),
            Some(PrivacyPermission::Accessibility.url())
        );
        assert_eq!(
            find("xcast:settings-privacy-full-disk-access").map(|p| p.url),
            Some(PrivacyPermission::FullDiskAccess.url())
        );
        assert_eq!(
            find("xcast:settings-privacy-screen-recording").map(|p| p.url),
            Some(PrivacyPermission::ScreenRecording.url())
        );
        assert_eq!(
            find("xcast:settings-privacy-input-monitoring").map(|p| p.url),
            Some(PrivacyPermission::InputMonitoring.url())
        );
        assert!(find("xcast:settings-printers-scanners").is_some());
        assert!(find("xcast:settings-nonexistent").is_none());
    }

    #[test]
    fn preferences_url_validator_rejects_non_preferences_or_unsafe_urls() {
        assert!(validate_preferences_url("x-apple.systempreferences:com.apple.BluetoothSettings").is_ok());
        assert!(validate_preferences_url("x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension?Privacy_AllFiles").is_ok());
        assert!(validate_preferences_url(PRIVACY_ACCESSIBILITY_URL).is_ok());
        for perm in PrivacyPermission::ALL {
            assert!(
                validate_preferences_url(perm.url()).is_ok(),
                "invalid privacy url for {:?}: {}",
                perm,
                perm.url()
            );
            assert!(!perm.label().is_empty());
            assert!(!perm.description().is_empty());
        }
        for bad in [
            "",
            "x-apple.systempreferences:",
            "https://apple.com",
            "file:///System/Applications/System Settings.app",
            "x-apple.systempreferences:com.apple.Foo; rm -rf /",
            "x-apple.systempreferences:com.apple.Foo bar",
            "x-apple.systempreferences:com.apple.Foo\nbar",
        ] {
            assert!(validate_preferences_url(bad).is_err(), "should reject {bad:?}");
        }
    }

    #[test]
    fn detects_privacy_permission_from_error_messages() {
        assert_eq!(
            detect_permission_from_error(
                "Accessibility permission required · enable XCast in System Settings > Privacy & Security > Accessibility"
            ),
            Some(PrivacyPermission::Accessibility)
        );
        assert_eq!(
            detect_permission_from_error(
                "clipboard paste failed: System Events got an error: osascript is not allowed to send keystrokes. (1002)"
            ),
            Some(PrivacyPermission::Accessibility)
        );
        assert_eq!(
            detect_permission_from_error(
                "System Events got an error: XCast is not allowed assistive access. (-1719)"
            ),
            Some(PrivacyPermission::Accessibility)
        );
        assert_eq!(
            detect_permission_from_error(
                "Accessibility permission required to paste — enable XCast in System Settings > Privacy & Security > Accessibility (if already listed, remove and re-add XCast)"
            ),
            Some(PrivacyPermission::Accessibility)
        );
        assert_eq!(
            detect_permission_from_error("Input Monitoring permission is disabled"),
            Some(PrivacyPermission::InputMonitoring)
        );
        assert_eq!(
            detect_permission_from_error(
                "Safari bookmarks require Full Disk Access (System Settings > Privacy & Security > Full Disk Access)"
            ),
            Some(PrivacyPermission::FullDiskAccess)
        );
        assert_eq!(
            detect_permission_from_error("Contacts permission not granted"),
            Some(PrivacyPermission::Contacts)
        );
        assert_eq!(
            detect_permission_from_error("Calendar permission denied"),
            Some(PrivacyPermission::Calendars)
        );
        assert_eq!(
            detect_permission_from_error("Reminders permission denied"),
            Some(PrivacyPermission::Reminders)
        );
        assert_eq!(
            detect_permission_from_error("Microphone permission denied"),
            Some(PrivacyPermission::Microphone)
        );
        assert_eq!(
            detect_permission_from_error("Speech recognition permission not granted"),
            Some(PrivacyPermission::SpeechRecognition)
        );
        assert_eq!(
            detect_permission_from_error("Screen Recording permission required for capture"),
            Some(PrivacyPermission::ScreenRecording)
        );
        assert_eq!(detect_permission_from_error("Calendar event title is required"), None);
        assert_eq!(detect_permission_from_error("No speech detected during dictation window"), None);
    }

    #[test]
    fn every_catalog_pane_maps_to_existing_svg_icon() {
        let icons_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../extensions/bridge/icons");
        assert!(
            icons_dir.is_dir(),
            "expected bridge icons directory at {}",
            icons_dir.display()
        );

        let mut distinct_icons = HashSet::new();
        for pane in catalog() {
            let icon = icon_for(pane.id);
            assert!(
                !icon.is_empty() && !icon.ends_with(".svg"),
                "icon for {} should be a bare icon stem without .svg, got {icon:?}",
                pane.id
            );
            let svg_path = icons_dir.join(format!("{icon}.svg"));
            assert!(
                svg_path.is_file(),
                "missing SVG icon for {} ({icon}): {}",
                pane.id,
                svg_path.display()
            );
            distinct_icons.insert(icon);
        }
        assert!(
            distinct_icons.len() >= 20,
            "expected distinct semantic icons across panes, got only {}",
            distinct_icons.len()
        );

        let fallback = icon_for("xcast:settings-nonexistent");
        assert_eq!(fallback, "cog-16");
        assert!(icons_dir.join(format!("{fallback}.svg")).is_file());
    }
}
