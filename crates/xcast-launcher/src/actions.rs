use gpui::Keystroke;
use xcast_core::{emoji_symbols::EmojiPreferences, Entry, EntryKind};
use xcast_launcher::lifecycle::LifecycleSettings;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PanelAction {
    RunPrimary,
    Edit,
    Delete,
    Favorite,
    Alias,
    Shortcut,
    Link,
    Snippet,
    Note,
    Refresh,
    OpenPreferences,
    ToggleAutostart,
    ToggleBackgroundClose,
    Language,
    Theme,
    Quit,
    EmojiCopyUnicode,
    EmojiCopySection,
    EmojiSaveSnippet,
    EmojiPin,
    EmojiVariants,
    EmojiKeywords,
    EmojiDefaultTone,
    EmojiCategoryPrevious,
    EmojiCategoryNext,
    EmojiAiToggle,
    EmojiAiSaveToggle,
    ClearCalculatorHistory,
    PinNote,
    ClipboardToggleCapture,
    ClipboardCycleFilter,
    ClipboardPin,
    ClipboardClearUnpinned,
    FileOpen,
    FileReveal,
    FileCopyPath,
    GameLaunch,
    GameReveal,
    GameCopyUri,
    GameRefresh,
    FocusStart25,
    FocusStart45,
    FocusTogglePause,
    FocusExtend15,
    FocusStop,
    ThemeReset,
    TagBack,
    PopoutNotes,
    PopoutAiChat,
    QuicklinkInstallPreset,
    WindowFocus,
    WindowPositionOnGrid,
    WindowTileApp,
    WindowRestore,
    WindowRestoreBatch,
    WindowTileApply,
    WindowTileCycleApp,
    WindowTileCycleDisplay,
    WindowTileToggleScope,
    WindowMoveTiledNextDisplay,
    WindowPositionApply,
    WindowPositionCycleWindow,
    WindowPositionCycleDisplay,
    WindowPositionCycleFamily,
    WindowRefresh,
    WindowCaptureLayout,
    WindowApplyLayout,
    WindowDeleteLayout,
    KeepAwakeToggle,
    AutoQuitToggle,
    FallbackToggle,
    FallbackMoveUp,
    FallbackMoveDown,
    FallbackDisable,
    FallbackRemove,
    FallbackAddCustom,
    FallbackManageAll,
    RegionReset,
    OnlineCalcToggle,
    OnlineCalcToggleStocks,
    OnlineCalcConfigureStocks,
    ExtensionToggleAll,
    ExtensionOpen,
    ExtensionBack,
    ExtensionCommandToggle,
    BackupScheduleCycle,
    TranslateRun,
    TranslateSwap,
    TranslateCopy,
    DictateStyleCycle,
    DictateAiCleanupToggle,
    DictateFormat,
    DictateClearHistory,
    CliProviderInstallPreset,
    ImageGenRun,
    ScriptRegisterFolder,
    ScriptRescanFolders,
    ScriptRemoveFolder,
    ScriptRun,
    ScriptCancelRun,
    ScriptCopyOutput,
    SyncCategoryToggle,
    SyncCategoryReset,
    SyncNow,
    SyncToggleBackground,
    SyncCloudAccount,
    CloudTotpManage,
    CloudSessionsRefresh,
    CloudSessionRename,
    CloudSessionRevoke,
    CloudSessionRevokeOthers,
    CloudTeamRefresh,
    CloudTeamCycle,
    CloudTeamImportItem,
    CloudTeamSyncTracked,
    CloudTeamRemoveItem,
    CloudTeamCreateInvite,
    CloudTeamRevokeInvite,
    CloudTeamAcceptInvite,
    CloudTeamRemoveAsset,
    CloudAuditRefresh,
    CloudAuditCycleTeam,
    CloudEnterpriseRefresh,
    CloudEnterpriseCycleTeam,
    CloudEnterpriseCopySamlMetadata,
    CloudEnterpriseImportSamlMetadata,
    CloudEnterpriseDomainAdd,
    CloudEnterpriseDomainVerify,
    CloudEnterpriseDomainRemove,
    CloudEnterpriseScimCreate,
    CloudEnterpriseScimRevoke,
    CloudEnterpriseToggleRequireSso,
    CloudEnterpriseToggleRequire2fa,
    CloudEnterpriseToggleRequireE2ee,
    CloudEnterpriseAuditPrune,
    CloudHostedAiRefresh,
    CloudHostedAiCycleTeam,
    CloudHostedAiCycleModel,
    CloudHostedAiSendPrompt,
    CloudHostedAiCopyReply,
    StoreRefresh,
    StoreCopyDigest,
    StoreCopyPublisher,
    AppCopyPath,
    AppQuit,
    AppForceQuit,
    FileBrowseFolder,
    FileParentFolder,
    FileCycleSort,
    ClipboardCaptureCurrent,
    ClipboardQueueToggle,
    ClipboardCopyNextQueued,
    ClipboardClearQueue,
    ProcessQuit,
    ProcessForceQuit,
    ProcessRefresh,
    CalculatorCopyEquation,
    CalculatorPin,
    CalculatorDeleteUnpinned,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ActionItem {
    pub action: PanelAction,
    pub title: &'static str,
    pub section: &'static str,
    pub shortcut: &'static str,
    pub destructive: bool,
}

fn item(
    action: PanelAction,
    title: &'static str,
    section: &'static str,
    shortcut: &'static str,
) -> ActionItem {
    ActionItem {
        action,
        title,
        section,
        shortcut,
        destructive: false,
    }
}

fn destructive_item(
    action: PanelAction,
    title: &'static str,
    section: &'static str,
    shortcut: &'static str,
) -> ActionItem {
    ActionItem {
        action,
        title,
        section,
        shortcut,
        destructive: true,
    }
}

pub(crate) fn root_actions(
    entry: Option<&Entry>,
    favorite: bool,
    lifecycle: &LifecycleSettings,
) -> Vec<ActionItem> {
    let mut items = Vec::new();
    if let Some(entry) = entry {
        let section = "Selected Item";
        let primary = match entry.kind {
            EntryKind::Snippet => "Copy",
            EntryKind::Calculator => "Copy Result",
            EntryKind::Command => "Run",
            _ => "Open",
        };
        items.push(item(PanelAction::RunPrimary, primary, section, "Enter"));
        if matches!(
            entry.kind,
            EntryKind::Quicklink | EntryKind::Snippet | EntryKind::Note
        ) {
            items.push(item(PanelAction::Edit, "Edit", section, "Ctrl+E"));
            items.push(destructive_item(
                PanelAction::Delete,
                "Delete",
                section,
                "Ctrl+D",
            ));
        }
        if entry.kind == EntryKind::Note {
            items.push(item(PanelAction::PinNote, "Toggle Pin Note", section, ""));
            items.push(item(PanelAction::PopoutNotes, "Open in Notes Window", section, ""));
        }
        if entry.id.starts_with("xcast:fallback:") {
            let fb_section = "Fallback Commands";
            items.push(item(
                PanelAction::FallbackMoveUp,
                "Move Fallback Up",
                fb_section,
                "",
            ));
            items.push(item(
                PanelAction::FallbackMoveDown,
                "Move Fallback Down",
                fb_section,
                "",
            ));
            items.push(item(
                PanelAction::FallbackDisable,
                "Disable Fallback Command",
                fb_section,
                "",
            ));
            items.push(destructive_item(
                PanelAction::FallbackRemove,
                "Remove Fallback Command",
                fb_section,
                "Ctrl+D",
            ));
            items.push(item(
                PanelAction::FallbackAddCustom,
                "Add Custom Fallback…",
                fb_section,
                "",
            ));
            items.push(item(
                PanelAction::FallbackManageAll,
                "Manage All Fallback Commands…",
                fb_section,
                "",
            ));
        }
        if entry.kind != EntryKind::Calculator {
            items.push(item(
                PanelAction::Favorite,
                if favorite { "Unfavorite" } else { "Favorite" },
                section,
                "Ctrl+F",
            ));
            items.push(item(PanelAction::Alias, "Set Alias", section, "Ctrl+Shift+A"));
            items.push(item(
                PanelAction::Shortcut,
                "Set Global Shortcut",
                section,
                "Ctrl+Shift+H",
            ));
        }
        if entry.kind == EntryKind::Application {
            items.push(item(
                PanelAction::AppCopyPath,
                "Copy App Path",
                section,
                "Ctrl+Shift+C",
            ));
            items.push(item(PanelAction::AppQuit, "Quit Application", section, ""));
            items.push(destructive_item(
                PanelAction::AppForceQuit,
                "Force Quit Application",
                section,
                "",
            ));
        }
    }
    let section = "Launcher";
    items.push(item(PanelAction::Link, "Create Quicklink", section, "Ctrl+L"));
    items.push(item(PanelAction::Snippet, "Create Snippet", section, "Ctrl+S"));
    items.push(item(PanelAction::Note, "Create Note", section, "Ctrl+N"));
    items.push(item(PanelAction::PopoutNotes, "Open Notes Window", section, ""));
    items.push(item(PanelAction::PopoutAiChat, "Open AI Chat Window", section, ""));
    items.push(item(PanelAction::KeepAwakeToggle, "Keep Awake", section, ""));
    items.push(item(
        PanelAction::Refresh,
        "Refresh Applications",
        section,
        "Ctrl+R",
    ));
    items.push(item(
        PanelAction::ToggleAutostart,
        if lifecycle.autostart {
            "Disable Start at Login"
        } else {
            "Enable Start at Login"
        },
        section,
        "",
    ));
    items.push(item(
        PanelAction::ToggleBackgroundClose,
        if lifecycle.close_to_background {
            "Quit When Window Closes"
        } else {
            "Close Window to Background"
        },
        section,
        "",
    ));
    items.push(item(
        PanelAction::OpenPreferences,
        "Settings",
        section,
        "Ctrl+,",
    ));
    items.push(item(
        PanelAction::Language,
        "Cycle Language",
        section,
        "Ctrl+Shift+L",
    ));
    items.push(item(PanelAction::Theme, "Cycle Appearance", section, "Ctrl+T"));
    items.push(destructive_item(
        PanelAction::Quit,
        "Quit XCast",
        section,
        "Ctrl+Q",
    ));
    items
}

pub(crate) fn calculator_history_actions(entry: Option<&Entry>, pinned: bool) -> Vec<ActionItem> {
    let mut items = Vec::new();
    if entry.is_some() {
        items.push(item(
            PanelAction::RunPrimary,
            "Copy Result",
            "Selected Calculation",
            "Enter",
        ));
        items.push(destructive_item(
            PanelAction::Delete,
            "Delete Calculation",
            "Selected Calculation",
            "Ctrl+D",
        ));
        items.push(item(
            PanelAction::CalculatorCopyEquation,
            "Copy Question & Answer",
            "Selected Calculation",
            "Ctrl+Shift+C",
        ));
        items.push(item(
            PanelAction::CalculatorPin,
            if pinned {
                "Unpin Calculation"
            } else {
                "Pin Calculation"
            },
            "Selected Calculation",
            "Ctrl+P",
        ));
    }
    items.push(item(
        PanelAction::CalculatorDeleteUnpinned,
        "Delete Unpinned Calculations",
        "History",
        "",
    ));
    items.push(destructive_item(
        PanelAction::ClearCalculatorHistory,
        "Clear Calculator History",
        "History",
        "Ctrl+Shift+D",
    ));
    items
}

pub(crate) fn clipboard_history_actions(
    has_selection: bool,
    capture_enabled: bool,
    pinned: bool,
    queued: bool,
    queue_len: usize,
) -> Vec<ActionItem> {
    let mut items = Vec::new();
    if has_selection {
        items.push(item(PanelAction::RunPrimary, "Copy", "Selected Clip", "Enter"));
        items.push(item(
            PanelAction::ClipboardPin,
            if pinned { "Unpin" } else { "Pin" },
            "Selected Clip",
            "Ctrl+Enter",
        ));
        items.push(item(
            PanelAction::ClipboardQueueToggle,
            if queued {
                "Remove from Paste Queue"
            } else {
                "Add to Paste Queue"
            },
            "Selected Clip",
            "Ctrl+Shift+Q",
        ));
        items.push(destructive_item(
            PanelAction::Delete,
            "Delete",
            "Selected Clip",
            "Ctrl+D",
        ));
    }
    let section = "Clipboard";
    if queue_len > 0 {
        items.push(item(
            PanelAction::ClipboardCopyNextQueued,
            "Copy Next Queued Item",
            section,
            "",
        ));
        items.push(item(
            PanelAction::ClipboardClearQueue,
            "Clear Paste Queue",
            section,
            "",
        ));
    }
    items.push(item(
        PanelAction::ClipboardCaptureCurrent,
        "Capture Current Clipboard",
        section,
        "",
    ));
    items.push(item(
        PanelAction::ClipboardCycleFilter,
        "Cycle Filter",
        section,
        "",
    ));
    items.push(item(
        PanelAction::ClipboardToggleCapture,
        if capture_enabled {
            "Pause Clipboard History"
        } else {
            "Enable Clipboard History"
        },
        section,
        "",
    ));
    items.push(destructive_item(
        PanelAction::ClipboardClearUnpinned,
        "Delete Unpinned Items",
        section,
        "",
    ));
    items
}

pub(crate) fn file_search_actions(
    has_selection: bool,
    selected_is_dir: bool,
    browsing_dir: bool,
) -> Vec<ActionItem> {
    let mut items = Vec::new();
    if has_selection {
        items.push(item(PanelAction::FileOpen, "Open", "Selected File", "Enter"));
        items.push(item(
            PanelAction::FileReveal,
            "Reveal in File Manager",
            "Selected File",
            "Ctrl+Enter",
        ));
        items.push(item(
            PanelAction::FileCopyPath,
            "Copy Path",
            "Selected File",
            "Ctrl+Shift+C",
        ));
        if selected_is_dir {
            items.push(item(
                PanelAction::FileBrowseFolder,
                "Browse Folder",
                "Selected File",
                "",
            ));
        }
    }
    let section = "File Search";
    if browsing_dir {
        items.push(item(
            PanelAction::FileParentFolder,
            "Parent Folder",
            section,
            "",
        ));
    }
    items.push(item(
        PanelAction::FileCycleSort,
        "Cycle Sort Order",
        section,
        "",
    ));
    items
}

pub(crate) fn process_manager_actions(has_selection: bool) -> Vec<ActionItem> {
    let mut items = Vec::new();
    if has_selection {
        items.push(item(
            PanelAction::ProcessQuit,
            "Quit Process (SIGTERM)",
            "Selected Process",
            "Enter",
        ));
        items.push(destructive_item(
            PanelAction::ProcessForceQuit,
            "Force Kill Process (SIGKILL)",
            "Selected Process",
            "Ctrl+Shift+D",
        ));
    }
    items.push(item(
        PanelAction::ProcessRefresh,
        "Refresh Processes",
        "Processes",
        "Ctrl+R",
    ));
    items
}

pub(crate) fn games_actions(has_selection: bool, has_install_dir: bool) -> Vec<ActionItem> {
    let mut items = Vec::new();
    if has_selection {
        items.push(item(PanelAction::GameLaunch, "Launch Game", "Game", "Enter"));
        if has_install_dir {
            items.push(item(
                PanelAction::GameReveal,
                "Reveal Install Folder",
                "Game",
                "Ctrl+Enter",
            ));
        }
        items.push(item(
            PanelAction::GameCopyUri,
            "Copy Launch URI",
            "Game",
            "Ctrl+Shift+C",
        ));
    }
    items.push(item(
        PanelAction::GameRefresh,
        "Refresh Game Library",
        "Library",
        "Ctrl+R",
    ));
    items
}

pub(crate) fn preferences_actions() -> Vec<ActionItem> {
    vec![item(PanelAction::RunPrimary, "Open", "Settings", "Enter")]
}

pub(crate) fn focus_actions(active: bool, paused: bool) -> Vec<ActionItem> {
    let section = "Focus Mode";
    if active {
        vec![
            item(
                PanelAction::FocusTogglePause,
                if paused { "Resume Focus" } else { "Pause Focus" },
                section,
                "",
            ),
            item(PanelAction::FocusExtend15, "+15 Minutes", section, ""),
            destructive_item(PanelAction::FocusStop, "Stop Focus Session", section, ""),
        ]
    } else {
        vec![
            item(PanelAction::FocusStart25, "Start 25m Focus", section, "Enter"),
            item(PanelAction::FocusStart45, "Start 45m Deep Work", section, ""),
        ]
    }
}

pub(crate) fn themes_actions() -> Vec<ActionItem> {
    vec![
        item(PanelAction::RunPrimary, "Apply Theme Preset", "Theme", "Enter"),
        item(PanelAction::Theme, "Cycle Appearance", "Theme", "Ctrl+T"),
        item(PanelAction::ThemeReset, "Reset Custom Theme", "Theme", ""),
    ]
}

pub(crate) fn tag_browser_actions(inside_tag: bool) -> Vec<ActionItem> {
    let mut items = vec![item(PanelAction::RunPrimary, "Open", "Tag Browser", "Enter")];
    if inside_tag {
        items.push(item(PanelAction::TagBack, "All Tags", "Tag Browser", "Esc"));
    }
    items
}

pub(crate) fn quicklink_library_actions(has_selection: bool) -> Vec<ActionItem> {
    if has_selection {
        vec![item(
            PanelAction::QuicklinkInstallPreset,
            "Install Quicklink Preset",
            "Quicklink Library",
            "Enter",
        )]
    } else {
        Vec::new()
    }
}

pub(crate) fn window_switcher_actions(
    has_selection: bool,
    has_undo_batch: bool,
) -> Vec<ActionItem> {
    let mut items = Vec::new();
    if has_selection {
        items.push(item(
            PanelAction::WindowFocus,
            "Focus Window",
            "Windows",
            "Enter",
        ));
        items.push(item(
            PanelAction::WindowPositionOnGrid,
            "Position on Grid…",
            "Windows",
            "Ctrl+G",
        ));
        items.push(item(
            PanelAction::WindowTileApp,
            "Tile All App Windows…",
            "Windows",
            "Ctrl+M",
        ));
    }
    items.push(item(
        PanelAction::WindowRestore,
        "Restore Last Window",
        "Windows",
        "",
    ));
    if has_undo_batch {
        items.push(item(
            PanelAction::WindowRestoreBatch,
            "Restore Last Tiled Windows",
            "Windows",
            "Ctrl+U",
        ));
    }
    items
}

pub(crate) fn tile_app_windows_actions(
    has_selection: bool,
    has_undo_batch: bool,
) -> Vec<ActionItem> {
    let section = "Tile App Windows";
    let mut items = Vec::new();
    if has_selection {
        items.push(item(
            PanelAction::WindowTileApply,
            "Tile Windows",
            section,
            "Enter",
        ));
    }
    items.push(item(
        PanelAction::WindowTileCycleApp,
        "Switch Application",
        section,
        "Ctrl+E",
    ));
    items.push(item(
        PanelAction::WindowTileCycleDisplay,
        "Switch Display",
        section,
        "Ctrl+D",
    ));
    items.push(item(
        PanelAction::WindowTileToggleScope,
        "Toggle Display Scope",
        section,
        "Ctrl+O",
    ));
    items.push(item(
        PanelAction::WindowMoveTiledNextDisplay,
        "Move Tiled Windows to Next Display",
        section,
        "Ctrl+M",
    ));
    if has_undo_batch {
        items.push(item(
            PanelAction::WindowRestoreBatch,
            "Restore Last Tiled Windows",
            section,
            "Ctrl+U",
        ));
    }
    items.push(item(
        PanelAction::WindowRefresh,
        "Refresh Windows",
        section,
        "Ctrl+R",
    ));
    items
}

pub(crate) fn position_window_actions(has_selection: bool) -> Vec<ActionItem> {
    let section = "Position Window on Display";
    let mut items = Vec::new();
    if has_selection {
        items.push(item(
            PanelAction::WindowPositionApply,
            "Position Window",
            section,
            "Enter",
        ));
    }
    items.push(item(
        PanelAction::WindowPositionCycleWindow,
        "Switch Window",
        section,
        "Ctrl+W",
    ));
    items.push(item(
        PanelAction::WindowPositionCycleDisplay,
        "Switch Display",
        section,
        "Ctrl+D",
    ));
    items.push(item(
        PanelAction::WindowPositionCycleFamily,
        "Cycle Grid Family",
        section,
        "Ctrl+G",
    ));
    items.push(item(
        PanelAction::WindowRestore,
        "Restore Last Window",
        section,
        "Ctrl+U",
    ));
    items.push(item(
        PanelAction::WindowRefresh,
        "Refresh Windows",
        section,
        "Ctrl+R",
    ));
    items
}

pub(crate) fn window_layouts_actions(has_selection: bool) -> Vec<ActionItem> {
    let mut items = Vec::new();
    if has_selection {
        items.push(item(
            PanelAction::WindowApplyLayout,
            "Apply Layout",
            "Window Layouts",
            "Enter",
        ));
        items.push(destructive_item(
            PanelAction::WindowDeleteLayout,
            "Delete Layout",
            "Window Layouts",
            "Ctrl+D",
        ));
    }
    items.push(item(
        PanelAction::WindowCaptureLayout,
        "Capture Current Layout",
        "Window Layouts",
        "",
    ));
    items
}

pub(crate) fn translator_actions() -> Vec<ActionItem> {
    let section = "Translator";
    vec![
        item(PanelAction::TranslateRun, "Translate", section, "Ctrl+Enter"),
        item(PanelAction::TranslateSwap, "Swap Languages", section, ""),
        item(PanelAction::TranslateCopy, "Copy Translation", section, ""),
    ]
}

pub(crate) fn auto_quit_actions(has_selection: bool) -> Vec<ActionItem> {
    let mut items = Vec::new();
    if has_selection {
        items.push(item(
            PanelAction::AutoQuitToggle,
            "Toggle Rule",
            "Auto Quit",
            "Enter",
        ));
    }
    items
}

pub(crate) fn fallback_commands_actions(has_selection: bool, is_command_row: bool) -> Vec<ActionItem> {
    let section = "Fallback Commands";
    let mut items = Vec::new();
    if has_selection {
        items.push(item(
            PanelAction::FallbackToggle,
            "Toggle Fallback Command",
            section,
            "Enter",
        ));
    }
    if is_command_row {
        items.push(item(
            PanelAction::FallbackMoveUp,
            "Move Fallback Up",
            section,
            "",
        ));
        items.push(item(
            PanelAction::FallbackMoveDown,
            "Move Fallback Down",
            section,
            "",
        ));
        items.push(destructive_item(
            PanelAction::FallbackRemove,
            "Remove Fallback Command",
            section,
            "Ctrl+D",
        ));
    }
    items.push(item(
        PanelAction::FallbackAddCustom,
        "Add Custom Fallback…",
        section,
        "",
    ));
    items
}

pub(crate) fn region_actions() -> Vec<ActionItem> {
    let section = "Region";
    vec![
        item(PanelAction::RunPrimary, "Select Region", section, "Enter"),
        item(PanelAction::RegionReset, "Use System Default", section, ""),
    ]
}

pub(crate) fn online_calculator_actions() -> Vec<ActionItem> {
    let section = "Online Calculator";
    vec![
        item(
            PanelAction::OnlineCalcToggle,
            "Toggle Selected Setting",
            section,
            "Enter",
        ),
        item(
            PanelAction::OnlineCalcToggleStocks,
            "Toggle BYO Stock Quotes",
            section,
            "",
        ),
        item(
            PanelAction::OnlineCalcConfigureStocks,
            "Configure Stock Endpoint & API Key…",
            section,
            "",
        ),
    ]
}

pub(crate) fn extensions_actions(
    inside_extension: bool,
    has_selection: bool,
    any_enabled_in_group: bool,
) -> Vec<ActionItem> {
    let section = "Extensions";
    let mut items = Vec::new();
    if inside_extension {
        if has_selection {
            items.push(item(
                PanelAction::ExtensionCommandToggle,
                "Toggle Command Enabled",
                section,
                "Enter",
            ));
        }
        items.push(if any_enabled_in_group {
            destructive_item(
                PanelAction::ExtensionToggleAll,
                "Disable All Commands in Extension",
                section,
                "",
            )
        } else {
            item(
                PanelAction::ExtensionToggleAll,
                "Enable All Commands in Extension",
                section,
                "",
            )
        });
        items.push(item(
            PanelAction::ExtensionBack,
            "All Extensions",
            section,
            "Esc",
        ));
    } else if has_selection {
        items.push(item(
            PanelAction::ExtensionOpen,
            "View Extension Commands",
            section,
            "Enter",
        ));
        items.push(if any_enabled_in_group {
            destructive_item(
                PanelAction::ExtensionToggleAll,
                "Disable Extension (All Commands)",
                section,
                "",
            )
        } else {
            item(
                PanelAction::ExtensionToggleAll,
                "Enable Extension (All Commands)",
                section,
                "",
            )
        });
    }
    items
}

pub(crate) fn backup_schedule_actions() -> Vec<ActionItem> {
    vec![item(
        PanelAction::BackupScheduleCycle,
        "Cycle Backup Schedule",
        "Scheduled Backups",
        "Enter",
    )]
}

pub(crate) fn sync_categories_actions(can_toggle: bool) -> Vec<ActionItem> {
    let mut items = Vec::new();
    if can_toggle {
        items.push(item(
            PanelAction::SyncCategoryToggle,
            "Toggle Sync Category",
            "Sync Categories",
            "Enter",
        ));
    }
    items.push(item(
        PanelAction::SyncCategoryReset,
        "Reset to Default Categories",
        "Sync Categories",
        "",
    ));
    items.push(item(PanelAction::SyncNow, "Sync Now", "Cloud Sync", ""));
    items.push(item(
        PanelAction::SyncToggleBackground,
        "Toggle Background Sync",
        "Cloud Sync",
        "",
    ));
    items.push(item(
        PanelAction::SyncCloudAccount,
        "Cloud Account & Sync…",
        "Cloud Sync",
        "",
    ));
    items.push(item(
        PanelAction::CloudTotpManage,
        "Two-Factor Authentication (2FA)…",
        "Cloud Sync",
        "",
    ));
    items
}

pub(crate) fn cloud_sessions_actions(can_revoke: bool) -> Vec<ActionItem> {
    let section = "Device Sessions";
    let mut items = vec![
        item(PanelAction::CloudSessionsRefresh, "Refresh Sessions", section, "Ctrl+R"),
        item(PanelAction::CloudSessionRename, "Rename This Device", section, ""),
    ];
    if can_revoke {
        items.push(destructive_item(
            PanelAction::CloudSessionRevoke,
            "Revoke Selected Session",
            section,
            "",
        ));
    }
    items.push(destructive_item(
        PanelAction::CloudSessionRevokeOthers,
        "Revoke All Other Sessions",
        section,
        "",
    ));
    items.push(item(
        PanelAction::SyncCloudAccount,
        "Cloud Account & Sync…",
        "Cloud Sync",
        "",
    ));
    items
}

pub(crate) fn cloud_team_actions(
    has_item: bool,
    has_invite: bool,
    has_asset: bool,
) -> Vec<ActionItem> {
    let section = "Team Sharing";
    let mut items = vec![
        item(PanelAction::CloudTeamRefresh, "Refresh Team Data", section, "Ctrl+R"),
        item(PanelAction::CloudTeamCycle, "Switch Active Team", section, ""),
        item(
            PanelAction::CloudTeamSyncTracked,
            "Sync Tracked Imports",
            section,
            "",
        ),
        item(
            PanelAction::CloudTeamCreateInvite,
            "Send Team Invitation (from query email)",
            section,
            "",
        ),
        item(
            PanelAction::CloudTeamAcceptInvite,
            "Accept Team Invitation (from query token)",
            section,
            "",
        ),
    ];
    if has_item {
        items.push(item(
            PanelAction::CloudTeamImportItem,
            "Import Selected Shared Item",
            section,
            "Enter",
        ));
        items.push(destructive_item(
            PanelAction::CloudTeamRemoveItem,
            "Remove Selected Shared Item",
            section,
            "",
        ));
    }
    if has_invite {
        items.push(destructive_item(
            PanelAction::CloudTeamRevokeInvite,
            "Revoke Selected Invitation",
            section,
            "",
        ));
    }
    if has_asset {
        items.push(destructive_item(
            PanelAction::CloudTeamRemoveAsset,
            "Remove Selected Shared Asset",
            section,
            "",
        ));
    }
    items.push(item(
        PanelAction::SyncCloudAccount,
        "Cloud Account & Sync…",
        "Cloud Sync",
        "",
    ));
    items
}

pub(crate) fn cloud_audit_actions() -> Vec<ActionItem> {
    let section = "Enterprise Audit Logs";
    vec![
        item(PanelAction::CloudAuditRefresh, "Refresh Audit Logs", section, "Ctrl+R"),
        item(PanelAction::CloudAuditCycleTeam, "Switch Active Team", section, ""),
        item(
            PanelAction::SyncCloudAccount,
            "Cloud Account & Sync…",
            "Cloud Sync",
            "",
        ),
    ]
}

pub(crate) fn cloud_enterprise_actions(selected_id: Option<&str>) -> Vec<ActionItem> {
    let section = "Enterprise Admin";
    let mut items = vec![
        item(PanelAction::CloudEnterpriseRefresh, "Refresh Enterprise State", section, "Ctrl+R"),
        item(PanelAction::CloudEnterpriseCycleTeam, "Switch Active Team", section, ""),
        item(
            PanelAction::CloudEnterpriseCopySamlMetadata,
            "Copy SAML SP Metadata XML",
            section,
            "",
        ),
        item(
            PanelAction::CloudEnterpriseImportSamlMetadata,
            "Import SAML IdP Metadata XML (File or Query)",
            section,
            "",
        ),
        item(
            PanelAction::CloudEnterpriseDomainAdd,
            "Claim Domain from Query Box",
            section,
            "",
        ),
        item(
            PanelAction::CloudEnterpriseScimCreate,
            "Create SCIM Token from Query Box",
            section,
            "",
        ),
        item(
            PanelAction::CloudEnterpriseToggleRequireSso,
            "Toggle Require SSO",
            section,
            "",
        ),
        item(
            PanelAction::CloudEnterpriseToggleRequire2fa,
            "Toggle Require 2FA",
            section,
            "",
        ),
        item(
            PanelAction::CloudEnterpriseToggleRequireE2ee,
            "Toggle Require E2EE",
            section,
            "",
        ),
        destructive_item(
            PanelAction::CloudEnterpriseAuditPrune,
            "Prune Expired Audit Logs",
            section,
            "",
        ),
    ];
    if selected_id.is_some_and(|id| id.starts_with("ent:domain:")) {
        items.push(item(
            PanelAction::CloudEnterpriseDomainVerify,
            "Verify Selected Domain",
            section,
            "",
        ));
        items.push(destructive_item(
            PanelAction::CloudEnterpriseDomainRemove,
            "Remove Selected Domain",
            section,
            "",
        ));
    }
    if selected_id.is_some_and(|id| id.starts_with("ent:scim:")) {
        items.push(destructive_item(
            PanelAction::CloudEnterpriseScimRevoke,
            "Revoke Selected SCIM Token",
            section,
            "",
        ));
    }
    items.push(item(
        PanelAction::SyncCloudAccount,
        "Cloud Account & Sync…",
        "Cloud Sync",
        "",
    ));
    items
}

pub(crate) fn cloud_hosted_ai_actions(has_reply: bool) -> Vec<ActionItem> {
    let section = "Hosted Team AI & Billing";
    let mut items = vec![
        item(
            PanelAction::CloudHostedAiSendPrompt,
            "Send Hosted AI Prompt",
            section,
            "Ctrl+Enter",
        ),
        item(
            PanelAction::CloudHostedAiRefresh,
            "Refresh Models, Billing & Ledger",
            section,
            "Ctrl+R",
        ),
        item(
            PanelAction::CloudHostedAiCycleTeam,
            "Switch Active Team",
            section,
            "",
        ),
        item(
            PanelAction::CloudHostedAiCycleModel,
            "Cycle Hosted AI Model",
            section,
            "",
        ),
    ];
    if has_reply {
        items.push(item(
            PanelAction::CloudHostedAiCopyReply,
            "Copy Last Hosted AI Reply",
            section,
            "",
        ));
    }
    items.push(item(
        PanelAction::SyncCloudAccount,
        "Cloud Account & Sync…",
        "Cloud Sync",
        "",
    ));
    items
}

pub(crate) fn extension_store_actions(has_package: bool, has_publisher: bool) -> Vec<ActionItem> {
    let section = "Extension Store";
    let mut items = vec![item(
        PanelAction::StoreRefresh,
        "Refresh Store Catalog & Safety",
        section,
        "Ctrl+R",
    )];
    if has_package {
        items.push(item(
            PanelAction::StoreCopyDigest,
            "Copy Package Digest / Image",
            section,
            "Enter",
        ));
    }
    if has_publisher {
        items.push(item(
            PanelAction::StoreCopyPublisher,
            "Copy Publisher Account ID",
            section,
            if has_package { "Ctrl+Enter" } else { "" },
        ));
    }
    items.push(item(
        PanelAction::SyncCloudAccount,
        "Configure Server URL / Cloud Account…",
        "Cloud Sync",
        "",
    ));
    items
}

pub(crate) fn dictation_actions() -> Vec<ActionItem> {
    let section = "Dictation";
    vec![
        item(PanelAction::DictateFormat, "Format & Save Draft", section, "Enter"),
        item(PanelAction::DictateStyleCycle, "Cycle Dictation Style", section, ""),
        item(
            PanelAction::DictateAiCleanupToggle,
            "Toggle AI Cleanup",
            section,
            "",
        ),
        destructive_item(
            PanelAction::DictateClearHistory,
            "Clear Dictation History",
            section,
            "",
        ),
    ]
}

pub(crate) fn cli_providers_actions(has_selection: bool) -> Vec<ActionItem> {
    if has_selection {
        vec![item(
            PanelAction::CliProviderInstallPreset,
            "Enable & Activate AI Profile",
            "CLI AI Providers",
            "Enter",
        )]
    } else {
        Vec::new()
    }
}

pub(crate) fn image_gen_actions() -> Vec<ActionItem> {
    vec![item(
        PanelAction::ImageGenRun,
        "Generate Image",
        "Generate Image",
        "Enter",
    )]
}

pub(crate) fn scripts_actions(
    has_folder: bool,
    has_script: bool,
    running: bool,
    has_output: bool,
) -> Vec<ActionItem> {
    let section = "Script Commands";
    let mut items = Vec::new();
    if has_script {
        items.push(item(PanelAction::ScriptRun, "Run Script", section, "Enter"));
    }
    if has_folder {
        items.push(destructive_item(
            PanelAction::ScriptRemoveFolder,
            "Remove Script Folder",
            section,
            "",
        ));
    }
    if running {
        items.push(destructive_item(
            PanelAction::ScriptCancelRun,
            "Cancel Running Script",
            section,
            "",
        ));
    }
    if has_output {
        items.push(item(
            PanelAction::ScriptCopyOutput,
            "Copy Script Output",
            section,
            "",
        ));
    }
    items.push(item(
        PanelAction::ScriptRegisterFolder,
        "Register Folder Path",
        section,
        "",
    ));
    items.push(item(
        PanelAction::ScriptRescanFolders,
        "Rescan Script Folders",
        section,
        "",
    ));
    items
}

pub(crate) fn emoji_actions(
    entry: Option<&Entry>,
    pinned: bool,
    supports_tone: bool,
    prefs: &EmojiPreferences,
) -> Vec<ActionItem> {
    let mut items = Vec::new();
    if entry.is_some() {
        let section = "Selected Emoji";
        items.push(item(PanelAction::RunPrimary, "Copy", section, "Enter"));
        items.push(item(
            PanelAction::EmojiCopyUnicode,
            "Copy Unicode",
            section,
            "Ctrl+Alt+Shift+C",
        ));
        items.push(item(
            PanelAction::EmojiCopySection,
            "Copy All Emojis from Section",
            section,
            if cfg!(target_os = "macos") {
                "Ctrl+Cmd+C"
            } else {
                "Ctrl+Shift+C"
            },
        ));
        items.push(item(
            PanelAction::EmojiSaveSnippet,
            "Save as Snippet",
            section,
            if cfg!(target_os = "macos") {
                "Cmd+S"
            } else {
                "Ctrl+S"
            },
        ));
        items.push(item(
            PanelAction::EmojiPin,
            if pinned { "Unpin" } else { "Pin" },
            section,
            "Ctrl+.",
        ));
        if supports_tone {
            items.push(item(
                PanelAction::EmojiVariants,
                "Copy with Skin Tone",
                section,
                "Ctrl+Alt+C",
            ));
        }
        items.push(item(
            PanelAction::EmojiKeywords,
            "Edit Custom Keywords",
            section,
            "Ctrl+E",
        ));
    }
    let section = "Preferences";
    items.push(item(
        PanelAction::EmojiDefaultTone,
        "Default Skin Tone",
        section,
        "Ctrl+Shift+T",
    ));
    items.push(item(
        PanelAction::EmojiCategoryPrevious,
        "Previous Category",
        section,
        "Ctrl+Alt+Left",
    ));
    items.push(item(
        PanelAction::EmojiCategoryNext,
        "Next Category",
        section,
        "Ctrl+Alt+Right",
    ));
    items.push(item(
        PanelAction::EmojiAiToggle,
        if prefs.ai_results {
            "Disable AI Suggestions"
        } else {
            "Enable AI Suggestions"
        },
        section,
        "",
    ));
    items.push(item(
        PanelAction::EmojiAiSaveToggle,
        if prefs.save_ai_keywords {
            "Stop Saving AI Keywords"
        } else {
            "Save AI Keywords"
        },
        section,
        "",
    ));
    items.push(item(
        PanelAction::Language,
        "Cycle Language",
        section,
        "Ctrl+Shift+L",
    ));
    items.push(item(
        PanelAction::Theme,
        "Cycle Appearance",
        section,
        "Ctrl+T",
    ));
    items.push(destructive_item(
        PanelAction::Quit,
        "Quit XCast",
        section,
        "Ctrl+Q",
    ));
    items
}

pub(crate) fn filter_actions(
    items: &[ActionItem],
    query: &str,
    translate: impl Fn(&str) -> String,
) -> Vec<usize> {
    let needle = query.trim().to_lowercase();
    if needle.is_empty() {
        return (0..items.len()).collect();
    }
    items
        .iter()
        .enumerate()
        .filter(|(_, action)| {
            action.title.to_lowercase().contains(&needle)
                || translate(action.title).to_lowercase().contains(&needle)
                || action.section.to_lowercase().contains(&needle)
                || translate(action.section).to_lowercase().contains(&needle)
        })
        .map(|(index, _)| index)
        .collect()
}

pub(crate) fn step_selection(filtered: &[usize], current: usize, backwards: bool) -> usize {
    if filtered.is_empty() {
        return 0;
    }
    let pos = filtered.iter().position(|&idx| idx == current).unwrap_or(0);
    if backwards {
        filtered[(pos + filtered.len() - 1) % filtered.len()]
    } else {
        filtered[(pos + 1) % filtered.len()]
    }
}

pub(crate) fn scroll_child_index(
    items: &[ActionItem],
    filtered: &[usize],
    selected: usize,
) -> usize {
    let mut child = 0usize;
    let mut prev_section: Option<&str> = None;
    for &idx in filtered {
        let item = &items[idx];
        if !item.section.is_empty() && prev_section != Some(item.section) {
            child += 1;
        }
        if idx == selected {
            return child;
        }
        child += 1;
        prev_section = Some(item.section);
    }
    0
}

fn shortcut_matches(spec: &str, keystroke: &Keystroke) -> bool {
    if spec.is_empty() {
        return false;
    }
    let mut want_ctrl = false;
    let mut want_cmd = false;
    let mut want_alt = false;
    let mut want_shift = false;
    let mut target_key: Option<&str> = None;
    for part in spec.split('+') {
        match part {
            "Ctrl" => want_ctrl = true,
            "Cmd" => want_cmd = true,
            "Alt" => want_alt = true,
            "Shift" => want_shift = true,
            other => target_key = Some(other),
        }
    }
    let Some(target_key) = target_key else {
        return false;
    };
    let expected = match target_key {
        "Enter" => "enter",
        "Esc" => "escape",
        "Left" => "left",
        "Right" => "right",
        other => other,
    };
    let key_ok = keystroke.key.eq_ignore_ascii_case(expected);
    let mod_ok = if want_ctrl && want_cmd {
        keystroke.modifiers.control && keystroke.modifiers.platform
    } else if want_cmd {
        keystroke.modifiers.platform && !keystroke.modifiers.control
    } else if want_ctrl {
        keystroke.modifiers.control || keystroke.modifiers.platform
    } else {
        !keystroke.modifiers.control && !keystroke.modifiers.platform
    };
    key_ok
        && mod_ok
        && keystroke.modifiers.alt == want_alt
        && keystroke.modifiers.shift == want_shift
        && !keystroke.modifiers.function
}

pub(crate) fn match_shortcut(
    items: &[ActionItem],
    keystroke: &Keystroke,
    searching_actions: bool,
) -> Option<PanelAction> {
    if !keystroke.modifiers.control
        && !keystroke.modifiers.platform
        && !keystroke.modifiers.alt
        && !keystroke.modifiers.shift
        && matches!(keystroke.key.as_str(), "enter" | "escape")
    {
        return None;
    }
    let has_primary_mod = keystroke.modifiers.control || keystroke.modifiers.platform;
    if searching_actions {
        if !has_primary_mod && !keystroke.modifiers.alt {
            return None;
        }
        if has_primary_mod
            && !keystroke.modifiers.alt
            && !keystroke.modifiers.shift
            && matches!(
                keystroke.key.to_ascii_lowercase().as_str(),
                "a" | "c" | "x" | "v" | "z"
            )
        {
            return None;
        }
    }
    if let Some(item) = items
        .iter()
        .find(|item| shortcut_matches(item.shortcut, keystroke))
    {
        return Some(item.action);
    }
    if keystroke.key == "enter"
        && has_primary_mod
        && !keystroke.modifiers.alt
        && !keystroke.modifiers.shift
        && items.len() >= 2
        && items[0].shortcut == "Enter"
    {
        return Some(items[1].action);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(kind: EntryKind) -> Entry {
        Entry {
            id: "id".into(),
            kind,
            title: "Sample".into(),
            subtitle: String::new(),
            target: "target".into(),
        }
    }

    #[test]
    fn root_actions_adapt_to_entry_kind_favorite_and_lifecycle() {
        let lifecycle = LifecycleSettings {
            close_to_background: true,
            autostart: false,
        };
        let app = sample(EntryKind::Application);
        let items = root_actions(Some(&app), false, &lifecycle);
        assert_eq!(items[0].title, "Open");
        assert!(items.iter().any(|i| i.title == "Favorite"));
        assert!(!items.iter().any(|i| i.action == PanelAction::Edit));
        assert!(items.iter().any(|i| i.title == "Enable Start at Login"));
        assert!(items.iter().any(|i| i.title == "Quit When Window Closes"));

        let snippet = sample(EntryKind::Snippet);
        let items = root_actions(
            Some(&snippet),
            true,
            &LifecycleSettings {
                close_to_background: false,
                autostart: true,
            },
        );
        assert_eq!(items[0].title, "Copy");
        assert!(items.iter().any(|i| i.title == "Edit"));
        assert!(items.iter().any(|i| i.title == "Delete" && i.destructive));
        assert!(items.iter().any(|i| i.title == "Unfavorite"));
        assert!(items.iter().any(|i| i.title == "Disable Start at Login"));
        assert!(items.iter().any(|i| i.title == "Close Window to Background"));

        let calc = sample(EntryKind::Calculator);
        let items = root_actions(Some(&calc), false, &lifecycle);
        assert_eq!(items[0].title, "Copy Result");
        assert!(!items.iter().any(|i| i.action == PanelAction::Favorite));
        assert!(!items.iter().any(|i| i.action == PanelAction::Alias));

        let cmd = sample(EntryKind::Command);
        let items = root_actions(Some(&cmd), false, &lifecycle);
        assert_eq!(items[0].title, "Run");
        assert!(items.iter().any(|i| i.action == PanelAction::Alias));

        let none_items = root_actions(None, false, &lifecycle);
        assert!(!none_items.iter().any(|i| i.section == "Selected Item"));
        assert!(none_items.iter().any(|i| i.action == PanelAction::Quit && i.destructive));

        let clip = clipboard_history_actions(true, true, false, false, 0);
        assert!(clip.iter().any(|i| i.action == PanelAction::ClipboardToggleCapture));
        assert!(clip.iter().any(|i| i.action == PanelAction::ClipboardClearUnpinned && i.destructive));
        let games = games_actions(true, true);
        assert_eq!(games[0].action, PanelAction::GameLaunch);
        assert!(games.iter().any(|i| i.action == PanelAction::GameReveal));
        let focus = focus_actions(true, false);
        assert!(focus.iter().any(|i| i.action == PanelAction::FocusStop && i.destructive));
    }

    #[test]
    fn emoji_actions_cover_selection_tones_and_preferences() {
        let entry = sample(EntryKind::Command);
        let prefs = EmojiPreferences {
            ai_results: true,
            save_ai_keywords: false,
            ..Default::default()
        };
        let with_tone = emoji_actions(Some(&entry), true, true, &prefs);
        assert!(with_tone.iter().any(|i| i.title == "Unpin"));
        assert!(with_tone.iter().any(|i| i.action == PanelAction::EmojiVariants));
        assert!(with_tone.iter().any(|i| i.title == "Disable AI Suggestions"));
        assert!(with_tone.iter().any(|i| i.title == "Save AI Keywords"));

        let without_selection = emoji_actions(None, false, false, &prefs);
        assert!(!without_selection
            .iter()
            .any(|i| i.section == "Selected Emoji"));
        assert!(without_selection
            .iter()
            .any(|i| i.section == "Preferences"));
    }

    #[test]
    fn filter_and_step_handle_translations_empty_and_wraparound() {
        let items = root_actions(None, false, &LifecycleSettings::default());
        assert_eq!(
            filter_actions(&items, "  ", |s| s.to_owned()),
            (0..items.len()).collect::<Vec<_>>()
        );
        let translated = filter_actions(&items, "登录", |s| {
            if s == "Enable Start at Login" {
                "启用开机启动".into()
            } else {
                s.into()
            }
        });
        assert!(translated.is_empty());
        let translated = filter_actions(&items, "开机", |s| {
            if s == "Enable Start at Login" {
                "启用开机启动".into()
            } else {
                s.into()
            }
        });
        assert_eq!(translated.len(), 1);
        assert_eq!(items[translated[0]].action, PanelAction::ToggleAutostart);

        assert!(filter_actions(&items, "definitely-missing", |s| s.to_owned()).is_empty());
        assert_eq!(step_selection(&[], 3, false), 0);
        let subset = vec![2, 5, 8];
        assert_eq!(step_selection(&subset, 2, false), 5);
        assert_eq!(step_selection(&subset, 8, false), 2);
        assert_eq!(step_selection(&subset, 2, true), 8);
        assert_eq!(step_selection(&subset, 99, true), 8);
        assert_eq!(step_selection(&subset, 99, false), 5);

        // Two sections in `items` when entry is Some(app): "Selected Item" and "Launcher".
        let app_items = root_actions(Some(&sample(EntryKind::Application)), false, &LifecycleSettings::default());
        let all = filter_actions(&app_items, "", |s| s.to_owned());
        assert_eq!(scroll_child_index(&app_items, &all, 0), 1); // after "Selected Item" header
        let first_launcher = app_items
            .iter()
            .position(|i| i.section == "Launcher")
            .unwrap();
        assert_eq!(scroll_child_index(&app_items, &all, first_launcher),
            first_launcher + 2 // 2 section headers before first Launcher row
        );
        assert_eq!(scroll_child_index(&app_items, &[], 0), 0);
    }

    #[test]
    fn p1_subview_action_builders_include_expected_actions() {
        let ql = quicklink_library_actions(true);
        assert_eq!(ql.len(), 1);
        assert_eq!(ql[0].action, PanelAction::QuicklinkInstallPreset);
        assert!(quicklink_library_actions(false).is_empty());

        let ws = window_switcher_actions(true, true);
        assert!(ws.iter().any(|i| i.action == PanelAction::WindowFocus));
        assert!(ws
            .iter()
            .any(|i| i.action == PanelAction::WindowPositionOnGrid && i.title == "Position on Grid…"));
        assert!(ws
            .iter()
            .any(|i| i.action == PanelAction::WindowTileApp && i.title == "Tile All App Windows…"));
        assert!(ws.iter().any(|i| i.action == PanelAction::WindowRestore));
        assert!(ws.iter().any(|i| i.action == PanelAction::WindowRestoreBatch));

        let ws_empty = window_switcher_actions(false, false);
        assert!(!ws_empty.iter().any(|i| i.action == PanelAction::WindowPositionOnGrid));
        assert!(!ws_empty.iter().any(|i| i.action == PanelAction::WindowTileApp));
        assert!(!ws_empty.iter().any(|i| i.action == PanelAction::WindowRestoreBatch));
        assert!(ws_empty.iter().any(|i| i.action == PanelAction::WindowRestore));

        let tile_actions = tile_app_windows_actions(true, true);
        assert!(tile_actions.iter().any(|i| i.action == PanelAction::WindowTileApply));
        assert!(tile_actions.iter().any(|i| i.action == PanelAction::WindowTileCycleApp));
        assert!(tile_actions.iter().any(|i| i.action == PanelAction::WindowTileCycleDisplay));
        assert!(tile_actions.iter().any(|i| i.action == PanelAction::WindowTileToggleScope));
        assert!(tile_actions
            .iter()
            .any(|i| i.action == PanelAction::WindowMoveTiledNextDisplay));
        assert!(tile_actions.iter().any(|i| i.action == PanelAction::WindowRestoreBatch));
        assert!(tile_actions.iter().any(|i| i.action == PanelAction::WindowRefresh));

        let tile_no_undo = tile_app_windows_actions(false, false);
        assert!(!tile_no_undo.iter().any(|i| i.action == PanelAction::WindowTileApply));
        assert!(!tile_no_undo.iter().any(|i| i.action == PanelAction::WindowRestoreBatch));

        let pos_actions = position_window_actions(true);
        assert!(pos_actions.iter().any(|i| i.action == PanelAction::WindowPositionApply));
        assert!(pos_actions.iter().any(|i| i.action == PanelAction::WindowPositionCycleWindow));
        assert!(pos_actions.iter().any(|i| i.action == PanelAction::WindowPositionCycleDisplay));
        assert!(pos_actions.iter().any(|i| i.action == PanelAction::WindowPositionCycleFamily));
        assert!(pos_actions.iter().any(|i| i.action == PanelAction::WindowRestore));
        assert!(pos_actions.iter().any(|i| i.action == PanelAction::WindowRefresh));

        let wl = window_layouts_actions(true);
        assert!(wl.iter().any(|i| i.action == PanelAction::WindowApplyLayout));
        assert!(wl.iter().any(|i| i.action == PanelAction::WindowCaptureLayout));
        assert!(wl.iter().any(|i| i.action == PanelAction::WindowDeleteLayout && i.destructive));

        let tr = translator_actions();
        assert!(tr.iter().any(|i| i.action == PanelAction::TranslateRun));
        assert!(tr.iter().any(|i| i.action == PanelAction::TranslateSwap));
        assert!(tr.iter().any(|i| i.action == PanelAction::TranslateCopy));

        let aq = auto_quit_actions(true);
        assert_eq!(aq[0].action, PanelAction::AutoQuitToggle);

        let sc = scripts_actions(true, true, true, true);
        assert!(sc.iter().any(|i| i.action == PanelAction::ScriptRun));
        assert!(sc.iter().any(|i| i.action == PanelAction::ScriptRemoveFolder && i.destructive));
        assert!(sc.iter().any(|i| i.action == PanelAction::ScriptCancelRun));
        assert!(sc.iter().any(|i| i.action == PanelAction::ScriptCopyOutput));

        let syn = sync_categories_actions(true);
        assert_eq!(syn[0].action, PanelAction::SyncCategoryToggle);
        assert_eq!(syn[1].action, PanelAction::SyncCategoryReset);
        assert!(syn.iter().any(|i| i.action == PanelAction::SyncNow));
        assert!(syn.iter().any(|i| i.action == PanelAction::SyncToggleBackground));
        assert!(syn.iter().any(|i| i.action == PanelAction::SyncCloudAccount));
        assert!(syn.iter().any(|i| i.action == PanelAction::CloudTotpManage));

        let sess = cloud_sessions_actions(true);
        assert!(sess.iter().any(|i| i.action == PanelAction::CloudSessionsRefresh));
        assert!(sess.iter().any(|i| i.action == PanelAction::CloudSessionRename));
        assert!(sess.iter().any(|i| i.action == PanelAction::CloudSessionRevoke && i.destructive));
        assert!(sess.iter().any(|i| i.action == PanelAction::CloudSessionRevokeOthers && i.destructive));
        assert!(!cloud_sessions_actions(false)
            .iter()
            .any(|i| i.action == PanelAction::CloudSessionRevoke));

        let team = cloud_team_actions(true, true, true);
        assert!(team.iter().any(|i| i.action == PanelAction::CloudTeamImportItem));
        assert!(team.iter().any(|i| i.action == PanelAction::CloudTeamRevokeInvite && i.destructive));
        assert!(team.iter().any(|i| i.action == PanelAction::CloudTeamRemoveAsset && i.destructive));

        let audit = cloud_audit_actions();
        assert!(audit.iter().any(|i| i.action == PanelAction::CloudAuditRefresh));
        assert!(audit.iter().any(|i| i.action == PanelAction::CloudAuditCycleTeam));

        let ent = cloud_enterprise_actions(Some("ent:domain:d1"));
        assert!(ent.iter().any(|i| i.action == PanelAction::CloudEnterpriseImportSamlMetadata));
        assert!(ent.iter().any(|i| i.action == PanelAction::CloudEnterpriseDomainVerify));
        assert!(ent.iter().any(|i| i.action == PanelAction::CloudEnterpriseDomainRemove && i.destructive));
        assert!(ent.iter().any(|i| i.action == PanelAction::CloudEnterpriseAuditPrune && i.destructive));

        let hosted = cloud_hosted_ai_actions(true);
        assert!(hosted.iter().any(|i| i.action == PanelAction::CloudHostedAiSendPrompt));
        assert!(hosted.iter().any(|i| i.action == PanelAction::CloudHostedAiRefresh));
        assert!(hosted.iter().any(|i| i.action == PanelAction::CloudHostedAiCycleTeam));
        assert!(hosted.iter().any(|i| i.action == PanelAction::CloudHostedAiCycleModel));
        assert!(hosted.iter().any(|i| i.action == PanelAction::CloudHostedAiCopyReply));
        assert!(!cloud_hosted_ai_actions(false)
            .iter()
            .any(|i| i.action == PanelAction::CloudHostedAiCopyReply));

        let store = extension_store_actions(true, true);
        assert!(store.iter().any(|i| i.action == PanelAction::StoreRefresh));
        assert!(store.iter().any(|i| i.action == PanelAction::StoreCopyDigest));
        assert!(store.iter().any(|i| i.action == PanelAction::StoreCopyPublisher));
        assert!(!extension_store_actions(false, false)
            .iter()
            .any(|i| i.action == PanelAction::StoreCopyDigest));
    }

    #[test]
    fn shortcut_matching_supports_exact_secondary_fallback_and_search_edit_guard() {
        let ks = |s| Keystroke::parse(s).unwrap();
        let lifecycle = LifecycleSettings::default();
        let snippet = sample(EntryKind::Snippet);
        let root = root_actions(Some(&snippet), false, &lifecycle);
        assert_eq!(
            match_shortcut(&root, &ks("ctrl-e"), false),
            Some(PanelAction::Edit)
        );
        assert_eq!(
            match_shortcut(&root, &ks("ctrl-,"), false),
            Some(PanelAction::OpenPreferences)
        );
        assert_eq!(
            match_shortcut(&root, &ks("cmd-,"), true),
            Some(PanelAction::OpenPreferences)
        );
        // Never intercept text editing in the action panel filter input.
        for edit_key in ["ctrl-a", "ctrl-c", "ctrl-x", "ctrl-v", "ctrl-z", "a", "enter", "escape"] {
            assert_eq!(match_shortcut(&root, &ks(edit_key), true), None, "{edit_key}");
        }

        // Ctrl+Enter maps to explicit shortcut or secondary item[1] fallback when item[0] is Enter.
        let files = file_search_actions(true, true, true);
        assert_eq!(
            match_shortcut(&files, &ks("ctrl-enter"), false),
            Some(PanelAction::FileReveal)
        );
        assert_eq!(
            match_shortcut(&files, &ks("ctrl-shift-c"), true),
            Some(PanelAction::FileCopyPath)
        );
        assert_eq!(match_shortcut(&files, &ks("enter"), false), None);
        assert!(files.iter().any(|i| i.action == PanelAction::FileBrowseFolder));
        assert!(files.iter().any(|i| i.action == PanelAction::FileParentFolder));
        assert!(files.iter().any(|i| i.action == PanelAction::FileCycleSort));

        let app_root = root_actions(Some(&sample(EntryKind::Application)), false, &lifecycle);
        assert!(app_root.iter().any(|i| i.action == PanelAction::AppCopyPath));
        assert!(app_root.iter().any(|i| i.action == PanelAction::AppQuit));
        assert!(app_root
            .iter()
            .any(|i| i.action == PanelAction::AppForceQuit && i.destructive));

        let clip = clipboard_history_actions(true, false, true, true, 2);
        assert!(clip.iter().any(|i| i.action == PanelAction::ClipboardQueueToggle));
        assert!(clip.iter().any(|i| i.action == PanelAction::ClipboardCopyNextQueued));
        assert!(clip.iter().any(|i| i.action == PanelAction::ClipboardClearQueue));
        assert!(clip.iter().any(|i| i.action == PanelAction::ClipboardCaptureCurrent));

        let procs = process_manager_actions(true);
        assert!(procs.iter().any(|i| i.action == PanelAction::ProcessQuit));
        assert!(procs
            .iter()
            .any(|i| i.action == PanelAction::ProcessForceQuit && i.destructive));
        assert!(procs.iter().any(|i| i.action == PanelAction::ProcessRefresh));

        let calc = calculator_history_actions(Some(&snippet), false);
        assert_eq!(
            match_shortcut(&calc, &ks("ctrl-enter"), false),
            Some(PanelAction::Delete)
        );
        assert_eq!(
            match_shortcut(&calc, &ks("ctrl-shift-c"), false),
            Some(PanelAction::CalculatorCopyEquation)
        );
        assert_eq!(
            match_shortcut(&calc, &ks("ctrl-p"), false),
            Some(PanelAction::CalculatorPin)
        );

        let ql = vec![item(PanelAction::RunPrimary, "Open", "Preferences", "Enter")];
        assert_eq!(match_shortcut(&ql, &ks("ctrl-enter"), false), None);
        assert_eq!(
            match_shortcut(&preferences_actions(), &ks("enter"), false),
            None
        );
    }

    #[test]
    fn wave2_fallback_region_stocks_and_extension_actions_are_present() {
        let lifecycle = LifecycleSettings::default();
        let fb_entry = Entry {
            id: "xcast:fallback:google".into(),
            kind: EntryKind::Command,
            title: "Search Google".into(),
            subtitle: "Search for \"hello\"".into(),
            target: "https://www.google.com/search?q=hello".into(),
        };
        let fb_root = root_actions(Some(&fb_entry), false, &lifecycle);
        assert!(fb_root.iter().any(|i| i.action == PanelAction::FallbackMoveUp));
        assert!(fb_root.iter().any(|i| i.action == PanelAction::FallbackMoveDown));
        assert!(fb_root.iter().any(|i| i.action == PanelAction::FallbackDisable));
        assert!(fb_root
            .iter()
            .any(|i| i.action == PanelAction::FallbackRemove && i.destructive));
        assert!(fb_root.iter().any(|i| i.action == PanelAction::FallbackAddCustom));

        let fb_sub = fallback_commands_actions(true, true);
        assert!(fb_sub.iter().any(|i| i.action == PanelAction::FallbackMoveUp));
        assert!(fb_sub.iter().any(|i| i.action == PanelAction::FallbackAddCustom));
        assert!(fb_sub
            .iter()
            .any(|i| i.action == PanelAction::FallbackRemove && i.destructive));

        let reg = region_actions();
        assert!(reg.iter().any(|i| i.action == PanelAction::RegionReset));

        let ocalc = online_calculator_actions();
        assert!(ocalc.iter().any(|i| i.action == PanelAction::OnlineCalcToggleStocks));
        assert!(ocalc.iter().any(|i| i.action == PanelAction::OnlineCalcConfigureStocks));

        let ext_disable = extensions_actions(false, true, true);
        assert!(ext_disable
            .iter()
            .any(|i| i.action == PanelAction::ExtensionToggleAll && i.destructive));
        let ext_enable = extensions_actions(false, true, false);
        assert!(ext_enable
            .iter()
            .any(|i| i.action == PanelAction::ExtensionToggleAll && !i.destructive));
        let ext_inner = extensions_actions(true, true, true);
        assert!(ext_inner
            .iter()
            .any(|i| i.action == PanelAction::ExtensionCommandToggle));
        assert!(ext_inner.iter().any(|i| i.action == PanelAction::ExtensionBack));
    }
}
