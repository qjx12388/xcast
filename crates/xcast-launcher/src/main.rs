#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
use anyhow::{Context as _, Result};
use global_hotkey::{hotkey::HotKey, GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use gpui::{
    div, img, prelude::*, px, size, uniform_list, App, Application, Bounds, ClipboardItem, Context,
    Entity, Focusable, FocusHandle, KeyDownEvent, PathPromptOptions, ScrollHandle, ScrollStrategy,
    Subscription, Timer, UniformListScrollHandle, Window, WindowBounds, WindowOptions,
};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};
use xcast_core::{default_db_path, Entry, EntryKind, LauncherUsage, SearchIndex, Store};
use xcast_launcher::{
    icons::{self, apply_icon_results, prune_catalog_icons},
    instance::Claim,
    lifecycle::LifecycleSettings,
    tray::{TrayCommand, TrayStatus},
    scan_applications, validate_local_entry,
};

// Share the shipped controls/catalog directly so fixes reach both desktop clients.
#[allow(dead_code)]
#[path = "../../xcast-desktop/src/i18n.rs"]
mod i18n;
#[allow(dead_code)]
#[path = "../../xcast-desktop/src/input.rs"]
mod input;
#[allow(dead_code)]
#[path = "../../xcast-desktop/src/theme.rs"]
mod theme;
use input::TextInput;
mod actions;
use actions::PanelAction;
mod ai;
mod hotkeys;
mod popout_windows;
mod snippet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Link,
    Snippet,
    Note,
    Edit,
    Delete,
    Favorite,
    Alias,
    Shortcut,
    Refresh,
    OpenPreferences,
    Language,
    Theme,
    ToggleActionPanel,
    ToggleAutostart,
    ToggleBackgroundClose,
    Quit,
    Save,
    Cancel,
    ConfirmDelete,
    ConfirmSnippetImport,
    ChooseSnippetExport,
    EmojiPin,
    EmojiCopyUnicode,
    EmojiVariants,
    EmojiDefaultTone,
    EmojiCategoryPrevious,
    EmojiCategoryNext,
    EmojiColumnsDecrease,
    EmojiColumnsIncrease,
    EmojiColumnsReset,
    EmojiKeywords,
    EmojiAiToggle,
    EmojiAiSaveToggle,
    EmojiSaveSnippet,
    EmojiCopySection,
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
    ConfirmSystemCommand,
    SubmitRunCommand,
    ConfirmShellCommand,
    BackupToggle(usize),
    ConfirmBackupExport,
    ConfirmBackupImport,
    FocusStart(u64),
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
    FallbackSaveCustom,
    FallbackManageAll,
    RegionReset,
    OnlineCalcToggle,
    OnlineCalcToggleStocks,
    OnlineCalcConfigureStocks,
    OnlineCalcSaveConfig,
    ExtensionToggleAll,
    ExtensionOpen,
    ExtensionBack,
    ExtensionCommandToggle,
    ConfirmExtensionDisable,
    BackupScheduleCycle,
    CycleSnippetFormat,
    EditorInsertHighlight,
    EditorToggleNotePreview,
    EditorToggleNoteHeading(usize),
    TranslateRun,
    TranslateRunToEn,
    TranslateRunToZh,
    TranslateBackToInput,
    TranslateSwap,
    TranslateCopy,
    TranslateCycleSource,
    TranslateCycleTarget,
    TranslateTabTranslation,
    TranslateTabReply,
    TranslateReplyRun,
    TranslateReplyRunToEn,
    TranslateReplyRunToZh,
    TranslateReplyCopy,
    TranslateReplySetTone(xcast_core::translator::ReplyTone),
    TranslateReplyToggleContext,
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
    ScriptDialogSubmit,
    ScriptCancelRun,
    ScriptCopyOutput,
    ScriptDismissOutput,
    SyncCategoryToggle,
    SyncCategoryReset,
    SyncNow,
    SyncToggleBackground,
    SyncCloudAccount,
    CloudSetMode(CloudDialogMode),
    CloudSaveUrl,
    CloudSubmitPasswordLogin,
    CloudSubmitOidcLogin,
    CloudSubmitSamlLogin,
    CloudLogout,
    CloudEnableE2ee,
    CloudImportKey,
    CloudExportKey,
    CloudRotateKey,
    CloudConfirmWipe,
    CloudTotpManage,
    CloudTotpSetup,
    CloudTotpConfirm,
    CloudTotpDisable,
    CloudTotpClear,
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
enum CloudDialogMode {
    Overview,
    Url,
    PasswordLogin,
    OidcSso,
    SamlSso,
    ImportKey,
    ConfirmWipe,
    TotpManage,
}

fn launcher_hotkey_should_hide(window_active: bool) -> bool {
    window_active
}

fn should_hide_main_window_on_deactivation(
    was_active: bool,
    active: bool,
    blocking_dialog: bool,
) -> bool {
    was_active && !active && !blocking_dialog
}

pub(crate) struct NativeDialogGuard(Arc<AtomicUsize>);

impl NativeDialogGuard {
    fn new(depth: Arc<AtomicUsize>) -> Self {
        depth.fetch_add(1, Ordering::AcqRel);
        Self(depth)
    }
}

impl Drop for NativeDialogGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

#[cfg(target_os = "macos")]
unsafe fn macos_is_window_titled(window: *mut objc::runtime::Object, expected: &[u8]) -> bool {
    use objc::{msg_send, runtime::Object, sel, sel_impl};
    if window.is_null() {
        return false;
    }
    let title: *mut Object = msg_send![window, title];
    if title.is_null() {
        return false;
    }
    let text: *const std::ffi::c_char = msg_send![title, UTF8String];
    !text.is_null() && std::ffi::CStr::from_ptr(text).to_bytes() == expected
}

fn has_blocking_macos_panel() -> bool {
    #[cfg(target_os = "macos")]
    unsafe {
        use objc::{
            class, msg_send,
            runtime::{Object, BOOL, YES},
            sel, sel_impl,
        };
        let app: *mut Object = msg_send![class!(NSApplication), sharedApplication];
        if app.is_null() {
            return false;
        }
        let modal: *mut Object = msg_send![app, modalWindow];
        if !modal.is_null() {
            return true;
        }
        let windows: *mut Object = msg_send![app, windows];
        if windows.is_null() {
            return false;
        }
        let count: usize = msg_send![windows, count];
        for idx in 0..count {
            let win: *mut Object = msg_send![windows, objectAtIndex: idx];
            if win.is_null() {
                continue;
            }
            let sheet: *mut Object = msg_send![win, attachedSheet];
            if !sheet.is_null() {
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

fn hide_inactive_launcher_window(window: &mut Window, cx: &mut App) {
    #[cfg(target_os = "macos")]
    unsafe {
        use objc::{
            class, msg_send,
            runtime::{Object, BOOL, YES},
            sel, sel_impl,
        };
        let _ = window;
        let app: *mut Object = msg_send![class!(NSApplication), sharedApplication];
        if app.is_null() {
            return;
        }
        let hidden: BOOL = msg_send![app, isHidden];
        if hidden == YES {
            return;
        }
        let windows: *mut Object = msg_send![app, windows];
        if windows.is_null() {
            return;
        }
        let count: usize = msg_send![windows, count];
        let mut main: *mut Object = std::ptr::null_mut();
        let mut has_other_visible_normal_window = false;
        for idx in 0..count {
            let win: *mut Object = msg_send![windows, objectAtIndex: idx];
            if win.is_null() {
                continue;
            }
            if main.is_null() && macos_is_window_titled(win, b"XCast") {
                main = win;
            } else {
                let visible: BOOL = msg_send![win, isVisible];
                let level: isize = msg_send![win, level];
                if visible == YES && level == 0 {
                    has_other_visible_normal_window = true;
                }
            }
        }
        if main.is_null() {
            return;
        }
        let is_key: BOOL = msg_send![main, isKeyWindow];
        let visible: BOOL = msg_send![main, isVisible];
        let minimized: BOOL = msg_send![main, isMiniaturized];
        if is_key == YES || visible != YES || minimized == YES {
            return;
        }
        if has_other_visible_normal_window {
            let _: () = msg_send![main, orderOut: std::ptr::null_mut::<Object>()];
        } else {
            cx.hide();
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = cx;
        window.minimize_window();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WindowDismissAction {
    HideApp,
    MinimizeWindow,
}

const fn window_dismiss_action(is_macos: bool) -> WindowDismissAction {
    if is_macos {
        WindowDismissAction::HideApp
    } else {
        WindowDismissAction::MinimizeWindow
    }
}

fn dismiss_launcher_window(window: &mut Window, cx: &mut App) {
    #[cfg(target_os = "macos")]
    {
        debug_assert_eq!(window_dismiss_action(true), WindowDismissAction::HideApp);
        let _ = window;
        cx.hide();
    }
    #[cfg(not(target_os = "macos"))]
    {
        debug_assert_eq!(
            window_dismiss_action(false),
            WindowDismissAction::MinimizeWindow
        );
        let _ = cx;
        window.minimize_window();
    }
}

fn is_valid_fallback_url(target: &str) -> bool {
    let trimmed = target.trim();
    (trimmed.starts_with("https://") || trimmed.starts_with("http://"))
        && !trimmed.chars().any(char::is_control)
        && !trimmed.chars().any(char::is_whitespace)
}

fn should_reset_and_dismiss_on_external_launch(kind: EntryKind, id: &str) -> bool {
    matches!(
        kind,
        EntryKind::Application | EntryKind::Quicklink | EntryKind::File
    ) || id.starts_with("xcast:fallback:")
}

fn command_hotkey_should_activate_window(store: &Store, entry: &Entry) -> bool {
    if !should_reset_and_dismiss_on_external_launch(entry.kind, &entry.id) {
        return true;
    }
    if entry.id.starts_with("xcast:fallback:") {
        return !is_valid_fallback_url(&entry.target);
    }
    if entry.kind == EntryKind::Quicklink {
        if resolve_quicklink_application(store, entry).is_err() {
            return true;
        }
        let Ok((prepared, arguments)) = snippet::prepare_quicklink(store, &entry.target) else {
            return true;
        };
        if !arguments.is_empty() || prepared.uses_selection().unwrap_or(false) {
            return true;
        }
    }
    false
}

fn cloud_dialog_escape_should_step_back(mode: CloudDialogMode) -> bool {
    mode != CloudDialogMode::Overview
}

enum CloudOpOutcome {
    Status {
        message: String,
        url: String,
        signed_in: bool,
        key_id: Option<String>,
        key_verified: Option<bool>,
    },
    CopyKey {
        message: String,
        recovery_key: String,
        key_id: Option<String>,
    },
    TotpSetup {
        message: String,
        info: xcast_core::cloud_sync::TotpSetupInfo,
    },
    SessionsLoaded {
        message: String,
        sessions: Vec<xcast_core::cloud_sync::CloudSessionInfo>,
    },
    TeamLoaded {
        message: String,
        teams: Vec<xcast_core::cloud_sharing::TeamSummary>,
        selected_team: Option<String>,
        shared_items: Vec<(String, String, String)>,
        assets: Vec<xcast_core::cloud_sharing::SharedAssetItem>,
        invitations: Vec<xcast_core::cloud_sharing::TeamInvitation>,
    },
    AuditLoaded {
        message: String,
        teams: Vec<xcast_core::cloud_sharing::TeamSummary>,
        selected_team: Option<String>,
        entries: Vec<xcast_core::cloud_sync::AuditLogEntry>,
    },
    EnterpriseLoaded {
        message: String,
        teams: Vec<xcast_core::cloud_sharing::TeamSummary>,
        selected_team: Option<String>,
        sso: Option<Box<xcast_core::cloud_sync::TeamSsoConfig>>,
        domains: Vec<xcast_core::cloud_sync::TeamDomainInfo>,
        scim_tokens: Vec<xcast_core::cloud_sync::ScimTokenInfo>,
        policy: Option<Box<xcast_core::cloud_sync::TeamPolicyEnvelope>>,
        clipboard_secret: Option<String>,
    },
    HostedAiLoaded {
        message: String,
        teams: Vec<xcast_core::cloud_sharing::TeamSummary>,
        selected_team: Option<String>,
        models: Vec<String>,
        selected_model: Option<String>,
        billing: Option<Box<xcast_core::cloud_sync::TeamBillingSummary>>,
        ledger: Option<Box<xcast_core::cloud_sync::TeamAiLedger>>,
    },
    HostedAiReplied {
        message: String,
        model: String,
        content: String,
        billing: Option<Box<xcast_core::cloud_sync::TeamBillingSummary>>,
        ledger: Option<Box<xcast_core::cloud_sync::TeamAiLedger>>,
    },
    StoreLoaded {
        message: String,
        index: Box<xcast_core::cloud_sync::StoreIndexResponse>,
        safety: Option<Box<xcast_core::cloud_sync::StoreSafetyResponse>>,
        safety_error: Option<String>,
        publishers: HashMap<uuid::Uuid, xcast_core::cloud_sync::StorePublisherProfile>,
    },
    Wiped,
}

struct CloudAccountDialog {
    mode: CloudDialogMode,
    url_input: Entity<TextInput>,
    email_input: Entity<TextInput>,
    password_input: Entity<TextInput>,
    totp_input: Entity<TextInput>,
    team_input: Entity<TextInput>,
    recovery_input: Entity<TextInput>,
    cloud_url: String,
    signed_in: bool,
    background_sync: bool,
    key_id: Option<String>,
    key_verified: Option<bool>,
    totp_setup: Option<xcast_core::cloud_sync::TotpSetupInfo>,
    status_note: String,
    pending: bool,
}

impl CloudAccountDialog {
    fn is_composing(&self, cx: &Context<Launcher>) -> bool {
        self.url_input.read(cx).is_composing()
            || self.email_input.read(cx).is_composing()
            || self.password_input.read(cx).is_composing()
            || self.totp_input.read(cx).is_composing()
            || self.team_input.read(cx).is_composing()
            || self.recovery_input.read(cx).is_composing()
    }
}
struct EmojiKeywordEditor {
    value: String,
    title: String,
    input: Entity<TextInput>,
}
struct Editor {
    id: String,
    kind: EntryKind,
    title: Entity<TextInput>,
    body: Entity<TextInput>,
    keyword: Option<Entity<TextInput>>,
    tags: Option<Entity<TextInput>>,
    snippet_format: xcast_core::SnippetFormat,
    note_preview_mode: bool,
    note_collapsed_headings: Vec<usize>,
}
impl Editor {
    fn is_composing(&self, cx: &Context<Launcher>) -> bool {
        self.title.read(cx).is_composing() || self.body.read(cx).is_composing()
            || self.keyword.as_ref().is_some_and(|input| input.read(cx).is_composing())
            || self.tags.as_ref().is_some_and(|input| input.read(cx).is_composing())
    }

    fn tab(&self, reverse: bool, window: &mut Window, cx: &Context<Launcher>) {
        let mut fields = vec![self.title.focus_handle(cx), self.body.focus_handle(cx)];
        if let Some(keyword) = &self.keyword { fields.push(keyword.focus_handle(cx)); }
        if let Some(tags) = &self.tags { fields.push(tags.focus_handle(cx)); }
        let current = fields.iter().position(|field| field.is_focused(window)).unwrap_or(0);
        let next = if reverse { (current + fields.len() - 1) % fields.len() } else { (current + 1) % fields.len() };
        window.focus(&fields[next]);
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
enum SubView {
    CalculatorHistory,
    ClipboardHistory { filter: xcast_core::ClipboardFilter },
    FileSearch,
    Games,
    Processes,
    SystemCommands,
    Preferences,
    Themes,
    TagBrowser { selected_tag: Option<String> },
    Focus,
    QuicklinkLibrary,
    WindowSwitcher,
    WindowLayouts,
    TileAppWindows,
    PositionWindow,
    AutoQuit,
    FallbackCommands,
    Region,
    OnlineCalculator,
    Extensions { selected_extension: Option<String> },
    BackupSchedule,
    Dictation,
    CliProviders,
    ImageGeneration,
    Scripts,
    SyncCategories,
    EnterprisePolicy,
    CloudSessions,
    CloudTeam,
    CloudAuditLogs,
    CloudEnterpriseAdmin,
    CloudHostedAi,
    ExtensionStore,
}
struct ScriptDialog {
    script: xcast_core::script_commands::PortableScript,
    inputs: Vec<(
        xcast_core::Argument,
        xcast_core::script_commands::ScriptArgumentKind,
        Entity<TextInput>,
    )>,
}

#[derive(Default)]
struct TilePickerState {
    target_app: Option<xcast_core::window_layouts::AppMatch>,
    target_desktop_id: Option<String>,
    scope: xcast_core::window_layouts::TileScope,
    app_groups: Vec<xcast_core::window_layouts::AppWindowGroup>,
    layouts: Vec<xcast_core::window_layouts::AppTileLayout>,
}

#[derive(Default)]
struct PositionPickerState {
    target_window_id: Option<String>,
    target_desktop_id: Option<String>,
    family_index: usize,
    slots: Vec<xcast_core::window_layouts::GridPositionSlot>,
}
enum TranslatorStreamMsg {
    Progress(usize, usize),
    Chunk(String),
    Done(Result<()>),
}

struct TranslatorStreamRequest {
    settings: xcast_core::ai::Settings,
    source_lang: String,
    target_lang: String,
    text: String,
    tone: xcast_core::translator::ReplyTone,
    reference_context: Option<String>,
}

fn spawn_translator_stream(
    req: TranslatorStreamRequest,
    guard: Arc<AtomicU64>,
    generation: u64,
    tx: std::sync::mpsc::SyncSender<TranslatorStreamMsg>,
) {
    std::thread::spawn(move || {
        let options = xcast_core::translator::TranslationOptions {
            tone: req.tone,
            reference_context: req.reference_context.as_deref(),
        };
        let active = || guard.load(Ordering::Relaxed) == generation;
        let res = xcast_core::translator::translate_with_options_streaming_with_progress(
            &req.settings,
            &req.source_lang,
            &req.target_lang,
            &req.text,
            options,
            active,
            |cur, tot| {
                let _ = tx.send(TranslatorStreamMsg::Progress(cur, tot));
            },
            |chunk| {
                let _ = tx.send(TranslatorStreamMsg::Chunk(chunk.to_owned()));
            },
        );
        let _ = tx.send(TranslatorStreamMsg::Done(res.map(|_| ())));
    });
}

#[allow(clippy::too_many_arguments)]
fn drain_translator_stream(
    rx_slot: &mut Option<std::sync::mpsc::Receiver<TranslatorStreamMsg>>,
    running: &mut bool,
    result: &mut String,
    error: &mut Option<String>,
    segment_progress: &mut Option<(usize, usize)>,
    source_lang: &str,
    target_lang: &str,
    source_text: &str,
    status: &mut String,
) -> bool {
    let Some(rx) = rx_slot.as_ref() else {
        return false;
    };
    let mut changed = false;
    let mut finished = false;
    let mut disconnected = false;
    loop {
        match rx.try_recv() {
            Ok(TranslatorStreamMsg::Progress(cur, tot)) => {
                *segment_progress = (tot > 1).then_some((cur.max(1), tot));
                *status = if tot > 1 && cur > 0 {
                    format!("{} {cur}/{tot}…", i18n::text("Translating segment"))
                } else {
                    i18n::text("Translating…")
                };
                changed = true;
            }
            Ok(TranslatorStreamMsg::Chunk(chunk)) => {
                if !chunk.is_empty() {
                    if result.len() + chunk.len() > xcast_core::translator::MAX_TRANSLATE_OUTPUT_BYTES {
                        *running = false;
                        let msg = "Translation response exceeds 256 KiB limit".to_owned();
                        *error = Some(msg.clone());
                        *status = msg;
                        finished = true;
                        changed = true;
                        break;
                    }
                    result.push_str(&chunk);
                    changed = true;
                }
            }
            Ok(TranslatorStreamMsg::Done(Ok(()))) => {
                *running = false;
                if let Some((_, tot)) = *segment_progress {
                    *segment_progress = Some((tot, tot));
                }
                let trimmed = result.trim().to_owned();
                *result = trimmed.clone();
                *error = None;
                let hist_path = xcast_core::translator::TranslationHistory::default_path();
                let mut history =
                    xcast_core::translator::TranslationHistory::load_from(&hist_path).unwrap_or_default();
                history.add(source_lang, target_lang, source_text, &trimmed, "AI");
                let _ = history.save_to(&hist_path);
                *status = i18n::text("Translation complete");
                finished = true;
                changed = true;
                break;
            }
            Ok(TranslatorStreamMsg::Done(Err(err))) => {
                *running = false;
                let msg = format!("{}: {err}", i18n::text("Translation failed"));
                *error = Some(msg.clone());
                *status = msg;
                finished = true;
                changed = true;
                break;
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                disconnected = true;
                break;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => break,
        }
    }
    if disconnected && !finished {
        *running = false;
        let msg = "AI connection closed".to_owned();
        *error = Some(msg.clone());
        *status = msg;
        finished = true;
        changed = true;
    }
    if finished {
        *rx_slot = None;
    }
    changed
}

struct TranslatorDialog {
    source_idx: usize,
    target_idx: usize,
    previous_source_lang: Option<String>,
    input: Entity<TextInput>,
    result: String,
    running: bool,
    showing_result: bool,
    result_source_text: String,
    error: Option<String>,
    pending_choice: Option<xcast_core::translator::ZhEnDetection>,
    last_pair: (String, String),
    generation: Arc<AtomicU64>,
    segment_progress: Option<(usize, usize)>,
    receiver: Option<std::sync::mpsc::Receiver<TranslatorStreamMsg>>,
    reply_mode: bool,
    reply_input: Entity<TextInput>,
    reply_result: String,
    reply_running: bool,
    reply_source_text: String,
    reply_error: Option<String>,
    reply_pending_choice: Option<xcast_core::translator::ZhEnDetection>,
    reply_last_pair: (String, String),
    reply_tone: xcast_core::translator::ReplyTone,
    reply_use_context: bool,
    reply_generation: Arc<AtomicU64>,
    reply_segment_progress: Option<(usize, usize)>,
    reply_receiver: Option<std::sync::mpsc::Receiver<TranslatorStreamMsg>>,
}
struct RunCommandDialog {
    input: Entity<TextInput>,
    pending_shell: Option<String>,
    output: Option<xcast_launcher::platform_ops::RunCommandOutput>,
}
enum BackupTransfer {
    ExportOptions { selection: xcast_core::BackupSelection },
    ReviewImport {
        doc: xcast_core::BackupDocument,
        selection: xcast_core::BackupSelection,
    },
}
struct AliasEditor {
    id: String,
    title: String,
    input: Entity<TextInput>,
    shortcut: bool,
}
struct SnippetArguments {
    entry: Entry,
    prepared_snippet: Option<xcast_core::PreparedSnippet>,
    fields: Vec<(xcast_core::Argument, Entity<TextInput>)>,
    selection: Option<Entity<TextInput>>,
}
struct FallbackEditorDialog {
    title: Entity<TextInput>,
    url_template: Entity<TextInput>,
}
struct OnlineCalcConfigDialog {
    stock_api_url: Entity<TextInput>,
    stock_api_key: Entity<TextInput>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
struct PendingExtensionDisable {
    extension_id: String,
    title: String,
    command_ids: Vec<String>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SnippetImportSource {
    Auto,
    Alfred,
    MacosTextReplacements,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TransferKind { Snippets(SnippetImportSource), Quicklinks }
#[derive(Clone)]
enum TransferItems {
    Snippets {
        items: Vec<xcast_core::snippet_json::SnippetJson>,
        source_label: String,
    },
    Quicklinks(Vec<xcast_core::quicklink_json::QuicklinkJson>),
}
enum SnippetTransfer {
    ChoosingImport(u64),
    Loading(u64),
    Review(TransferItems),
    Importing(u64),
    ExportDisclosure(TransferKind),
    ChoosingExport(u64),
    Exporting(u64),
}
type ClipboardFileCheckMsg = (
    u64,
    Vec<String>,
    HashMap<String, ClipboardFileAvailability>,
);
type ImageGenRx = std::sync::mpsc::Receiver<Result<(String, Option<String>)>>;
type ScriptRunRx = std::sync::mpsc::Receiver<(
    u64,
    xcast_core::script_commands::OutputMode,
    String,
    Result<String>,
)>;
struct Launcher {
    store: Store,
    input: Entity<TextInput>,
    index: SearchIndex,
    applications: Vec<Entry>,
    results: Vec<Entry>,
    icon_sources: HashMap<String, String>,
    entry_icons: HashMap<String, Option<PathBuf>>,
    icon_pending: HashSet<String>,
    icon_generation: u64,
    usage: HashMap<String, LauncherUsage>,
    selected: usize,
    scroll: UniformListScrollHandle,
    editor: Option<Editor>,
    alias_editor: Option<AliasEditor>,
    snippet_arguments: Option<SnippetArguments>,
    snippet_transfer: Option<SnippetTransfer>,
    snippet_transfer_focus: FocusHandle,
    snippet_transfer_generation: u64,
    emoji_keyword_editor: Option<EmojiKeywordEditor>,
    subview: Option<SubView>,
    clipboard_cache: Vec<xcast_core::ClipboardListItem>,
    clipboard_cache_key: Option<(String, xcast_core::ClipboardFilter)>,
    clipboard_cache_dirty: bool,
    clipboard_rows_dirty: bool,
    clipboard_selected_preview: Option<(String, String)>,
    clipboard_file_status: HashMap<String, ClipboardFileAvailability>,
    clipboard_file_inflight_ids: HashSet<String>,
    clipboard_file_check_gen: u64,
    clipboard_file_check_tx: Option<std::sync::mpsc::Sender<ClipboardFileCheckMsg>>,
    clipboard_file_check_rx: Option<std::sync::mpsc::Receiver<ClipboardFileCheckMsg>>,
    clipboard_prune_rx: Option<std::sync::mpsc::Receiver<usize>>,
    clipboard_last_prune: Instant,
    clipboard_last_change_count: Option<isize>,
    clipboard_last_text: Option<String>,
    clipboard_last_poll: Instant,
    clipboard_capture_enabled: bool,
    clipboard_queue: std::collections::VecDeque<String>,
    calculator_pinned_ids: HashSet<String>,
    file_search_results: Vec<xcast_launcher::platform_ops::LocalFileEntry>,
    file_browse_dir: Option<PathBuf>,
    file_sort: xcast_launcher::platform_ops::FileSortOrder,
    file_preview_cache: Option<(PathBuf, xcast_launcher::platform_ops::FilePreviewInfo)>,
    games_cache: Option<xcast_core::games::GameCatalog>,
    process_cache: Vec<xcast_launcher::platform_ops::ProcessEntry>,
    pending_force_kill_pid: Option<(u32, String)>,
    pending_system_command: Option<xcast_launcher::platform_ops::SystemCommandSpec>,
    pending_extension_disable: Option<PendingExtensionDisable>,
    fallback_editor: Option<FallbackEditorDialog>,
    online_calc_editor: Option<OnlineCalcConfigDialog>,
    general_settings: xcast_core::GeneralSettings,
    run_command_dialog: Option<RunCommandDialog>,
    backup_transfer: Option<BackupTransfer>,
    focus_session: Option<xcast_core::focus::FocusSession>,
    root_tags_cache: HashMap<String, Vec<String>>,
    root_notes_cache: HashMap<String, xcast_core::notes::NoteRecord>,
    root_note_checklists: HashMap<String, (usize, usize)>,
    root_preferences_cache: HashMap<String, xcast_core::LauncherPreference>,
    root_snapshot_dirty: bool,
    last_observed_query: String,
    last_observed_composing: bool,
    popout_notes: Option<gpui::WindowHandle<popout_windows::PopoutNotesWindow>>,
    popout_ai: Option<gpui::WindowHandle<popout_windows::PopoutAiChatWindow>>,
    currency: xcast_core::currency::Currency,
    currency_rx: Option<std::sync::mpsc::Receiver<Result<xcast_core::currency::Cache>>>,
    online_calc_settings: xcast_core::calculator_online::OnlineCalculatorSettings,
    online_calc_query: String,
    online_calc_entry: Option<Entry>,
    online_calc_status: Option<String>,
    online_calc_rx: Option<
        std::sync::mpsc::Receiver<(
            String,
            Result<Option<xcast_core::calculator_online::OnlineCalcResult>>,
        )>,
    >,
    translator_dialog: Option<TranslatorDialog>,
    dictation_preview: String,
    dictation_rx: Option<
        std::sync::mpsc::Receiver<Result<(String, String, xcast_core::dictation::DictationStyle)>>,
    >,
    last_generated_image_path: Option<String>,
    image_gen_rx: Option<ImageGenRx>,
    script_dialog: Option<ScriptDialog>,
    script_running: bool,
    script_output: Option<(String, String, xcast_core::script_commands::OutputMode)>,
    script_generation: Arc<AtomicU64>,
    script_rx: Option<ScriptRunRx>,
    script_inline_outputs: HashMap<String, (String, Instant)>,
    script_refresh_last_check: Instant,
    script_refresh_rx: Option<std::sync::mpsc::Receiver<Option<xcast_core::script_commands::PortableScript>>>,
    window_gaps: xcast_core::window_layouts::WindowGaps,
    window_undo: xcast_core::window_layouts::WindowUndoHistory,
    window_pinned: xcast_core::window_layouts::PinnedTileState,
    window_cache: Vec<xcast_core::window_layouts::WindowInfo>,
    window_all_cache: Vec<xcast_core::window_layouts::WindowInfo>,
    desktop_cache: Vec<xcast_core::window_layouts::DesktopInfo>,
    window_backend_error: Option<String>,
    tile_picker: TilePickerState,
    position_picker: PositionPickerState,
    layout_cache: Vec<xcast_core::window_layouts::WindowLayout>,
    keep_awake: xcast_launcher::platform_ops::KeepAwakeGuard,
    auto_quit_config: xcast_core::auto_quit::AutoQuitConfig,
    fallback_config: xcast_core::fallback_commands::FallbackConfig,
    auto_quit_tracker: Arc<std::sync::Mutex<xcast_core::auto_quit::AutoQuitTracker>>,
    auto_quit_inflight: Arc<AtomicBool>,
    auto_quit_last_check: Instant,
    focus_enforce_inflight: Arc<AtomicBool>,
    focus_last_enforce: Instant,
    backup_schedule_enabled: bool,
    backup_inflight: Arc<AtomicBool>,
    backup_last_check: Instant,
    sync_rx: Option<std::sync::mpsc::Receiver<Result<xcast_core::cloud_sync::SyncReport>>>,
    sync_last_run: Instant,
    cloud_dialog: Option<CloudAccountDialog>,
    cloud_op_rx: Option<std::sync::mpsc::Receiver<Result<CloudOpOutcome>>>,
    cloud_sessions: Vec<xcast_core::cloud_sync::CloudSessionInfo>,
    cloud_teams: Vec<xcast_core::cloud_sharing::TeamSummary>,
    cloud_active_team: Option<String>,
    cloud_shared_items: Vec<(String, String, String)>,
    cloud_shared_assets: Vec<xcast_core::cloud_sharing::SharedAssetItem>,
    cloud_invitations: Vec<xcast_core::cloud_sharing::TeamInvitation>,
    cloud_audit_logs: Vec<xcast_core::cloud_sync::AuditLogEntry>,
    cloud_enterprise_sso: Option<xcast_core::cloud_sync::TeamSsoConfig>,
    cloud_enterprise_domains: Vec<xcast_core::cloud_sync::TeamDomainInfo>,
    cloud_enterprise_scim: Vec<xcast_core::cloud_sync::ScimTokenInfo>,
    cloud_enterprise_policy: Option<xcast_core::cloud_sync::TeamPolicyEnvelope>,
    cloud_hosted_ai_models: Vec<String>,
    cloud_hosted_ai_selected_model: Option<String>,
    cloud_hosted_ai_billing: Option<xcast_core::cloud_sync::TeamBillingSummary>,
    cloud_hosted_ai_ledger: Option<xcast_core::cloud_sync::TeamAiLedger>,
    cloud_hosted_ai_prompt: Entity<TextInput>,
    cloud_hosted_ai_reply: Option<(String, String)>,
    store_index: Option<xcast_core::cloud_sync::StoreIndexResponse>,
    store_safety: Option<xcast_core::cloud_sync::StoreSafetyResponse>,
    store_safety_error: Option<String>,
    store_publishers: HashMap<uuid::Uuid, xcast_core::cloud_sync::StorePublisherProfile>,
    ai: Option<ai::AiState>,
    ai_commands_cache: Vec<xcast_core::ai_commands::AiCommand>,
    emoji_picker: bool,
    emoji_category: Option<String>,
    emoji_preferences: xcast_core::emoji_symbols::EmojiPreferences,
    emoji_variant_source: Option<String>,
    emoji_variant_source_ai: bool,
    emoji_variant_restore: Option<(bool, String)>,
    emoji_variant_query: String,
    emoji_variant_ai_query: Option<String>,
    emoji_ai: xcast_core::emoji_ai::Suggestions,
    emoji_ai_query: String,
    emoji_ai_showing: bool,
    emoji_ai_alternatives: bool,
    emoji_local_count: usize,
    emoji_editor_selection: Option<(bool, String)>,
    root_query: String,
    root_selected_id: Option<String>,
    pending_delete: Option<Entry>,
    status: String,
    scanning: bool,
    last_scan: Instant,
    last_scan_warning: Option<String>,
    launching: bool,
    hotkey_status: String,
    hotkeys: Option<hotkeys::Registry>,
    action_panel_open: bool,
    action_input: Entity<TextInput>,
    action_selected: usize,
    action_scroll: ScrollHandle,
    lifecycle: LifecycleSettings,
    tray_status: TrayStatus,
    close_to_background: Arc<AtomicBool>,
    quit_requested: Arc<AtomicBool>,
    window_was_active: bool,
    native_dialog_depth: Arc<AtomicUsize>,
    _action_input_observer: Subscription,
    _input_observer: Subscription,
}

fn resolve_cloud_credentials() -> Result<(PathBuf, url::Url, String)> {
    let dir = data_dir()?;
    let base = xcast_core::cloud_sync::resolve_sync_url(&dir)?;
    let token = xcast_core::cloud_sync::load_session_token(&dir, &base)?;
    Ok((dir, base, token))
}

fn parse_invite_query(raw: &str) -> (&str, &str) {
    let mut parts = raw.split_whitespace();
    let email = parts.next().unwrap_or("");
    let role = parts.next().unwrap_or("member");
    (email, role)
}

fn select_team_id(
    teams: &[xcast_core::cloud_sharing::TeamSummary],
    desired: Option<&str>,
    cycle: bool,
) -> Option<String> {
    if teams.is_empty() {
        return None;
    }
    let idx = desired.and_then(|id| teams.iter().position(|t| t.id == id));
    let next = match (idx, cycle) {
        (Some(i), true) => (i + 1) % teams.len(),
        (Some(i), false) => i,
        (None, _) => 0,
    };
    Some(teams[next].id.clone())
}

fn load_team_snapshot(
    base: &url::Url,
    token: &str,
    desired_team: Option<&str>,
    cycle: bool,
    message: String,
) -> Result<CloudOpOutcome> {
    let teams = xcast_core::cloud_sharing::list_teams(base, token)?;
    let selected_team = select_team_id(&teams, desired_team, cycle);
    let mut shared_items = Vec::new();
    let mut assets = Vec::new();
    let mut invitations = Vec::new();
    if let Some(ref tid) = selected_team {
        if let Ok(val) = xcast_core::cloud_sharing::list(base, token, tid) {
            if let Some(arr) = val.as_array() {
                for row in arr {
                    let id = row["id"].as_str().unwrap_or_default().to_owned();
                    let (title, kind_label) = row
                        .get("document")
                        .cloned()
                        .and_then(|d| xcast_core::decode_content_document(d).ok())
                        .map(|doc| {
                            let kind = format!("{:?}", doc.entry.kind);
                            (doc.entry.title, format!("{kind} · {id}"))
                        })
                        .unwrap_or_else(|| (id.clone(), id.clone()));
                    if !id.is_empty() {
                        shared_items.push((id, title, kind_label));
                    }
                }
            }
        }
        assets = xcast_core::cloud_sharing::list_shared_assets(base, token, tid).unwrap_or_default();
        let can_manage_invites = teams
            .iter()
            .find(|t| &t.id == tid)
            .is_some_and(|t| matches!(t.role.as_str(), "owner" | "admin"));
        if can_manage_invites {
            invitations =
                xcast_core::cloud_sharing::list_invitations(base, token, tid).unwrap_or_default();
        }
    }
    Ok(CloudOpOutcome::TeamLoaded {
        message,
        teams,
        selected_team,
        shared_items,
        assets,
        invitations,
    })
}

fn load_audit_snapshot(
    base: &url::Url,
    token: &str,
    desired_team: Option<&str>,
    cycle: bool,
) -> Result<CloudOpOutcome> {
    let teams = xcast_core::cloud_sharing::list_teams(base, token)?;
    let selected_team = select_team_id(&teams, desired_team, cycle);
    let entries = if let Some(ref tid) = selected_team {
        xcast_core::cloud_sync::list_audit_logs(base, token, tid, 100)?
    } else {
        Vec::new()
    };
    let message = format!(
        "{} ({})",
        i18n::text("Loaded enterprise audit logs"),
        entries.len()
    );
    Ok(CloudOpOutcome::AuditLoaded {
        message,
        teams,
        selected_team,
        entries,
    })
}

fn load_enterprise_snapshot(
    base: &url::Url,
    token: &str,
    desired_team: Option<&str>,
    cycle: bool,
    message: String,
    clipboard_secret: Option<String>,
) -> Result<CloudOpOutcome> {
    let teams = xcast_core::cloud_sharing::list_teams(base, token)?;
    let selected_team = select_team_id(&teams, desired_team, cycle);
    let (sso, domains, scim_tokens, policy) = if let Some(ref tid) = selected_team {
        (
            xcast_core::cloud_sync::get_team_sso(base, token, tid).ok(),
            xcast_core::cloud_sync::list_domains(base, token, tid).unwrap_or_default(),
            xcast_core::cloud_sync::list_scim_tokens(base, token, tid).unwrap_or_default(),
            Some(xcast_core::cloud_sync::get_team_policy(base, token, tid)?),
        )
    } else {
        (None, Vec::new(), Vec::new(), None)
    };
    Ok(CloudOpOutcome::EnterpriseLoaded {
        message,
        teams,
        selected_team,
        sso: sso.map(Box::new),
        domains,
        scim_tokens,
        policy: policy.map(Box::new),
        clipboard_secret,
    })
}

fn select_hosted_ai_model(models: &[String], desired: Option<&str>, cycle: bool) -> Option<String> {
    if models.is_empty() {
        return None;
    }
    let idx = desired.and_then(|m| models.iter().position(|item| item == m));
    let next = match (idx, cycle) {
        (Some(i), true) => (i + 1) % models.len(),
        (Some(i), false) => i,
        (None, _) => 0,
    };
    Some(models[next].clone())
}

fn load_hosted_ai_snapshot(
    base: &url::Url,
    token: &str,
    desired_team: Option<&str>,
    cycle_team: bool,
    desired_model: Option<&str>,
    base_message: String,
) -> Result<CloudOpOutcome> {
    let teams = xcast_core::cloud_sharing::list_teams(base, token)?;
    let selected_team = select_team_id(&teams, desired_team, cycle_team);
    let (models, model_note) = match xcast_core::cloud_sync::list_hosted_ai_models(base, token) {
        Ok(list) => (list, None),
        Err(err) => (Vec::new(), Some(err.to_string())),
    };
    let selected_model = select_hosted_ai_model(&models, desired_model, false);
    let (billing, ledger) = if let Some(ref tid) = selected_team {
        (
            xcast_core::cloud_sync::get_team_billing(base, token, tid).ok(),
            xcast_core::cloud_sync::get_team_ai_ledger(base, token, tid).ok(),
        )
    } else {
        (None, None)
    };
    let message = match model_note {
        Some(note) => format!("{base_message} ({note})"),
        None => base_message,
    };
    Ok(CloudOpOutcome::HostedAiLoaded {
        message,
        teams,
        selected_team,
        models,
        selected_model,
        billing: billing.map(Box::new),
        ledger: ledger.map(Box::new),
    })
}

fn load_store_snapshot(
    base: &url::Url,
    store_public_key: Option<&str>,
) -> Result<CloudOpOutcome> {
    let index_resp = xcast_core::cloud_sync::fetch_store_index(base, store_public_key)?;
    let (safety_resp, safety_error) =
        match xcast_core::cloud_sync::fetch_store_safety(base, store_public_key) {
            Ok(resp) => (Some(resp), None),
            Err(err) => (None, Some(err.to_string())),
        };
    let mut publisher_ids = Vec::new();
    let mut seen = HashSet::new();
    for pkg in &index_resp.index.packages {
        if seen.insert(pkg.publisher_account_id) {
            publisher_ids.push(pkg.publisher_account_id);
        }
    }
    for ctr in &index_resp.index.containers {
        if seen.insert(ctr.publisher_account_id) {
            publisher_ids.push(ctr.publisher_account_id);
        }
    }
    if let Some(ref safety) = safety_resp {
        for r in &safety.safety.restrictions {
            if seen.insert(r.publisher_account_id) {
                publisher_ids.push(r.publisher_account_id);
            }
        }
    }
    let mut publishers = HashMap::new();
    for id in publisher_ids.into_iter().take(32) {
        if let Ok(profile) = xcast_core::cloud_sync::fetch_store_publisher(base, &id.to_string()) {
            publishers.insert(id, profile);
        }
    }
    let pkg_count = index_resp.index.packages.len() + index_resp.index.containers.len();
    let restriction_count = safety_resp
        .as_ref()
        .map(|s| s.safety.restrictions.len())
        .unwrap_or(0);
    let sig_label = if index_resp.signature_verified {
        "signature verified"
    } else {
        "unverified read-only"
    };
    let message = format!(
        "{} ({pkg_count} packages, {restriction_count} safety advisories, {sig_label})",
        i18n::text("Loaded Extension Store catalog")
    );
    Ok(CloudOpOutcome::StoreLoaded {
        message,
        index: Box::new(index_resp),
        safety: safety_resp.map(Box::new),
        safety_error,
        publishers,
    })
}

fn build_hosted_ai_entries(
    teams: &[xcast_core::cloud_sharing::TeamSummary],
    active_team: Option<&str>,
    models: &[String],
    selected_model: Option<&str>,
    billing: Option<&xcast_core::cloud_sync::TeamBillingSummary>,
    ledger: Option<&xcast_core::cloud_sync::TeamAiLedger>,
    query: &str,
) -> Vec<Entry> {
    let ql = query.trim().to_lowercase();
    let mut list = Vec::new();
    let Some(team_id) = active_team else {
        list.push(Entry {
            id: "hosted-ai:empty".into(),
            kind: EntryKind::Command,
            title: i18n::text("No teams available or loaded"),
            subtitle: i18n::text("Press Enter or Ctrl+K to refresh hosted team AI & billing"),
            target: String::new(),
        });
        return list;
    };
    let team_label = teams
        .iter()
        .find(|t| t.id == team_id)
        .map(|t| format!("{} ({})", t.name, t.role))
        .unwrap_or_else(|| team_id.to_owned());
    list.push(Entry {
        id: "hosted-ai:team".into(),
        kind: EntryKind::Command,
        title: format!(
            "{}: {team_label} ({} teams)",
            i18n::text("Hosted AI Team"),
            teams.len()
        ),
        subtitle: i18n::text("Press Enter to switch team, or Ctrl+K for refresh, models & prompt"),
        target: team_id.to_owned(),
    });
    if let Some(b) = billing {
        let limit_text = b
            .limits
            .ai_spending_limit_cents
            .map(xcast_core::cloud_sync::format_cents)
            .unwrap_or_else(|| "None (quota & prepaid credits)".to_owned());
        let credits_text = xcast_core::cloud_sync::format_cents(b.credits.balance_cents);
        let spend_text = xcast_core::cloud_sync::format_cents(b.usage.ai_spend_cents);
        let quota_text = match b.limits.ai_requests_per_month {
            Some(cap) => format!(
                "{}/{} ({} remaining)",
                b.usage.ai_requests, cap, b.usage.ai_remaining
            ),
            None => format!("{} requests", b.usage.ai_requests),
        };
        list.push(Entry {
            id: "hosted-ai:billing".into(),
            kind: EntryKind::Command,
            title: format!(
                "Billing: {} ({}) · Credits {credits_text} · Limit {limit_text}",
                b.plan, b.status
            ),
            subtitle: format!(
                "Monthly AI: {quota_text} · Spend {spend_text} · Provider: {}",
                if b.provider.is_empty() { "none" } else { b.provider.as_str() }
            ),
            target: team_id.to_owned(),
        });
    }
    let active_model_label = selected_model
        .or_else(|| models.first().map(String::as_str))
        .unwrap_or("default");
    list.push(Entry {
        id: "hosted-ai:prompt".into(),
        kind: EntryKind::Command,
        title: format!("Send Hosted Team AI Prompt (Model: {active_model_label})"),
        subtitle: i18n::text(
            "Press Enter to focus prompt box below, or Ctrl+Enter to send non-blocking request",
        ),
        target: active_model_label.to_owned(),
    });
    for model in models {
        let is_selected = selected_model == Some(model.as_str());
        list.push(Entry {
            id: format!("hosted-ai:model:{model}"),
            kind: EntryKind::Command,
            title: if is_selected {
                format!("Model: {model} [Active]")
            } else {
                format!("Model: {model}")
            },
            subtitle: i18n::text("Press Enter to select this hosted AI model"),
            target: model.clone(),
        });
    }
    if let Some(ledger) = ledger {
        if ledger.entries.is_empty() {
            list.push(Entry {
                id: "hosted-ai:ledger-empty".into(),
                kind: EntryKind::Command,
                title: "AI Usage Ledger: no entries yet".into(),
                subtitle: format!(
                    "Balance: {}",
                    xcast_core::cloud_sync::format_cents(ledger.balance_cents)
                ),
                target: String::new(),
            });
        } else {
            for entry in &ledger.entries {
                let delta = xcast_core::cloud_sync::format_cents(entry.delta_cents);
                let note = if entry.note.is_empty() {
                    entry.created_at.clone()
                } else {
                    format!("{} · {}", entry.note, entry.created_at)
                };
                list.push(Entry {
                    id: format!("hosted-ai:ledger:{}", entry.id),
                    kind: EntryKind::Command,
                    title: format!("Ledger: {delta} · {}", entry.kind),
                    subtitle: note,
                    target: entry.id.clone(),
                });
            }
        }
    }
    if !ql.is_empty() {
        list.retain(|e| {
            e.title.to_lowercase().contains(&ql)
                || e.subtitle.to_lowercase().contains(&ql)
                || e.target.to_lowercase().contains(&ql)
        });
    }
    list
}

fn format_store_publisher(
    publisher_id: uuid::Uuid,
    publishers: &HashMap<uuid::Uuid, xcast_core::cloud_sync::StorePublisherProfile>,
) -> String {
    match publishers.get(&publisher_id) {
        Some(profile) if !profile.display_name.trim().is_empty() => {
            format!("{} ({})", profile.display_name, &publisher_id.to_string()[..8])
        }
        _ => publisher_id.to_string(),
    }
}

fn build_store_catalog_entries(
    index: Option<&xcast_core::StoreIndex>,
    safety: Option<&xcast_core::StoreSafety>,
    publishers: &HashMap<uuid::Uuid, xcast_core::cloud_sync::StorePublisherProfile>,
    query: &str,
) -> Vec<Entry> {
    let ql = query.trim().to_lowercase();
    let mut list = Vec::new();
    let mut matched_restrictions: HashSet<(String, String, uuid::Uuid, Option<String>)> =
        HashSet::new();

    if let Some(index) = index {
        for pkg in &index.packages {
            let status = xcast_core::cloud_sync::evaluate_store_safety(
                safety,
                "extensions",
                &pkg.name,
                pkg.publisher_account_id,
                &pkg.version,
            );
            let (badge, reason_suffix) = match &status {
                xcast_core::cloud_sync::StoreSafetyStatus::Allowed => ("Safe", String::new()),
                xcast_core::cloud_sync::StoreSafetyStatus::VersionDisabled { reason } => {
                    matched_restrictions.insert((
                        "extensions".into(),
                        pkg.name.clone(),
                        pkg.publisher_account_id,
                        Some(pkg.version.to_string()),
                    ));
                    ("[DISABLED VERSION]", format!(" · Safety: {reason}"))
                }
                xcast_core::cloud_sync::StoreSafetyStatus::PackageSuspended { reason } => {
                    matched_restrictions.insert((
                        "extensions".into(),
                        pkg.name.clone(),
                        pkg.publisher_account_id,
                        None,
                    ));
                    ("[SUSPENDED PACKAGE]", format!(" · Safety: {reason}"))
                }
            };
            let pub_label = format_store_publisher(pkg.publisher_account_id, publishers);
            let title = format!("{} v{} [Archive] · {badge}", pkg.name, pkg.version);
            let subtitle = format!(
                "Publisher: {pub_label} · sha256:{} · {} B · min v{}{reason_suffix}",
                pkg.sha256, pkg.size_bytes, pkg.min_xcast_version
            );
            list.push(Entry {
                id: format!("store:archive:{}:{}", pkg.name, pkg.version),
                kind: EntryKind::Command,
                title,
                subtitle,
                target: pkg.sha256.clone(),
            });
        }
        for ctr in &index.containers {
            let status = xcast_core::cloud_sync::evaluate_store_safety(
                safety,
                "containers",
                &ctr.name,
                ctr.publisher_account_id,
                &ctr.version,
            );
            let (badge, reason_suffix) = match &status {
                xcast_core::cloud_sync::StoreSafetyStatus::Allowed => ("Safe", String::new()),
                xcast_core::cloud_sync::StoreSafetyStatus::VersionDisabled { reason } => {
                    matched_restrictions.insert((
                        "containers".into(),
                        ctr.name.clone(),
                        ctr.publisher_account_id,
                        Some(ctr.version.to_string()),
                    ));
                    ("[DISABLED VERSION]", format!(" · Safety: {reason}"))
                }
                xcast_core::cloud_sync::StoreSafetyStatus::PackageSuspended { reason } => {
                    matched_restrictions.insert((
                        "containers".into(),
                        ctr.name.clone(),
                        ctr.publisher_account_id,
                        None,
                    ));
                    ("[SUSPENDED PACKAGE]", format!(" · Safety: {reason}"))
                }
            };
            let pub_label = format_store_publisher(ctr.publisher_account_id, publishers);
            let title = format!("{} v{} [Container] · {badge}", ctr.name, ctr.version);
            let subtitle = format!(
                "Publisher: {pub_label} · {} · min v{}{reason_suffix}",
                ctr.image, ctr.min_xcast_version
            );
            list.push(Entry {
                id: format!("store:container:{}:{}", ctr.name, ctr.version),
                kind: EntryKind::Command,
                title,
                subtitle,
                target: ctr.image.clone(),
            });
        }
    }

    if let Some(safety) = safety {
        for r in &safety.restrictions {
            let key = (
                r.kind.clone(),
                r.name.clone(),
                r.publisher_account_id,
                r.version.as_ref().map(ToString::to_string),
            );
            if matched_restrictions.contains(&key) {
                continue;
            }
            let kind_label = if r.kind == "containers" {
                "Container"
            } else {
                "Archive"
            };
            let (badge, ver_label, ver_key) = match &r.version {
                Some(v) => ("[DISABLED VERSION]", format!("v{v}"), v.to_string()),
                None => ("[SUSPENDED PACKAGE]", "all versions".to_owned(), "*".to_owned()),
            };
            let pub_label = format_store_publisher(r.publisher_account_id, publishers);
            list.push(Entry {
                id: format!("store:restriction:{}:{}:{ver_key}", r.kind, r.name),
                kind: EntryKind::Command,
                title: format!("{} ({ver_label}) [{kind_label}] · {badge}", r.name),
                subtitle: format!("Safety Advisory · Publisher: {pub_label} · Reason: {}", r.reason),
                target: r.publisher_account_id.to_string(),
            });
        }
    }

    if !ql.is_empty() {
        list.retain(|e| {
            e.title.to_lowercase().contains(&ql)
                || e.subtitle.to_lowercase().contains(&ql)
                || e.target.to_lowercase().contains(&ql)
        });
    }
    list
}

fn store_entry_publisher_id(
    entry_id: &str,
    index: Option<&xcast_core::StoreIndex>,
    safety: Option<&xcast_core::StoreSafety>,
) -> Option<String> {
    if let Some(rest) = entry_id.strip_prefix("store:archive:") {
        let (name, ver) = rest.rsplit_once(':')?;
        return index?
            .packages
            .iter()
            .find(|p| p.name == name && p.version.to_string() == ver)
            .map(|p| p.publisher_account_id.to_string());
    }
    if let Some(rest) = entry_id.strip_prefix("store:container:") {
        let (name, ver) = rest.rsplit_once(':')?;
        return index?
            .containers
            .iter()
            .find(|c| c.name == name && c.version.to_string() == ver)
            .map(|c| c.publisher_account_id.to_string());
    }
    if let Some(rest) = entry_id.strip_prefix("store:restriction:") {
        let mut parts = rest.splitn(3, ':');
        let kind = parts.next()?;
        let name = parts.next()?;
        let ver = parts.next()?;
        return safety?
            .restrictions
            .iter()
            .find(|r| {
                r.kind == kind
                    && r.name == name
                    && r.version
                        .as_ref()
                        .map(ToString::to_string)
                        .as_deref()
                        .unwrap_or("*")
                        == ver
            })
            .map(|r| r.publisher_account_id.to_string());
    }
    None
}

impl Launcher {
    fn configure_inline_emoji(&mut self, input: &Entity<TextInput>, enabled: bool, cx: &mut Context<Self>) {
        let prefs = match self.store.emoji_preferences() {
            Ok(prefs) => prefs,
            Err(error) => { self.status = error.to_string(); cx.notify(); Default::default() }
        };
        let usage = match self.store.launcher_usage() {
            Ok(usage) => usage,
            Err(error) => { self.status = error.to_string(); cx.notify(); Default::default() }
        };
        input.update(cx, |input, cx| input.configure_inline_emoji(enabled, prefs, usage, cx));
    }

    fn enable_inline_emoji(&mut self, input: &Entity<TextInput>, cx: &mut Context<Self>) {
        self.configure_inline_emoji(input, true, cx);
        cx.subscribe(input, |this, _, event: &input::InlineEmojiAccepted, cx| {
            if let Err(error) = this.store.record_launcher_use(&format!("emoji:{}", event.0)) {
                this.status = error.to_string();
            } else {
                this.root_snapshot_dirty = true;
            }
            this.refresh_inline_emoji(cx);
        }).detach();
    }

    fn refresh_inline_emoji(&mut self, cx: &mut Context<Self>) {
        let mut inputs = vec![(self.input.clone(), !self.emoji_picker)];
        if let Some(editor) = &self.editor {
            inputs.push((editor.title.clone(), true));
            if editor.kind != EntryKind::Quicklink { inputs.push((editor.body.clone(), true)); }
        }
        if let Some(state) = &self.ai { inputs.push((state.prompt.clone(), true)); }
        for (input, enabled) in inputs { self.configure_inline_emoji(&input, enabled, cx); }
    }

    fn new(
        store: Store,
        lifecycle: LifecycleSettings,
        tray_status: TrayStatus,
        close_to_background: Arc<AtomicBool>,
        quit_requested: Arc<AtomicBool>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(TextInput::new);
        input.update(cx, |input, cx| {
            input.set_placeholder(&i18n::text("Search apps and commands"), cx)
        });
        let action_input = cx.new(TextInput::new);
        action_input.update(cx, |input, cx| {
            input.set_placeholder(&i18n::text("Search actions"), cx)
        });
        let cloud_hosted_ai_prompt = cx.new(TextInput::new);
        cloud_hosted_ai_prompt.update(cx, |input, cx| {
            input.set_placeholder(&i18n::text("Ask hosted team AI (Ctrl+Enter to send)"), cx)
        });
        window.focus(&input.focus_handle(cx));
        let observer = cx.observe(&input, |this, _, cx| {
            let query = this.input.read(cx).text().to_owned();
            let composing = this.input.read(cx).is_composing();
            let restore_pending = this.emoji_variant_restore.is_some();
            if !restore_pending
                && !input_observation_changed(
                    &this.last_observed_query,
                    this.last_observed_composing,
                    &query,
                    composing,
                    this.emoji_picker,
                )
            {
                return;
            }
            this.last_observed_query = query;
            this.last_observed_composing = composing;
            this.selected = 0;
            this.scroll.scroll_to_item(0, ScrollStrategy::Top);
            this.refresh(cx);
            if let Some((source_ai, id)) = this.emoji_variant_restore.take() {
                this.selected = emoji_source_selection(&this.results, this.emoji_local_count, this.emoji_ai_showing, source_ai, Some(&id));
                this.scroll.scroll_to_item(this.selected_scroll_index(), ScrollStrategy::Top);
            }
        });
        let action_observer = cx.observe(&action_input, |this, _, cx| {
            if this.action_panel_open {
                let items = this.current_panel_actions();
                let filtered = actions::filter_actions(&items, this.action_input.read(cx).text(), i18n::text);
                this.action_selected = filtered.first().copied().unwrap_or(0);
                this.action_scroll.scroll_to_item(0);
                cx.notify();
            }
        });
        let shortcut = std::env::var("XCAST_HOTKEY").unwrap_or_else(|_| "ctrl+alt+Space".into());
        let hotkeys = (|| -> Result<GlobalHotKeyManager> {
            anyhow::ensure!(
                !(cfg!(target_os = "linux") && std::env::var_os("WAYLAND_DISPLAY").is_some()),
                "Global shortcut unavailable on Wayland; use your desktop's window switcher"
            );
            let key: HotKey = shortcut.parse()?;
            anyhow::ensure!(!key.mods.is_empty(), "Global shortcut requires a modifier");
            let manager = GlobalHotKeyManager::new()?;
            manager.register(key)?;
            Ok(manager)
        })();
        let (hotkeys, hotkey_status) = match hotkeys {
            Ok(manager) => {
                let key: HotKey = shortcut.parse().expect("validated shortcut");
                let mut registry = hotkeys::Registry::new(manager, key);
                let errors = registry.restore(&store);
                let status = if errors.is_empty() { shortcut.clone() } else { format!("{} · {}", shortcut, errors.join(" · ")) };
                (Some(registry), status)
            },
            Err(error) => (None, error.to_string()),
        };
        let _ = store.init_notes();
        let initial_clipboard_enabled = store
            .clipboard_settings()
            .map(|s| s.enabled)
            .unwrap_or(false);
        let initial_backup_schedule_enabled = xcast_core::BackupScheduleConfig::load_from(
            &xcast_core::BackupScheduleConfig::default_path(),
        )
        .map(|cfg| cfg.frequency.interval_secs().is_some())
        .unwrap_or(false);
        let initial_focus = match xcast_core::focus::FocusSession::load_active(
            &xcast_core::focus::session_path(),
            xcast_core::focus::unix_now(),
        ) {
            Ok((active, expired)) => {
                if let Some(hist) = expired {
                    let _ = xcast_core::focus::record_history(
                        &xcast_core::focus::history_path(),
                        hist,
                    );
                }
                active
            }
            Err(_) => None,
        };
        let window_was_active = window.is_window_active();
        let native_dialog_depth = Arc::new(AtomicUsize::new(0));
        cx.observe_window_activation(window, |this: &mut Self, window, cx| {
            let active = window.is_window_active();
            let blocking = this.native_dialog_depth.load(Ordering::Acquire) > 0
                || has_blocking_macos_panel();
            let should_hide = should_hide_main_window_on_deactivation(
                this.window_was_active,
                active,
                blocking,
            );
            this.window_was_active = active;
            if should_hide {
                hide_inactive_launcher_window(window, cx);
            }
        })
        .detach();
        let mut this = Self {
            store,
            input,
            index: SearchIndex::default(),
            applications: vec![],
            results: vec![],
            icon_sources: HashMap::new(),
            entry_icons: HashMap::new(),
            icon_pending: HashSet::new(),
            icon_generation: 0,
            usage: HashMap::new(),
            selected: 0,
            scroll: UniformListScrollHandle::new(),
            editor: None,
            alias_editor: None,
            snippet_arguments: None,
            snippet_transfer: None,
            snippet_transfer_focus: cx.focus_handle(),
            snippet_transfer_generation: 0,
            emoji_keyword_editor: None,
            subview: None,
            clipboard_cache: vec![],
            clipboard_cache_key: None,
            clipboard_cache_dirty: true,
            clipboard_rows_dirty: true,
            clipboard_selected_preview: None,
            clipboard_file_status: HashMap::new(),
            clipboard_file_inflight_ids: HashSet::new(),
            clipboard_file_check_gen: 0,
            clipboard_file_check_tx: None,
            clipboard_file_check_rx: None,
            clipboard_prune_rx: None,
            clipboard_last_prune: Instant::now(),
            clipboard_last_change_count: None,
            clipboard_last_text: None,
            clipboard_last_poll: Instant::now() - Duration::from_secs(5),
            clipboard_capture_enabled: initial_clipboard_enabled,
            clipboard_queue: std::collections::VecDeque::new(),
            calculator_pinned_ids: HashSet::new(),
            file_search_results: vec![],
            file_browse_dir: None,
            file_sort: xcast_launcher::platform_ops::FileSortOrder::default(),
            file_preview_cache: None,
            games_cache: None,
            process_cache: Vec::new(),
            pending_force_kill_pid: None,
            pending_system_command: None,
            pending_extension_disable: None,
            fallback_editor: None,
            online_calc_editor: None,
            general_settings: xcast_core::GeneralSettings::load_from(
                &xcast_core::GeneralSettings::default_path(),
            )
            .unwrap_or_default(),
            run_command_dialog: None,
            backup_transfer: None,
            focus_session: initial_focus,
            root_tags_cache: HashMap::new(),
            root_notes_cache: HashMap::new(),
            root_note_checklists: HashMap::new(),
            root_preferences_cache: HashMap::new(),
            root_snapshot_dirty: true,
            last_observed_query: String::new(),
            last_observed_composing: false,
            popout_notes: None,
            popout_ai: None,
            currency: xcast_core::currency::Currency::new(
                default_db_path().with_file_name("currency-cache.json"),
            ),
            currency_rx: None,
            online_calc_settings: xcast_core::calculator_online::OnlineCalculatorSettings::load_from(
                &xcast_core::calculator_online::OnlineCalculatorSettings::default_path(),
            )
            .unwrap_or_default(),
            online_calc_query: String::new(),
            online_calc_entry: None,
            online_calc_status: None,
            online_calc_rx: None,
            translator_dialog: None,
            dictation_preview: String::new(),
            dictation_rx: None,
            last_generated_image_path: None,
            image_gen_rx: None,
            script_dialog: None,
            script_running: false,
            script_output: None,
            script_generation: Arc::new(AtomicU64::new(1)),
            script_rx: None,
            script_inline_outputs: HashMap::new(),
            script_refresh_last_check: Instant::now(),
            script_refresh_rx: None,
            window_gaps: xcast_core::window_layouts::WindowGaps::load_from(
                &xcast_core::window_layouts::WindowGaps::path(),
            )
            .unwrap_or_default(),
            window_undo: xcast_core::window_layouts::WindowUndoHistory::default(),
            window_pinned: xcast_core::window_layouts::PinnedTileState::default(),
            window_cache: Vec::new(),
            window_all_cache: Vec::new(),
            desktop_cache: Vec::new(),
            window_backend_error: None,
            tile_picker: TilePickerState::default(),
            position_picker: PositionPickerState::default(),
            layout_cache: xcast_core::window_layouts::load_layouts_from(
                &xcast_core::window_layouts::layouts_path(),
            )
            .unwrap_or_default(),
            keep_awake: xcast_launcher::platform_ops::KeepAwakeGuard::new(),
            auto_quit_config: xcast_core::auto_quit::AutoQuitConfig::load_from(
                &xcast_core::auto_quit::AutoQuitConfig::default_path(),
            )
            .unwrap_or_default(),
            fallback_config: xcast_core::fallback_commands::FallbackConfig::load_from(
                &xcast_core::fallback_commands::FallbackConfig::default_path(),
            )
            .unwrap_or_default(),
            auto_quit_tracker: Arc::new(std::sync::Mutex::new(
                xcast_core::auto_quit::AutoQuitTracker::default(),
            )),
            auto_quit_inflight: Arc::new(AtomicBool::new(false)),
            auto_quit_last_check: Instant::now() - Duration::from_secs(30),
            focus_enforce_inflight: Arc::new(AtomicBool::new(false)),
            focus_last_enforce: Instant::now() - Duration::from_secs(5),
            backup_schedule_enabled: initial_backup_schedule_enabled,
            backup_inflight: Arc::new(AtomicBool::new(false)),
            backup_last_check: Instant::now() - Duration::from_secs(300),
            sync_rx: None,
            sync_last_run: Instant::now() - Duration::from_secs(60),
            cloud_dialog: None,
            cloud_op_rx: None,
            cloud_sessions: Vec::new(),
            cloud_teams: Vec::new(),
            cloud_active_team: None,
            cloud_shared_items: Vec::new(),
            cloud_shared_assets: Vec::new(),
            cloud_invitations: Vec::new(),
            cloud_audit_logs: Vec::new(),
            cloud_enterprise_sso: None,
            cloud_enterprise_domains: Vec::new(),
            cloud_enterprise_scim: Vec::new(),
            cloud_enterprise_policy: None,
            cloud_hosted_ai_models: Vec::new(),
            cloud_hosted_ai_selected_model: None,
            cloud_hosted_ai_billing: None,
            cloud_hosted_ai_ledger: None,
            cloud_hosted_ai_prompt,
            cloud_hosted_ai_reply: None,
            store_index: None,
            store_safety: None,
            store_safety_error: None,
            store_publishers: HashMap::new(),
            ai: None,
            ai_commands_cache: xcast_core::ai_commands::load_all_commands()
                .unwrap_or_else(|_| xcast_core::ai_commands::builtin_commands()),
            emoji_picker: false,
            emoji_category: None,
            emoji_preferences: Default::default(),
            emoji_variant_source: None,
            emoji_variant_source_ai: false,
            emoji_variant_restore: None,
            emoji_variant_query: String::new(),
            emoji_variant_ai_query: None,
            emoji_ai: Default::default(),
            emoji_ai_query: String::new(),
            emoji_ai_showing: false,
            emoji_ai_alternatives: false,
            emoji_local_count: 0,
            emoji_editor_selection: None,
            root_query: String::new(),
            root_selected_id: None,
            pending_delete: None,
            status: String::new(),
            scanning: false,
            last_scan: Instant::now(),
            last_scan_warning: None,
            launching: false,
            hotkey_status,
            hotkeys,
            action_panel_open: false,
            action_input,
            action_selected: 0,
            action_scroll: ScrollHandle::new(),
            lifecycle,
            tray_status,
            close_to_background,
            quit_requested,
            window_was_active,
            native_dialog_depth,
            _action_input_observer: action_observer,
            _input_observer: observer,
        };
        this.enable_inline_emoji(&this.input.clone(), cx);
        this.refresh(cx);
        this.scan(cx);
        this
    }

    pub(crate) fn enter_native_dialog(&self) -> NativeDialogGuard {
        NativeDialogGuard::new(Arc::clone(&self.native_dialog_depth))
    }

    fn in_calculator_history(&self) -> bool {
        matches!(self.subview, Some(SubView::CalculatorHistory))
    }

    fn action_panel_allowed(&self) -> bool {
        self.ai.is_none()
            && self.editor.is_none()
            && self.alias_editor.is_none()
            && self.snippet_arguments.is_none()
            && self.snippet_transfer.is_none()
            && self.emoji_keyword_editor.is_none()
            && self.pending_delete.is_none()
            && self.pending_system_command.is_none()
            && self.pending_extension_disable.is_none()
            && self.fallback_editor.is_none()
            && self.online_calc_editor.is_none()
            && self.run_command_dialog.is_none()
            && self.backup_transfer.is_none()
            && self.script_dialog.is_none()
            && self.cloud_dialog.is_none()
            && !(self.emoji_picker && self.emoji_variant_source.is_some())
    }

    pub(crate) fn open_popout_ai_window(&mut self, cx: &mut Context<Self>) {
        if let Err(error) = popout_windows::PopoutAiChatWindow::open_ai_chat_window(
            &mut self.popout_ai,
            &mut *cx,
        ) {
            self.status = error.to_string();
        }
    }

    fn open_popout_notes_window(&mut self, note_id: Option<String>, cx: &mut Context<Self>) {
        if let Err(error) = popout_windows::PopoutNotesWindow::open_notes_window(
            &mut self.popout_notes,
            note_id,
            &mut *cx,
        ) {
            self.status = error.to_string();
        }
    }

    fn current_panel_actions(&self) -> Vec<actions::ActionItem> {
        if self.translator_dialog.is_some() {
            return actions::translator_actions();
        }
        let entry = self.results.get(self.selected);
        match &self.subview {
            Some(SubView::CalculatorHistory) => {
                let pinned = entry
                    .is_some_and(|e| self.calculator_pinned_ids.contains(&e.id));
                actions::calculator_history_actions(entry, pinned)
            }
            Some(SubView::ClipboardHistory { .. }) => {
                let selected_item = self.clipboard_cache.get(self.selected);
                let pinned = selected_item.is_some_and(|item| item.pinned);
                let queued = selected_item
                    .is_some_and(|item| self.clipboard_queue.iter().any(|id| id == &item.id));
                actions::clipboard_history_actions(
                    entry.is_some(),
                    self.clipboard_capture_enabled,
                    pinned,
                    queued,
                    self.clipboard_queue.len(),
                )
            }
            Some(SubView::FileSearch) => {
                let selected_is_dir = self
                    .file_search_results
                    .get(self.selected)
                    .is_some_and(|f| f.is_dir);
                actions::file_search_actions(
                    entry.is_some(),
                    selected_is_dir,
                    self.file_browse_dir.is_some(),
                )
            }
            Some(SubView::Processes) => actions::process_manager_actions(entry.is_some()),
            Some(SubView::Games) => {
                let has_dir = entry.is_some_and(|e| {
                    self.games_cache
                        .as_ref()
                        .and_then(|c| c.games.iter().find(|g| g.id == e.id))
                        .is_some_and(|g| g.install_dir.as_ref().is_some_and(|p| p.is_dir()))
                });
                actions::games_actions(entry.is_some(), has_dir)
            }
            Some(SubView::Focus) => actions::focus_actions(
                self.focus_session.is_some(),
                self.focus_session
                    .as_ref()
                    .is_some_and(|s| s.is_paused()),
            ),
            Some(SubView::Themes) => actions::themes_actions(),
            Some(SubView::Preferences) => actions::preferences_actions(),
            Some(SubView::TagBrowser { selected_tag }) => {
                actions::tag_browser_actions(selected_tag.is_some())
            }
            Some(SubView::QuicklinkLibrary) => actions::quicklink_library_actions(entry.is_some()),
            Some(SubView::WindowSwitcher) => actions::window_switcher_actions(
                entry.is_some_and(|e| e.id.starts_with("winswitch:")),
                self.window_undo.batch_count() > 0,
            ),
            Some(SubView::WindowLayouts) => actions::window_layouts_actions(entry.is_some()),
            Some(SubView::TileAppWindows) => actions::tile_app_windows_actions(
                entry.is_some(),
                self.window_undo.batch_count() > 0,
            ),
            Some(SubView::PositionWindow) => actions::position_window_actions(entry.is_some()),
            Some(SubView::AutoQuit) => actions::auto_quit_actions(entry.is_some()),
            Some(SubView::FallbackCommands) => actions::fallback_commands_actions(
                entry.is_some(),
                entry.is_some_and(|e| e.id.starts_with("fallback:cmd:")),
            ),
            Some(SubView::Region) => actions::region_actions(),
            Some(SubView::OnlineCalculator) => actions::online_calculator_actions(),
            Some(SubView::Extensions { selected_extension }) => {
                let groups = self.collect_extension_groups();
                let prefs = self.store.launcher_preferences().unwrap_or_default();
                let target_ext = selected_extension.as_deref().or_else(|| {
                    entry.and_then(|e| e.id.strip_prefix("ext:group:"))
                });
                let any_enabled = target_ext
                    .and_then(|ext_id| groups.iter().find(|g| g.id == ext_id))
                    .is_some_and(|g| {
                        g.commands.iter().any(|cmd| {
                            !is_always_enabled_command(&cmd.id)
                                && !prefs.get(&cmd.id).is_some_and(|p| p.disabled)
                        })
                    });
                actions::extensions_actions(
                    selected_extension.is_some(),
                    entry.is_some(),
                    any_enabled,
                )
            }
            Some(SubView::BackupSchedule) => actions::backup_schedule_actions(),
            Some(SubView::Dictation) => actions::dictation_actions(),
            Some(SubView::CliProviders) => actions::cli_providers_actions(entry.is_some()),
            Some(SubView::ImageGeneration) => actions::image_gen_actions(),
            Some(SubView::Scripts) => actions::scripts_actions(
                entry.is_some_and(|e| e.id.starts_with("scripts:folder:")),
                entry.is_some_and(|e| e.kind == EntryKind::ScriptCommand),
                self.script_running,
                self.script_output.is_some(),
            ),
            Some(SubView::SyncCategories) => {
                actions::sync_categories_actions(entry.is_some_and(|e| e.id.starts_with("sync-cat:")))
            }
            Some(SubView::EnterprisePolicy) => Vec::new(),
            Some(SubView::CloudSessions) => actions::cloud_sessions_actions(
                entry.is_some_and(|e| e.id.starts_with("session:")),
            ),
            Some(SubView::CloudTeam) => actions::cloud_team_actions(
                entry.is_some_and(|e| e.id.starts_with("team-item:")),
                entry.is_some_and(|e| e.id.starts_with("team-invite:")),
                entry.is_some_and(|e| e.id.starts_with("team-asset:")),
            ),
            Some(SubView::CloudAuditLogs) => actions::cloud_audit_actions(),
            Some(SubView::CloudEnterpriseAdmin) => {
                actions::cloud_enterprise_actions(entry.map(|e| e.id.as_str()))
            }
            Some(SubView::CloudHostedAi) => {
                actions::cloud_hosted_ai_actions(self.cloud_hosted_ai_reply.is_some())
            }
            Some(SubView::ExtensionStore) => {
                let has_pkg = entry.is_some_and(|e| {
                    e.id.starts_with("store:archive:") || e.id.starts_with("store:container:")
                });
                let has_pub = entry.is_some_and(|e| {
                    store_entry_publisher_id(
                        &e.id,
                        self.store_index.as_ref().map(|r| &r.index),
                        self.store_safety.as_ref().map(|r| &r.safety),
                    )
                    .is_some()
                });
                actions::extension_store_actions(has_pkg, has_pub)
            }
            Some(SubView::SystemCommands) => {
                let favorite = entry
                    .is_some_and(|e| self.usage.get(&e.id).is_some_and(|u| u.favorite));
                actions::root_actions(entry, favorite, &self.lifecycle)
            }
            None if self.emoji_picker => {
                let pinned =
                    entry.is_some_and(|e| self.emoji_preferences.favorites.contains(&e.target));
                let supports_tone = entry
                    .is_some_and(|e| xcast_core::emoji_symbols::variants(&e.target).len() > 1);
                actions::emoji_actions(entry, pinned, supports_tone, &self.emoji_preferences)
            }
            None => {
                let favorite = entry
                    .is_some_and(|e| self.usage.get(&e.id).is_some_and(|usage| usage.favorite));
                actions::root_actions(entry, favorite, &self.lifecycle)
            }
        }
    }

    fn toggle_action_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.action_panel_allowed() {
            return;
        }
        if self.action_panel_open {
            self.close_action_panel(window, cx);
        } else {
            self.action_panel_open = true;
            self.action_selected = 0;
            self.action_input
                .update(cx, |input, cx| input.set_text("", cx));
            self.action_scroll.scroll_to_item(0);
            window.focus(&self.action_input.focus_handle(cx));
            cx.notify();
        }
    }

    fn close_action_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.action_panel_open {
            return;
        }
        self.action_panel_open = false;
        self.action_selected = 0;
        self.action_input
            .update(cx, |input, cx| input.set_text("", cx));
        self.action_scroll.scroll_to_item(0);
        window.focus(&self.input.focus_handle(cx));
        cx.notify();
    }

    fn reset_to_root_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.action_panel_open = false;
        self.action_selected = 0;
        self.action_input
            .update(cx, |input, cx| input.set_text("", cx));
        self.action_scroll.scroll_to_item(0);
        self.snippet_arguments = None;
        self.run_command_dialog = None;
        self.root_query.clear();
        self.root_selected_id = None;
        self.emoji_category = None;
        self.emoji_variant_source = None;
        self.emoji_variant_source_ai = false;
        self.emoji_variant_restore = None;
        self.emoji_variant_query.clear();
        self.emoji_variant_ai_query = None;
        self.status.clear();
        let left_view = if self.emoji_picker {
            self.leave_emoji_picker(window, cx);
            true
        } else {
            false
        };
        let left_subview = if self.subview.is_some() {
            self.leave_subview(window, cx);
            true
        } else {
            false
        };
        if !left_view && !left_subview {
            self.input.update(cx, |input, cx| {
                input.set_placeholder(&i18n::text("Search apps and commands"), cx);
                input.set_text("", cx);
            });
            self.root_snapshot_dirty = true;
            self.refresh(cx);
        }
        self.selected = 0;
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        window.focus(&self.input.focus_handle(cx));
        cx.notify();
    }

    fn run_panel_action(&mut self, action: PanelAction, window: &mut Window, cx: &mut Context<Self>) {
        self.close_action_panel(window, cx);
        match action {
            PanelAction::RunPrimary => self.run_selected(window, cx),
            PanelAction::Edit => self.action(Action::Edit, window, cx),
            PanelAction::Delete => self.action(Action::Delete, window, cx),
            PanelAction::Favorite => self.action(Action::Favorite, window, cx),
            PanelAction::Alias => self.action(Action::Alias, window, cx),
            PanelAction::Shortcut => self.action(Action::Shortcut, window, cx),
            PanelAction::Link => self.action(Action::Link, window, cx),
            PanelAction::Snippet => self.action(Action::Snippet, window, cx),
            PanelAction::Note => self.action(Action::Note, window, cx),
            PanelAction::Refresh => self.action(Action::Refresh, window, cx),
            PanelAction::OpenPreferences => self.action(Action::OpenPreferences, window, cx),
            PanelAction::ToggleAutostart => self.action(Action::ToggleAutostart, window, cx),
            PanelAction::ToggleBackgroundClose => {
                self.action(Action::ToggleBackgroundClose, window, cx)
            }
            PanelAction::Language => self.action(Action::Language, window, cx),
            PanelAction::Theme => self.action(Action::Theme, window, cx),
            PanelAction::Quit => self.action(Action::Quit, window, cx),
            PanelAction::EmojiCopyUnicode => self.action(Action::EmojiCopyUnicode, window, cx),
            PanelAction::EmojiCopySection => self.action(Action::EmojiCopySection, window, cx),
            PanelAction::EmojiSaveSnippet => self.action(Action::EmojiSaveSnippet, window, cx),
            PanelAction::EmojiPin => self.action(Action::EmojiPin, window, cx),
            PanelAction::EmojiVariants => self.action(Action::EmojiVariants, window, cx),
            PanelAction::EmojiKeywords => self.action(Action::EmojiKeywords, window, cx),
            PanelAction::EmojiDefaultTone => self.action(Action::EmojiDefaultTone, window, cx),
            PanelAction::EmojiCategoryPrevious => {
                self.action(Action::EmojiCategoryPrevious, window, cx)
            }
            PanelAction::EmojiCategoryNext => self.action(Action::EmojiCategoryNext, window, cx),
            PanelAction::EmojiAiToggle => self.action(Action::EmojiAiToggle, window, cx),
            PanelAction::EmojiAiSaveToggle => self.action(Action::EmojiAiSaveToggle, window, cx),
            PanelAction::ClearCalculatorHistory => {
                self.action(Action::ClearCalculatorHistory, window, cx)
            }
            PanelAction::PinNote => self.action(Action::PinNote, window, cx),
            PanelAction::ClipboardToggleCapture => {
                self.action(Action::ClipboardToggleCapture, window, cx)
            }
            PanelAction::ClipboardCycleFilter => {
                self.action(Action::ClipboardCycleFilter, window, cx)
            }
            PanelAction::ClipboardPin => self.action(Action::ClipboardPin, window, cx),
            PanelAction::ClipboardClearUnpinned => {
                self.action(Action::ClipboardClearUnpinned, window, cx)
            }
            PanelAction::FileOpen => self.action(Action::FileOpen, window, cx),
            PanelAction::FileReveal => self.action(Action::FileReveal, window, cx),
            PanelAction::FileCopyPath => self.action(Action::FileCopyPath, window, cx),
            PanelAction::GameLaunch => self.action(Action::GameLaunch, window, cx),
            PanelAction::GameReveal => self.action(Action::GameReveal, window, cx),
            PanelAction::GameCopyUri => self.action(Action::GameCopyUri, window, cx),
            PanelAction::GameRefresh => self.action(Action::GameRefresh, window, cx),
            PanelAction::FocusStart25 => self.action(Action::FocusStart(25), window, cx),
            PanelAction::FocusStart45 => self.action(Action::FocusStart(45), window, cx),
            PanelAction::FocusTogglePause => self.action(Action::FocusTogglePause, window, cx),
            PanelAction::FocusExtend15 => self.action(Action::FocusExtend15, window, cx),
            PanelAction::FocusStop => self.action(Action::FocusStop, window, cx),
            PanelAction::ThemeReset => self.action(Action::ThemeReset, window, cx),
            PanelAction::TagBack => self.action(Action::TagBack, window, cx),
            PanelAction::PopoutNotes => self.action(Action::PopoutNotes, window, cx),
            PanelAction::PopoutAiChat => self.action(Action::PopoutAiChat, window, cx),
            PanelAction::QuicklinkInstallPreset => {
                self.action(Action::QuicklinkInstallPreset, window, cx)
            }
            PanelAction::WindowFocus => self.action(Action::WindowFocus, window, cx),
            PanelAction::WindowPositionOnGrid => {
                self.action(Action::WindowPositionOnGrid, window, cx)
            }
            PanelAction::WindowTileApp => self.action(Action::WindowTileApp, window, cx),
            PanelAction::WindowRestore => self.action(Action::WindowRestore, window, cx),
            PanelAction::WindowRestoreBatch => self.action(Action::WindowRestoreBatch, window, cx),
            PanelAction::WindowTileApply => self.action(Action::WindowTileApply, window, cx),
            PanelAction::WindowTileCycleApp => self.action(Action::WindowTileCycleApp, window, cx),
            PanelAction::WindowTileCycleDisplay => {
                self.action(Action::WindowTileCycleDisplay, window, cx)
            }
            PanelAction::WindowTileToggleScope => {
                self.action(Action::WindowTileToggleScope, window, cx)
            }
            PanelAction::WindowMoveTiledNextDisplay => {
                self.action(Action::WindowMoveTiledNextDisplay, window, cx)
            }
            PanelAction::WindowPositionApply => {
                self.action(Action::WindowPositionApply, window, cx)
            }
            PanelAction::WindowPositionCycleWindow => {
                self.action(Action::WindowPositionCycleWindow, window, cx)
            }
            PanelAction::WindowPositionCycleDisplay => {
                self.action(Action::WindowPositionCycleDisplay, window, cx)
            }
            PanelAction::WindowPositionCycleFamily => {
                self.action(Action::WindowPositionCycleFamily, window, cx)
            }
            PanelAction::WindowRefresh => self.action(Action::WindowRefresh, window, cx),
            PanelAction::WindowCaptureLayout => {
                self.action(Action::WindowCaptureLayout, window, cx)
            }
            PanelAction::WindowApplyLayout => self.action(Action::WindowApplyLayout, window, cx),
            PanelAction::WindowDeleteLayout => self.action(Action::WindowDeleteLayout, window, cx),
            PanelAction::KeepAwakeToggle => self.action(Action::KeepAwakeToggle, window, cx),
            PanelAction::AutoQuitToggle => self.action(Action::AutoQuitToggle, window, cx),
            PanelAction::FallbackToggle => self.action(Action::FallbackToggle, window, cx),
            PanelAction::FallbackMoveUp => self.action(Action::FallbackMoveUp, window, cx),
            PanelAction::FallbackMoveDown => self.action(Action::FallbackMoveDown, window, cx),
            PanelAction::FallbackDisable => self.action(Action::FallbackDisable, window, cx),
            PanelAction::FallbackRemove => self.action(Action::FallbackRemove, window, cx),
            PanelAction::FallbackAddCustom => self.action(Action::FallbackAddCustom, window, cx),
            PanelAction::FallbackManageAll => self.action(Action::FallbackManageAll, window, cx),
            PanelAction::RegionReset => self.action(Action::RegionReset, window, cx),
            PanelAction::OnlineCalcToggle => self.action(Action::OnlineCalcToggle, window, cx),
            PanelAction::OnlineCalcToggleStocks => {
                self.action(Action::OnlineCalcToggleStocks, window, cx)
            }
            PanelAction::OnlineCalcConfigureStocks => {
                self.action(Action::OnlineCalcConfigureStocks, window, cx)
            }
            PanelAction::ExtensionToggleAll => {
                self.action(Action::ExtensionToggleAll, window, cx)
            }
            PanelAction::ExtensionOpen => self.action(Action::ExtensionOpen, window, cx),
            PanelAction::ExtensionBack => self.action(Action::ExtensionBack, window, cx),
            PanelAction::ExtensionCommandToggle => {
                self.action(Action::ExtensionCommandToggle, window, cx)
            }
            PanelAction::BackupScheduleCycle => self.action(Action::BackupScheduleCycle, window, cx),
            PanelAction::TranslateRun => self.action(Action::TranslateRun, window, cx),
            PanelAction::TranslateSwap => self.action(Action::TranslateSwap, window, cx),
            PanelAction::TranslateCopy => self.action(Action::TranslateCopy, window, cx),
            PanelAction::DictateStyleCycle => self.action(Action::DictateStyleCycle, window, cx),
            PanelAction::DictateAiCleanupToggle => {
                self.action(Action::DictateAiCleanupToggle, window, cx)
            }
            PanelAction::DictateFormat => self.action(Action::DictateFormat, window, cx),
            PanelAction::DictateClearHistory => {
                self.action(Action::DictateClearHistory, window, cx)
            }
            PanelAction::CliProviderInstallPreset => {
                self.action(Action::CliProviderInstallPreset, window, cx)
            }
            PanelAction::ImageGenRun => self.action(Action::ImageGenRun, window, cx),
            PanelAction::ScriptRegisterFolder => self.action(Action::ScriptRegisterFolder, window, cx),
            PanelAction::ScriptRescanFolders => self.action(Action::ScriptRescanFolders, window, cx),
            PanelAction::ScriptRemoveFolder => self.action(Action::ScriptRemoveFolder, window, cx),
            PanelAction::ScriptRun => self.action(Action::ScriptRun, window, cx),
            PanelAction::ScriptCancelRun => self.action(Action::ScriptCancelRun, window, cx),
            PanelAction::ScriptCopyOutput => self.action(Action::ScriptCopyOutput, window, cx),
            PanelAction::SyncCategoryToggle => self.action(Action::SyncCategoryToggle, window, cx),
            PanelAction::SyncCategoryReset => self.action(Action::SyncCategoryReset, window, cx),
            PanelAction::SyncNow => self.action(Action::SyncNow, window, cx),
            PanelAction::SyncToggleBackground => {
                self.action(Action::SyncToggleBackground, window, cx)
            }
            PanelAction::SyncCloudAccount => self.action(Action::SyncCloudAccount, window, cx),
            PanelAction::CloudTotpManage => self.action(Action::CloudTotpManage, window, cx),
            PanelAction::CloudSessionsRefresh => {
                self.action(Action::CloudSessionsRefresh, window, cx)
            }
            PanelAction::CloudSessionRename => self.action(Action::CloudSessionRename, window, cx),
            PanelAction::CloudSessionRevoke => self.action(Action::CloudSessionRevoke, window, cx),
            PanelAction::CloudSessionRevokeOthers => {
                self.action(Action::CloudSessionRevokeOthers, window, cx)
            }
            PanelAction::CloudTeamRefresh => self.action(Action::CloudTeamRefresh, window, cx),
            PanelAction::CloudTeamCycle => self.action(Action::CloudTeamCycle, window, cx),
            PanelAction::CloudTeamImportItem => {
                self.action(Action::CloudTeamImportItem, window, cx)
            }
            PanelAction::CloudTeamSyncTracked => {
                self.action(Action::CloudTeamSyncTracked, window, cx)
            }
            PanelAction::CloudTeamRemoveItem => {
                self.action(Action::CloudTeamRemoveItem, window, cx)
            }
            PanelAction::CloudTeamCreateInvite => {
                self.action(Action::CloudTeamCreateInvite, window, cx)
            }
            PanelAction::CloudTeamRevokeInvite => {
                self.action(Action::CloudTeamRevokeInvite, window, cx)
            }
            PanelAction::CloudTeamAcceptInvite => {
                self.action(Action::CloudTeamAcceptInvite, window, cx)
            }
            PanelAction::CloudTeamRemoveAsset => {
                self.action(Action::CloudTeamRemoveAsset, window, cx)
            }
            PanelAction::CloudAuditRefresh => self.action(Action::CloudAuditRefresh, window, cx),
            PanelAction::CloudAuditCycleTeam => {
                self.action(Action::CloudAuditCycleTeam, window, cx)
            }
            PanelAction::CloudEnterpriseRefresh => {
                self.action(Action::CloudEnterpriseRefresh, window, cx)
            }
            PanelAction::CloudEnterpriseCycleTeam => {
                self.action(Action::CloudEnterpriseCycleTeam, window, cx)
            }
            PanelAction::CloudEnterpriseCopySamlMetadata => {
                self.action(Action::CloudEnterpriseCopySamlMetadata, window, cx)
            }
            PanelAction::CloudEnterpriseImportSamlMetadata => {
                self.action(Action::CloudEnterpriseImportSamlMetadata, window, cx)
            }
            PanelAction::CloudEnterpriseDomainAdd => {
                self.action(Action::CloudEnterpriseDomainAdd, window, cx)
            }
            PanelAction::CloudEnterpriseDomainVerify => {
                self.action(Action::CloudEnterpriseDomainVerify, window, cx)
            }
            PanelAction::CloudEnterpriseDomainRemove => {
                self.action(Action::CloudEnterpriseDomainRemove, window, cx)
            }
            PanelAction::CloudEnterpriseScimCreate => {
                self.action(Action::CloudEnterpriseScimCreate, window, cx)
            }
            PanelAction::CloudEnterpriseScimRevoke => {
                self.action(Action::CloudEnterpriseScimRevoke, window, cx)
            }
            PanelAction::CloudEnterpriseToggleRequireSso => {
                self.action(Action::CloudEnterpriseToggleRequireSso, window, cx)
            }
            PanelAction::CloudEnterpriseToggleRequire2fa => {
                self.action(Action::CloudEnterpriseToggleRequire2fa, window, cx)
            }
            PanelAction::CloudEnterpriseToggleRequireE2ee => {
                self.action(Action::CloudEnterpriseToggleRequireE2ee, window, cx)
            }
            PanelAction::CloudEnterpriseAuditPrune => {
                self.action(Action::CloudEnterpriseAuditPrune, window, cx)
            }
            PanelAction::CloudHostedAiRefresh => {
                self.action(Action::CloudHostedAiRefresh, window, cx)
            }
            PanelAction::CloudHostedAiCycleTeam => {
                self.action(Action::CloudHostedAiCycleTeam, window, cx)
            }
            PanelAction::CloudHostedAiCycleModel => {
                self.action(Action::CloudHostedAiCycleModel, window, cx)
            }
            PanelAction::CloudHostedAiSendPrompt => {
                self.action(Action::CloudHostedAiSendPrompt, window, cx)
            }
            PanelAction::CloudHostedAiCopyReply => {
                self.action(Action::CloudHostedAiCopyReply, window, cx)
            }
            PanelAction::StoreRefresh => self.action(Action::StoreRefresh, window, cx),
            PanelAction::StoreCopyDigest => self.action(Action::StoreCopyDigest, window, cx),
            PanelAction::StoreCopyPublisher => self.action(Action::StoreCopyPublisher, window, cx),
            PanelAction::AppCopyPath => self.action(Action::AppCopyPath, window, cx),
            PanelAction::AppQuit => self.action(Action::AppQuit, window, cx),
            PanelAction::AppForceQuit => self.action(Action::AppForceQuit, window, cx),
            PanelAction::FileBrowseFolder => self.action(Action::FileBrowseFolder, window, cx),
            PanelAction::FileParentFolder => self.action(Action::FileParentFolder, window, cx),
            PanelAction::FileCycleSort => self.action(Action::FileCycleSort, window, cx),
            PanelAction::ClipboardCaptureCurrent => {
                self.action(Action::ClipboardCaptureCurrent, window, cx)
            }
            PanelAction::ClipboardQueueToggle => {
                self.action(Action::ClipboardQueueToggle, window, cx)
            }
            PanelAction::ClipboardCopyNextQueued => {
                self.action(Action::ClipboardCopyNextQueued, window, cx)
            }
            PanelAction::ClipboardClearQueue => {
                self.action(Action::ClipboardClearQueue, window, cx)
            }
            PanelAction::ProcessQuit => self.action(Action::ProcessQuit, window, cx),
            PanelAction::ProcessForceQuit => self.action(Action::ProcessForceQuit, window, cx),
            PanelAction::ProcessRefresh => self.action(Action::ProcessRefresh, window, cx),
            PanelAction::CalculatorCopyEquation => {
                self.action(Action::CalculatorCopyEquation, window, cx)
            }
            PanelAction::CalculatorPin => self.action(Action::CalculatorPin, window, cx),
            PanelAction::CalculatorDeleteUnpinned => {
                self.action(Action::CalculatorDeleteUnpinned, window, cx)
            }
        }
    }

    fn focus_cloud_mode(&self, window: &mut Window, cx: &Context<Self>) {
        let Some(dlg) = &self.cloud_dialog else {
            return;
        };
        match dlg.mode {
            CloudDialogMode::Overview | CloudDialogMode::ConfirmWipe => {}
            CloudDialogMode::Url => window.focus(&dlg.url_input.focus_handle(cx)),
            CloudDialogMode::PasswordLogin => window.focus(&dlg.email_input.focus_handle(cx)),
            CloudDialogMode::OidcSso | CloudDialogMode::SamlSso => {
                window.focus(&dlg.team_input.focus_handle(cx))
            }
            CloudDialogMode::ImportKey => window.focus(&dlg.recovery_input.focus_handle(cx)),
            CloudDialogMode::TotpManage => window.focus(&dlg.totp_input.focus_handle(cx)),
        }
    }

    fn spawn_cloud_sso_login(&mut self, use_saml: bool, cx: &mut Context<Self>) -> Result<()> {
        let Some(dlg) = &self.cloud_dialog else {
            return Ok(());
        };
        let team_id = dlg.team_input.read(cx).text().trim().to_owned();
        let dir = data_dir()?;
        let base = xcast_core::cloud_sync::resolve_sync_url(&dir)?;
        let db_path = default_db_path();
        let url_display = base.as_str().trim_end_matches('/').to_owned();
        let redirect_uri = env_sso_redirect_uri();
        self.spawn_cloud_op(cx, move || {
            let open_browser = |auth_url: &str| -> Result<()> {
                if !xcast_core::cloud_sync::write_test_auth_url_if_configured(auth_url)? {
                    xcast_launcher::platform_ops::open_web_url(auth_url)?;
                }
                Ok(())
            };
            if use_saml {
                xcast_core::cloud_sync::login_with_saml_loopback(
                    &dir,
                    &base,
                    &team_id,
                    redirect_uri.as_deref(),
                    open_browser,
                )?;
            } else {
                xcast_core::cloud_sync::login_with_oidc_loopback(
                    &dir,
                    &base,
                    &team_id,
                    redirect_uri.as_deref(),
                    open_browser,
                )?;
            }
            let token = xcast_core::cloud_sync::load_session_token(&dir, &base)?;
            let store = Store::open(&db_path)?;
            let st = xcast_core::cloud_sync::encryption_status(&dir, &store, &base, &token)?;
            Ok(CloudOpOutcome::Status {
                message: i18n::text("Signed in via SSO successfully"),
                url: url_display,
                signed_in: true,
                key_id: st.key_id,
                key_verified: Some(st.key_verified),
            })
        })
    }

    fn spawn_cloud_op(
        &mut self,
        cx: &mut Context<Self>,
        work: impl FnOnce() -> Result<CloudOpOutcome> + Send + 'static,
    ) -> Result<()> {
        if self.cloud_op_rx.is_some() || self.sync_rx.is_some() {
            if let Some(dlg) = &mut self.cloud_dialog {
                dlg.status_note = i18n::text("A cloud operation is already running");
            }
            self.status = i18n::text("A cloud operation is already running");
            cx.notify();
            return Ok(());
        }
        let (tx, rx) = std::sync::mpsc::channel();
        self.cloud_op_rx = Some(rx);
        if let Some(dlg) = &mut self.cloud_dialog {
            dlg.pending = true;
            dlg.status_note = i18n::text("Working…");
        }
        cx.notify();
        std::thread::spawn(move || {
            let _ = tx.send(work());
        });
        Ok(())
    }

    fn open_cloud_dialog(&mut self, cx: &mut Context<Self>) -> Result<()> {
        let dir = data_dir()?;
        let settings = xcast_core::cloud_sync::load_cloud_settings(&dir);
        let resolved = xcast_core::cloud_sync::resolve_sync_url(&dir);
        let url_str = resolved
            .as_ref()
            .map(|u| u.as_str().trim_end_matches('/').to_owned())
            .unwrap_or_else(|_| settings.url.clone());
        let signed_in = xcast_core::cloud_sync::has_saved_session(&dir, resolved.as_ref().ok());
        let background_sync = self.store.sync_enabled().unwrap_or(false);
        let key_id = self.store.encryption_key_id().unwrap_or(None);

        let url_input = cx.new(|cx| {
            let mut input = TextInput::new(cx);
            input.set_text(&url_str, cx);
            input.set_placeholder("https://cloud.example (or http://127.0.0.1:8787)", cx);
            input
        });
        let email_input = cx.new(|cx| {
            let mut input = TextInput::new(cx);
            input.set_placeholder(&i18n::text("Email"), cx);
            input
        });
        let password_input = cx.new(|cx| {
            let mut input = TextInput::new(cx);
            input.set_masked(true, cx);
            input.set_placeholder(&i18n::text("Password"), cx);
            input
        });
        let totp_input = cx.new(|cx| {
            let mut input = TextInput::new(cx);
            input.set_placeholder(&i18n::text("2FA Code (optional)"), cx);
            input
        });
        let team_input = cx.new(|cx| {
            let mut input = TextInput::new(cx);
            input.set_placeholder("Team UUID (for OIDC / SAML SSO)", cx);
            input
        });
        let recovery_input = cx.new(|cx| {
            let mut input = TextInput::new(cx);
            input.set_masked(true, cx);
            input.set_placeholder(&i18n::text("Base64 recovery key"), cx);
            input
        });

        self.cloud_dialog = Some(CloudAccountDialog {
            mode: CloudDialogMode::Overview,
            url_input,
            email_input,
            password_input,
            totp_input,
            team_input,
            recovery_input,
            cloud_url: url_str,
            signed_in,
            background_sync,
            key_id: key_id.clone(),
            key_verified: None,
            totp_setup: None,
            status_note: if signed_in {
                i18n::text("Signed in; checking encryption state…")
            } else {
                i18n::text("Local account-free mode active")
            },
            pending: false,
        });
        if let (Ok(base), true) = (resolved, signed_in) {
            if let Ok(token) = xcast_core::cloud_sync::load_session_token(&dir, &base) {
                let db_path = default_db_path();
                let url_display = base.as_str().trim_end_matches('/').to_owned();
                let _ = self.spawn_cloud_op(cx, move || {
                    let store = Store::open(&db_path)?;
                    let st = xcast_core::cloud_sync::encryption_status(&dir, &store, &base, &token)?;
                    Ok(CloudOpOutcome::Status {
                        message: i18n::text("Cloud status up to date"),
                        url: url_display,
                        signed_in: true,
                        key_id: st.key_id,
                        key_verified: Some(st.key_verified),
                    })
                });
            }
        }
        cx.notify();
        Ok(())
    }

    fn spawn_cloud_sync(&mut self, manual: bool, cx: &mut Context<Self>) -> Result<()> {
        if self.sync_rx.is_some() {
            if manual {
                self.status = i18n::text("Cloud sync is already running");
                cx.notify();
            }
            return Ok(());
        }
        let dir = data_dir()?;
        let base = match xcast_core::cloud_sync::resolve_sync_url(&dir) {
            Ok(url) => url,
            Err(err) => {
                if manual {
                    return Err(err);
                }
                return Ok(());
            }
        };
        let token = match xcast_core::cloud_sync::load_session_token(&dir, &base) {
            Ok(tok) => tok,
            Err(err) => {
                if manual {
                    return Err(err);
                }
                return Ok(());
            }
        };
        let categories = xcast_core::SyncCategorySettings::load_from(&dir.join("sync-categories.json"))?;
        let db_path = default_db_path();
        let (tx, rx) = std::sync::mpsc::channel();
        self.sync_rx = Some(rx);
        self.sync_last_run = Instant::now();
        if manual {
            self.status = i18n::text("Synchronizing cloud data…");
            cx.notify();
        }
        std::thread::spawn(move || {
            let res = Store::open(&db_path).and_then(|store| {
                xcast_core::cloud_sync::run_sync(&dir, &store, &base, &token, &categories)
            });
            let _ = tx.send(res);
        });
        Ok(())
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        if let Some(subview) = self.subview.clone() {
            let query = self.input.read(cx).text().to_owned();
            let ql = query.trim().to_lowercase();
            match subview {
                SubView::CalculatorHistory => {
                    match self.store.search_calculator_history(&query) {
                        Ok(records) => {
                            self.calculator_pinned_ids = records
                                .iter()
                                .filter(|rec| rec.pinned)
                                .map(|rec| rec.entry.id.clone())
                                .collect();
                            self.results = records
                                .into_iter()
                                .map(|mut rec| {
                                    if rec.pinned {
                                        rec.entry.title = format!("★ {}", rec.entry.title);
                                    }
                                    rec.entry
                                })
                                .collect();
                        }
                        Err(error) => {
                            self.calculator_pinned_ids.clear();
                            self.results.clear();
                            self.status = error.to_string();
                        }
                    }
                }
                SubView::ClipboardHistory { filter } => {
                    let need_query = should_reload_clipboard_cache(
                        self.clipboard_cache_dirty,
                        self.clipboard_cache_key.as_ref(),
                        &query,
                        filter,
                    );
                    if need_query {
                        match self
                            .store
                            .clipboard_history_summaries_filtered(&query, filter, 150)
                        {
                            Ok(items) => {
                                let pending_checks: Vec<(String, Vec<PathBuf>)> = items
                                    .iter()
                                    .filter(|item| {
                                        item.is_file()
                                            && !self.clipboard_file_status.contains_key(&item.id)
                                            && !self.clipboard_file_inflight_ids.contains(&item.id)
                                    })
                                    .take(MAX_CLIPBOARD_FILE_CHECKS)
                                    .filter_map(|item| {
                                        let paths = clipboard_item_paths(item);
                                        (!paths.is_empty()).then(|| (item.id.clone(), paths))
                                    })
                                    .collect();
                                self.clipboard_cache = items;
                                self.clipboard_cache_key = Some((query.clone(), filter));
                                self.clipboard_cache_dirty = false;
                                self.clipboard_rows_dirty = true;
                                self.clipboard_selected_preview = None;
                                if !pending_checks.is_empty() {
                                    let requested_ids: Vec<String> = pending_checks
                                        .iter()
                                        .map(|(id, _)| id.clone())
                                        .collect();
                                    for id in &requested_ids {
                                        self.clipboard_file_inflight_ids.insert(id.clone());
                                    }
                                    if self.clipboard_file_check_tx.is_none()
                                        || self.clipboard_file_check_rx.is_none()
                                    {
                                        let (tx, rx) = std::sync::mpsc::channel();
                                        self.clipboard_file_check_tx = Some(tx);
                                        self.clipboard_file_check_rx = Some(rx);
                                    }
                                    if let Some(tx) = self.clipboard_file_check_tx.clone() {
                                        let gen = self.clipboard_file_check_gen;
                                        cx.background_executor()
                                            .spawn(async move {
                                                let checked = check_clipboard_file_batch(
                                                    pending_checks,
                                                    CLIPBOARD_FILE_CHECK_BUDGET,
                                                );
                                                let _ = tx.send((gen, requested_ids, checked));
                                            })
                                            .detach();
                                    }
                                }
                            }
                            Err(error) => {
                                self.clipboard_cache.clear();
                                self.clipboard_cache_key = None;
                                self.clipboard_cache_dirty = true;
                                self.clipboard_rows_dirty = false;
                                self.clipboard_selected_preview = None;
                                self.results.clear();
                                self.status = error.to_string();
                            }
                        }
                    }
                    if self.clipboard_rows_dirty {
                        let queue = &self.clipboard_queue;
                        let file_status = &self.clipboard_file_status;
                        self.results = self
                            .clipboard_cache
                            .iter()
                            .map(|item| {
                                let mut row = clipboard_entry_row_with_availability(
                                    item,
                                    file_status.get(&item.id).copied(),
                                );
                                if let Some(pos) = queue.iter().position(|id| id == &item.id) {
                                    row.subtitle =
                                        format!("[Q#{}] {}", pos + 1, row.subtitle);
                                }
                                row
                            })
                            .collect();
                        self.clipboard_rows_dirty = false;
                    }
                }
                SubView::FileSearch => {
                    let files = match &self.file_browse_dir {
                        Some(dir) => xcast_launcher::platform_ops::list_directory_entries(
                            dir,
                            &query,
                            self.file_sort,
                            150,
                        )
                        .unwrap_or_default(),
                        None => xcast_launcher::platform_ops::search_files_in_roots_sorted(
                            &xcast_launcher::platform_ops::default_file_search_roots(),
                            &query,
                            self.file_sort,
                            100,
                        ),
                    };
                    self.results = files
                        .iter()
                        .map(|f| Entry {
                            id: format!("file:{}", f.path.display()),
                            kind: EntryKind::Command,
                            title: f.name.clone(),
                            subtitle: format!(
                                "{} · {}",
                                i18n::text(if f.is_dir { "Folder" } else { "File" }),
                                f.parent
                            ),
                            target: f.path.to_string_lossy().into_owned(),
                        })
                        .collect();
                    self.file_search_results = files;
                    self.sync_selected_file_preview();
                }
                SubView::Processes => {
                    if self.process_cache.is_empty() {
                        match xcast_launcher::platform_ops::list_processes() {
                            Ok(procs) => self.process_cache = procs,
                            Err(error) => self.status = error.to_string(),
                        }
                    }
                    self.results = self
                        .process_cache
                        .iter()
                        .filter(|proc| {
                            ql.is_empty()
                                || proc.name.to_lowercase().contains(&ql)
                                || proc.command.to_lowercase().contains(&ql)
                                || proc.pid.to_string().contains(&ql)
                        })
                        .map(|proc| Entry {
                            id: format!("proc:{}", proc.pid),
                            kind: EntryKind::Command,
                            title: proc.name.clone(),
                            subtitle: format!(
                                "PID {} · CPU {:.1}% · {:.1} MB · {}",
                                proc.pid,
                                proc.cpu_percent,
                                proc.rss_kib as f64 / 1024.0,
                                proc.command
                            ),
                            target: proc.pid.to_string(),
                        })
                        .collect();
                }
                SubView::Games => {
                    let catalog = self
                        .games_cache
                        .get_or_insert_with(xcast_core::games::discover_games);
                    let games = xcast_core::games::filter_games(catalog, &query);
                    self.results = games.iter().map(|g| game_entry_row(g)).collect();
                    if self.results.is_empty() && !catalog.unavailable_libraries.is_empty() {
                        self.status = format!(
                            "{}: {}",
                            i18n::text("Unavailable library drives"),
                            catalog
                                .unavailable_libraries
                                .iter()
                                .map(|l| l.path.display().to_string())
                                .collect::<Vec<_>>()
                                .join(", ")
                        );
                    }
                }
                SubView::SystemCommands => {
                    self.results = xcast_launcher::platform_ops::system_commands()
                        .into_iter()
                        .filter(|cmd| {
                            ql.is_empty()
                                || cmd.title.to_lowercase().contains(&ql)
                                || cmd.subtitle.to_lowercase().contains(&ql)
                        })
                        .map(|cmd| Entry {
                            id: format!("sys:{}", cmd.id),
                            kind: EntryKind::Command,
                            title: i18n::text(cmd.title),
                            subtitle: format!(
                                "{} · {}",
                                i18n::text(cmd.subtitle),
                                cmd.capability_note
                            ),
                            target: cmd.id.into(),
                        })
                        .collect();
                }
                SubView::Preferences => {
                    let autostart_state = if self.lifecycle.autostart {
                        "Enabled"
                    } else {
                        "Disabled"
                    };
                    let close_state = if self.lifecycle.close_to_background {
                        "Close to tray / background"
                    } else {
                        "Quit when closed"
                    };
                    let online_calc_state = if self.online_calc_settings.enabled {
                        if self.online_calc_settings.enable_stock_quotes {
                            "Enabled (opt-in · BYO Stocks on)"
                        } else {
                            "Enabled (opt-in)"
                        }
                    } else {
                        "Off (local only)"
                    };
                    let region_summary = format_region_summary(&self.general_settings);
                    let rows = vec![
                        (
                            "pref:language",
                            "Language",
                            format!("Current: {} · Ctrl+Shift+L", i18n::preference()),
                        ),
                        (
                            "pref:region",
                            "Region",
                            region_summary,
                        ),
                        (
                            "pref:extensions",
                            "Extensions & Commands",
                            i18n::text("Enable or disable individual commands or entire extensions"),
                        ),
                        (
                            "pref:appearance",
                            "Appearance",
                            format!("{} · Ctrl+T", i18n::text("Cycle System / Dark / Light")),
                        ),
                        (
                            "pref:themes",
                            "Appearance & Themes",
                            i18n::text("Apply built-in color presets and light/dark themes"),
                        ),
                        (
                            "pref:autostart",
                            "Start at Login",
                            i18n::text(autostart_state),
                        ),
                        (
                            "pref:background",
                            "Close Window to Background",
                            i18n::text(close_state),
                        ),
                        (
                            "pref:online-calc",
                            "Online Calculator Settings",
                            i18n::text(online_calc_state),
                        ),
                        (
                            "pref:fallback-commands",
                            "Fallback Commands",
                            i18n::text(if self.fallback_config.enabled {
                                "Enabled for unmatched Root Search queries"
                            } else {
                                "Disabled"
                            }),
                        ),
                        (
                            "pref:backup-schedule",
                            "Scheduled Local Backups",
                            i18n::text("Configure automatic daily or weekly local JSON backups"),
                        ),
                        (
                            "pref:sync-categories",
                            "Sync Categories",
                            i18n::text("Choose which categories participate in opt-in cloud sync"),
                        ),
                        (
                            "pref:cloud-sync",
                            "Cloud Account & Sync",
                            i18n::text("Configure cloud URL, sign in, and manage E2EE recovery keys"),
                        ),
                    ];
                    self.results = rows
                        .into_iter()
                        .filter_map(|(id, title, subtitle)| {
                            let localized = i18n::text(title);
                            if ql.is_empty()
                                || title.to_lowercase().contains(&ql)
                                || localized.to_lowercase().contains(&ql)
                                || subtitle.to_lowercase().contains(&ql)
                            {
                                Some(Entry {
                                    id: id.into(),
                                    kind: EntryKind::Command,
                                    title: localized,
                                    subtitle,
                                    target: String::new(),
                                })
                            } else {
                                None
                            }
                        })
                        .collect();
                }
                SubView::Themes => {
                    let active_name = theme::CustomTheme::load_active().map(|t| t.name);
                    let mut rows: Vec<Entry> = theme::CustomTheme::presets()
                        .into_iter()
                        .filter(|p| ql.is_empty() || p.name.to_lowercase().contains(&ql))
                        .map(|p| {
                            let mark = if active_name.as_deref() == Some(p.name.as_str()) {
                                "✓ "
                            } else {
                                ""
                            };
                            Entry {
                                id: format!("theme-preset:{}", p.name),
                                kind: EntryKind::Command,
                                title: format!("{mark}{}", p.name),
                                subtitle: i18n::text(if p.dark {
                                    "Dark preset"
                                } else {
                                    "Light preset"
                                }),
                                target: p.name,
                            }
                        })
                        .collect();
                    rows.push(Entry {
                        id: "theme-reset".into(),
                        kind: EntryKind::Command,
                        title: i18n::text("Reset Custom Theme"),
                        subtitle: i18n::text("Revert to default system light/dark palette"),
                        target: String::new(),
                    });
                    self.results = rows;
                }
                SubView::TagBrowser { selected_tag } => {
                    let tag_map = self.store.all_content_tags().unwrap_or_default();
                    if let Some(tag) = selected_tag {
                        self.results = self
                            .store
                            .list()
                            .unwrap_or_default()
                            .into_iter()
                            .filter(|e| {
                                tag_map
                                    .get(&e.id)
                                    .is_some_and(|tags| tags.iter().any(|t| t == &tag))
                                    && (ql.is_empty() || e.title.to_lowercase().contains(&ql))
                            })
                            .collect();
                    } else {
                        let mut counts = std::collections::BTreeMap::<String, usize>::new();
                        for tags in tag_map.values() {
                            for tag in tags {
                                *counts.entry(tag.clone()).or_default() += 1;
                            }
                        }
                        self.results = counts
                            .into_iter()
                            .filter(|(tag, _)| ql.is_empty() || tag.to_lowercase().contains(&ql))
                            .map(|(tag, count)| Entry {
                                id: format!("tag:{tag}"),
                                kind: EntryKind::Command,
                                title: format!("#{tag}"),
                                subtitle: format!("{count} {}", i18n::text("items")),
                                target: tag,
                            })
                            .collect();
                    }
                }
                SubView::Focus => {
                    let now = xcast_core::focus::unix_now();
                    let mut rows = Vec::new();
                    if let Some(session) = &self.focus_session {
                        let rem = session.remaining_secs(now);
                        let state = i18n::text(if session.is_paused() {
                            "Paused"
                        } else {
                            "Running"
                        });
                        rows.push(Entry {
                            id: "focus:toggle".into(),
                            kind: EntryKind::Command,
                            title: format!(
                                "{} · {state} · {}m {:02}s",
                                session.goal,
                                rem / 60,
                                rem % 60
                            ),
                            subtitle: i18n::text("Enter to Pause/Resume"),
                            target: String::new(),
                        });
                        rows.push(Entry {
                            id: "focus:extend".into(),
                            kind: EntryKind::Command,
                            title: i18n::text("+15 Minutes"),
                            subtitle: i18n::text("Extend active Focus session"),
                            target: String::new(),
                        });
                        rows.push(Entry {
                            id: "focus:stop".into(),
                            kind: EntryKind::Command,
                            title: i18n::text("Stop Focus Session"),
                            subtitle: i18n::text("End Focus session early and record history"),
                            target: String::new(),
                        });
                    } else {
                        for (mins, label) in [
                            (25u64, "Start 25m Focus"),
                            (45u64, "Start 45m Deep Work"),
                            (60u64, "Start 60m Focus"),
                        ] {
                            rows.push(Entry {
                                id: format!("focus:start:{mins}"),
                                kind: EntryKind::Command,
                                title: i18n::text(label),
                                subtitle: i18n::text("Sleep-aware local Focus session timer"),
                                target: mins.to_string(),
                            });
                        }
                    }
                    for hist in xcast_core::focus::load_history(&xcast_core::focus::history_path())
                        .unwrap_or_default()
                        .into_iter()
                        .take(5)
                    {
                        rows.push(Entry {
                            id: format!("focus:hist:{}", hist.started_at_unix),
                            kind: EntryKind::Command,
                            title: format!(
                                "{} ({})",
                                hist.goal,
                                if hist.completed { "✓" } else { "■" }
                            ),
                            subtitle: format!("{}m", hist.actual_secs / 60),
                            target: String::new(),
                        });
                    }
                    self.results = rows;
                }
                SubView::QuicklinkLibrary => {
                    self.results = xcast_core::quicklink_library::search_presets(&query)
                        .into_iter()
                        .map(|preset| Entry {
                            id: preset.id.to_owned(),
                            kind: EntryKind::Command,
                            title: preset.title.to_owned(),
                            subtitle: format!("{} · {}", preset.category, preset.subtitle),
                            target: preset.target.to_owned(),
                        })
                        .collect();
                }
                SubView::WindowSwitcher => {
                    match xcast_launcher::platform_ops::list_windows_and_desktops() {
                        Ok((windows, _)) => {
                            let filtered: Vec<_> = windows
                                .into_iter()
                                .filter(|w| !xcast_launcher::platform_ops::is_xcast_window(w))
                                .filter(|w| {
                                    ql.is_empty()
                                        || w.title.to_lowercase().contains(&ql)
                                        || w.app_name.to_lowercase().contains(&ql)
                                        || w.bundle_id.to_lowercase().contains(&ql)
                                })
                                .collect();
                            self.results = filtered
                                .iter()
                                .map(|w| {
                                    let active_mark = if w.active { "● " } else { "" };
                                    Entry {
                                        id: format!("winswitch:{}", w.id),
                                        kind: EntryKind::Command,
                                        title: format!("{active_mark}{} — {}", w.app_name, w.title),
                                        subtitle: w
                                            .bounds
                                            .map(|b| {
                                                format!(
                                                    "{}x{} @ ({},{})",
                                                    b.width as i64,
                                                    b.height as i64,
                                                    b.x as i64,
                                                    b.y as i64
                                                )
                                            })
                                            .unwrap_or_else(|| w.desktop_id.clone()),
                                        target: w.id.clone(),
                                    }
                                })
                                .collect();
                            self.window_cache = filtered;
                        }
                        Err(error) => {
                            self.window_cache.clear();
                            self.status = error.to_string();
                            self.results = vec![Entry {
                                id: "win:capability".into(),
                                kind: EntryKind::Command,
                                title: i18n::text("Window Switcher Unavailable on This Backend"),
                                subtitle: xcast_launcher::platform_ops::window_management_capability_note()
                                    .to_owned(),
                                target: String::new(),
                            }];
                        }
                    }
                }
                SubView::WindowLayouts => {
                    let layouts = xcast_core::window_layouts::load_layouts_from(
                        &xcast_core::window_layouts::layouts_path(),
                    )
                    .unwrap_or_default();
                    let filtered: Vec<_> = layouts
                        .into_iter()
                        .filter(|l| ql.is_empty() || l.name.to_lowercase().contains(&ql))
                        .collect();
                    let mut rows = vec![Entry {
                        id: "layout:capture".into(),
                        kind: EntryKind::Command,
                        title: i18n::text("Capture Current Window Layout"),
                        subtitle: i18n::text("Save open window positions into a reusable workspace layout"),
                        target: String::new(),
                    }];
                    rows.extend(filtered.iter().map(|l| Entry {
                        id: format!("layout:apply:{}", l.id),
                        kind: EntryKind::Command,
                        title: l.name.clone(),
                        subtitle: format!("{} {}", l.slots.len(), i18n::text("windows")),
                        target: l.id.clone(),
                    }));
                    self.layout_cache = filtered;
                    self.results = rows;
                }
                SubView::TileAppWindows => {
                    let layouts = xcast_launcher::window_tiling::filter_tile_layouts(&query);
                    let target_app = self
                        .tile_picker
                        .target_app
                        .clone()
                        .unwrap_or(xcast_core::window_layouts::AppMatch::ActiveApp);
                    let mut rows: Vec<Entry> = layouts
                        .iter()
                        .map(|&layout| {
                            let subtitle = if !self.window_all_cache.is_empty()
                                && !self.desktop_cache.is_empty()
                            {
                                match xcast_core::window_layouts::plan_app_window_tiling(
                                    &self.window_all_cache,
                                    &self.desktop_cache,
                                    &target_app,
                                    self.tile_picker.target_desktop_id.as_deref(),
                                    self.tile_picker.scope,
                                    layout,
                                    self.window_gaps,
                                ) {
                                    Ok(plan) => {
                                        let count = plan.assignments.len();
                                        let auto_dims = if layout
                                            == xcast_core::window_layouts::AppTileLayout::AutoGrid
                                        {
                                            let (cols, rows) =
                                                xcast_core::window_layouts::auto_grid_dimensions(
                                                    count,
                                                );
                                            format!(" → {cols}×{rows}")
                                        } else {
                                            String::new()
                                        };
                                        let wrapped_note = if plan.wrapped_count > 0 {
                                            format!(
                                                " · {} {}",
                                                plan.wrapped_count,
                                                i18n::text("wrapped")
                                            )
                                        } else {
                                            String::new()
                                        };
                                        format!(
                                            "{count} {}{auto_dims}{wrapped_note} · {}",
                                            i18n::text("windows"),
                                            layout.subtitle()
                                        )
                                    }
                                    Err(_) => layout.subtitle(),
                                }
                            } else {
                                layout.subtitle()
                            };
                            Entry {
                                id: format!("tile:layout:{}", layout.id()),
                                kind: EntryKind::Command,
                                title: layout.title(),
                                subtitle,
                                target: layout.id(),
                            }
                        })
                        .collect();

                    let show_restore =
                        xcast_launcher::window_tiling::should_show_restore_batch_row(
                            &query,
                            self.window_undo.batch_count(),
                        );
                    if show_restore {
                        let subtitle = self
                            .window_undo
                            .peek_batch()
                            .map(|batch| {
                                format!(
                                    "{} · {} {}",
                                    batch.label,
                                    batch.entries.len(),
                                    i18n::text("windows")
                                )
                            })
                            .unwrap_or_else(|| {
                                i18n::text("Undo the most recent same-app window tiling batch")
                            });
                        rows.push(Entry {
                            id: "tile:restore-batch".into(),
                            kind: EntryKind::Command,
                            title: i18n::text("Restore Last Tiled Windows"),
                            subtitle,
                            target: String::new(),
                        });
                    }
                    self.tile_picker.layouts = layouts;
                    self.results = rows;
                }
                SubView::PositionWindow => {
                    let family = self
                        .position_picker
                        .family_index
                        .checked_sub(1)
                        .and_then(|idx| {
                            xcast_launcher::window_tiling::GRID_POSITION_FAMILIES
                                .get(idx)
                                .copied()
                        });
                    let slots =
                        xcast_launcher::window_tiling::filter_grid_position_slots(&query, family);
                    let rows: Vec<Entry> = slots
                        .iter()
                        .map(|slot| Entry {
                            id: format!("poscell:{}", slot.id),
                            kind: EntryKind::Command,
                            title: slot.label.clone(),
                            subtitle: format!(
                                "{} · {}×{} · R{}C{} (#{})",
                                slot.layout.title(),
                                slot.cell.cols,
                                slot.cell.rows,
                                slot.cell.row + 1,
                                slot.cell.col + 1,
                                slot.index + 1,
                            ),
                            target: slot.id.clone(),
                        })
                        .collect();
                    self.position_picker.slots = slots;
                    self.results = rows;
                }
                SubView::AutoQuit => {
                    let mut rows = vec![Entry {
                        id: "autoquit:add-sample".into(),
                        kind: EntryKind::Command,
                        title: i18n::text("Add Auto Quit Rule From Query"),
                        subtitle: i18n::text("Type app name/ID in search box (e.g. slack) and press Enter (default 15m)"),
                        target: query.trim().to_owned(),
                    }];
                    for rule in &self.auto_quit_config.rules {
                        if ql.is_empty()
                            || rule.app_name.to_lowercase().contains(&ql)
                            || rule.app_id.to_lowercase().contains(&ql)
                        {
                            rows.push(Entry {
                                id: format!("autoquit:toggle:{}", rule.app_id),
                                kind: EntryKind::Command,
                                title: format!(
                                    "[{}] {} ({}m)",
                                    if rule.enabled { "On" } else { "Off" },
                                    rule.app_name,
                                    rule.idle_minutes
                                ),
                                subtitle: rule.app_id.clone(),
                                target: rule.app_id.clone(),
                            });
                        }
                    }
                    self.results = rows;
                }
                SubView::FallbackCommands => {
                    let mut rows = vec![Entry {
                        id: "fallback:__global__".into(),
                        kind: EntryKind::Command,
                        title: i18n::text(if self.fallback_config.enabled {
                            "Fallback Commands: Enabled"
                        } else {
                            "Fallback Commands: Disabled"
                        }),
                        subtitle: i18n::text("Show web search fallbacks on unmatched Root Search queries"),
                        target: String::new(),
                    }];
                    for cmd in &self.fallback_config.commands {
                        if ql.is_empty()
                            || cmd.title.to_lowercase().contains(&ql)
                            || cmd.url_template.to_lowercase().contains(&ql)
                        {
                            rows.push(Entry {
                                id: format!("fallback:cmd:{}", cmd.id),
                                kind: EntryKind::Command,
                                title: format!(
                                    "[{}] {}",
                                    if cmd.enabled { "On" } else { "Off" },
                                    i18n::text(&cmd.title)
                                ),
                                subtitle: cmd.url_template.clone(),
                                target: cmd.id.clone(),
                            });
                        }
                    }
                    self.results = rows;
                }
                SubView::Region => {
                    let active_code = self.general_settings.region.as_deref();
                    let mut rows = Vec::new();
                    let sys_defaults = xcast_core::region_defaults(None);
                    let sys_subtitle = format!(
                        "{} · {} · {}",
                        if sys_defaults.day_first { "DD/MM/YYYY" } else { "MM/DD/YYYY" },
                        if sys_defaults.metric { "Metric" } else { "Imperial" },
                        sys_defaults.currency
                    );
                    if ql.is_empty()
                        || "system default auto".contains(&ql)
                        || sys_subtitle.to_lowercase().contains(&ql)
                    {
                        rows.push(Entry {
                            id: "region:system".into(),
                            kind: EntryKind::Command,
                            title: format!(
                                "{}{}",
                                if active_code.is_none() { "[Active] " } else { "" },
                                i18n::text("System Default (Auto)")
                            ),
                            subtitle: sys_subtitle,
                            target: String::new(),
                        });
                    }
                    for opt in xcast_core::SUPPORTED_REGIONS {
                        let subtitle = format!(
                            "{} · {} · {}",
                            if opt.defaults.day_first { "DD/MM/YYYY" } else { "MM/DD/YYYY" },
                            if opt.defaults.metric { "Metric" } else { "Imperial" },
                            opt.defaults.currency
                        );
                        if ql.is_empty()
                            || opt.code.to_lowercase().contains(&ql)
                            || opt.name.to_lowercase().contains(&ql)
                            || opt.defaults.currency.to_lowercase().contains(&ql)
                            || subtitle.to_lowercase().contains(&ql)
                        {
                            let is_active = active_code == Some(opt.code);
                            rows.push(Entry {
                                id: format!("region:{}", opt.code),
                                kind: EntryKind::Command,
                                title: format!(
                                    "{}{} ({})",
                                    if is_active { "[Active] " } else { "" },
                                    opt.name,
                                    opt.code
                                ),
                                subtitle,
                                target: opt.code.to_owned(),
                            });
                        }
                    }
                    self.results = rows;
                }
                SubView::OnlineCalculator => {
                    let stock_endpoint_summary =
                        format_stock_endpoint_summary(&self.online_calc_settings);
                    self.results = vec![
                        Entry {
                            id: "ocalc:toggle".into(),
                            kind: EntryKind::Command,
                            title: format!(
                                "{}: {}",
                                i18n::text("Online Calculator"),
                                i18n::text(if self.online_calc_settings.enabled {
                                    "Enabled (Opted In)"
                                } else {
                                    "Disabled (Offline Only)"
                                })
                            ),
                            subtitle: i18n::text("Off by default. Enabling sends typed = weather/distance/flight/stock queries to configured HTTPS endpoints"),
                            target: String::new(),
                        },
                        Entry {
                            id: "ocalc:metric".into(),
                            kind: EntryKind::Command,
                            title: format!(
                                "{}: {}",
                                i18n::text("Units"),
                                i18n::text(if self.online_calc_settings.metric {
                                    "Metric (°C, km)"
                                } else {
                                    "Imperial (°F, mi)"
                                })
                            ),
                            subtitle: i18n::text("Toggle metric vs imperial units for online weather and distance"),
                            target: String::new(),
                        },
                        Entry {
                            id: "ocalc:stocks-toggle".into(),
                            kind: EntryKind::Command,
                            title: format!(
                                "{}: {}",
                                i18n::text("BYO Stock Quotes"),
                                i18n::text(if self.online_calc_settings.enable_stock_quotes {
                                    "Enabled (Opted In)"
                                } else {
                                    "Disabled (Off by Default)"
                                })
                            ),
                            subtitle: i18n::text("Opt-in only for explicit $TICKER / stock queries (e.g. 25 $AAPL); requires Online Calculator enabled + BYO HTTPS endpoint"),
                            target: String::new(),
                        },
                        Entry {
                            id: "ocalc:stocks-config".into(),
                            kind: EntryKind::Command,
                            title: i18n::text("Configure BYO Stock Quote Endpoint & API Key…"),
                            subtitle: stock_endpoint_summary,
                            target: String::new(),
                        },
                    ];
                }
                SubView::Extensions { selected_extension } => {
                    let groups = self.collect_extension_groups();
                    let prefs = self.store.launcher_preferences().unwrap_or_default();
                    let mut rows = Vec::new();
                    if let Some(ext_id) = selected_extension {
                        if let Some(group) = groups.iter().find(|g| g.id == ext_id) {
                            let (enabled_count, total_count) =
                                extension_group_counts(group, &prefs);
                            rows.push(Entry {
                                id: format!("ext:toggle-all:{}", group.id),
                                kind: EntryKind::Command,
                                title: if enabled_count > 0 {
                                    format!(
                                        "{} ({enabled_count}/{total_count} {})",
                                        i18n::text("Disable All Commands in Extension"),
                                        i18n::text("enabled")
                                    )
                                } else {
                                    format!(
                                        "{} ({total_count})",
                                        i18n::text("Enable All Commands in Extension")
                                    )
                                },
                                subtitle: format!(
                                    "{} · {}",
                                    group.title,
                                    i18n::text("Bulk disable requires confirmation")
                                ),
                                target: group.id.clone(),
                            });
                            for cmd in &group.commands {
                                if ql.is_empty()
                                    || cmd.title.to_lowercase().contains(&ql)
                                    || cmd.subtitle.to_lowercase().contains(&ql)
                                    || cmd.id.to_lowercase().contains(&ql)
                                {
                                    let locked = is_always_enabled_command(&cmd.id);
                                    let disabled =
                                        !locked && prefs.get(&cmd.id).is_some_and(|p| p.disabled);
                                    let badge = if locked {
                                        "Always On"
                                    } else if disabled {
                                        "Off"
                                    } else {
                                        "On"
                                    };
                                    rows.push(Entry {
                                        id: format!("ext:cmd:{}", cmd.id),
                                        kind: EntryKind::Command,
                                        title: format!("[{badge}] {}", i18n::text(&cmd.title)),
                                        subtitle: i18n::text(&cmd.subtitle),
                                        target: cmd.id.clone(),
                                    });
                                }
                            }
                        }
                    } else {
                        for group in &groups {
                            let (enabled_count, total_count) =
                                extension_group_counts(group, &prefs);
                            if ql.is_empty()
                                || group.title.to_lowercase().contains(&ql)
                                || group.description.to_lowercase().contains(&ql)
                                || group
                                    .commands
                                    .iter()
                                    .any(|c| c.title.to_lowercase().contains(&ql))
                            {
                                let state_tag = if enabled_count == total_count {
                                    "On".to_owned()
                                } else if enabled_count == 0 {
                                    "Off".to_owned()
                                } else {
                                    format!("{enabled_count}/{total_count}")
                                };
                                rows.push(Entry {
                                    id: format!("ext:group:{}", group.id),
                                    kind: EntryKind::Command,
                                    title: format!("[{state_tag}] {}", i18n::text(&group.title)),
                                    subtitle: format!(
                                        "{enabled_count}/{total_count} {} · {} · {}",
                                        i18n::text("commands enabled"),
                                        i18n::text(&group.description),
                                        i18n::text("Enter to inspect · Ctrl+K to toggle all")
                                    ),
                                    target: group.id.clone(),
                                });
                            }
                        }
                    }
                    self.results = rows;
                }
                SubView::BackupSchedule => {
                    let cfg = xcast_core::BackupScheduleConfig::load_from(
                        &xcast_core::BackupScheduleConfig::default_path(),
                    )
                    .unwrap_or_default();
                    self.backup_schedule_enabled = cfg.frequency.interval_secs().is_some();
                    self.results = vec![
                        Entry {
                            id: "backup-sched:cycle".into(),
                            kind: EntryKind::Command,
                            title: format!(
                                "{}: {}",
                                i18n::text("Scheduled Backups"),
                                cfg.frequency.label()
                            ),
                            subtitle: format!(
                                "{} · retain {} · {}",
                                cfg.directory,
                                cfg.retention_count,
                                i18n::text("Enter to cycle Off / Daily / Weekly")
                            ),
                            target: String::new(),
                        },
                        Entry {
                            id: "backup-sched:run".into(),
                            kind: EntryKind::Command,
                            title: i18n::text("Run Scheduled Backup Now"),
                            subtitle: i18n::text("Write an atomic 0o600 JSON backup excluding secrets and clipboard"),
                            target: String::new(),
                        },
                    ];
                }
                SubView::Dictation => {
                    let cfg = xcast_core::dictation::load_dictation_settings().unwrap_or_default();
                    let hist = xcast_core::dictation::load_dictation_history().unwrap_or_default();
                    let mut list = vec![
                        Entry {
                            id: "dict:format".into(),
                            kind: EntryKind::Command,
                            title: i18n::text("Format & Save Draft"),
                            subtitle: if query.trim().is_empty() {
                                i18n::text("Type draft text above, then press Enter to format and copy")
                            } else {
                                query.clone()
                            },
                            target: query.clone(),
                        },
                        Entry {
                            id: "dict:style".into(),
                            kind: EntryKind::Command,
                            title: format!("{}: {}", i18n::text("Dictation Style"), cfg.style.label()),
                            subtitle: i18n::text("Enter to cycle Natural / Clean / Email / Note / Code Comment"),
                            target: String::new(),
                        },
                        Entry {
                            id: "dict:ai-cleanup".into(),
                            kind: EntryKind::Command,
                            title: format!(
                                "{}: {}",
                                i18n::text("AI Post-Processing"),
                                if cfg.ai_cleanup { "On" } else { "Off" }
                            ),
                            subtitle: i18n::text("Toggle active AI provider cleanup vs offline formatter"),
                            target: String::new(),
                        },
                        Entry {
                            id: "dict:clear-history".into(),
                            kind: EntryKind::Command,
                            title: i18n::text("Clear Dictation History"),
                            subtitle: format!("{} entries saved in private 0600 store", hist.entries.len()),
                            target: String::new(),
                        },
                    ];
                    for entry in hist.entries.into_iter().take(6) {
                        list.push(Entry {
                            id: format!("dict:hist:{}", entry.id),
                            kind: EntryKind::Command,
                            title: entry.formatted_text.clone(),
                            subtitle: format!("[{}]", entry.style.label()),
                            target: entry.formatted_text,
                        });
                    }
                    self.results = list;
                }
                SubView::CliProviders => {
                    let statuses = xcast_core::ai_cli_providers::detect_cli_providers();
                    self.results = statuses
                        .into_iter()
                        .filter(|s| {
                            ql.is_empty()
                                || s.kind.display_name().to_lowercase().contains(&ql)
                                || s.kind.protocol().contains(&ql)
                        })
                        .map(|s| {
                            let ver = s.version.unwrap_or_else(|| "not installed".into());
                            let state = i18n::text(if s.installed { "Installed" } else { "Not Installed" });
                            Entry {
                                id: s.kind.protocol().to_owned(),
                                kind: EntryKind::Command,
                                title: format!("{} ({state})", s.kind.display_name()),
                                subtitle: format!("{ver} · {}", s.note),
                                target: s.kind.protocol().to_owned(),
                            }
                        })
                        .collect();
                }
                SubView::ImageGeneration => {
                    let mut list = vec![
                        ("1024x1024", "Generate Image (1024x1024 Square)"),
                        ("1792x1024", "Generate Image (1792x1024 Landscape)"),
                        ("1024x1792", "Generate Image (1024x1792 Portrait)"),
                        ("512x512", "Generate Image (512x512 Fast)"),
                    ]
                    .into_iter()
                    .map(|(sz, title)| Entry {
                        id: format!("imggen:{sz}"),
                        kind: EntryKind::Command,
                        title: i18n::text(title),
                        subtitle: if query.trim().is_empty() {
                            i18n::text("Type prompt above and press Enter to generate via OpenAI-compatible profile")
                        } else {
                            query.clone()
                        },
                        target: sz.to_owned(),
                    })
                    .collect::<Vec<_>>();
                    if let Some(last) = &self.last_generated_image_path {
                        list.push(Entry {
                            id: "imggen:open-last".into(),
                            kind: EntryKind::File,
                            title: i18n::text("Last Generated Image"),
                            subtitle: last.clone(),
                            target: last.clone(),
                        });
                    }
                    self.results = list;
                }
                SubView::Scripts => {
                    let folders = self.store.script_folders().unwrap_or_default();
                    let scripts = self
                        .store
                        .list()
                        .unwrap_or_default()
                        .into_iter()
                        .filter(|e| e.kind == EntryKind::ScriptCommand)
                        .collect::<Vec<_>>();
                    let mut list = Vec::new();
                    let trimmed = query.trim();
                    if !trimmed.is_empty() && Path::new(trimmed).is_dir() {
                        list.push(Entry {
                            id: "scripts:register".into(),
                            kind: EntryKind::Command,
                            title: i18n::text("Register Script Folder"),
                            subtitle: trimmed.to_owned(),
                            target: trimmed.to_owned(),
                        });
                    }
                    list.push(Entry {
                        id: "scripts:rescan".into(),
                        kind: EntryKind::Command,
                        title: i18n::text("Rescan Script Folders"),
                        subtitle: format!(
                            "{} folders · {} scripts",
                            folders.len(),
                            scripts.len()
                        ),
                        target: String::new(),
                    });
                    for mut entry in scripts {
                        if let Some((out, _)) = self.script_inline_outputs.get(&entry.id) {
                            if !out.is_empty() {
                                entry.subtitle = format!("{out} · {}", entry.subtitle);
                            }
                        }
                        if ql.is_empty()
                            || entry.title.to_lowercase().contains(&ql)
                            || entry.subtitle.to_lowercase().contains(&ql)
                        {
                            list.push(entry);
                        }
                    }
                    for folder in folders {
                        if ql.is_empty() || folder.to_lowercase().contains(&ql) {
                            list.push(Entry {
                                id: format!("scripts:folder:{folder}"),
                                kind: EntryKind::Command,
                                title: format!("{}: {folder}", i18n::text("Folder")),
                                subtitle: i18n::text("Enter to rescan or Ctrl+K to remove folder"),
                                target: folder,
                            });
                        }
                    }
                    self.results = list;
                }
                SubView::SyncCategories => {
                    let settings = xcast_core::SyncCategorySettings::load();
                    let dir = data_dir().unwrap_or_else(|_| xcast_core::cloud_sync::default_data_dir());
                    let base_res = xcast_core::cloud_sync::resolve_sync_url(&dir);
                    let signed_in =
                        xcast_core::cloud_sync::has_saved_session(&dir, base_res.as_ref().ok());
                    let bg_enabled = self.store.sync_enabled().unwrap_or(false);
                    let mut list = Vec::new();
                    let sync_now_title = if self.sync_rx.is_some() {
                        i18n::text("Sync Now · Synchronizing…")
                    } else if let (Ok(ref url), true) = (&base_res, signed_in) {
                        format!("{} · {}", i18n::text("Sync Now"), url.host_str().unwrap_or("cloud"))
                    } else {
                        format!("{} · {}", i18n::text("Sync Now"), i18n::text("Not signed in (local mode)"))
                    };
                    let sync_now_sub = i18n::text("Run an immediate E2EE cloud sync pass using CLI login / SSO session");
                    if ql.is_empty()
                        || sync_now_title.to_lowercase().contains(&ql)
                        || sync_now_sub.to_lowercase().contains(&ql)
                    {
                        list.push(Entry {
                            id: "sync-action:now".into(),
                            kind: EntryKind::Command,
                            title: sync_now_title,
                            subtitle: sync_now_sub,
                            target: String::new(),
                        });
                    }
                    let bg_title = format!(
                        "{} · {}",
                        i18n::text("Background Sync"),
                        i18n::text(if bg_enabled { "Enabled" } else { "Disabled" })
                    );
                    let bg_sub = i18n::text("Automatically sync enabled categories every 60s when signed in");
                    if ql.is_empty()
                        || bg_title.to_lowercase().contains(&ql)
                        || bg_sub.to_lowercase().contains(&ql)
                    {
                        list.push(Entry {
                            id: "sync-action:toggle-bg".into(),
                            kind: EntryKind::Command,
                            title: bg_title,
                            subtitle: bg_sub,
                            target: String::new(),
                        });
                    }
                    let acct_title = if signed_in {
                        i18n::text("Cloud Account & E2EE Keys… · Signed in")
                    } else {
                        i18n::text("Cloud Account & E2EE Keys…")
                    };
                    let acct_sub = i18n::text(
                        "Configure URL, password/OIDC SSO login, and enable/import/export/rotate/wipe keys",
                    );
                    if ql.is_empty()
                        || acct_title.to_lowercase().contains(&ql)
                        || acct_sub.to_lowercase().contains(&ql)
                    {
                        list.push(Entry {
                            id: "sync-action:account".into(),
                            kind: EntryKind::Command,
                            title: acct_title,
                            subtitle: acct_sub,
                            target: String::new(),
                        });
                    }
                    for cat in xcast_core::SyncCategory::ALL {
                        let on = settings.is_enabled(cat);
                        let badge = i18n::text(if on { "Enabled" } else { "Disabled" });
                        let label = i18n::text(cat.label());
                        let desc = i18n::text(cat.description());
                        if ql.is_empty()
                            || label.to_lowercase().contains(&ql)
                            || desc.to_lowercase().contains(&ql)
                            || cat.collection_name().contains(&ql)
                        {
                            list.push(Entry {
                                id: format!("sync-cat:{}", cat.collection_name()),
                                kind: EntryKind::Command,
                                title: format!("{label} · {badge}"),
                                subtitle: desc,
                                target: String::new(),
                            });
                        }
                    }
                    if ql.is_empty() || "reset defaults".contains(&ql) {
                        list.push(Entry {
                            id: "sync-cat-reset".into(),
                            kind: EntryKind::Command,
                            title: i18n::text("Reset Sync Categories to Defaults"),
                            subtitle: i18n::text("Enable core sync categories only and turn off opt-in categories"),
                            target: String::new(),
                        });
                    }
                    for (title, detail) in xcast_core::sync_config::DEVICE_LOCAL_EXCLUSIONS {
                        let t = i18n::text(title);
                        let d = i18n::text(detail);
                        if ql.is_empty()
                            || t.to_lowercase().contains(&ql)
                            || d.to_lowercase().contains(&ql)
                        {
                            list.push(Entry {
                                id: format!("sync-cat-local:{title}"),
                                kind: EntryKind::Command,
                                title: format!("{t} · {}", i18n::text("Always Device-Local")),
                                subtitle: d,
                                target: String::new(),
                            });
                        }
                    }
                    self.results = list;
                }
                SubView::EnterprisePolicy => {
                    let mut list = Vec::new();
                    match xcast_core::enterprise_policy::load_effective_managed_policy() {
                        Ok(None) => {
                            let title = i18n::text("Unmanaged (Personal)");
                            let subtitle = i18n::text("No MDM profile or org policy cache active · local tools & BYOK AI unrestricted");
                            if ql.is_empty()
                                || title.to_lowercase().contains(&ql)
                                || subtitle.to_lowercase().contains(&ql)
                            {
                                list.push(Entry {
                                    id: "ent-policy:unmanaged".into(),
                                    kind: EntryKind::Command,
                                    title,
                                    subtitle,
                                    target: String::new(),
                                });
                            }
                        }
                        Ok(Some(env)) => {
                            let source = match env.source {
                                xcast_core::enterprise_policy::PolicySource::Mdm => i18n::text("MDM Profile"),
                                xcast_core::enterprise_policy::PolicySource::ServerCache => i18n::text("Organization Server Cache"),
                            };
                            let stale = env.is_stale(xcast_core::enterprise_policy::unix_now());
                            let p = &env.policy;
                            let rows = [
                                ("source", format!("{source} · {}", p.org_id), format!("Stale fail-closed: {stale} · Max stale: {}h", p.policy_max_stale_hours)),
                                ("auth", format!("SSO Required: {} · 2FA Required: {}", p.require_sso, p.require_2fa), format!("IP Allowlist CIDRs: {} · Audit retention: {}d", p.ip_allowlist.len(), p.audit_retention_days)),
                                ("sync", format!("Cloud Sync Allowed: {} · E2EE Required: {}", p.sync_allowed, p.sync_require_e2ee), format!("Allowed sync categories: {}", if p.allowed_sync_categories.is_empty() { "all".into() } else { p.allowed_sync_categories.join(", ") })),
                                ("ai", format!("AI Allowed: {}", p.ai_allowed), format!("Allowed providers: {} · Models: {}", if p.allowed_ai_providers.is_empty() { "all".into() } else { p.allowed_ai_providers.join(", ") }, if p.allowed_ai_models.is_empty() { "all".into() } else { p.allowed_ai_models.join(", ") })),
                                ("ext", format!("Block Unlisted Extensions: {}", p.block_unlisted_extensions), format!("Allowlisted extensions: {}", p.allowed_extensions.len())),
                            ];
                            for (key, title, subtitle) in rows {
                                if ql.is_empty()
                                    || title.to_lowercase().contains(&ql)
                                    || subtitle.to_lowercase().contains(&ql)
                                {
                                    list.push(Entry {
                                        id: format!("ent-policy:{key}"),
                                        kind: EntryKind::Command,
                                        title,
                                        subtitle,
                                        target: String::new(),
                                    });
                                }
                            }
                        }
                        Err(err) => {
                            list.push(Entry {
                                id: "ent-policy:error".into(),
                                kind: EntryKind::Command,
                                title: i18n::text("Managed Policy Load Error"),
                                subtitle: err.to_string(),
                                target: String::new(),
                            });
                        }
                    }
                    self.results = list;
                }
                SubView::CloudSessions => {
                    let dir = data_dir().unwrap_or_else(|_| xcast_core::cloud_sync::default_data_dir());
                    let base_res = xcast_core::cloud_sync::resolve_sync_url(&dir);
                    let signed_in =
                        xcast_core::cloud_sync::has_saved_session(&dir, base_res.as_ref().ok());
                    let mut list = Vec::new();
                    if !signed_in {
                        list.push(Entry {
                            id: "cloud:signin".into(),
                            kind: EntryKind::Command,
                            title: i18n::text("Cloud Sign-In Required (Local Mode Active)"),
                            subtitle: i18n::text(
                                "Press Enter to open Cloud Account & Sync and sign in",
                            ),
                            target: String::new(),
                        });
                    } else if self.cloud_sessions.is_empty() {
                        list.push(Entry {
                            id: "cloud:sessions-empty".into(),
                            kind: EntryKind::Command,
                            title: i18n::text("No active device sessions loaded"),
                            subtitle: i18n::text("Press Enter or Ctrl+K to refresh device sessions"),
                            target: String::new(),
                        });
                    } else {
                        for sess in &self.cloud_sessions {
                            let badge = if sess.current {
                                i18n::text("Current Device")
                            } else if sess.revoked_at.is_some() {
                                i18n::text("Revoked")
                            } else {
                                i18n::text("Active")
                            };
                            let title = format!("{} · {badge}", sess.device_name);
                            let subtitle = format!(
                                "{}: {} · {}: {}",
                                i18n::text("Last used"),
                                sess.last_used_at.as_deref().unwrap_or(&sess.created_at),
                                i18n::text("Expires"),
                                sess.expires_at
                            );
                            if ql.is_empty()
                                || title.to_lowercase().contains(&ql)
                                || subtitle.to_lowercase().contains(&ql)
                            {
                                list.push(Entry {
                                    id: format!("session:{}", sess.id),
                                    kind: EntryKind::Command,
                                    title,
                                    subtitle,
                                    target: sess.id.clone(),
                                });
                            }
                        }
                    }
                    self.results = list;
                }
                SubView::CloudTeam => {
                    let dir = data_dir().unwrap_or_else(|_| xcast_core::cloud_sync::default_data_dir());
                    let base_res = xcast_core::cloud_sync::resolve_sync_url(&dir);
                    let signed_in =
                        xcast_core::cloud_sync::has_saved_session(&dir, base_res.as_ref().ok());
                    let mut list = Vec::new();
                    if !signed_in {
                        list.push(Entry {
                            id: "cloud:signin".into(),
                            kind: EntryKind::Command,
                            title: i18n::text("Cloud Sign-In Required (Local Mode Active)"),
                            subtitle: i18n::text(
                                "Press Enter to open Cloud Account & Sync and sign in",
                            ),
                            target: String::new(),
                        });
                    } else if let Some(team_id) = &self.cloud_active_team {
                        let team_label = self
                            .cloud_teams
                            .iter()
                            .find(|t| &t.id == team_id)
                            .map(|t| format!("{} ({})", t.name, t.role))
                            .unwrap_or_else(|| team_id.clone());
                        list.push(Entry {
                            id: "cloud:team-header".into(),
                            kind: EntryKind::Command,
                            title: format!("{}: {team_label}", i18n::text("Active Team")),
                            subtitle: i18n::text(
                                "Use Ctrl+K to refresh, switch team, invite, or sync tracked imports",
                            ),
                            target: team_id.clone(),
                        });
                        for (id, title, kind_desc) in &self.cloud_shared_items {
                            let row_title = format!("{}: {title}", i18n::text("Shared Item"));
                            if ql.is_empty()
                                || row_title.to_lowercase().contains(&ql)
                                || kind_desc.to_lowercase().contains(&ql)
                            {
                                list.push(Entry {
                                    id: format!("team-item:{id}"),
                                    kind: EntryKind::Command,
                                    title: row_title,
                                    subtitle: kind_desc.clone(),
                                    target: id.clone(),
                                });
                            }
                        }
                        for asset in &self.cloud_shared_assets {
                            let row_title = format!("{}: {}", i18n::text("Shared Asset"), asset.title);
                            let sub = format!("{} · {}", asset.kind, asset.created_at);
                            if ql.is_empty()
                                || row_title.to_lowercase().contains(&ql)
                                || sub.to_lowercase().contains(&ql)
                            {
                                list.push(Entry {
                                    id: format!("team-asset:{}", asset.id),
                                    kind: EntryKind::Command,
                                    title: row_title,
                                    subtitle: sub,
                                    target: asset.id.clone(),
                                });
                            }
                        }
                        for inv in &self.cloud_invitations {
                            let row_title = format!("{}: {}", i18n::text("Pending Invitation"), inv.email);
                            let sub = format!("{} · {}: {}", inv.role, i18n::text("Expires"), inv.expires_at);
                            if ql.is_empty()
                                || row_title.to_lowercase().contains(&ql)
                                || sub.to_lowercase().contains(&ql)
                            {
                                list.push(Entry {
                                    id: format!("team-invite:{}", inv.id),
                                    kind: EntryKind::Command,
                                    title: row_title,
                                    subtitle: sub,
                                    target: inv.id.clone(),
                                });
                            }
                        }
                    } else {
                        list.push(Entry {
                            id: "cloud:team-empty".into(),
                            kind: EntryKind::Command,
                            title: i18n::text("No teams available or loaded"),
                            subtitle: i18n::text("Press Enter or Ctrl+K to refresh team sharing data"),
                            target: String::new(),
                        });
                    }
                    self.results = list;
                }
                SubView::CloudAuditLogs => {
                    let dir = data_dir().unwrap_or_else(|_| xcast_core::cloud_sync::default_data_dir());
                    let base_res = xcast_core::cloud_sync::resolve_sync_url(&dir);
                    let signed_in =
                        xcast_core::cloud_sync::has_saved_session(&dir, base_res.as_ref().ok());
                    let mut list = Vec::new();
                    if !signed_in {
                        list.push(Entry {
                            id: "cloud:signin".into(),
                            kind: EntryKind::Command,
                            title: i18n::text("Cloud Sign-In Required (Local Mode Active)"),
                            subtitle: i18n::text(
                                "Press Enter to open Cloud Account & Sync and sign in",
                            ),
                            target: String::new(),
                        });
                    } else if self.cloud_audit_logs.is_empty() {
                        list.push(Entry {
                            id: "cloud:audit-empty".into(),
                            kind: EntryKind::Command,
                            title: i18n::text("No audit log events loaded"),
                            subtitle: i18n::text("Press Enter or Ctrl+K to refresh enterprise audit logs"),
                            target: String::new(),
                        });
                    } else {
                        for entry in &self.cloud_audit_logs {
                            let title = format!("#{} · {} ({})", entry.seq, entry.action, entry.outcome);
                            let sub = format!(
                                "{} · {} · {}",
                                entry.actor_kind,
                                entry.target.as_deref().unwrap_or("-"),
                                entry.created_at
                            );
                            if ql.is_empty()
                                || title.to_lowercase().contains(&ql)
                                || sub.to_lowercase().contains(&ql)
                            {
                                list.push(Entry {
                                    id: format!("audit:{}", entry.seq),
                                    kind: EntryKind::Command,
                                    title,
                                    subtitle: sub,
                                    target: entry.id.clone(),
                                });
                            }
                        }
                    }
                    self.results = list;
                }
                SubView::CloudEnterpriseAdmin => {
                    let dir = data_dir().unwrap_or_else(|_| xcast_core::cloud_sync::default_data_dir());
                    let base_res = xcast_core::cloud_sync::resolve_sync_url(&dir);
                    let signed_in =
                        xcast_core::cloud_sync::has_saved_session(&dir, base_res.as_ref().ok());
                    let mut list = Vec::new();
                    if !signed_in {
                        list.push(Entry {
                            id: "cloud:signin".into(),
                            kind: EntryKind::Command,
                            title: i18n::text("Cloud Sign-In Required (Local Mode Active)"),
                            subtitle: i18n::text(
                                "Press Enter to open Cloud Account & Sync and sign in",
                            ),
                            target: String::new(),
                        });
                    } else if let Some(team_id) = &self.cloud_active_team {
                        let team_label = self
                            .cloud_teams
                            .iter()
                            .find(|t| &t.id == team_id)
                            .map(|t| format!("{} ({})", t.name, t.role))
                            .unwrap_or_else(|| team_id.clone());
                        let version = self
                            .cloud_enterprise_policy
                            .as_ref()
                            .map(|p| p.version)
                            .unwrap_or(0);
                        list.push(Entry {
                            id: "ent:team".into(),
                            kind: EntryKind::Command,
                            title: format!("{}: {team_label} (Policy v{version})", i18n::text("Enterprise Admin")),
                            subtitle: i18n::text("Press Enter to refresh, or Ctrl+K for team switch, domain claim, SCIM token, policy toggles & prune"),
                            target: team_id.clone(),
                        });
                        if let Some(sso) = &self.cloud_enterprise_sso {
                            let proto = sso.protocol.as_deref().unwrap_or("none");
                            let sub = if sso.configured {
                                format!(
                                    "{} · enforced={} · saml_xml={}",
                                    sso.sso_url.as_deref().unwrap_or("-"),
                                    sso.enforced.unwrap_or(false),
                                    sso.saml_xml_configured.unwrap_or(false)
                                )
                            } else {
                                i18n::text("SSO not configured for this organization")
                            };
                            list.push(Entry {
                                id: "ent:sso".into(),
                                kind: EntryKind::Command,
                                title: format!("{}: {proto}", i18n::text("SSO Configuration")),
                                subtitle: sub,
                                target: team_id.clone(),
                            });
                            list.push(Entry {
                                id: "ent:saml-import".into(),
                                kind: EntryKind::Command,
                                title: i18n::text("Import SAML IdP Metadata XML"),
                                subtitle: i18n::text("Press Enter to pick a metadata .xml file, or type a file path / paste XML in the query box"),
                                target: team_id.clone(),
                            });
                        }
                        if let Some(pol_env) = &self.cloud_enterprise_policy {
                            let p = &pol_env.policy;
                            for (pid, label, on) in [
                                ("require_sso", "Policy: Require SSO", p.require_sso),
                                ("require_2fa", "Policy: Require 2FA", p.require_2fa),
                                ("sync_require_e2ee", "Policy: Require E2EE", p.sync_require_e2ee),
                            ] {
                                list.push(Entry {
                                    id: format!("ent:pol:{pid}"),
                                    kind: EntryKind::Command,
                                    title: format!(
                                        "{}: {}",
                                        i18n::text(label),
                                        if on { i18n::text("Enabled") } else { i18n::text("Disabled") }
                                    ),
                                    subtitle: i18n::text("Press Enter to toggle and save organization policy"),
                                    target: team_id.clone(),
                                });
                            }
                        }
                        for dom in &self.cloud_enterprise_domains {
                            list.push(Entry {
                                id: format!("ent:domain:{}", dom.id),
                                kind: EntryKind::Command,
                                title: format!(
                                    "{}: {} ({})",
                                    i18n::text("Domain"),
                                    dom.domain,
                                    if dom.verified { i18n::text("Verified") } else { i18n::text("Pending") }
                                ),
                                subtitle: format!("capture={} · token={}", dom.capture_mode, dom.verification_token),
                                target: dom.verification_token.clone(),
                            });
                        }
                        for tok in &self.cloud_enterprise_scim {
                            list.push(Entry {
                                id: format!("ent:scim:{}", tok.id),
                                kind: EntryKind::Command,
                                title: format!(
                                    "{}: {} ({})",
                                    i18n::text("SCIM Token"),
                                    tok.label,
                                    if tok.revoked { i18n::text("Revoked") } else { i18n::text("Active") }
                                ),
                                subtitle: format!("{} · {}", tok.id, tok.created_at),
                                target: tok.id.clone(),
                            });
                        }
                        list.push(Entry {
                            id: "ent:audit-prune".into(),
                            kind: EntryKind::Command,
                            title: i18n::text("Prune Expired Audit Logs"),
                            subtitle: i18n::text("Run retention pruning on enterprise audit events"),
                            target: team_id.clone(),
                        });
                        if !ql.is_empty() {
                            list.retain(|e| {
                                e.title.to_lowercase().contains(&ql)
                                    || e.subtitle.to_lowercase().contains(&ql)
                            });
                        }
                    } else {
                        list.push(Entry {
                            id: "cloud:enterprise-empty".into(),
                            kind: EntryKind::Command,
                            title: i18n::text("No teams available or loaded"),
                            subtitle: i18n::text("Press Enter or Ctrl+K to refresh enterprise state"),
                            target: String::new(),
                        });
                    }
                    self.results = list;
                }
                SubView::CloudHostedAi => {
                    let dir =
                        data_dir().unwrap_or_else(|_| xcast_core::cloud_sync::default_data_dir());
                    let base_res = xcast_core::cloud_sync::resolve_sync_url(&dir);
                    let signed_in =
                        xcast_core::cloud_sync::has_saved_session(&dir, base_res.as_ref().ok());
                    if !signed_in {
                        self.results = vec![Entry {
                            id: "cloud:signin".into(),
                            kind: EntryKind::Command,
                            title: i18n::text("Cloud Sign-In Required (Local Mode Active)"),
                            subtitle: i18n::text(
                                "Press Enter to open Cloud Account & Sync · Local BYOK & CLI AI remain usable without an account",
                            ),
                            target: String::new(),
                        }];
                    } else {
                        self.results = build_hosted_ai_entries(
                            &self.cloud_teams,
                            self.cloud_active_team.as_deref(),
                            &self.cloud_hosted_ai_models,
                            self.cloud_hosted_ai_selected_model.as_deref(),
                            self.cloud_hosted_ai_billing.as_ref(),
                            self.cloud_hosted_ai_ledger.as_ref(),
                            &ql,
                        );
                    }
                }
                SubView::ExtensionStore => {
                    let dir =
                        data_dir().unwrap_or_else(|_| xcast_core::cloud_sync::default_data_dir());
                    let store_url_ok = xcast_core::cloud_sync::resolve_store_url(&dir).is_ok();
                    if !store_url_ok && self.store_index.is_none() {
                        self.results = vec![Entry {
                            id: "store:configure".into(),
                            kind: EntryKind::Command,
                            title: i18n::text("Configure Server URL for Extension Store"),
                            subtitle: i18n::text(
                                "Press Enter to open Cloud Account & Sync and set your server URL (no sign-in required for public store browsing)",
                            ),
                            target: String::new(),
                        }];
                    } else {
                        let entries = build_store_catalog_entries(
                            self.store_index.as_ref().map(|r| &r.index),
                            self.store_safety.as_ref().map(|r| &r.safety),
                            &self.store_publishers,
                            &ql,
                        );
                        if entries.is_empty() && ql.is_empty() {
                            self.results = vec![Entry {
                                id: "store:empty".into(),
                                kind: EntryKind::Command,
                                title: i18n::text("No extension packages loaded"),
                                subtitle: i18n::text(
                                    "Press Enter or Ctrl+K to refresh public Extension Store catalog & safety advisories",
                                ),
                                target: String::new(),
                            }];
                        } else {
                            self.results = entries;
                        }
                    }
                }
            }
            self.selected = self.selected.min(self.results.len().saturating_sub(1));
            self.sync_selected_clipboard_preview();
            cx.notify();
            return;
        }
        if self.emoji_picker {
            let locale = i18n::emoji_locale();
            let query = self.input.read(cx).text().to_owned();
            if self.emoji_variant_source.is_none() && self.emoji_ai_query != query {
                self.emoji_ai.clear();
                self.emoji_ai_query = query.clone();
                self.emoji_ai_showing = false;
                self.emoji_ai_alternatives = false;
            }
            self.results = if let Some(source) = &self.emoji_variant_source {
                self.emoji_local_count = 0;
                let family = xcast_core::emoji_symbols::variants(source);
                if query.trim().is_empty() {
                    family.into_iter().map(|symbol| emoji_entry(symbol, locale)).collect()
                } else {
                    let members: HashSet<_> = family.iter().map(|entry| entry.value.as_str()).collect();
                    xcast_core::emoji_symbols::search_locale(&query, usize::MAX, locale).into_iter()
                        .filter(|entry| members.contains(entry.value.as_str())).map(|symbol| emoji_entry(symbol, locale)).collect()
                }
            } else {
                let mut local = emoji_results(&query, &self.emoji_preferences, self.emoji_category.as_deref(), locale);
                self.emoji_local_count = local.len();
                let composing = self.input.read(cx).is_composing();
                self.emoji_ai_showing = should_show_emoji_ai(self.emoji_preferences.ai_results, composing, &query, local.is_empty(), self.emoji_ai_showing, self.emoji_ai_alternatives);
                if self.emoji_ai_showing {
                    let was_loading = self.emoji_ai.loading();
                    self.emoji_ai.request(query.trim());
                    if !was_loading && self.emoji_ai.loading() {
                        self.selected = local.len();
                        self.scroll.scroll_to_item(emoji_scroll_index(self.selected, local.len(), true, self.emoji_preferences.grid_columns as usize), ScrollStrategy::Top);
                    }
                    local.extend(emoji_ai_entries(self.emoji_ai.values(), locale));
                    local
                } else {
                    self.emoji_ai.clear();
                    local
                }
            };
            self.selected = self.selected.min(self.emoji_navigation_len().saturating_sub(1));
            cx.notify();
            return;
        }
        let result = (|| -> Result<()> {
            if self.root_snapshot_dirty {
                let mut entries = self.applications.clone();
                for (id, title, subtitle) in [
                ("xcast:import-snippets", "Import Snippets", "Review snippets from XCast/Raycast JSON, Alfred, or macOS Text Replacements plist"),
                ("xcast:import-alfred-snippets", "Import Alfred Snippets", "Review snippets from an Alfred snippet JSON file or folder (local-first)"),
                ("xcast:import-macos-text-replacements", "Import macOS Text Replacements", "Review snippets from a macOS Text Replacements .plist file (local-first)"),
                ("xcast:export-snippets", "Export Snippets", "Export snippets as plaintext JSON"),
                ("xcast:import-quicklinks", "Import Quicklinks", "Review quicklinks from a JSON file"),
                ("xcast:export-quicklinks", "Export Quicklinks", "Export quicklinks as plaintext JSON"),
                ("xcast:games", "Search Games", "Discover and launch Steam, Epic, Heroic and Lutris games"),
                ("xcast:clipboard-history", "Clipboard History", "Browse, search, pin and copy captured text clips"),
                ("xcast:file-search", "File Search", "Search recent files across Desktop, Documents and Downloads"),
                ("xcast:processes", "Kill Process", "Inspect running processes and quit or force-kill safely"),
                ("xcast:system-commands", "System Commands", "Lock, sleep, volume, trash and confirmed power actions"),
                ("xcast:run-command", "Run Command", "Open paths/URLs or confirm bounded shell commands"),
                ("xcast:settings", "XCast Settings", "Preferences · appearance · language · startup · Ctrl+,"),
                ("xcast:region", "Region Settings", "Set General → Region for calculator date order and regional defaults"),
                ("xcast:extensions", "Manage Extensions & Commands", "Enable or disable commands and toggle extensions in bulk"),
                ("xcast:themes", "Appearance & Themes", "Apply built-in color presets and light/dark themes"),
                ("xcast:browse-tags", "Filter by Tag", "Browse Quicklinks and Snippets grouped by #tag"),
                ("xcast:backup-export", "Export Local Backup", "Export selected snippets, quicklinks, notes, and settings"),
                ("xcast:backup-import", "Import Local Backup", "Preview and restore a local XCast backup"),
                ("xcast:rayconfig-export", "Export Raycast Config (.rayconfig)", "Export portable JSON bundle of snippets, quicklinks, notes and aliases"),
                ("xcast:rayconfig-import", "Import Raycast Config (.rayconfig)", "Import portable .rayconfig, Snippets or Quicklinks JSON"),
                ("xcast:focus", "Focus Mode", "Sleep-aware Focus timer and session history"),
                ("xcast:translate", "Translate", "Translate text with your configured AI provider and language presets"),
                ("xcast:quicklink-library", "Quicklink Library", "Install curated Quicklink presets for dev, docs, and search"),
                ("xcast:window-switcher", "Switch Windows", "List and focus open desktop windows across displays"),
                ("xcast:window-layouts", "Window Layouts", "Capture, apply, and manage saved multi-window layouts"),
                ("xcast:win-restore", "Window: Restore Last Position", "Undo the last XCast window resize or move"),
                ("xcast:keep-awake", "Keep Awake", "Toggle system and display sleep prevention"),
                ("xcast:auto-quit", "Auto Quit Inactive Apps", "Automatically quit idle background applications by rule"),
                ("xcast:fallback-commands", "Fallback Commands", "Configure Root Search fallback web searches"),
                ("xcast:backup-schedule", "Scheduled Local Backups", "Configure automatic daily or weekly local JSON backups"),
                ("xcast:online-calculator", "Online Calculator Settings", "Opt in to weather, distance, and flight queries (off by default)"),
                ("xcast:dictate", "Dictate", "Format speech/text transcripts with styles, AI cleanup and 0o600 history"),
                ("xcast:generate-image", "Generate Image", "Generate AI images into local storage with OpenAI-compatible profiles"),
                ("xcast:cli-providers", "CLI AI Providers", "Detect and activate Claude Code CLI or Codex CLI subscription profiles"),
                ("xcast:scripts", "Script Commands", "Register folders and run @raycast/@xcast script commands"),
                ("xcast:sync-categories", "Sync Categories", "Choose which categories participate in opt-in cloud sync"),
                ("xcast:cloud-sync", "Cloud Account & Sync", "Configure cloud URL, sign in (Password/OIDC/SAML SSO), and manage E2EE recovery keys"),
                ("xcast:sessions", "Device Sessions", "View, rename, and revoke signed-in cloud device sessions"),
                ("xcast:team-sharing", "Team Sharing & Invitations", "Browse team shared items, AI/extension assets, and invitations"),
                ("xcast:hosted-ai", "Hosted Team AI & Billing", "Send hosted team AI prompts, inspect models, billing, credits & usage ledger"),
                ("xcast:extension-store", "Extension Store Catalog", "Browse extension & container packages and safety advisories (read-only)"),
                ("xcast:audit-logs", "Enterprise Audit Logs", "Inspect organization hash-chained security audit events"),
                ("xcast:enterprise-admin", "Enterprise Admin", "Manage org SSO, SAML metadata, verified domains, SCIM tokens, policy & audit prune"),
                ("xcast:enterprise-policy", "Enterprise Policy Status", "Inspect active MDM or organization policy boundaries"),
                ("xcast:popout-notes", "Open Notes Window", "Pop out standalone Markdown & Checklist Notes window"),
                ("xcast:create-daily-note", "Create Daily Note", "Open or create today's dated Daily Note in Notes"),
                ("xcast:wrapped-2026", "Wrapped 2026", "Local account-free year-in-review summary and wallpaper export"),
                ("xcast:import-mcp-servers", "Import MCP Servers", "Discover and import MCP server configs from local AI clients"),
                ("xcast:popout-ai-chat", "Open AI Chat Window", "Pop out standalone AI Chat workspace window"),
            ] {
                let subtitle_owned = if id == "xcast:keep-awake" {
                    format!(
                        "{subtitle} ({})",
                        if self.keep_awake.is_active() { "Active" } else { "Off" }
                    )
                } else {
                    subtitle.to_owned()
                };
                entries.push(Entry { id: id.into(), kind: EntryKind::Command, title: title.into(), subtitle: subtitle_owned, target: String::new() });
            }
            for spec in xcast_launcher::window_tiling::BUILTIN_WINDOW_TILING_COMMANDS {
                entries.push(Entry {
                    id: spec.id.into(),
                    kind: EntryKind::Command,
                    title: spec.title.into(),
                    subtitle: spec.subtitle.into(),
                    target: String::new(),
                });
            }
            for preset in xcast_core::window_layouts::WindowPreset::ALL {
                entries.push(Entry {
                    id: format!("xcast:win:{}", preset.id()),
                    kind: EntryKind::Command,
                    title: preset.title().to_owned(),
                    subtitle: preset.subtitle().to_owned(),
                    target: String::new(),
                });
            }
            entries.push(Entry {
                id: "xcast:emoji-symbols".into(),
                kind: EntryKind::Command,
                title: "Search Emoji & Symbols".into(),
                subtitle: "Browse and copy emoji and Unicode symbols offline".into(),
                target: String::new(),
            });
            entries.push(Entry {
                id: "xcast:calculator-history".into(),
                kind: EntryKind::Command,
                title: "Calculator History".into(),
                subtitle: "Browse, copy and manage recent calculations".into(),
                target: String::new(),
            });
            entries.push(Entry {
                id: "xcast:ai-commands".into(),
                kind: EntryKind::Command,
                title: "AI Commands".into(),
                subtitle: "Ask, summarize, translate and rewrite with your configured provider"
                    .into(),
                target: String::new(),
            });
            for cmd in &self.ai_commands_cache {
                entries.push(cmd.root_entry());
            }
            entries.extend(self.store.list()?.into_iter().filter(|e| {
                matches!(
                    e.kind,
                    EntryKind::Quicklink
                        | EntryKind::Snippet
                        | EntryKind::Note
                        | EntryKind::ScriptCommand
                )
            }));
            self.root_tags_cache = self.store.all_content_tags().unwrap_or_default();
            self.root_notes_cache = self
                .store
                .list_notes(xcast_core::notes::NoteSort::UpdatedDesc)
                .unwrap_or_default()
                .into_iter()
                .map(|r| (r.entry.id.clone(), r))
                .collect();
            self.root_note_checklists = compute_note_checklist_counts(&self.root_notes_cache);
            let usage = self.store.launcher_usage()?;
            let preferences = self.store.launcher_preferences()?;
            self.index.update(entries);
            self.usage = usage;
            self.root_preferences_cache = preferences;
            self.root_snapshot_dirty = false;
            }
            let query = self.input.read(cx).text().to_owned();
            let preferences = &self.root_preferences_cache;
            self.results = self.index.search(
                &query,
                usize::MAX,
                &self.usage,
                preferences,
            );
            for entry in i18n::search_entries(self.index.entries(), &query) {
                if !preferences.get(&entry.id).is_some_and(|p| p.disabled)
                    && !self.results.iter().any(|item| item.id == entry.id)
                {
                    self.results.push(entry);
                }
            }
            let day_first = self.general_settings.region_defaults().day_first;
            if let Some(calculator) = evaluate_calculator_for_region(&query, day_first) {
                self.results.insert(0, calculator);
            } else if xcast_core::currency::is_query(&query) {
                let (entry_opt, note_opt) = self.currency.result(&query);
                if self.currency_rx.is_none() && self.currency.begin(&query) {
                    let (tx, rx) = std::sync::mpsc::channel();
                    self.currency_rx = Some(rx);
                    cx.background_executor()
                        .spawn(async move {
                            let _ = tx.send(xcast_core::currency::fetch());
                        })
                        .detach();
                }
                if let Some(entry) = entry_opt {
                    self.results.insert(0, entry);
                } else if let Some(note) = note_opt {
                    self.status = note;
                }
            } else if let Some(hint) =
                evaluate_root_online_calc_offline_guard(&query, &self.online_calc_settings)
            {
                self.status = i18n::text(hint);
            } else if online_calc_query_allowed(&query, &self.online_calc_settings) {
                if self.online_calc_query == query {
                    if let Some(entry) = &self.online_calc_entry {
                        self.results.insert(0, entry.clone());
                    } else if let Some(st) = &self.online_calc_status {
                        self.status = st.clone();
                    }
                } else if self.online_calc_rx.is_none() {
                    self.online_calc_query = query.clone();
                    self.online_calc_entry = None;
                    let note = i18n::text("Fetching online calculator result…");
                    self.online_calc_status = Some(note.clone());
                    self.status = note;
                    let (tx, rx) = std::sync::mpsc::channel();
                    self.online_calc_rx = Some(rx);
                    let q_owned = query.clone();
                    let settings = self.online_calc_settings.clone();
                    cx.background_executor()
                        .spawn(async move {
                            let res = xcast_core::calculator_online::evaluate_online_query(
                                &settings,
                                &q_owned,
                            );
                            let _ = tx.send((q_owned, res));
                        })
                        .detach();
                }
            }
            apply_inline_window_root_entry(&query, &mut self.results, preferences);
            apply_root_fallbacks(&query, &mut self.results, &self.fallback_config);
            self.selected = self.selected.min(self.results.len().saturating_sub(1));
            Ok(())
        })();
        if let Err(error) = result {
            self.status = error.to_string();
        }
        cx.notify();
    }

    fn scan(&mut self, cx: &mut Context<Self>) {
        if self.scanning {
            return;
        }
        self.scanning = true;
        self.last_scan = Instant::now();
        let locale = i18n::preference();
        let locale = if locale == "system" {
            sys_locale::get_locale().unwrap_or_else(|| "en".into())
        } else {
            locale
        };
        let task = cx
            .background_executor()
            .spawn(async move { scan_applications(&locale) });
        cx.spawn(async move |this, cx| {
            let catalog = task.await;
            let _ = this.update(cx, |this, cx| {
                this.scanning = false;
                let (next_status, next_warning) = resolve_scan_status(
                    &this.status,
                    this.last_scan_warning.as_deref(),
                    &catalog.warnings,
                );
                this.status = next_status;
                this.last_scan_warning = next_warning;
                // Keep the previous catalog when a scan fails completely, and avoid
                // churn/scroll jumps when an unchanged scan completes.
                let should_replace = !catalog.entries.is_empty() || catalog.warnings.is_empty();
                let catalog_changed = should_replace
                    && should_apply_catalog_update(
                        &this.applications,
                        &this.icon_sources,
                        &catalog.entries,
                        &catalog.icons,
                    );
                if catalog_changed {
                    this.applications = catalog.entries;
                    this.icon_sources = catalog.icons;
                    this.icon_generation += 1;
                    let current_ids = this
                        .applications
                        .iter()
                        .map(|entry| entry.id.clone())
                        .collect::<Vec<_>>();
                    prune_catalog_icons(&mut this.entry_icons, &current_ids);
                    this.icon_pending.clear();
                    this.request_icons(cx);
                    this.root_snapshot_dirty = true;
                    let selected_id = this.results.get(this.selected).map(|entry| entry.id.clone());
                    let selected_loading = this.emoji_loading_tile() && this.selected == this.results.len();
                    this.refresh(cx);
                    this.selected = if selected_loading && this.emoji_loading_tile() { this.results.len() }
                        else { selection_after_refresh(&this.results, selected_id.as_deref(), this.selected) };
                    this.scroll.scroll_to_item(this.selected_scroll_index(), ScrollStrategy::Top);
                } else {
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn request_icons(&mut self, cx: &mut Context<Self>) {
        let sources = icons::sources_to_schedule(&self.icon_sources, &self.icon_pending);
        for (id, _) in &sources {
            self.icon_pending.insert(id.clone());
        }
        if sources.is_empty() {
            return;
        }
        let generation = self.icon_generation;
        let roots = icons::linux_icon_roots();
        let cache_dir = default_db_path().with_file_name("icons");
        cx.spawn(async move |this, cx| {
            for batch in sources.chunks(16).map(<[_]>::to_vec) {
                let results = cx
                    .background_executor()
                    .spawn({
                        let roots = roots.clone();
                        let cache_dir = cache_dir.clone();
                        async move { icons::resolve_batch(batch, &roots, &cache_dir) }
                    })
                    .await;
                let current = this.update(cx, |this, cx| {
                    if this.icon_generation != generation {
                        return false;
                    }
                    for (id, _) in &results {
                        this.icon_pending.remove(id);
                    }
                    if apply_icon_results(&mut this.entry_icons, generation, generation, results) {
                        cx.notify();
                    }
                    true
                });
                if !current.unwrap_or(false) {
                    break;
                }
            }
        })
        .detach();
    }

    fn edit(&mut self, entry: Entry, keyword_value: &str, editing: bool, window: &mut Window, cx: &mut Context<Self>) {
        let title = cx.new(TextInput::new);
        title.update(cx, |input, cx| {
            input.set_placeholder(&i18n::text("Title"), cx);
            input.set_text(&entry.title, cx);
            if entry.kind == EntryKind::Snippet && !editing { input.set_accessible_selection(0, entry.title.encode_utf16().count(), cx); }
        });
        let keyword = (entry.kind == EntryKind::Snippet).then(|| {
            let input = cx.new(TextInput::new);
            input.update(cx, |input, cx| {
                input.set_placeholder(&i18n::text("Keyword"), cx);
                input.set_text(keyword_value, cx);
            });
            input
        });
        let body = cx.new(TextInput::new);
        body.update(cx, |input, cx| {
            input.set_multiline(entry.kind != EntryKind::Quicklink, cx);
            input.set_placeholder(
                &i18n::text(if entry.kind == EntryKind::Quicklink {
                    "URL"
                } else {
                    "Content"
                }),
                cx,
            );
            input.set_text(&entry.target, cx);
        });
        let tags = matches!(entry.kind, EntryKind::Snippet | EntryKind::Quicklink).then(|| {
            let existing = self
                .store
                .all_content_tags()
                .ok()
                .and_then(|map| map.get(&entry.id).cloned())
                .unwrap_or_default()
                .join(", ");
            let input = cx.new(TextInput::new);
            input.update(cx, |input, cx| {
                input.set_placeholder(&i18n::text("Tags (comma-separated)"), cx);
                input.set_text(&existing, cx);
            });
            input
        });
        self.enable_inline_emoji(&title, cx);
        if entry.kind != EntryKind::Quicklink {
            self.enable_inline_emoji(&body, cx);
        }
        let snippet_format = if entry.kind == EntryKind::Snippet && editing {
            self.store
                .content_document(&entry.id)
                .ok()
                .flatten()
                .map(|doc| doc.metadata.snippet_format)
                .unwrap_or_default()
        } else {
            xcast_core::SnippetFormat::Plain
        };
        window.focus(&if entry.kind == EntryKind::Snippet && editing { body.focus_handle(cx) } else { title.focus_handle(cx) });
        self.editor = Some(Editor {
            id: entry.id,
            kind: entry.kind,
            title,
            body,
            keyword,
            tags,
            snippet_format,
            note_preview_mode: false,
            note_collapsed_headings: Vec::new(),
        });
        self.pending_delete = None;
    }

    fn activate_script_entry(
        &mut self,
        entry: &Entry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match xcast_core::script_commands::load_script(&self.store, entry) {
            Ok(script) => {
                if script.fields.is_empty() && !script.needs_confirmation {
                    self.spawn_script_run(script, Vec::new(), false, cx);
                } else {
                    let inputs: Vec<_> = script
                        .fields
                        .iter()
                        .zip(script.argument_kinds.iter())
                        .map(|(arg, kind)| {
                            let input = cx.new(TextInput::new);
                            input.update(cx, |input, cx| {
                                let ph = if arg.placeholder.is_empty() {
                                    arg.name.as_str()
                                } else {
                                    arg.placeholder.as_str()
                                };
                                input.set_placeholder(ph, cx);
                                if let xcast_core::script_commands::ScriptArgumentKind::Dropdown(
                                    opts,
                                ) = kind
                                {
                                    if let Some(first) = opts.first() {
                                        input.set_text(&first.value, cx);
                                    }
                                    input.set_editable(false, cx);
                                }
                            });
                            (arg.clone(), kind.clone(), input)
                        })
                        .collect();
                    if let Some((_, _, first)) = inputs.first() {
                        window.focus(&first.focus_handle(cx));
                    }
                    self.script_output = None;
                    self.script_dialog = Some(ScriptDialog { script, inputs });
                    cx.notify();
                }
            }
            Err(err) => {
                self.status = err.to_string();
                cx.notify();
            }
        }
    }

    fn spawn_script_run(
        &mut self,
        script: xcast_core::script_commands::PortableScript,
        values: Vec<String>,
        confirmed: bool,
        cx: &mut Context<Self>,
    ) {
        let gen = self.script_generation.fetch_add(1, Ordering::Relaxed) + 1;
        self.script_running = true;
        self.script_output = None;
        self.status = format!("{}: {}", i18n::text("Running script"), script.entry.title);
        let cancel = self.script_generation.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        self.script_rx = Some(rx);
        let mode = script.mode;
        let id = script.entry.id.clone();
        cx.background_executor()
            .spawn(async move {
                let res = xcast_core::script_commands::run_portable_script(
                    &script,
                    &values,
                    cancel,
                    gen,
                    confirmed,
                    xcast_core::script_commands::DEFAULT_SCRIPT_TIMEOUT,
                );
                let _ = tx.send((gen, mode, id, res));
            })
            .detach();
        cx.notify();
    }

    fn run_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(entry) = self.results.get(self.selected).cloned() else {
            return;
        };
        self.run_entry(entry, window, cx);
    }

    fn emoji_loading_tile(&self) -> bool {
        self.emoji_picker && self.emoji_variant_source.is_none() && self.emoji_ai_showing && self.emoji_ai.loading()
    }

    fn emoji_navigation_len(&self) -> usize {
        self.results.len() + usize::from(self.emoji_loading_tile())
    }

    fn run_entry(&mut self, entry: Entry, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(
            entry.id.as_str(),
            "xcast:import-snippets"
                | "xcast:import-alfred-snippets"
                | "xcast:import-macos-text-replacements"
                | "xcast:import-quicklinks"
        ) {
            window.focus(&self.snippet_transfer_focus);
            let kind = match entry.id.as_str() {
                "xcast:import-snippets" => TransferKind::Snippets(SnippetImportSource::Auto),
                "xcast:import-alfred-snippets" => {
                    TransferKind::Snippets(SnippetImportSource::Alfred)
                }
                "xcast:import-macos-text-replacements" => {
                    TransferKind::Snippets(SnippetImportSource::MacosTextReplacements)
                }
                _ => TransferKind::Quicklinks,
            };
            self.choose_snippet_import(kind, window, cx);
            return;
        }
        if matches!(entry.id.as_str(), "xcast:export-snippets" | "xcast:export-quicklinks") {
            window.focus(&self.snippet_transfer_focus);
            self.status.clear();
            self.snippet_transfer = Some(SnippetTransfer::ExportDisclosure(if entry.id == "xcast:export-snippets" { TransferKind::Snippets(SnippetImportSource::Auto) } else { TransferKind::Quicklinks }));
            cx.notify();
            return;
        }
        if self.emoji_picker && entry.id.starts_with("emoji:") {
            cx.write_to_clipboard(ClipboardItem::new_string(entry.target.clone()));
            self.status = format!("{} {}", i18n::text("Copied"), entry.title);
            let ai_query = if let Some(source) = self.emoji_variant_source.as_deref() {
                emoji_variant_ai_keyword(self.emoji_variant_ai_query.as_deref(), source, &entry.target)
            } else if self.emoji_ai_showing && self.selected >= self.emoji_local_count && self.emoji_ai.query() == self.input.read(cx).text().trim()
                && self.emoji_ai.values().contains(&entry.target) {
                Some(self.emoji_ai.query())
            } else { None };
            let mut learned = false;
            if let Some(query) = ai_query {
                match self.store.save_emoji_ai_keyword(&entry.target, query) {
                    Ok(true) => match self.store.emoji_preferences() {
                        Ok(preferences) => { self.emoji_preferences = preferences; learned = true; },
                        Err(error) => self.status = format!("{} · {}: {error}", self.status, i18n::text("Could not load emoji preferences")),
                    },
                    Ok(false) => {},
                    Err(error) => self.status = format!("{} · {}: {error}", self.status, i18n::text("Could not save AI keyword")),
                }
            }
            if let Err(error) = self.store.record_launcher_use(&entry.id) {
                self.status = error.to_string();
            } else {
                self.root_snapshot_dirty = true;
            }
            if self.emoji_variant_source.is_some() {
                self.leave_emoji_variants(cx);
            } else if learned {
                self.refresh(cx);
                if let Some(index) = emoji_ai_selection(&self.results, self.emoji_local_count, &entry.id) {
                    self.selected = index;
                    self.scroll.scroll_to_item(self.selected_scroll_index(), ScrollStrategy::Top);
                }
            }
            cx.notify();
            return;
        }
        if entry.id == "xcast:emoji-symbols" {
            match self.store.emoji_preferences() {
                Ok(preferences) => self.emoji_preferences = preferences,
                Err(error) => { self.status = error.to_string(); cx.notify(); return; }
            }
            self.emoji_variant_source = None;
            self.emoji_variant_ai_query = None;
            self.emoji_category = None;
            self.root_query = self.input.read(cx).text().to_owned();
            self.root_selected_id = self.results.get(self.selected).map(|entry| entry.id.clone());
            self.emoji_picker = true;
            self.status.clear();
            self.configure_inline_emoji(&self.input.clone(), false, cx);
            self.input.update(cx, |input, cx| {
                input.set_placeholder(&i18n::text("Search Emoji & Symbols"), cx);
                input.set_text("", cx);
            });
            self.selected = 0;
            self.scroll.scroll_to_item(0, ScrollStrategy::Top);
            self.refresh(cx);
            window.focus(&self.input.focus_handle(cx));
            return;
        }
        if entry.id == "xcast:calculator-history" {
            self.enter_subview(
                SubView::CalculatorHistory,
                "Search calculator history",
                window,
                cx,
            );
            return;
        }
        if entry.id == "xcast:clipboard-history" {
            self.clipboard_capture_enabled = self
                .store
                .clipboard_settings()
                .map(|s| s.enabled)
                .unwrap_or(false);
            self.clipboard_cache_dirty = true;
            self.clipboard_rows_dirty = true;
            self.clipboard_cache_key = None;
            self.clipboard_selected_preview = None;
            self.spawn_clipboard_prune(cx);
            self.enter_subview(
                SubView::ClipboardHistory {
                    filter: xcast_core::ClipboardFilter::All,
                },
                "Search clipboard history",
                window,
                cx,
            );
            return;
        }
        if entry.id == "xcast:file-search" {
            self.enter_subview(SubView::FileSearch, "Search local files", window, cx);
            return;
        }
        if entry.id == "xcast:processes" {
            self.process_cache.clear();
            self.pending_force_kill_pid = None;
            self.enter_subview(SubView::Processes, "Filter processes by name or PID", window, cx);
            return;
        }
        if entry.id == "xcast:games" {
            self.games_cache = None;
            self.enter_subview(SubView::Games, "Search installed games", window, cx);
            return;
        }
        if entry.id == "xcast:system-commands" {
            self.enter_subview(SubView::SystemCommands, "Search system commands", window, cx);
            return;
        }
        if entry.id == "xcast:run-command" {
            let input = cx.new(TextInput::new);
            input.update(cx, |input, cx| {
                input.set_placeholder(&i18n::text("Enter ~/path, https:// URL or command…"), cx);
            });
            window.focus(&input.focus_handle(cx));
            self.run_command_dialog = Some(RunCommandDialog {
                input,
                pending_shell: None,
                output: None,
            });
            cx.notify();
            return;
        }
        if entry.id == "xcast:settings" {
            self.action(Action::OpenPreferences, window, cx);
            return;
        }
        if entry.id == "xcast:region" {
            self.enter_subview(
                SubView::Region,
                "Search regions (US, GB, DE, JP, CN…)",
                window,
                cx,
            );
            return;
        }
        if entry.id == "xcast:extensions" {
            self.enter_subview(
                SubView::Extensions {
                    selected_extension: None,
                },
                "Filter extensions and commands",
                window,
                cx,
            );
            return;
        }
        if entry.id == "xcast:themes" {
            self.enter_subview(SubView::Themes, "Search color themes", window, cx);
            return;
        }
        if entry.id == "xcast:browse-tags" {
            self.enter_subview(
                SubView::TagBrowser { selected_tag: None },
                "Filter tags",
                window,
                cx,
            );
            return;
        }
        if entry.id == "xcast:focus" {
            self.enter_subview(SubView::Focus, "Focus mode", window, cx);
            return;
        }
        if entry.id == "xcast:translate" {
            let input = cx.new(TextInput::new);
            input.update(cx, |input, cx| {
                input.set_multiline(true, cx);
                input.set_placeholder(&i18n::text("Enter text to translate with your AI provider"), cx);
            });
            cx.observe(&input, |this, _, cx| {
                if let Some(dlg) = &mut this.translator_dialog {
                    dlg.pending_choice = None;
                    cx.notify();
                }
            })
            .detach();
            let reply_input = cx.new(TextInput::new);
            reply_input.update(cx, |input, cx| {
                input.set_multiline(true, cx);
                input.set_placeholder(&i18n::text("Type Chinese → English or English → Chinese…"), cx);
            });
            cx.observe(&reply_input, |this, _, cx| {
                if let Some(dlg) = &mut this.translator_dialog {
                    dlg.reply_pending_choice = None;
                    cx.notify();
                }
            })
            .detach();
            window.focus(&input.focus_handle(cx));
            self.translator_dialog = Some(TranslatorDialog {
                source_idx: 0,
                target_idx: 0,
                previous_source_lang: None,
                input,
                result: String::new(),
                running: false,
                showing_result: false,
                result_source_text: String::new(),
                error: None,
                pending_choice: None,
                last_pair: ("auto".to_owned(), "zh-en".to_owned()),
                generation: Arc::new(AtomicU64::new(0)),
                segment_progress: None,
                receiver: None,
                reply_mode: false,
                reply_input,
                reply_result: String::new(),
                reply_running: false,
                reply_source_text: String::new(),
                reply_error: None,
                reply_pending_choice: None,
                reply_last_pair: ("auto".to_owned(), "zh-en".to_owned()),
                reply_tone: xcast_core::translator::ReplyTone::Natural,
                reply_use_context: true,
                reply_generation: Arc::new(AtomicU64::new(0)),
                reply_segment_progress: None,
                reply_receiver: None,
            });
            cx.notify();
            return;
        }
        if entry.id == "xcast:quicklink-library" {
            self.enter_subview(
                SubView::QuicklinkLibrary,
                "Search curated Quicklink presets",
                window,
                cx,
            );
            return;
        }
        if entry.id == "xcast:window-switcher" {
            self.enter_subview(
                SubView::WindowSwitcher,
                "Search open windows by title or app",
                window,
                cx,
            );
            return;
        }
        if entry.id == "xcast:window-layouts" {
            self.enter_subview(
                SubView::WindowLayouts,
                "Search saved window layouts",
                window,
                cx,
            );
            return;
        }
        if entry.id == "xcast:auto-quit" {
            self.enter_subview(
                SubView::AutoQuit,
                "Search Auto Quit rules or type app name to add",
                window,
                cx,
            );
            return;
        }
        if entry.id == "xcast:fallback-commands" {
            self.enter_subview(
                SubView::FallbackCommands,
                "Search Fallback Commands",
                window,
                cx,
            );
            return;
        }
        if entry.id == "xcast:online-calculator" {
            self.enter_subview(
                SubView::OnlineCalculator,
                "Online calculator settings (opt-in)",
                window,
                cx,
            );
            return;
        }
        if entry.id == "xcast:backup-schedule" {
            self.enter_subview(
                SubView::BackupSchedule,
                "Scheduled local backups",
                window,
                cx,
            );
            return;
        }
        if entry.id == "xcast:dictate" {
            self.enter_subview(
                SubView::Dictation,
                "Type draft text to format and copy",
                window,
                cx,
            );
            return;
        }
        if entry.id == "xcast:cli-providers" {
            self.enter_subview(
                SubView::CliProviders,
                "Filter CLI AI providers",
                window,
                cx,
            );
            return;
        }
        if entry.id == "xcast:generate-image" {
            self.enter_subview(
                SubView::ImageGeneration,
                "Describe the image to generate…",
                window,
                cx,
            );
            return;
        }
        if entry.id == "xcast:scripts" {
            self.enter_subview(
                SubView::Scripts,
                "Filter scripts or enter folder path to register",
                window,
                cx,
            );
            return;
        }
        if entry.id == "xcast:sync-categories" {
            self.enter_subview(
                SubView::SyncCategories,
                "Filter sync categories or press Enter to toggle",
                window,
                cx,
            );
            return;
        }
        if entry.id == "xcast:cloud-sync" {
            self.action(Action::SyncCloudAccount, window, cx);
            return;
        }
        if entry.id == "xcast:sessions" {
            self.enter_subview(
                SubView::CloudSessions,
                "Filter sessions or type a new device name for rename",
                window,
                cx,
            );
            self.action(Action::CloudSessionsRefresh, window, cx);
            return;
        }
        if entry.id == "xcast:team-sharing" {
            self.enter_subview(
                SubView::CloudTeam,
                "Filter shared items or type invite email / 64-hex token",
                window,
                cx,
            );
            self.action(Action::CloudTeamRefresh, window, cx);
            return;
        }
        if entry.id == "xcast:audit-logs" {
            self.enter_subview(
                SubView::CloudAuditLogs,
                "Filter enterprise audit log events",
                window,
                cx,
            );
            self.action(Action::CloudAuditRefresh, window, cx);
            return;
        }
        if entry.id == "xcast:enterprise-admin" {
            self.enter_subview(
                SubView::CloudEnterpriseAdmin,
                "Filter enterprise state or type domain / SCIM token label",
                window,
                cx,
            );
            self.action(Action::CloudEnterpriseRefresh, window, cx);
            return;
        }
        if entry.id == "xcast:hosted-ai" {
            self.enter_subview(
                SubView::CloudHostedAi,
                "Filter hosted AI teams, models, billing & ledger (Tab for prompt)",
                window,
                cx,
            );
            self.action(Action::CloudHostedAiRefresh, window, cx);
            return;
        }
        if entry.id == "xcast:extension-store" {
            self.enter_subview(
                SubView::ExtensionStore,
                "Filter store packages by name, kind, publisher, digest or safety",
                window,
                cx,
            );
            self.action(Action::StoreRefresh, window, cx);
            return;
        }
        if entry.id == "xcast:enterprise-policy" {
            self.enter_subview(
                SubView::EnterprisePolicy,
                "Filter enterprise policy boundaries",
                window,
                cx,
            );
            return;
        }
        if entry.id == "xcast:keep-awake" {
            self.action(Action::KeepAwakeToggle, window, cx);
            return;
        }
        if entry.id == "xcast:win-restore" {
            self.action(Action::WindowRestore, window, cx);
            return;
        }
        if entry.id == "xcast:win-restore-batch" {
            self.action(Action::WindowRestoreBatch, window, cx);
            return;
        }
        if entry.id == "xcast:tile-app-windows" {
            if let Some((layout, scope)) =
                xcast_launcher::window_tiling::parse_inline_tile_arg(&entry.target)
            {
                match xcast_launcher::platform_ops::tile_app_windows(
                    &xcast_core::window_layouts::AppMatch::ActiveApp,
                    None,
                    scope,
                    layout,
                    self.window_gaps,
                    &mut self.window_undo,
                    Some(&mut self.window_pinned),
                ) {
                    Ok(msg) => self.status = msg,
                    Err(error) => self.status = error.to_string(),
                }
                cx.notify();
                return;
            }
            self.open_tile_app_windows_subview(None, None, window, cx);
            return;
        }
        if let Some(layout) =
            xcast_launcher::window_tiling::quick_tile_layout_for_command_id(&entry.id)
        {
            match xcast_launcher::platform_ops::tile_app_windows(
                &xcast_core::window_layouts::AppMatch::ActiveApp,
                None,
                xcast_core::window_layouts::TileScope::ActiveDisplay,
                layout,
                self.window_gaps,
                &mut self.window_undo,
                Some(&mut self.window_pinned),
            ) {
                Ok(msg) => self.status = msg,
                Err(error) => self.status = error.to_string(),
            }
            cx.notify();
            return;
        }
        if entry.id == "xcast:move-tiled-next-display" {
            match xcast_launcher::platform_ops::move_tiled_windows_to_display(
                None,
                Some(xcast_core::window_layouts::DisplayMoveDirection::Next),
                None,
                self.window_gaps,
                &mut self.window_undo,
                &mut self.window_pinned,
            ) {
                Ok(msg) => self.status = i18n::text(&msg),
                Err(error) => self.status = i18n::text(&error.to_string()),
            }
            cx.notify();
            return;
        }
        if entry.id == "xcast:move-tiled-prev-display" {
            match xcast_launcher::platform_ops::move_tiled_windows_to_display(
                None,
                Some(xcast_core::window_layouts::DisplayMoveDirection::Previous),
                None,
                self.window_gaps,
                &mut self.window_undo,
                &mut self.window_pinned,
            ) {
                Ok(msg) => self.status = i18n::text(&msg),
                Err(error) => self.status = i18n::text(&error.to_string()),
            }
            cx.notify();
            return;
        }
        if entry.id == "xcast:move-tiled-to-display" {
            let outcome = if entry.target.trim().is_empty() {
                xcast_launcher::platform_ops::move_tiled_windows_to_display(
                    None,
                    Some(xcast_core::window_layouts::DisplayMoveDirection::Next),
                    None,
                    self.window_gaps,
                    &mut self.window_undo,
                    &mut self.window_pinned,
                )
            } else {
                xcast_launcher::platform_ops::move_tiled_windows_by_query(
                    &entry.target,
                    self.window_gaps,
                    &mut self.window_undo,
                    &mut self.window_pinned,
                )
            };
            match outcome {
                Ok(msg) => self.status = i18n::text(&msg),
                Err(error) => self.status = i18n::text(&error.to_string()),
            }
            cx.notify();
            return;
        }
        if entry.id == "xcast:position-window" {
            if let Some((_, cell, label)) =
                xcast_launcher::window_tiling::parse_inline_position_arg(&entry.target)
            {
                self.window_pinned.clear();
                match xcast_launcher::platform_ops::apply_grid_cell_to_window(
                    None,
                    cell,
                    Some(&label),
                    None,
                    self.window_gaps,
                    &mut self.window_undo,
                ) {
                    Ok(msg) => self.status = msg,
                    Err(error) => self.status = error.to_string(),
                }
                cx.notify();
                return;
            }
            self.open_position_window_subview(None, window, cx);
            return;
        }
        if let Some(preset_id) = entry.id.strip_prefix("xcast:win:") {
            if let Some(preset) = xcast_core::window_layouts::WindowPreset::from_id(preset_id) {
                self.window_pinned.clear();
                match xcast_launcher::platform_ops::apply_window_preset(
                    preset,
                    self.window_gaps,
                    &mut self.window_undo,
                ) {
                    Ok(label) => self.status = label,
                    Err(error) => self.status = error.to_string(),
                }
                cx.notify();
                return;
            }
        }
        if entry.id == "xcast:popout-notes" {
            self.open_popout_notes_window(None, cx);
            cx.notify();
            return;
        }
        if entry.id == "xcast:create-daily-note" {
            match self.store.open_or_create_today_daily_note() {
                Ok(note) => {
                    self.root_snapshot_dirty = true;
                    self.open_popout_notes_window(Some(note.entry.id), cx);
                    self.status = i18n::text("Opened daily note");
                }
                Err(error) => self.status = error.to_string(),
            }
            cx.notify();
            return;
        }
        if entry.id == "xcast:wrapped-2026" {
            let titles: std::collections::HashMap<String, String> = self
                .index
                .entries()
                .iter()
                .map(|e| (e.id.clone(), e.title.clone()))
                .collect();
            let notes = self
                .store
                .list_notes(xcast_core::notes::NoteSort::UpdatedDesc)
                .map(|v| v.len())
                .unwrap_or(0);
            let calculations = self.store.calculator_history().map(|v| v.len()).unwrap_or(0);
            let all_entries = self.store.list().unwrap_or_default();
            let snippets = all_entries.iter().filter(|e| e.kind == EntryKind::Snippet).count();
            let quicklinks = all_entries.iter().filter(|e| e.kind == EntryKind::Quicklink).count();
            let ai_hist = xcast_core::ai_history::History::load(&xcast_core::ai_history::path())
                .unwrap_or_default();
            let ai_chats = ai_hist.conversations.len();
            let ai_messages = ai_hist.conversations.iter().map(|c| c.messages.len()).sum();
            let dictations = xcast_core::dictation::load_dictation_history()
                .map(|h| h.entries.len())
                .unwrap_or(0);
            let translations = xcast_core::translator::TranslationHistory::load_from(
                &xcast_core::translator::TranslationHistory::default_path(),
            )
            .map(|h| h.entries.len())
            .unwrap_or(0);
            let clipboard_items = self.store.clipboard_history("", 500).map(|v| v.len()).unwrap_or(0);
            let summary = xcast_core::wrapped::compute_wrapped_summary(
                2026,
                &self.usage,
                &titles,
                xcast_core::wrapped::WrappedCounts {
                    notes,
                    calculations,
                    snippets,
                    quicklinks,
                    ai_chats,
                    ai_messages,
                    dictations,
                    translations,
                    clipboard_items,
                },
            );
            let md = xcast_core::wrapped::render_wrapped_markdown(&summary);
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(md));
            let export_dir = std::env::var_os("HOME")
                .or_else(|| std::env::var_os("USERPROFILE"))
                .map(std::path::PathBuf::from)
                .map(|h| {
                    let desktop = h.join("Desktop");
                    if desktop.is_dir() { desktop } else { h }
                })
                .unwrap_or_else(|| std::path::PathBuf::from("."));
            let svg = xcast_core::wrapped::render_wrapped_wallpaper_svg(&summary);
            let png = xcast_core::wrapped::render_wrapped_wallpaper_png(&summary);
            let svg_path = export_dir.join("XCast-Wrapped-2026.svg");
            let png_path = export_dir.join("XCast-Wrapped-2026.png");
            match xcast_core::wrapped::export_wrapped_file(&svg_path, svg.as_bytes())
                .and_then(|_| xcast_core::wrapped::export_wrapped_file(&png_path, &png))
            {
                Ok(_) => {
                    self.status = format!(
                        "{}: {}",
                        i18n::text("Copied Wrapped 2026 summary & exported wallpapers"),
                        export_dir.display()
                    );
                }
                Err(error) => self.status = error.to_string(),
            }
            cx.notify();
            return;
        }
        if entry.id == "xcast:import-mcp-servers" {
            let sources = xcast_core::mcp::discover_local_mcp_import_sources();
            let path = xcast_core::mcp::user_servers_path();
            let mut imported = 0usize;
            for src in sources {
                for srv in src.servers {
                    if xcast_core::mcp::upsert_user_server_at(&path, srv).is_ok() {
                        imported += 1;
                    }
                }
            }
            self.status = if imported == 0 {
                i18n::text("No importable MCP server configs found in Claude Desktop, Cursor, Windsurf, or Codex.")
            } else {
                format!("{}: {imported}", i18n::text("Imported MCP servers"))
            };
            cx.notify();
            return;
        }
        if entry.id == "xcast:popout-ai-chat" {
            self.open_popout_ai_window(cx);
            cx.notify();
            return;
        }
        if let Some(cmd_id) = entry.id.strip_prefix("xcast:ai-cmd:") {
            self.ai_commands_cache = xcast_core::ai_commands::load_all_commands()
                .unwrap_or_else(|_| xcast_core::ai_commands::builtin_commands());
            self.root_snapshot_dirty = true;
            if let Some(cmd) = self
                .ai_commands_cache
                .iter()
                .find(|c| c.id == cmd_id)
                .cloned()
            {
                let mut state = ai::AiState::new(cx);
                state.tools = cmd.allow_tools;
                state.reasoning_effort = cmd.reasoning_effort;
                state
                    .prompt
                    .update(cx, |input, cx| input.set_text(&cmd.prompt, cx));
                state.status = format!("{} · {}", i18n::text("AI Command"), cmd.title);
                let prompt = state.prompt.clone();
                self.ai = Some(state);
                self.enable_inline_emoji(&prompt, cx);
                if let Some(state) = &self.ai {
                    ai::focus_active(state, window, cx);
                }
                cx.notify();
            } else {
                self.status = i18n::text("Saved AI command not found");
                cx.notify();
            }
            return;
        }
        if entry.id == "xcast:backup-export" {
            self.backup_transfer = Some(BackupTransfer::ExportOptions {
                selection: xcast_core::BackupSelection::default(),
            });
            cx.notify();
            return;
        }
        if entry.id == "xcast:backup-import" {
            self.begin_backup_import(window, cx);
            return;
        }
        if entry.id == "xcast:rayconfig-export" {
            self.begin_rayconfig_export(window, cx);
            return;
        }
        if entry.id == "xcast:rayconfig-import" {
            self.begin_rayconfig_import(window, cx);
            return;
        }
        if let Some(subview) = self.subview.clone() {
            match subview {
                SubView::ClipboardHistory { .. } => {
                    if let Some(clip) = self.clipboard_cache.get(self.selected) {
                        if clip.is_file()
                            && self.clipboard_file_status.get(&clip.id)
                                == Some(&ClipboardFileAvailability::Missing)
                        {
                            self.status = i18n::text(
                                "File unavailable — original file was deleted or moved",
                            );
                            cx.notify();
                            return;
                        }
                        if clip.has_plain_text {
                            if let Some(text) = self
                                .store
                                .clipboard_item_by_id(&clip.id)
                                .ok()
                                .flatten()
                                .and_then(|full| full.text)
                            {
                                cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                                self.record_seen_clipboard_text(text);
                                self.status = i18n::text("Copied to clipboard");
                                dismiss_launcher_window(window, cx);
                                cx.notify();
                                return;
                            }
                        }
                        if let Some(first_path) = clipboard_item_paths(clip).first() {
                            let path_str = first_path.to_string_lossy().into_owned();
                            cx.write_to_clipboard(ClipboardItem::new_string(path_str.clone()));
                            self.record_seen_clipboard_text(path_str);
                            self.status = i18n::text("Copied file path to clipboard");
                            dismiss_launcher_window(window, cx);
                            cx.notify();
                        }
                    }
                    return;
                }
                SubView::FileSearch => {
                    self.action(Action::FileOpen, window, cx);
                    return;
                }
                SubView::Games => {
                    self.action(Action::GameLaunch, window, cx);
                    return;
                }
                SubView::Processes => {
                    self.action(Action::ProcessQuit, window, cx);
                    return;
                }
                SubView::SystemCommands => {
                    if let Some(spec) = xcast_launcher::platform_ops::system_commands()
                        .into_iter()
                        .find(|c| c.id == entry.target)
                    {
                        if spec.destructive {
                            self.pending_system_command = Some(spec);
                            cx.notify();
                        } else {
                            match xcast_launcher::platform_ops::run_system_command(spec.id) {
                                Ok(label) => self.status = label,
                                Err(err) => self.status = err.to_string(),
                            }
                            cx.notify();
                        }
                    }
                    return;
                }
                SubView::Preferences => {
                    match entry.id.as_str() {
                        "pref:language" => self.action(Action::Language, window, cx),
                        "pref:region" => {
                            self.enter_subview(
                                SubView::Region,
                                "Search regions (US, GB, DE, JP, CN…)",
                                window,
                                cx,
                            );
                        }
                        "pref:extensions" => {
                            self.enter_subview(
                                SubView::Extensions {
                                    selected_extension: None,
                                },
                                "Filter extensions and commands",
                                window,
                                cx,
                            );
                        }
                        "pref:appearance" => self.action(Action::Theme, window, cx),
                        "pref:themes" => {
                            self.enter_subview(SubView::Themes, "Search color themes", window, cx);
                        }
                        "pref:autostart" => self.action(Action::ToggleAutostart, window, cx),
                        "pref:background" => {
                            self.action(Action::ToggleBackgroundClose, window, cx);
                        }
                        "pref:online-calc" => {
                            self.enter_subview(
                                SubView::OnlineCalculator,
                                "Online calculator settings (opt-in)",
                                window,
                                cx,
                            );
                        }
                        "pref:fallback-commands" => {
                            self.enter_subview(
                                SubView::FallbackCommands,
                                "Search Fallback Commands",
                                window,
                                cx,
                            );
                        }
                        "pref:backup-schedule" => {
                            self.enter_subview(
                                SubView::BackupSchedule,
                                "Scheduled local backups",
                                window,
                                cx,
                            );
                        }
                        "pref:sync-categories" => {
                            self.enter_subview(
                                SubView::SyncCategories,
                                "Filter sync categories",
                                window,
                                cx,
                            );
                        }
                        "pref:cloud-sync" => self.action(Action::SyncCloudAccount, window, cx),
                        _ => {}
                    }
                    return;
                }
                SubView::Themes => {
                    if entry.id == "theme-reset" {
                        self.action(Action::ThemeReset, window, cx);
                    } else if let Some(preset) = theme::CustomTheme::presets()
                        .into_iter()
                        .find(|p| p.name == entry.target)
                    {
                        if let Err(err) = theme::CustomTheme::save_active(Some(&preset)) {
                            self.status = err.to_string();
                        } else {
                            cx.global_mut::<theme::Theme>().custom = Some(preset.clone());
                            self.status = format!("{}: {}", i18n::text("Theme applied"), preset.name);
                            self.refresh(cx);
                        }
                    }
                    return;
                }
                SubView::TagBrowser { selected_tag: None } => {
                    self.subview = Some(SubView::TagBrowser {
                        selected_tag: Some(entry.target),
                    });
                    self.input.update(cx, |input, cx| {
                        input.set_placeholder(&i18n::text("Filter tagged items"), cx);
                        input.set_text("", cx);
                    });
                    self.selected = 0;
                    self.refresh(cx);
                    return;
                }
                SubView::Focus => {
                    if entry.id == "focus:toggle" {
                        self.action(Action::FocusTogglePause, window, cx);
                    } else if entry.id == "focus:extend" {
                        self.action(Action::FocusExtend15, window, cx);
                    } else if entry.id == "focus:stop" {
                        self.action(Action::FocusStop, window, cx);
                    } else if let Some(mins_str) = entry.id.strip_prefix("focus:start:") {
                        if let Ok(mins) = mins_str.parse::<u64>() {
                            self.action(Action::FocusStart(mins), window, cx);
                        }
                    }
                    return;
                }
                SubView::QuicklinkLibrary => {
                    self.action(Action::QuicklinkInstallPreset, window, cx);
                    return;
                }
                SubView::WindowSwitcher => {
                    self.action(Action::WindowFocus, window, cx);
                    return;
                }
                SubView::WindowLayouts => {
                    if entry.id == "layout:capture" {
                        self.action(Action::WindowCaptureLayout, window, cx);
                    } else {
                        self.action(Action::WindowApplyLayout, window, cx);
                    }
                    return;
                }
                SubView::TileAppWindows => {
                    if entry.id == "tile:restore-batch" {
                        self.action(Action::WindowRestoreBatch, window, cx);
                    } else {
                        self.action(Action::WindowTileApply, window, cx);
                    }
                    return;
                }
                SubView::PositionWindow => {
                    self.action(Action::WindowPositionApply, window, cx);
                    return;
                }
                SubView::AutoQuit => {
                    self.action(Action::AutoQuitToggle, window, cx);
                    return;
                }
                SubView::FallbackCommands => {
                    self.action(Action::FallbackToggle, window, cx);
                    return;
                }
                SubView::Region => {
                    let next_region = if entry.id == "region:system" {
                        None
                    } else {
                        Some(entry.target.clone())
                    };
                    let updated = xcast_core::GeneralSettings {
                        region: next_region,
                    };
                    match updated.save_to(&xcast_core::GeneralSettings::default_path()) {
                        Ok(()) => {
                            self.general_settings = updated;
                            self.status = format!(
                                "{}: {}",
                                i18n::text("Region updated"),
                                format_region_summary(&self.general_settings)
                            );
                            self.refresh(cx);
                        }
                        Err(err) => {
                            self.status = err.to_string();
                            cx.notify();
                        }
                    }
                    return;
                }
                SubView::OnlineCalculator => {
                    if entry.id == "ocalc:stocks-toggle" {
                        self.action(Action::OnlineCalcToggleStocks, window, cx);
                    } else if entry.id == "ocalc:stocks-config" {
                        self.action(Action::OnlineCalcConfigureStocks, window, cx);
                    } else {
                        self.action(Action::OnlineCalcToggle, window, cx);
                    }
                    return;
                }
                SubView::Extensions {
                    selected_extension: None,
                } => {
                    self.action(Action::ExtensionOpen, window, cx);
                    return;
                }
                SubView::Extensions {
                    selected_extension: Some(_),
                } => {
                    if entry.id.starts_with("ext:toggle-all:") {
                        self.action(Action::ExtensionToggleAll, window, cx);
                    } else {
                        self.action(Action::ExtensionCommandToggle, window, cx);
                    }
                    return;
                }
                SubView::BackupSchedule => {
                    if entry.id == "backup-sched:cycle" {
                        self.action(Action::BackupScheduleCycle, window, cx);
                    } else if entry.id == "backup-sched:run" {
                        match xcast_core::run_scheduled_backup_if_due(
                            &self.store,
                            &xcast_core::BackupScheduleConfig::default_path(),
                            xcast_core::focus::unix_now(),
                            true,
                        ) {
                            Ok(Some(path)) => {
                                self.status = format!(
                                    "{}: {}",
                                    i18n::text("Scheduled backup saved"),
                                    path.display()
                                );
                            }
                            Ok(None) => {}
                            Err(err) => self.status = err.to_string(),
                        }
                        self.refresh(cx);
                    }
                    return;
                }
                SubView::Dictation => {
                    if entry.id == "dict:style" {
                        self.action(Action::DictateStyleCycle, window, cx);
                    } else if entry.id == "dict:ai-cleanup" {
                        self.action(Action::DictateAiCleanupToggle, window, cx);
                    } else if entry.id == "dict:clear-history" {
                        self.action(Action::DictateClearHistory, window, cx);
                    } else if entry.id.starts_with("dict:hist:") {
                        cx.write_to_clipboard(ClipboardItem::new_string(entry.target.clone()));
                        self.status = i18n::text("Copied");
                        cx.notify();
                    } else {
                        self.action(Action::DictateFormat, window, cx);
                    }
                    return;
                }
                SubView::CliProviders => {
                    self.action(Action::CliProviderInstallPreset, window, cx);
                    return;
                }
                SubView::ImageGeneration => {
                    if entry.id == "imggen:open-last" {
                        match xcast_launcher::platform_ops::open_local_path(
                            std::path::Path::new(&entry.target),
                        ) {
                            Ok(()) => {
                                self.reset_to_root_search(window, cx);
                                dismiss_launcher_window(window, cx);
                            }
                            Err(err) => {
                                self.status = err.to_string();
                                cx.notify();
                            }
                        }
                    } else {
                        self.action(Action::ImageGenRun, window, cx);
                    }
                    return;
                }
                SubView::Scripts => {
                    if entry.id == "scripts:register" {
                        self.action(Action::ScriptRegisterFolder, window, cx);
                    } else if entry.id == "scripts:rescan" || entry.id.starts_with("scripts:folder:") {
                        self.action(Action::ScriptRescanFolders, window, cx);
                    } else if entry.kind == EntryKind::ScriptCommand {
                        self.activate_script_entry(&entry, window, cx);
                    }
                    return;
                }
                SubView::SyncCategories => {
                    if entry.id == "sync-action:now" {
                        self.action(Action::SyncNow, window, cx);
                    } else if entry.id == "sync-action:toggle-bg" {
                        self.action(Action::SyncToggleBackground, window, cx);
                    } else if entry.id == "sync-action:account" {
                        self.action(Action::SyncCloudAccount, window, cx);
                    } else if entry.id == "sync-cat-reset" {
                        self.action(Action::SyncCategoryReset, window, cx);
                    } else if entry.id.starts_with("sync-cat:") {
                        self.action(Action::SyncCategoryToggle, window, cx);
                    }
                    return;
                }
                SubView::EnterprisePolicy
                | SubView::CalculatorHistory
                | SubView::TagBrowser { selected_tag: Some(_) } => {}
                SubView::CloudSessions => {
                    if entry.id == "cloud:signin" {
                        self.action(Action::SyncCloudAccount, window, cx);
                    } else if entry.id == "cloud:sessions-empty" {
                        self.action(Action::CloudSessionsRefresh, window, cx);
                    }
                    return;
                }
                SubView::CloudTeam => {
                    if entry.id == "cloud:signin" {
                        self.action(Action::SyncCloudAccount, window, cx);
                    } else if entry.id == "cloud:team-empty" || entry.id == "cloud:team-header" {
                        self.action(Action::CloudTeamRefresh, window, cx);
                    } else if entry.id.starts_with("team-item:") {
                        self.action(Action::CloudTeamImportItem, window, cx);
                    }
                    return;
                }
                SubView::CloudAuditLogs => {
                    if entry.id == "cloud:signin" {
                        self.action(Action::SyncCloudAccount, window, cx);
                    } else if entry.id == "cloud:audit-empty" {
                        self.action(Action::CloudAuditRefresh, window, cx);
                    }
                    return;
                }
                SubView::CloudEnterpriseAdmin => {
                    if entry.id == "cloud:signin" {
                        self.action(Action::SyncCloudAccount, window, cx);
                    } else if entry.id == "cloud:enterprise-empty" || entry.id == "ent:team" {
                        self.action(Action::CloudEnterpriseRefresh, window, cx);
                    } else if entry.id == "ent:sso" {
                        self.action(Action::CloudEnterpriseCopySamlMetadata, window, cx);
                    } else if entry.id == "ent:saml-import" {
                        self.action(Action::CloudEnterpriseImportSamlMetadata, window, cx);
                    } else if entry.id == "ent:pol:require_sso" {
                        self.action(Action::CloudEnterpriseToggleRequireSso, window, cx);
                    } else if entry.id == "ent:pol:require_2fa" {
                        self.action(Action::CloudEnterpriseToggleRequire2fa, window, cx);
                    } else if entry.id == "ent:pol:sync_require_e2ee" {
                        self.action(Action::CloudEnterpriseToggleRequireE2ee, window, cx);
                    } else if entry.id.starts_with("ent:domain:") {
                        self.action(Action::CloudEnterpriseDomainVerify, window, cx);
                    } else if entry.id == "ent:audit-prune" {
                        self.action(Action::CloudEnterpriseAuditPrune, window, cx);
                    }
                    return;
                }
                SubView::CloudHostedAi => {
                    if entry.id == "cloud:signin" {
                        self.action(Action::SyncCloudAccount, window, cx);
                    } else if entry.id == "hosted-ai:empty" {
                        self.action(Action::CloudHostedAiRefresh, window, cx);
                    } else if entry.id == "hosted-ai:team" {
                        self.action(Action::CloudHostedAiCycleTeam, window, cx);
                    } else if entry.id == "hosted-ai:billing" {
                        self.action(Action::CloudHostedAiRefresh, window, cx);
                    } else if entry.id == "hosted-ai:prompt" {
                        let has_prompt =
                            !self.cloud_hosted_ai_prompt.read(cx).text().trim().is_empty();
                        if has_prompt {
                            self.action(Action::CloudHostedAiSendPrompt, window, cx);
                        } else {
                            window.focus(&self.cloud_hosted_ai_prompt.focus_handle(cx));
                            self.status = i18n::text(
                                "Type your hosted team AI prompt and press Enter or Ctrl+Enter",
                            );
                            cx.notify();
                        }
                    } else if let Some(model) = entry.id.strip_prefix("hosted-ai:model:") {
                        self.cloud_hosted_ai_selected_model = Some(model.to_owned());
                        self.status = format!("Selected hosted AI model: {model}");
                        self.refresh(cx);
                    }
                    return;
                }
                SubView::ExtensionStore => {
                    if entry.id == "store:configure" {
                        self.action(Action::SyncCloudAccount, window, cx);
                    } else if entry.id == "store:empty" {
                        self.action(Action::StoreRefresh, window, cx);
                    } else if entry.id.starts_with("store:archive:")
                        || entry.id.starts_with("store:container:")
                    {
                        self.action(Action::StoreCopyDigest, window, cx);
                    } else if entry.id.starts_with("store:restriction:") {
                        self.action(Action::StoreCopyPublisher, window, cx);
                    }
                    return;
                }
            }
        }
        if entry.id == "xcast:ai-commands" {
            self.open_local_ai_with_query("", window, cx);
            cx.notify();
            return;
        }
        if entry.kind == EntryKind::Note {
            self.edit(entry, "", true, window, cx);
            cx.notify();
            return;
        }
        if self.launching { return; }
        if entry.id.starts_with("xcast:fallback:") {
            if !is_valid_fallback_url(&entry.target) {
                self.status = i18n::text("Fallback URL must be a valid http(s) URL");
                cx.notify();
                return;
            }
            let mut browser_entry = entry;
            browser_entry.kind = EntryKind::Quicklink;
            self.launch_entry(browser_entry, window, cx);
            return;
        }
        if entry.kind == EntryKind::ScriptCommand {
            self.activate_script_entry(&entry, window, cx);
            return;
        }
        if entry.kind == EntryKind::Application {
            self.launch_entry(entry, window, cx);
        } else if matches!(entry.kind, EntryKind::Quicklink | EntryKind::Snippet) {
            self.status.clear();
            let prepared = if entry.kind == EntryKind::Quicklink {
                resolve_quicklink_application(&self.store, &entry).and_then(|_| {
                    snippet::prepare_quicklink(&self.store, &entry.target)
                })
            } else { snippet::prepare(&self.store, &entry.target) };
            match prepared {
                Ok((prepared_snippet, arguments)) if arguments.is_empty() && !(entry.kind == EntryKind::Quicklink && prepared_snippet.uses_selection().unwrap_or(false)) => {
                    if entry.kind == EntryKind::Quicklink {
                        match snippet::render_quicklink(&prepared_snippet, &[], None, || {
                            Ok(cx.read_from_clipboard().and_then(|item| item.text()))
                        }) {
                            Ok(target) => { let mut rendered = entry; rendered.target = target; self.launch_entry(rendered, window, cx); }
                            Err(error) => self.status = error.to_string(),
                        }
                    } else {
                        match snippet::render(&prepared_snippet, &[], || {
                            Ok(cx.read_from_clipboard().and_then(|item| item.text()))
                        }) {
                            Ok(value) => self.copy_snippet(&entry, value, cx),
                            Err(error) => self.status = error.to_string(),
                        }
                    }
                }
                Ok((prepared_snippet, arguments)) => {
                    let fields: Vec<_> = arguments.into_iter().map(|argument| {
                        let input = cx.new(TextInput::new);
                        input.update(cx, |input, cx| {
                            input.set_placeholder(if argument.placeholder.is_empty() { &argument.name } else { &argument.placeholder }, cx);
                            if !argument.options.is_empty() { input.set_editable(false, cx); }
                        });
                        (argument, input)
                    }).collect();
                    let selection = if entry.kind == EntryKind::Quicklink && prepared_snippet.uses_selection().unwrap_or(false) {
                        let input = cx.new(TextInput::new);
                        input.update(cx, |input, cx| { input.set_multiline(true, cx); input.set_placeholder(&i18n::text("Selection text"), cx); });
                        Some(input)
                    } else { None };
                    if let Some(input) = fields.first().map(|(_, input)| input).or(selection.as_ref()) { window.focus(&input.focus_handle(cx)); }
                    self.snippet_arguments = Some(SnippetArguments { entry, prepared_snippet: Some(prepared_snippet), fields, selection });
                }
                Err(error) => self.status = error.to_string(),
            }
        } else if entry.kind == EntryKind::Calculator {
            cx.write_to_clipboard(ClipboardItem::new_string(entry.target.clone()));
            self.status = i18n::text("Copied");
            if let Err(error) = self.store.record_calculation(&entry) {
                self.status = error.to_string();
            }
            if !self.in_calculator_history() {
                if let Err(error) = self.store.record_launcher_use(&entry.id) {
                    self.status = error.to_string();
                } else {
                    self.root_snapshot_dirty = true;
                }
            }
        }
        self.refresh(cx);
    }

    fn launch_entry(&mut self, entry: Entry, window: &mut Window, cx: &mut Context<Self>) {
        if self.launching { return; }
        let open_with = match resolve_quicklink_application(&self.store, &entry) {
            Ok(app) => app,
            Err(error) => {
                self.status = error.to_string();
                cx.notify();
                return;
            }
        };
        self.launching = true;
        let task_entry = entry.clone();
        let task = cx.background_executor().spawn(async move {
            if task_entry.kind == EntryKind::Application {
                xcast_launcher::launch_application(&task_entry)
            } else {
                xcast_launcher::open_quicklink_with(&task_entry, open_with.as_deref())
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.launching = false;
                match result {
                    Ok(()) => {
                        let record_error = this.store.record_launcher_use(&entry.id).err();
                        if record_error.is_none() {
                            this.root_snapshot_dirty = true;
                        }
                        if should_reset_and_dismiss_on_external_launch(entry.kind, &entry.id) {
                            this.reset_to_root_search(window, cx);
                            if let Some(error) = record_error {
                                this.status = error.to_string();
                                cx.notify();
                            }
                            dismiss_launcher_window(window, cx);
                        } else {
                            if let Some(error) = record_error {
                                this.status = error.to_string();
                            }
                            this.refresh(cx);
                        }
                    }
                    Err(error) => {
                        this.status = error.to_string();
                        this.refresh(cx);
                        if !window.is_window_active() {
                            activate_launcher(this, window, cx);
                        }
                    }
                }
            });
        }).detach();
    }

    fn choose_snippet_import(&mut self, kind: TransferKind, window: &mut Window, cx: &mut Context<Self>) {
        self.snippet_transfer_generation += 1;
        let generation = self.snippet_transfer_generation;
        self.snippet_transfer = Some(SnippetTransfer::ChoosingImport(generation));
        self.status.clear();
        let dialog_guard = self.enter_native_dialog();
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: matches!(
                kind,
                TransferKind::Snippets(SnippetImportSource::Auto | SnippetImportSource::Alfred)
            ),
            multiple: false,
            prompt: Some(
                match kind {
                    TransferKind::Snippets(SnippetImportSource::Auto) => {
                        "Choose Snippets JSON, Alfred Snippet/Folder, or macOS Text Replacements (.plist)"
                    }
                    TransferKind::Snippets(SnippetImportSource::Alfred) => {
                        "Choose Alfred Snippet JSON File or Collection Folder"
                    }
                    TransferKind::Snippets(SnippetImportSource::MacosTextReplacements) => {
                        "Choose macOS Text Replacements (.plist)"
                    }
                    TransferKind::Quicklinks => "Choose Quicklinks JSON",
                }
                .into(),
            ),
        });
        cx.spawn_in(window, async move |this, cx| {
            let receiver_result = receiver.await;
            drop(dialog_guard);
            let path = match receiver_result {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                Ok(Ok(None)) => None,
                result => {
                    let _ = this.update_in(cx, |this, window, cx| {
                        if matches!(this.snippet_transfer, Some(SnippetTransfer::ChoosingImport(g)) if g == generation) {
                            this.snippet_transfer = None;
                            window.focus(&this.input.focus_handle(cx));
                            this.status = format!("File picker failed: {result:?}");
                            cx.notify();
                        }
                    });
                    return;
                }
            };
            let Some(path) = path else {
                let _ = this.update_in(cx, |this, window, cx| { if matches!(this.snippet_transfer, Some(SnippetTransfer::ChoosingImport(g)) if g == generation) { this.snippet_transfer = None; window.focus(&this.input.focus_handle(cx)); cx.notify(); } });
                return;
            };
            let valid = this.update_in(cx, |this, _, cx| {
                if matches!(this.snippet_transfer, Some(SnippetTransfer::ChoosingImport(g)) if g == generation) {
                    this.snippet_transfer = Some(SnippetTransfer::Loading(generation));
                    cx.notify(); true
                } else { false }
            }).unwrap_or(false);
            if !valid { return; }
            let task = cx.background_executor().spawn(async move {
                match kind {
                    TransferKind::Snippets(source) => {
                        read_snippets_for_import(&path, source).map(|(source_label, items)| {
                            TransferItems::Snippets {
                                items,
                                source_label,
                            }
                        })
                    }
                    TransferKind::Quicklinks => {
                        xcast_core::quicklink_json::read(&path).map(TransferItems::Quicklinks)
                    }
                }
            });
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if matches!(this.snippet_transfer, Some(SnippetTransfer::Loading(g)) if g == generation) {
                    match result {
                        Ok(items) => this.snippet_transfer = Some(SnippetTransfer::Review(items)),
                        Err(error) => { this.snippet_transfer = None; this.status = format!("Import failed: {error:#}"); window.focus(&this.input.focus_handle(cx)); }
                    }
                    cx.notify();
                }
            });
        }).detach();
        cx.notify();
    }

    fn choose_snippet_export(&mut self, kind: TransferKind, window: &mut Window, cx: &mut Context<Self>) {
        self.snippet_transfer_generation += 1;
        let generation = self.snippet_transfer_generation;
        self.snippet_transfer = Some(SnippetTransfer::ChoosingExport(generation));
        let directory = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        let dialog_guard = self.enter_native_dialog();
        let receiver = cx.prompt_for_new_path(&directory, Some(match kind { TransferKind::Snippets(_) => "snippets.json", TransferKind::Quicklinks => "quicklinks.json" }));
        cx.spawn_in(window, async move |this, cx| {
            let result = receiver.await;
            drop(dialog_guard);
            let path = this.update_in(cx, |this, _, cx| {
                if !matches!(this.snippet_transfer, Some(SnippetTransfer::ChoosingExport(g)) if g == generation) { return None; }
                let path = match result {
                    Ok(Ok(Some(path))) => { this.snippet_transfer = Some(SnippetTransfer::Exporting(generation)); Some(path) }
                    Ok(Ok(None)) => { this.snippet_transfer = Some(SnippetTransfer::ExportDisclosure(kind)); None }
                    error => { this.snippet_transfer = Some(SnippetTransfer::ExportDisclosure(kind)); this.status = format!("File picker failed: {error:?}"); None }
                };
                cx.notify(); path
            }).ok().flatten();
            let Some(path) = path else { return; };
            let task = cx.background_executor().spawn(async move {
                let store = Store::open(&default_db_path())?;
                match kind {
                    TransferKind::Snippets(_) => { let items = store.export_snippets()?; xcast_core::snippet_json::write(&path, &items)?; Ok::<_, anyhow::Error>(items.len()) }
                    TransferKind::Quicklinks => { let items = store.export_quicklinks()?; xcast_core::quicklink_json::write(&path, &items)?; Ok(items.len()) }
                }
            });
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if !matches!(this.snippet_transfer, Some(SnippetTransfer::Exporting(g)) if g == generation) { return; }
                match result {
                    Ok(count) => { this.snippet_transfer = None; this.status = format!("Exported {count} {}", match kind { TransferKind::Snippets(_) => "snippets", TransferKind::Quicklinks => "quicklinks" }); window.focus(&this.input.focus_handle(cx)); }
                    Err(error) => { this.snippet_transfer = Some(SnippetTransfer::ExportDisclosure(kind)); this.status = format!("Export failed: {error:#}"); }
                }
                cx.notify();
            });
        }).detach();
        cx.notify();
    }

    fn confirm_snippet_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(SnippetTransfer::Review(items)) = &self.snippet_transfer else { return; };
        let items = items.clone();
        self.snippet_transfer_generation += 1;
        let generation = self.snippet_transfer_generation;
        self.snippet_transfer = Some(SnippetTransfer::Importing(generation));
        self.status.clear();
        let task = cx.background_executor().spawn(async move {
            let result = Store::open(&default_db_path()).and_then(|store| match &items {
                TransferItems::Snippets { items, source_label } => store.import_snippets(items).map(|r| format!("Imported {} snippets ({source_label}) · {} keywords inactive because they are already in use", r.imported, r.inactive_keywords)),
                TransferItems::Quicklinks(items) => store.import_quicklinks(items).map(|r| format!("Imported {} quicklinks · {} duplicates skipped", r.imported, r.skipped_duplicates)),
            });
            (items, result)
        });
        cx.spawn_in(window, async move |this, cx| {
            let (items, result) = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if !matches!(this.snippet_transfer, Some(SnippetTransfer::Importing(g)) if g == generation) { return; }
                match result {
                    Ok(result) => { this.snippet_transfer = None; this.status = result; this.root_snapshot_dirty = true; this.refresh(cx); window.focus(&this.input.focus_handle(cx)); }
                    Err(error) => { this.snippet_transfer = Some(SnippetTransfer::Review(items)); this.status = format!("Import failed: {error:#}"); }
                }
                cx.notify();
            });
        }).detach();
        cx.notify();
    }

    fn copy_snippet(&mut self, entry: &Entry, value: String, cx: &mut Context<Self>) {
        let final_text = match resolve_nested_snippet_text(&self.store, &value) {
            Ok(expanded) => expanded,
            Err(error) => {
                self.status = error.to_string();
                return;
            }
        };
        let format = self
            .store
            .content_document(&entry.id)
            .ok()
            .flatten()
            .map(|d| d.metadata.snippet_format)
            .unwrap_or_default();
        let copy_payload = if format == xcast_core::SnippetFormat::Plain {
            final_text
        } else {
            xcast_core::render_snippet_html(&final_text, format).unwrap_or(final_text)
        };
        cx.write_to_clipboard(ClipboardItem::new_string(copy_payload));
        self.status = i18n::text("Copied");
        if let Err(error) = self.store.record_launcher_use(&entry.id) { self.status = error.to_string(); } else { self.root_snapshot_dirty = true; }
    }

    fn leave_emoji_variants(&mut self, cx: &mut Context<Self>) {
        let source = self.emoji_variant_source.take();
        let source_ai = std::mem::take(&mut self.emoji_variant_source_ai);
        self.emoji_variant_ai_query = None;
        let query = std::mem::take(&mut self.emoji_variant_query);
        let id = source.map(|value| format!("emoji:{value}"));
        self.emoji_variant_restore = id.as_ref().map(|id| (source_ai, id.clone()));
        self.input.update(cx, |input, cx| input.set_text(&query, cx));
        self.refresh(cx);
        self.selected = emoji_source_selection(&self.results, self.emoji_local_count, self.emoji_ai_showing, source_ai, id.as_deref());
        self.scroll.scroll_to_item(self.selected_scroll_index(), ScrollStrategy::Top);
    }

    fn enter_subview(
        &mut self,
        subview: SubView,
        placeholder: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.subview.is_none() {
            self.root_query = self.input.read(cx).text().to_owned();
            self.root_selected_id = self.results.get(self.selected).map(|entry| entry.id.clone());
        }
        self.subview = Some(subview);
        self.status.clear();
        self.input.update(cx, |input, cx| {
            input.set_placeholder(&i18n::text(placeholder), cx);
            input.set_text("", cx);
        });
        self.selected = 0;
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        self.refresh(cx);
        window.focus(&self.input.focus_handle(cx));
    }

    fn open_local_ai_with_query(
        &mut self,
        query: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let state = ai::AiState::new(cx);
        let trimmed = query.trim();
        if !trimmed.is_empty() {
            state.prompt.update(cx, |input, cx| input.set_text(trimmed, cx));
        }
        let prompt = state.prompt.clone();
        self.ai = Some(state);
        self.enable_inline_emoji(&prompt, cx);
        if let Some(state) = &self.ai {
            ai::focus_active(state, window, cx);
        }
    }

    fn sync_selected_file_preview(&mut self) {
        if !matches!(self.subview, Some(SubView::FileSearch)) {
            return;
        }
        let Some(file) = self.file_search_results.get(self.selected) else {
            self.file_preview_cache = None;
            return;
        };
        if self
            .file_preview_cache
            .as_ref()
            .is_some_and(|(cached_path, _)| cached_path == &file.path)
        {
            return;
        }
        self.file_preview_cache = xcast_launcher::platform_ops::inspect_file_preview(&file.path)
            .ok()
            .map(|info| (file.path.clone(), info));
    }

    fn sync_selected_clipboard_preview(&mut self) {
        if !matches!(self.subview, Some(SubView::ClipboardHistory { .. })) {
            return;
        }
        let Some(item) = self.clipboard_cache.get(self.selected) else {
            self.clipboard_selected_preview = None;
            return;
        };
        if self
            .clipboard_selected_preview
            .as_ref()
            .is_some_and(|(cached_id, _)| cached_id == &item.id)
        {
            return;
        }
        let body = if item.is_file() && !item.has_plain_text {
            clipboard_item_paths(item)
                .iter()
                .map(|p| p.display().to_string())
                .collect::<Vec<_>>()
                .join("\n")
        } else if item.has_plain_text && (item.char_count > 200 || item.line_count > 1) {
            self.store
                .clipboard_item_by_id(&item.id)
                .ok()
                .flatten()
                .and_then(|full| full.text)
                .map(|text| text.chars().take(1_500).collect::<String>())
                .unwrap_or_else(|| item.preview_text.clone())
        } else if item.has_plain_text {
            item.preview_text.clone()
        } else {
            item.display_title()
                .unwrap_or("")
                .chars()
                .take(1_500)
                .collect()
        };
        self.clipboard_selected_preview = Some((item.id.clone(), body));
    }

    fn record_seen_clipboard_text(&mut self, text: String) {
        self.clipboard_last_change_count = system_clipboard_change_count();
        self.clipboard_last_text =
            (!text.is_empty() && text.len() <= MAX_CLIPBOARD_POLL_TEXT_BYTES).then_some(text);
    }

    fn spawn_clipboard_prune(&mut self, cx: &mut Context<Self>) {
        if self.clipboard_prune_rx.is_some() {
            return;
        }
        self.clipboard_last_prune = Instant::now();
        let db_path = default_db_path();
        let now = xcast_core::focus::unix_now();
        let (tx, rx) = std::sync::mpsc::channel();
        self.clipboard_prune_rx = Some(rx);
        cx.background_executor()
            .spawn(async move {
                let deleted = Store::open(&db_path)
                    .and_then(|store| store.prune_clipboard_count(now))
                    .unwrap_or(0);
                let _ = tx.send(deleted);
            })
            .detach();
    }

    fn collect_extension_groups(&self) -> Vec<ExtensionGroup> {
        let scripts: Vec<Entry> = self
            .store
            .list()
            .unwrap_or_default()
            .into_iter()
            .filter(|e| e.kind == EntryKind::ScriptCommand)
            .collect();
        collect_extension_groups_for_entries(&scripts, &self.ai_commands_cache)
    }

    fn reload_window_snapshot(&mut self) {
        match xcast_launcher::platform_ops::list_windows_and_desktops() {
            Ok((windows, desktops)) => {
                self.window_all_cache = windows
                    .into_iter()
                    .filter(|w| !xcast_launcher::platform_ops::is_xcast_window(w))
                    .collect();
                self.desktop_cache = desktops;
                self.window_backend_error = None;
                self.sync_tile_app_groups();
                self.sync_position_targets();
            }
            Err(error) => {
                self.window_all_cache.clear();
                self.desktop_cache.clear();
                self.tile_picker.app_groups.clear();
                self.tile_picker.target_desktop_id = None;
                self.position_picker.target_desktop_id = None;
                self.window_backend_error = Some(error.to_string());
            }
        }
    }

    fn sync_tile_app_groups(&mut self) {
        let active_desktops =
            xcast_core::window_layouts::usable_active_desktops(&self.desktop_cache);
        let valid_desktop = self
            .tile_picker
            .target_desktop_id
            .as_deref()
            .is_some_and(|tid| active_desktops.iter().any(|d| d.id == tid));
        if !valid_desktop {
            self.tile_picker.target_desktop_id = self
                .window_all_cache
                .iter()
                .find(|w| w.active)
                .and_then(|w| {
                    let idx =
                        xcast_core::window_layouts::resolve_desktop_index(w, &active_desktops);
                    active_desktops.get(idx).map(|d| d.id.clone())
                })
                .or_else(|| active_desktops.first().map(|d| d.id.clone()));
        }
        self.tile_picker.app_groups = xcast_core::window_layouts::list_tileable_app_groups(
            &self.window_all_cache,
            &self.desktop_cache,
            self.tile_picker.target_desktop_id.as_deref(),
        );
        let app_still_present = self.tile_picker.target_app.as_ref().is_some_and(|target| {
            self.window_all_cache
                .iter()
                .any(|w| target.matches(w))
        });
        if !app_still_present {
            self.tile_picker.target_app = self
                .tile_picker
                .app_groups
                .first()
                .map(xcast_core::window_layouts::AppWindowGroup::to_app_match);
        }
    }

    fn sync_position_targets(&mut self) {
        let active_desktops =
            xcast_core::window_layouts::usable_active_desktops(&self.desktop_cache);
        let win_valid = self
            .position_picker
            .target_window_id
            .as_deref()
            .is_some_and(|id| self.window_all_cache.iter().any(|w| w.id == id));
        if !win_valid {
            self.position_picker.target_window_id = self
                .window_all_cache
                .iter()
                .find(|w| w.active)
                .or_else(|| self.window_all_cache.first())
                .map(|w| w.id.clone());
        }
        let desk_valid = self
            .position_picker
            .target_desktop_id
            .as_deref()
            .is_some_and(|tid| active_desktops.iter().any(|d| d.id == tid));
        if !desk_valid {
            self.position_picker.target_desktop_id = self
                .position_picker
                .target_window_id
                .as_deref()
                .and_then(|id| self.window_all_cache.iter().find(|w| w.id == id))
                .and_then(|w| {
                    let idx =
                        xcast_core::window_layouts::resolve_desktop_index(w, &active_desktops);
                    active_desktops.get(idx).map(|d| d.id.clone())
                })
                .or_else(|| active_desktops.first().map(|d| d.id.clone()));
        }
    }

    fn open_tile_app_windows_subview(
        &mut self,
        initial_app: Option<xcast_core::window_layouts::AppMatch>,
        initial_desktop_id: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.tile_picker.target_app = initial_app;
        self.tile_picker.target_desktop_id = initial_desktop_id;
        self.reload_window_snapshot();
        self.enter_subview(
            SubView::TileAppWindows,
            "Filter tile layouts or type custom CxR (e.g. 4x2, 5x2, 3x3)…",
            window,
            cx,
        );
        if let Some(err) = &self.window_backend_error {
            self.status = err.clone();
            cx.notify();
        }
    }

    fn open_position_window_subview(
        &mut self,
        initial_window_id: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.position_picker.target_window_id = initial_window_id;
        self.position_picker.target_desktop_id = None;
        self.position_picker.family_index = 0;
        self.reload_window_snapshot();
        self.enter_subview(
            SubView::PositionWindow,
            "Type slot (e.g. eighths 3, tenths 10, 4x2 2,3) or filter grid cells…",
            window,
            cx,
        );
        if let Some(err) = &self.window_backend_error {
            self.status = err.clone();
            cx.notify();
        }
    }

    fn leave_subview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.subview = None;
        self.clipboard_cache.clear();
        self.clipboard_cache_key = None;
        self.clipboard_cache_dirty = true;
        self.clipboard_rows_dirty = true;
        self.clipboard_selected_preview = None;
        self.clipboard_file_status.clear();
        self.clipboard_file_inflight_ids.clear();
        self.clipboard_file_check_gen = self.clipboard_file_check_gen.wrapping_add(1);
        self.clipboard_file_check_tx = None;
        self.clipboard_file_check_rx = None;
        self.calculator_pinned_ids.clear();
        self.file_search_results.clear();
        self.file_browse_dir = None;
        self.file_preview_cache = None;
        self.process_cache.clear();
        self.pending_force_kill_pid = None;
        self.window_all_cache.clear();
        self.desktop_cache.clear();
        self.window_backend_error = None;
        let query = std::mem::take(&mut self.root_query);
        self.input.update(cx, |input, cx| {
            input.set_placeholder(&i18n::text("Search apps and commands"), cx);
            input.set_text(&query, cx);
        });
        self.root_snapshot_dirty = true;
        self.refresh(cx);
        self.selected = selection_after_refresh(&self.results, self.root_selected_id.take().as_deref(), 0);
        self.scroll.scroll_to_item(self.selected, ScrollStrategy::Top);
        window.focus(&self.input.focus_handle(cx));
    }

    fn start_focus_session(&mut self, minutes: u64, cx: &mut Context<Self>) -> Result<()> {
        let session = xcast_core::focus::FocusSession::start(
            "Focus Session",
            minutes * 60,
            xcast_core::focus::FocusRuleSet::default(),
            false,
            xcast_core::focus::unix_now(),
        )?;
        session.save_to(&xcast_core::focus::session_path())?;
        self.focus_session = Some(session);
        self.status = format!("{} ({minutes}m)", i18n::text("Focus session started"));
        self.refresh(cx);
        Ok(())
    }

    fn begin_backup_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.snippet_transfer_generation += 1;
        let generation = self.snippet_transfer_generation;
        let dialog_guard = self.enter_native_dialog();
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(i18n::text("Choose XCast Backup JSON").into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let receiver_result = receiver.await;
            drop(dialog_guard);
            let Ok(Ok(Some(paths))) = receiver_result else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let res = cx
                .background_executor()
                .spawn(async move { xcast_core::read_backup_file(&path) })
                .await;
            let _ = this.update_in(cx, |this, _, cx| {
                if this.snippet_transfer_generation != generation {
                    return;
                }
                match res {
                    Ok(doc) => {
                        let selection = doc.selection;
                        this.backup_transfer = Some(BackupTransfer::ReviewImport { doc, selection });
                    }
                    Err(err) => {
                        this.status = format!("Backup import failed: {err:#}");
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn execute_backup_export(
        &mut self,
        selection: xcast_core::BackupSelection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let directory = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        let dialog_guard = self.enter_native_dialog();
        let receiver = cx.prompt_for_new_path(&directory, Some("xcast-backup.json"));
        cx.spawn_in(window, async move |this, cx| {
            let receiver_result = receiver.await;
            drop(dialog_guard);
            let Ok(Ok(Some(path))) = receiver_result else {
                return;
            };
            let res = cx
                .background_executor()
                .spawn(async move {
                    let store = Store::open(&default_db_path())?;
                    let doc = store.export_backup(&selection)?;
                    let count = backup_document_summary(&doc).total_items();
                    xcast_core::write_backup_file(&doc, &path)?;
                    Ok::<usize, anyhow::Error>(count)
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                match res {
                    Ok(count) => {
                        this.backup_transfer = None;
                        this.status = format!("{count} {}", i18n::text("items exported to backup"));
                        window.focus(&this.input.focus_handle(cx));
                    }
                    Err(err) => this.status = format!("Backup export failed: {err:#}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn begin_rayconfig_export(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let directory = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        let dialog_guard = self.enter_native_dialog();
        let receiver = cx.prompt_for_new_path(&directory, Some("xcast.rayconfig"));
        cx.spawn_in(window, async move |this, cx| {
            let receiver_result = receiver.await;
            drop(dialog_guard);
            let Ok(Ok(Some(path))) = receiver_result else {
                return;
            };
            let res = cx
                .background_executor()
                .spawn(async move {
                    let store = Store::open(&default_db_path())?;
                    let bundle = store.export_rayconfig()?;
                    let count = bundle.snippets.len()
                        + bundle.quicklinks.len()
                        + bundle.notes.len()
                        + bundle.preferences.len();
                    xcast_core::rayconfig::write_rayconfig_file(&bundle, &path)?;
                    Ok::<usize, anyhow::Error>(count)
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                match res {
                    Ok(count) => {
                        this.status = format!(
                            "{} ({count})",
                            i18n::text("Exported .rayconfig bundle")
                        );
                        window.focus(&this.input.focus_handle(cx));
                    }
                    Err(err) => this.status = format!("{}: {err:#}", i18n::text("Export failed")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn begin_rayconfig_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let dialog_guard = self.enter_native_dialog();
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(i18n::text("Choose .rayconfig or JSON file").into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let receiver_result = receiver.await;
            drop(dialog_guard);
            let Ok(Ok(Some(paths))) = receiver_result else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let res = cx
                .background_executor()
                .spawn(async move {
                    let (bundle, fmt) = xcast_core::rayconfig::read_rayconfig_file(&path)?;
                    let store = Store::open(&default_db_path())?;
                    store.import_rayconfig(&bundle, &fmt)
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                match res {
                    Ok(report) => {
                        this.root_snapshot_dirty = true;
                        this.refresh(cx);
                        this.status = format!(
                            "{}: {}",
                            i18n::text("Imported .rayconfig"),
                            report.summary()
                        );
                        window.focus(&this.input.focus_handle(cx));
                    }
                    Err(err) => this.status = format!("{}: {err:#}", i18n::text("Import failed")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn leave_emoji_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.emoji_picker = false;
        self.emoji_ai.clear();
        self.emoji_ai_query.clear();
        self.emoji_ai_showing = false;
        self.emoji_ai_alternatives = false;
        self.configure_inline_emoji(&self.input.clone(), true, cx);
        let query = std::mem::take(&mut self.root_query);
        self.input.update(cx, |input, cx| {
            input.set_placeholder(&i18n::text("Search apps and commands"), cx);
            input.set_text(&query, cx);
        });
        self.root_snapshot_dirty = true;
        self.refresh(cx);
        self.selected = selection_after_refresh(&self.results, self.root_selected_id.take().as_deref(), 0);
        self.scroll.scroll_to_item(self.selected, ScrollStrategy::Top);
        window.focus(&self.input.focus_handle(cx));
    }

    fn run_reply_translation(
        &mut self,
        forced_target: Option<&str>,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let fallback_context = if let Some(dlg) = &self.translator_dialog {
            if dlg.reply_use_context {
                let src = if !dlg.result_source_text.trim().is_empty() {
                    dlg.result_source_text.clone()
                } else {
                    dlg.input.read(cx).text().to_owned()
                };
                (!src.trim().is_empty()).then_some(src)
            } else {
                None
            }
        } else {
            None
        };
        let Some(dlg) = &mut self.translator_dialog else {
            return Ok(());
        };
        anyhow::ensure!(!dlg.reply_running, "Translation already running");
        let text = dlg.reply_input.read(cx).text().to_owned();
        let chinese_target = if i18n::emoji_locale()
            == xcast_core::emoji_symbols::EmojiLocale::TraditionalChinese
        {
            "zh-TW"
        } else {
            "zh-CN"
        };
        let (src, tgt) = if let Some(forced) = forced_target {
            xcast_core::translator::validate_translation_request("auto", forced, &text)?;
            ("auto".to_owned(), forced.to_owned())
        } else {
            match xcast_core::translator::resolve_translation_pair_with_fallback(
                "auto",
                xcast_core::translator::BIDIRECTIONAL_ZH_EN_ID,
                &text,
                chinese_target,
                dlg.previous_source_lang.as_deref(),
            )? {
                xcast_core::translator::BidirectionalResolution::NeedsChoice { detected } => {
                    dlg.reply_pending_choice = Some(detected);
                    dlg.reply_result.clear();
                    dlg.reply_error = None;
                    self.status = i18n::text(
                        if detected == xcast_core::translator::ZhEnDetection::Mixed {
                            "Both Chinese and English detected — choose target language"
                        } else {
                            "Could not detect Chinese or English — choose target language"
                        },
                    );
                    cx.notify();
                    return Ok(());
                }
                xcast_core::translator::BidirectionalResolution::Resolved {
                    source_lang,
                    target_lang,
                    ..
                } => (source_lang, target_lang),
            }
        };
        dlg.reply_pending_choice = None;
        dlg.reply_last_pair = (src.clone(), tgt.clone());
        dlg.reply_source_text = text.clone();
        dlg.reply_result.clear();
        dlg.reply_error = None;
        let tone = dlg.reply_tone;
        let (settings, _, _) = ai::resolve_launcher_settings()?;
        let planned_total = xcast_core::translator::plan_translation_segments(&text).len();
        let gen = dlg.reply_generation.fetch_add(1, Ordering::Relaxed) + 1;
        let guard = dlg.reply_generation.clone();
        let (tx, rx) = std::sync::mpsc::sync_channel::<TranslatorStreamMsg>(64);
        dlg.reply_running = true;
        dlg.reply_segment_progress = (planned_total > 1).then_some((1, planned_total));
        dlg.reply_receiver = Some(rx);
        self.status = if planned_total > 1 {
            format!("{} 1/{planned_total}…", i18n::text("Translating segment"))
        } else {
            i18n::text("Translating…")
        };
        spawn_translator_stream(
            TranslatorStreamRequest {
                settings,
                source_lang: src,
                target_lang: tgt,
                text,
                tone,
                reference_context: fallback_context,
            },
            guard,
            gen,
            tx,
        );
        Ok(())
    }

    fn action(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        if self.launching && self.snippet_arguments.is_some() { return; }
        let snippet_selection = if matches!(action, Action::Cancel) { self.snippet_arguments.as_ref().map(|form| form.entry.id.clone()) } else { None };
        let selected_ai = self.emoji_picker && self.emoji_ai_showing && self.selected >= self.emoji_local_count;
        let pinned_id = if matches!(action, Action::EmojiPin) || (matches!(action, Action::Save | Action::Cancel) && self.emoji_keyword_editor.is_some()) {
            self.results.get(self.selected).map(|entry| entry.id.clone())
        } else { None };
        self.status.clear();
        let result = (|| -> Result<()> {
            match action {
                Action::ConfirmSnippetImport => {
                    self.confirm_snippet_import(window, cx);
                }
                Action::ChooseSnippetExport => {
                    if let Some(SnippetTransfer::ExportDisclosure(kind)) = self.snippet_transfer { self.choose_snippet_export(kind, window, cx); }
                }
                Action::EmojiSaveSnippet => {
                    if let Some(entry) = self.results.get(self.selected).cloned() {
                        let is_ai = self.emoji_ai_showing && self.emoji_variant_source.is_none() && self.selected >= self.emoji_local_count;
                        self.emoji_editor_selection = Some((is_ai, entry.id.clone()));
                        self.edit(Entry { id: uuid::Uuid::new_v4().to_string(), kind: EntryKind::Snippet,
                            title: if is_ai { entry.target.clone() } else { entry.title },
                            subtitle: String::new(), target: entry.target }, "", false, window, cx);
                    }
                }
                Action::EmojiCopySection => {
                    if self.results.get(self.selected).is_some() {
                        let (start, end) = emoji_section_bounds(self.selected, self.results.len(), self.emoji_local_count, self.emoji_ai_showing && self.emoji_variant_source.is_none());
                        let content = emoji_section_text(&self.results[start..end]);
                        cx.write_to_clipboard(ClipboardItem::new_string(content));
                        self.leave_emoji_picker(window, cx);
                        self.status = i18n::text("Copied");
                        dismiss_launcher_window(window, cx);
                    }
                }
                Action::EmojiAiToggle | Action::EmojiAiSaveToggle => {
                    let mut preferences = self.store.emoji_preferences()?;
                    if matches!(action, Action::EmojiAiToggle) {
                        preferences.ai_results = !preferences.ai_results;
                        if !preferences.ai_results {
                            self.emoji_ai.clear();
                            self.emoji_ai_showing = false;
                            self.emoji_ai_alternatives = false;
                        }
                    } else {
                        preferences.save_ai_keywords = !preferences.save_ai_keywords;
                    }
                    self.store.set_emoji_preferences(&preferences)?;
                    self.emoji_preferences = preferences;
                }
                Action::EmojiKeywords => {
                    if let Some(entry) = self.results.get(self.selected) {
                        let preferences = self.store.emoji_preferences()?;
                        let input = cx.new(TextInput::new);
                        input.update(cx, |input, cx| {
                            input.set_placeholder(&i18n::text("Custom Keywords"), cx);
                            input.set_text(preferences.custom_keywords.get(&entry.target).map_or("", String::as_str), cx);
                        });
                        window.focus(&input.focus_handle(cx));
                        self.emoji_keyword_editor = Some(EmojiKeywordEditor { value: entry.target.clone(), title: entry.title.clone(), input });
                    }
                }
                Action::EmojiCategoryPrevious | Action::EmojiCategoryNext => {
                    let categories = xcast_core::emoji_symbols::categories();
                    let count = categories.len() + 1;
                    let current = self.emoji_category.as_deref()
                        .and_then(|category| categories.iter().position(|value| *value == category))
                        .map_or(0, |index| index + 1);
                    let next = if matches!(action, Action::EmojiCategoryPrevious) { (current + count - 1) % count } else { (current + 1) % count };
                    self.emoji_category = next.checked_sub(1).map(|index| categories[index].to_owned());
                    self.selected = 0;
                    self.scroll.scroll_to_item(0, ScrollStrategy::Top);
                }
                Action::EmojiColumnsDecrease | Action::EmojiColumnsIncrease | Action::EmojiColumnsReset => {
                    let mut preferences = self.store.emoji_preferences()?;
                    preferences.grid_columns = match action {
                        Action::EmojiColumnsDecrease => preferences.grid_columns.saturating_sub(1).max(6),
                        Action::EmojiColumnsIncrease => (preferences.grid_columns + 1).min(10),
                        _ => 8,
                    };
                    self.store.set_emoji_preferences(&preferences)?;
                    self.emoji_preferences = preferences;
                }
                Action::EmojiCopyUnicode => {
                    if let Some(entry) = self.results.get(self.selected).filter(|entry| entry.id.starts_with("emoji:")) {
                        cx.write_to_clipboard(ClipboardItem::new_string(xcast_core::emoji_symbols::unicode_codepoints(&entry.target)));
                        self.status = format!("{} {}", i18n::text("Copied"), entry.title);
                        self.store.record_launcher_use(&entry.id)?;
                    }
                }
                Action::EmojiPin => {
                    if let Some(entry) = self.results.get(self.selected) {
                        let mut preferences = self.store.emoji_preferences()?;
                        if let Some(index) = preferences.favorites.iter().position(|value| value == &entry.target) {
                            preferences.favorites.remove(index);
                        } else {
                            preferences.favorites.push(entry.target.clone());
                        }
                        self.store.set_emoji_preferences(&preferences)?;
                        self.emoji_preferences = preferences;
                    }
                }
                Action::EmojiVariants => {
                    if let Some(entry) = self.results.get(self.selected) {
                        if xcast_core::emoji_symbols::variants(&entry.target).len() > 1 {
                            self.emoji_variant_source_ai = self.emoji_ai_showing && self.selected >= self.emoji_local_count;
                            self.emoji_variant_ai_query = (self.emoji_ai_showing && self.selected >= self.emoji_local_count
                                && self.emoji_ai.query() == self.input.read(cx).text().trim()
                                && self.emoji_ai.values().contains(&entry.target))
                                .then(|| self.emoji_ai.query().to_owned());
                            self.emoji_variant_source = Some(entry.target.clone());
                            self.emoji_variant_query = self.input.read(cx).text().to_owned();
                            self.input.update(cx, |input, cx| input.set_text("", cx));
                            self.selected = 0;
                            self.scroll.scroll_to_item(0, ScrollStrategy::Top);
                        }
                    }
                }
                Action::EmojiDefaultTone => {
                    use xcast_core::emoji_symbols::SkinTone;
                    let mut preferences = self.store.emoji_preferences()?;
                    preferences.default_skin_tone = match preferences.default_skin_tone {
                        None => Some(SkinTone::Light),
                        Some(SkinTone::Light) => Some(SkinTone::MediumLight),
                        Some(SkinTone::MediumLight) => Some(SkinTone::Medium),
                        Some(SkinTone::Medium) => Some(SkinTone::MediumDark),
                        Some(SkinTone::MediumDark) => Some(SkinTone::Dark),
                        Some(SkinTone::Dark) => None,
                    };
                    self.store.set_emoji_preferences(&preferences)?;
                    self.emoji_preferences = preferences;
                }
                Action::Link | Action::Snippet | Action::Note => {
                    let kind = match action {
                        Action::Link => EntryKind::Quicklink,
                        Action::Snippet => EntryKind::Snippet,
                        _ => EntryKind::Note,
                    };
                    self.edit(
                        Entry {
                            id: uuid::Uuid::new_v4().to_string(),
                            kind,
                            title: String::new(),
                            subtitle: String::new(),
                            target: String::new(),
                        },
                        "", false, window,
                        cx,
                    );
                }
                Action::Edit => {
                    if let Some(entry) = self.results.get(self.selected).cloned().filter(|e| {
                        matches!(
                            e.kind,
                            EntryKind::Quicklink | EntryKind::Snippet | EntryKind::Note
                        )
                    }) {
                        let (keyword, inactive) = if entry.kind == EntryKind::Snippet {
                            let document = self.store.content_document(&entry.id)?.ok_or_else(|| anyhow::anyhow!("Snippet no longer exists"))?;
                            let keyword = document.metadata.snippet_keyword;
                            let inactive = !keyword.is_empty() && !self.store.snippet_keyword_is_active(&entry.id)?;
                            (keyword, inactive)
                        } else { (String::new(), false) };
                        self.edit(entry, &keyword, true, window, cx);
                        if inactive { self.status = "Keyword inactive because it is already in use · Choose another keyword".into(); }
                    }
                }
                Action::Alias | Action::Shortcut => {
                    if let Some(entry) = self
                        .results
                        .get(self.selected)
                        .filter(|e| e.kind != EntryKind::Calculator)
                    {
                        let preference = self
                            .store
                            .launcher_preferences()?
                            .remove(&entry.id)
                            .unwrap_or_default();
                        let input = cx.new(TextInput::new);
                        input.update(cx, |input, cx| {
                            input.set_placeholder(&i18n::text(if matches!(action, Action::Shortcut) { "Global Shortcut" } else { "Alias" }), cx);
                            input.set_text(if matches!(action, Action::Shortcut) { &preference.hotkey } else { &preference.alias }, cx);
                        });
                        window.focus(&input.focus_handle(cx));
                        self.alias_editor = Some(AliasEditor {
                            id: entry.id.clone(),
                            title: entry.title.clone(),
                            input,
                            shortcut: matches!(action, Action::Shortcut),
                        });
                        self.pending_delete = None;
                    }
                }
                Action::Save => {
                    if let Some(form) = &self.snippet_arguments {
                        let values: Vec<_> = form.fields.iter().map(|(_, input)| input.read(cx).text().to_owned()).collect();
                        let mut entry = form.entry.clone();
                        if entry.kind == EntryKind::Quicklink {
                            let selection = form.selection.as_ref().map(|input| input.read(cx).text().to_owned());
                            entry.target = snippet::render_quicklink(
                                form.prepared_snippet.as_ref().context("Missing Quicklink snapshot")?,
                                &values,
                                selection.as_deref(),
                                || Ok(cx.read_from_clipboard().and_then(|item| item.text())),
                            )?;
                            self.launch_entry(entry, window, cx);
                        } else {
                            let value = snippet::render(
                                form.prepared_snippet.as_ref().context("Missing snippet snapshot")?,
                                &values,
                                || Ok(cx.read_from_clipboard().and_then(|item| item.text())),
                            )?;
                            self.copy_snippet(&entry, value, cx);
                            self.snippet_arguments = None;
                            window.focus(&self.input.focus_handle(cx));
                        }
                    } else if let Some(editor) = &self.emoji_keyword_editor {
                        let mut preferences = self.store.emoji_preferences()?;
                        let value = editor.input.read(cx).text().trim();
                        if value.is_empty() { preferences.custom_keywords.remove(&editor.value); }
                        else { preferences.custom_keywords.insert(editor.value.clone(), value.to_owned()); }
                        self.store.set_emoji_preferences(&preferences)?;
                        self.emoji_preferences = preferences;
                        self.emoji_keyword_editor = None;
                        window.focus(&self.input.focus_handle(cx));
                    } else if let Some(editor) = &self.alias_editor {
                        if editor.shortcut {
                            let value = editor.input.read(cx).text();
                            if let Some(registry) = self.hotkeys.as_mut() {
                                registry.set(&self.store, &editor.id, value)?;
                            } else if value.trim().is_empty() {
                                let mut preference = self.store.launcher_preferences()?.remove(&editor.id).unwrap_or_default();
                                preference.hotkey.clear();
                                self.store.set_launcher_preference(&editor.id, &preference)?;
                            } else {
                                anyhow::bail!("Global shortcuts unavailable");
                            }
                        } else {
                            save_alias(&self.store, &editor.id, editor.input.read(cx).text())?;
                        }
                        self.alias_editor = None;
                        window.focus(&self.input.focus_handle(cx));
                    } else if let Some(editor) = &self.editor {
                        let entry = Entry {
                            id: editor.id.clone(),
                            kind: editor.kind,
                            title: editor.title.read(cx).text().trim().into(),
                            subtitle: String::new(),
                            target: editor.body.read(cx).text().into(),
                        };
                        validate_local_entry(&entry)?;
                        if let Some(keyword) = &editor.keyword {
                            let mut document = self.store.content_document(&entry.id)?.unwrap_or_else(|| xcast_core::ContentDocument { entry: entry.clone(), metadata: Default::default() });
                            document.entry = entry.clone();
                            document.metadata.snippet_keyword = keyword.read(cx).text().into();
                            document.metadata.snippet_format = editor.snippet_format;
                            self.store.upsert_content_document(&document)?;
                        }
                        else { self.store.upsert(&entry)?; }
                        if let Some(tags_input) = &editor.tags {
                            let parsed_tags = xcast_core::parse_tags_csv(tags_input.read(cx).text())?;
                            self.store.set_content_tags(&entry.id, &parsed_tags)?;
                        }
                        self.editor = None;
                        window.focus(&self.input.focus_handle(cx));
                    }
                }
                Action::Cancel => {
                    self.snippet_transfer_generation += 1;
                    self.snippet_transfer = None;
                    self.snippet_arguments = None;
                    self.editor = None;
                    self.alias_editor = None;
                    self.emoji_keyword_editor = None;
                    self.pending_delete = None;
                    self.pending_system_command = None;
                    self.pending_extension_disable = None;
                    self.pending_force_kill_pid = None;
                    self.fallback_editor = None;
                    if let Some(dlg) = self.online_calc_editor.take() {
                        dlg.stock_api_key.update(cx, |i, cx| i.set_text("", cx));
                    }
                    self.run_command_dialog = None;
                    self.backup_transfer = None;
                    if let Some(dlg) = self.translator_dialog.take() {
                        dlg.generation.fetch_add(1, Ordering::Relaxed);
                        dlg.reply_generation.fetch_add(1, Ordering::Relaxed);
                    }
                    self.script_dialog = None;
                    self.script_output = None;
                    if let Some(dlg) = self.cloud_dialog.take() {
                        dlg.password_input.update(cx, |i, cx| i.set_text("", cx));
                        dlg.totp_input.update(cx, |i, cx| i.set_text("", cx));
                        dlg.recovery_input.update(cx, |i, cx| i.set_text("", cx));
                    }
                    window.focus(&self.input.focus_handle(cx));
                }
                Action::Delete => {
                    if self.in_calculator_history() {
                        if let Some(entry) = self.results.get(self.selected) {
                            self.store.delete_calculation(Some(&entry.id))?;
                            self.status = i18n::text("Calculation removed");
                        }
                    } else if matches!(self.subview, Some(SubView::ClipboardHistory { .. })) {
                        if let Some(clip) = self.clipboard_cache.get(self.selected) {
                            let clip_id = clip.id.clone();
                            self.store.delete_clipboard(&clip_id)?;
                            self.clipboard_queue.retain(|id| id != &clip_id);
                            self.clipboard_file_status.remove(&clip_id);
                            self.clipboard_file_inflight_ids.remove(&clip_id);
                            self.clipboard_cache_dirty = true;
                            self.clipboard_selected_preview = None;
                            self.status = i18n::text("Clipboard item deleted");
                        }
                    } else {
                        self.pending_delete = self
                            .results
                            .get(self.selected)
                            .filter(|e| {
                                matches!(
                                    e.kind,
                                    EntryKind::Quicklink | EntryKind::Snippet | EntryKind::Note
                                )
                            })
                            .cloned();
                    }
                }
                Action::ClearCalculatorHistory => {
                    if self.in_calculator_history() {
                        self.store.delete_calculation(None)?;
                        self.status = i18n::text("Calculator history cleared");
                    }
                }
                Action::CalculatorCopyEquation => {
                    if self.in_calculator_history() {
                        if let Some(entry) = self.results.get(self.selected) {
                            let eq = format!("{} = {}", entry.subtitle, entry.target);
                            cx.write_to_clipboard(ClipboardItem::new_string(eq));
                            self.status = i18n::text("Copied equation");
                        }
                    }
                }
                Action::CalculatorPin => {
                    if self.in_calculator_history() {
                        if let Some(entry) = self.results.get(self.selected) {
                            let next = !self.calculator_pinned_ids.contains(&entry.id);
                            self.store.pin_calculation(&entry.id, next)?;
                            if next {
                                self.calculator_pinned_ids.insert(entry.id.clone());
                            } else {
                                self.calculator_pinned_ids.remove(&entry.id);
                            }
                            self.status = i18n::text(if next {
                                "Calculation pinned"
                            } else {
                                "Calculation unpinned"
                            });
                        }
                    }
                }
                Action::CalculatorDeleteUnpinned => {
                    if self.in_calculator_history() {
                        let removed = self.store.delete_unpinned_calculations()?;
                        self.status = format!(
                            "{removed} {}",
                            i18n::text("unpinned calculations removed")
                        );
                    }
                }
                Action::PinNote => {
                    if let Some(entry) = self
                        .results
                        .get(self.selected)
                        .filter(|e| e.kind == EntryKind::Note)
                    {
                        let next_pin = !self
                            .root_notes_cache
                            .get(&entry.id)
                            .is_some_and(|n| n.pinned);
                        self.store.set_note_pinned(&entry.id, next_pin)?;
                        self.status = i18n::text(if next_pin {
                            "Note pinned"
                        } else {
                            "Note unpinned"
                        });
                    }
                }
                Action::ClipboardToggleCapture => {
                    let mut settings = self.store.clipboard_settings()?;
                    settings.enabled = !settings.enabled;
                    self.store.set_clipboard_settings(&settings)?;
                    self.clipboard_capture_enabled = settings.enabled;
                    self.clipboard_cache_dirty = true;
                    self.clipboard_selected_preview = None;
                    self.status = i18n::text(if settings.enabled {
                        "Clipboard capture enabled (local only)"
                    } else {
                        "Clipboard capture paused"
                    });
                }
                Action::ClipboardCycleFilter => {
                    if let Some(SubView::ClipboardHistory { filter }) = self.subview {
                        let next = next_clipboard_filter(filter);
                        self.subview = Some(SubView::ClipboardHistory { filter: next });
                        self.selected = 0;
                        self.clipboard_selected_preview = None;
                        self.status = format!(
                            "{}: {}",
                            i18n::text("Filter"),
                            clipboard_filter_label(next)
                        );
                    }
                }
                Action::ClipboardPin => {
                    if let Some(clip) = self.clipboard_cache.get(self.selected) {
                        let next = !clip.pinned;
                        self.store.pin_clipboard(&clip.id, next)?;
                        self.clipboard_cache_dirty = true;
                        self.clipboard_selected_preview = None;
                        self.status = i18n::text(if next { "Pinned" } else { "Unpinned" });
                    }
                }
                Action::ClipboardClearUnpinned => {
                    let removed = self.store.delete_unpinned_clipboard_history()?;
                    let remaining: HashSet<String> = self
                        .store
                        .clipboard_item_ids()
                        .unwrap_or_default()
                        .into_iter()
                        .collect();
                    self.clipboard_queue.retain(|id| remaining.contains(id));
                    self.clipboard_file_status.retain(|id, _| remaining.contains(id));
                    self.clipboard_file_inflight_ids
                        .retain(|id| remaining.contains(id));
                    self.clipboard_cache_dirty = true;
                    self.clipboard_selected_preview = None;
                    self.status = format!("{removed} {}", i18n::text("unpinned items removed"));
                }
                Action::ClipboardCaptureCurrent => {
                    if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                        if text.trim().is_empty() {
                            self.status = i18n::text("Clipboard is empty");
                        } else {
                            let clip = xcast_core::ClipboardItem {
                                text: Some(text.clone()),
                                ..Default::default()
                            };
                            let saved = self
                                .store
                                .capture_clipboard_once(&clip, xcast_core::focus::unix_now())?;
                            self.record_seen_clipboard_text(text);
                            if saved {
                                self.clipboard_cache_dirty = true;
                                self.clipboard_selected_preview = None;
                            }
                            self.status = i18n::text(if saved {
                                "Captured current clipboard item"
                            } else {
                                "Current clipboard item skipped by exclusion or size limit"
                            });
                        }
                    } else {
                        self.status = i18n::text("No text on system clipboard");
                    }
                }
                Action::ClipboardQueueToggle => {
                    if let Some(clip) = self.clipboard_cache.get(self.selected) {
                        let added = toggle_clipboard_queue(&mut self.clipboard_queue, &clip.id);
                        self.clipboard_rows_dirty = true;
                        self.status = if added {
                            format!(
                                "{} (#{})",
                                i18n::text("Added to paste queue"),
                                self.clipboard_queue.len()
                            )
                        } else {
                            i18n::text("Removed from paste queue")
                        };
                    }
                }
                Action::ClipboardCopyNextQueued => {
                    if let Some(id) = dequeue_clipboard_queue(&mut self.clipboard_queue) {
                        self.clipboard_rows_dirty = true;
                        if let Some(item) = self.store.clipboard_item_by_id(&id).ok().flatten() {
                            if let Some(text) = item.text {
                                cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                                self.record_seen_clipboard_text(text);
                                self.status = format!(
                                    "{} ({} {})",
                                    i18n::text("Copied queued item"),
                                    self.clipboard_queue.len(),
                                    i18n::text("remaining")
                                );
                                dismiss_launcher_window(window, cx);
                            } else {
                                self.status = i18n::text("Queued clipboard item has no text payload");
                            }
                        } else {
                            self.status = i18n::text("Queued clipboard item no longer exists");
                        }
                    } else {
                        self.status = i18n::text("Paste queue is empty");
                    }
                }
                Action::ClipboardClearQueue => {
                    self.clipboard_queue.clear();
                    self.clipboard_rows_dirty = true;
                    self.status = i18n::text("Paste queue cleared");
                }
                Action::FileBrowseFolder => {
                    if let Some(file) = self
                        .file_search_results
                        .get(self.selected)
                        .filter(|f| f.is_dir)
                    {
                        let dir = file.path.clone();
                        self.file_browse_dir = Some(dir.clone());
                        self.selected = 0;
                        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
                        self.input.update(cx, |input, cx| input.set_text("", cx));
                        self.status = format!("{}: {}", i18n::text("Browsing"), dir.display());
                    }
                }
                Action::FileParentFolder => {
                    if let Some(current) = self.file_browse_dir.clone() {
                        if let Some(parent) = current.parent().filter(|p| p.is_dir()) {
                            let parent_buf = parent.to_path_buf();
                            self.file_browse_dir = Some(parent_buf.clone());
                            self.status =
                                format!("{}: {}", i18n::text("Browsing"), parent_buf.display());
                        } else {
                            self.file_browse_dir = None;
                            self.status = i18n::text("Global File Search");
                        }
                        self.selected = 0;
                        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
                        self.input.update(cx, |input, cx| input.set_text("", cx));
                    }
                }
                Action::FileCycleSort => {
                    self.file_sort = self.file_sort.next();
                    self.selected = 0;
                    self.scroll.scroll_to_item(0, ScrollStrategy::Top);
                    self.status = format!(
                        "{}: {}",
                        i18n::text("Sort"),
                        i18n::text(self.file_sort.label())
                    );
                }
                Action::AppCopyPath => {
                    if let Some(entry) = self
                        .results
                        .get(self.selected)
                        .filter(|e| e.kind == EntryKind::Application)
                    {
                        cx.write_to_clipboard(ClipboardItem::new_string(entry.target.clone()));
                        self.status = i18n::text("Application path copied");
                    }
                }
                Action::AppQuit | Action::AppForceQuit => {
                    let force = matches!(action, Action::AppForceQuit);
                    if let Some(entry) = self
                        .results
                        .get(self.selected)
                        .filter(|e| e.kind == EntryKind::Application)
                    {
                        self.status = xcast_launcher::platform_ops::quit_application_by_entry(
                            &entry.title,
                            &entry.target,
                            force,
                        )?;
                    }
                }
                Action::ProcessQuit | Action::ProcessForceQuit => {
                    let force = matches!(action, Action::ProcessForceQuit);
                    if let Some(entry) = self.results.get(self.selected) {
                        let pid: u32 = entry.target.parse().context("Invalid process ID")?;
                        let name = entry.title.clone();
                        if force
                            && self.pending_force_kill_pid.as_ref().map(|(p, _)| *p) != Some(pid)
                        {
                            self.pending_force_kill_pid = Some((pid, name.clone()));
                            self.status = format!(
                                "{} {name} (PID {pid})",
                                i18n::text("Press Force Kill again to confirm SIGKILL for")
                            );
                        } else {
                            self.pending_force_kill_pid = None;
                            xcast_launcher::platform_ops::signal_process(pid, &name, force)?;
                            self.process_cache =
                                xcast_launcher::platform_ops::list_processes().unwrap_or_default();
                            self.status = format!(
                                "{} {name} (PID {pid})",
                                i18n::text(if force {
                                    "Force-killed"
                                } else {
                                    "Sent SIGTERM to"
                                })
                            );
                        }
                    }
                }
                Action::ProcessRefresh => {
                    self.pending_force_kill_pid = None;
                    self.process_cache = xcast_launcher::platform_ops::list_processes()?;
                    self.status = i18n::text("Processes refreshed");
                }
                Action::FileOpen => {
                    if let Some(file) = self.file_search_results.get(self.selected) {
                        xcast_launcher::platform_ops::open_local_path(&file.path)?;
                        self.reset_to_root_search(window, cx);
                        dismiss_launcher_window(window, cx);
                    }
                }
                Action::FileReveal => {
                    if let Some(file) = self.file_search_results.get(self.selected) {
                        xcast_launcher::platform_ops::reveal_in_file_manager(&file.path)?;
                        self.reset_to_root_search(window, cx);
                        dismiss_launcher_window(window, cx);
                    }
                }
                Action::FileCopyPath => {
                    if let Some(file) = self.file_search_results.get(self.selected) {
                        cx.write_to_clipboard(ClipboardItem::new_string(
                            file.path.to_string_lossy().into_owned(),
                        ));
                        self.status = i18n::text("Path copied");
                    }
                }
                Action::GameLaunch => {
                    if let Some(entry) = self.results.get(self.selected) {
                        let game = self
                            .games_cache
                            .as_ref()
                            .and_then(|c| c.games.iter().find(|g| g.id == entry.id))
                            .context("Game entry missing")?;
                        anyhow::ensure!(
                            game.available,
                            "{}",
                            game.unavailable_reason
                                .as_deref()
                                .unwrap_or("Game installation drive or folder is unavailable")
                        );
                        xcast_launcher::platform_ops::open_game_uri(&game.launch_uri)?;
                        self.reset_to_root_search(window, cx);
                        dismiss_launcher_window(window, cx);
                    }
                }
                Action::GameReveal => {
                    if let Some(entry) = self.results.get(self.selected) {
                        let dir = self
                            .games_cache
                            .as_ref()
                            .and_then(|c| c.games.iter().find(|g| g.id == entry.id))
                            .and_then(|g| g.install_dir.as_ref())
                            .context("Install folder unavailable")?;
                        xcast_launcher::platform_ops::reveal_in_file_manager(dir)?;
                        self.reset_to_root_search(window, cx);
                        dismiss_launcher_window(window, cx);
                    }
                }
                Action::GameCopyUri => {
                    if let Some(entry) = self.results.get(self.selected) {
                        cx.write_to_clipboard(ClipboardItem::new_string(entry.target.clone()));
                        self.status = i18n::text("Copied to clipboard");
                    }
                }
                Action::GameRefresh => {
                    self.games_cache = Some(xcast_core::games::discover_games());
                    self.status = i18n::text("Game library refreshed");
                }
                Action::ConfirmSystemCommand => {
                    if let Some(spec) = self.pending_system_command.take() {
                        match xcast_launcher::platform_ops::run_system_command(spec.id) {
                            Ok(label) => self.status = label,
                            Err(err) => self.status = err.to_string(),
                        }
                    }
                }
                Action::SubmitRunCommand => {
                    if let Some(raw) = self
                        .run_command_dialog
                        .as_ref()
                        .map(|dialog| dialog.input.read(cx).text().to_owned())
                    {
                        match xcast_launcher::platform_ops::classify_run_target(&raw)? {
                            xcast_launcher::platform_ops::RunTarget::LocalPath(path) => {
                                xcast_launcher::platform_ops::open_local_path(&path)?;
                                self.reset_to_root_search(window, cx);
                                dismiss_launcher_window(window, cx);
                            }
                            xcast_launcher::platform_ops::RunTarget::WebUrl(url) => {
                                xcast_launcher::platform_ops::open_web_url(&url)?;
                                self.reset_to_root_search(window, cx);
                                dismiss_launcher_window(window, cx);
                            }
                            xcast_launcher::platform_ops::RunTarget::ShellCommand(cmd) => {
                                if let Some(dialog) = &mut self.run_command_dialog {
                                    dialog.pending_shell = Some(cmd);
                                    dialog.output = None;
                                }
                            }
                        }
                    }
                }
                Action::ConfirmShellCommand => {
                    if let Some(dialog) = &mut self.run_command_dialog {
                        if let Some(cmd) = dialog.pending_shell.take() {
                            let out = xcast_launcher::platform_ops::execute_shell_command(
                                &cmd,
                                Duration::from_secs(15),
                            )?;
                            dialog.output = Some(out);
                        }
                    }
                }
                Action::BackupToggle(idx) => {
                    let toggle = |sel: &mut xcast_core::BackupSelection| match idx {
                        0 => sel.snippets = !sel.snippets,
                        1 => sel.quicklinks = !sel.quicklinks,
                        2 => sel.notes = !sel.notes,
                        3 => sel.launcher_preferences = !sel.launcher_preferences,
                        _ => sel.favorites = !sel.favorites,
                    };
                    match &mut self.backup_transfer {
                        Some(BackupTransfer::ExportOptions { selection }) => toggle(selection),
                        Some(BackupTransfer::ReviewImport { selection, .. }) => toggle(selection),
                        None => {}
                    }
                }
                Action::ConfirmBackupExport => {
                    if let Some(BackupTransfer::ExportOptions { selection }) = self.backup_transfer
                    {
                        anyhow::ensure!(
                            selection.any_selected(),
                            "Select at least one backup category"
                        );
                        self.execute_backup_export(selection, window, cx);
                    }
                }
                Action::ConfirmBackupImport => {
                    if let Some(BackupTransfer::ReviewImport { doc, selection }) =
                        &self.backup_transfer
                    {
                        anyhow::ensure!(
                            selection.any_selected(),
                            "Select at least one backup category"
                        );
                        let summary = self.store.restore_backup(doc, selection)?;
                        self.backup_transfer = None;
                        self.status = format!(
                            "{}: {}",
                            i18n::text("Backup restored"),
                            summary.total_items()
                        );
                        window.focus(&self.input.focus_handle(cx));
                    }
                }
                Action::FocusStart(mins) => {
                    self.start_focus_session(mins, cx)?;
                }
                Action::FocusTogglePause => {
                    if let Some(session) = &mut self.focus_session {
                        let now = xcast_core::focus::unix_now();
                        if session.is_paused() {
                            session.resume(now)?;
                            self.status = i18n::text("Focus session resumed");
                        } else {
                            session.pause(now)?;
                            self.status = i18n::text("Focus session paused");
                        }
                        session.save_to(&xcast_core::focus::session_path())?;
                    }
                }
                Action::FocusExtend15 => {
                    if let Some(session) = &mut self.focus_session {
                        session.extend(15 * 60, xcast_core::focus::unix_now());
                        session.save_to(&xcast_core::focus::session_path())?;
                        self.status = i18n::text("Extended Focus by 15 minutes");
                    }
                }
                Action::FocusStop => {
                    if let Some(session) = self.focus_session.take() {
                        let now = xcast_core::focus::unix_now();
                        let hist = session.into_history_entry(now, false);
                        let _ =
                            xcast_core::focus::record_history(&xcast_core::focus::history_path(), hist);
                        let _ = xcast_core::focus::FocusSession::clear_file(
                            &xcast_core::focus::session_path(),
                        );
                        self.status = i18n::text("Focus session stopped");
                    }
                }
                Action::ThemeReset => {
                    theme::CustomTheme::save_active(None)?;
                    cx.global_mut::<theme::Theme>().custom = None;
                    self.status = i18n::text("Reset custom theme");
                }
                Action::TagBack => {
                    self.subview = Some(SubView::TagBrowser { selected_tag: None });
                    self.input.update(cx, |input, cx| {
                        input.set_placeholder(&i18n::text("Filter tags"), cx);
                        input.set_text("", cx);
                    });
                    self.selected = 0;
                }
                Action::PopoutNotes => {
                    let note_id = self
                        .results
                        .get(self.selected)
                        .filter(|e| e.kind == EntryKind::Note)
                        .map(|e| e.id.clone());
                    self.open_popout_notes_window(note_id, cx);
                }
                Action::PopoutAiChat => {
                    self.open_popout_ai_window(cx);
                }
                Action::QuicklinkInstallPreset => {
                    if let Some(entry) = self.results.get(self.selected) {
                        xcast_core::quicklink_library::install_preset(&self.store, &entry.id)?;
                        self.status = format!(
                            "{}: {}",
                            i18n::text("Quicklink installed"),
                            entry.title
                        );
                    }
                }
                Action::WindowFocus => {
                    if let Some(win) = self.window_cache.get(self.selected) {
                        xcast_launcher::platform_ops::focus_window(&win.id)?;
                        self.reset_to_root_search(window, cx);
                        dismiss_launcher_window(window, cx);
                    } else if let Some(entry) = self.results.get(self.selected) {
                        self.status = entry.subtitle.clone();
                    }
                }
                Action::WindowPositionOnGrid => {
                    let target_id = self.window_cache.get(self.selected).map(|w| w.id.clone());
                    self.open_position_window_subview(target_id, window, cx);
                }
                Action::WindowTileApp => {
                    let selected = self.window_cache.get(self.selected).cloned();
                    let initial_app = selected
                        .as_ref()
                        .map(xcast_core::window_layouts::AppMatch::from_window);
                    let initial_desktop = selected
                        .as_ref()
                        .map(|w| w.desktop_id.trim())
                        .filter(|id| !id.is_empty())
                        .map(str::to_owned);
                    self.open_tile_app_windows_subview(initial_app, initial_desktop, window, cx);
                }
                Action::WindowRestore => {
                    self.window_pinned.clear();
                    self.status =
                        xcast_launcher::platform_ops::restore_last_window(&mut self.window_undo)?;
                    if matches!(
                        self.subview,
                        Some(SubView::TileAppWindows | SubView::PositionWindow)
                    ) {
                        self.reload_window_snapshot();
                    }
                }
                Action::WindowRestoreBatch => {
                    self.window_pinned.clear();
                    self.status = xcast_launcher::platform_ops::restore_last_tiled_batch(
                        &mut self.window_undo,
                    )?;
                    if matches!(
                        self.subview,
                        Some(SubView::TileAppWindows | SubView::PositionWindow)
                    ) {
                        self.reload_window_snapshot();
                    }
                }
                Action::WindowTileApply => {
                    if self
                        .results
                        .get(self.selected)
                        .is_some_and(|e| e.id == "tile:restore-batch")
                    {
                        self.window_pinned.clear();
                        self.status = xcast_launcher::platform_ops::restore_last_tiled_batch(
                            &mut self.window_undo,
                        )?;
                        self.reload_window_snapshot();
                    } else if let Some(&layout) = self.tile_picker.layouts.get(self.selected) {
                        let target_app = self
                            .tile_picker
                            .target_app
                            .clone()
                            .unwrap_or(xcast_core::window_layouts::AppMatch::ActiveApp);
                        self.status = xcast_launcher::platform_ops::tile_app_windows(
                            &target_app,
                            self.tile_picker.target_desktop_id.as_deref(),
                            self.tile_picker.scope,
                            layout,
                            self.window_gaps,
                            &mut self.window_undo,
                            Some(&mut self.window_pinned),
                        )?;
                        self.reload_window_snapshot();
                    }
                }
                Action::WindowMoveTiledNextDisplay => {
                    let msg = xcast_launcher::platform_ops::move_tiled_windows_to_display(
                        None,
                        Some(xcast_core::window_layouts::DisplayMoveDirection::Next),
                        None,
                        self.window_gaps,
                        &mut self.window_undo,
                        &mut self.window_pinned,
                    )?;
                    self.status = i18n::text(&msg);
                    if matches!(
                        self.subview,
                        Some(SubView::TileAppWindows | SubView::PositionWindow)
                    ) {
                        self.reload_window_snapshot();
                    }
                }
                Action::WindowTileCycleApp => {
                    let count = self.tile_picker.app_groups.len();
                    if count == 0 {
                        self.status = i18n::text("No tileable applications available");
                    } else {
                        let current_idx =
                            self.tile_picker.target_app.as_ref().and_then(|target| {
                                self.tile_picker
                                    .app_groups
                                    .iter()
                                    .position(|g| g.to_app_match() == *target)
                            });
                        let next_idx = match current_idx {
                            Some(idx) => (idx + 1) % count,
                            None => 0,
                        };
                        let next_group = &self.tile_picker.app_groups[next_idx];
                        self.tile_picker.target_app = Some(next_group.to_app_match());
                        self.status = format!(
                            "{}: {} ({}/{})",
                            i18n::text("Application"),
                            next_group.display_name,
                            next_group.on_target_display_count,
                            next_group.total_window_count
                        );
                    }
                }
                Action::WindowTileCycleDisplay => {
                    let active_desktops =
                        xcast_core::window_layouts::usable_active_desktops(&self.desktop_cache);
                    if active_desktops.len() < 2 {
                        self.status = i18n::text("Only one active display is available");
                    } else {
                        let current_idx = self
                            .tile_picker
                            .target_desktop_id
                            .as_deref()
                            .and_then(|tid| active_desktops.iter().position(|d| d.id == tid))
                            .unwrap_or(0);
                        let next_idx = (current_idx + 1) % active_desktops.len();
                        let next = &active_desktops[next_idx];
                        self.tile_picker.target_desktop_id = Some(next.id.clone());
                        self.tile_picker.scope =
                            xcast_core::window_layouts::resolve_tile_scope_after_display_switch(
                                &self.window_all_cache,
                                &self.desktop_cache,
                                self.tile_picker.target_app.as_ref(),
                                &next.id,
                                self.tile_picker.scope,
                            );
                        self.sync_tile_app_groups();
                        self.status = format!(
                            "{}: {}",
                            i18n::text("Display"),
                            xcast_launcher::window_tiling::format_display_label(
                                next,
                                next_idx,
                                active_desktops.len()
                            )
                        );
                    }
                }
                Action::WindowTileToggleScope => {
                    self.tile_picker.scope = match self.tile_picker.scope {
                        xcast_core::window_layouts::TileScope::ActiveDisplay => {
                            xcast_core::window_layouts::TileScope::AllDisplays
                        }
                        xcast_core::window_layouts::TileScope::AllDisplays => {
                            xcast_core::window_layouts::TileScope::ActiveDisplay
                        }
                    };
                    let scope_label = match self.tile_picker.scope {
                        xcast_core::window_layouts::TileScope::ActiveDisplay => {
                            i18n::text("Current Display")
                        }
                        xcast_core::window_layouts::TileScope::AllDisplays => {
                            i18n::text("All Displays")
                        }
                    };
                    self.status = format!("{}: {scope_label}", i18n::text("Scope"));
                }
                Action::WindowPositionApply => {
                    if let Some(slot) = self.position_picker.slots.get(self.selected).cloned() {
                        if let Some(id) = self.position_picker.target_window_id.as_deref() {
                            self.window_pinned.detach_window(id);
                        } else {
                            self.window_pinned.clear();
                        }
                        self.status = xcast_launcher::platform_ops::apply_grid_cell_to_window(
                            self.position_picker.target_window_id.as_deref(),
                            slot.cell,
                            Some(&slot.label),
                            self.position_picker.target_desktop_id.as_deref(),
                            self.window_gaps,
                            &mut self.window_undo,
                        )?;
                        self.reload_window_snapshot();
                    }
                }
                Action::WindowPositionCycleWindow => {
                    let count = self.window_all_cache.len();
                    if count == 0 {
                        self.status = i18n::text("No external desktop windows available");
                    } else {
                        let current_idx = self
                            .position_picker
                            .target_window_id
                            .as_deref()
                            .and_then(|id| self.window_all_cache.iter().position(|w| w.id == id));
                        let next_idx = match current_idx {
                            Some(idx) => (idx + 1) % count,
                            None => 0,
                        };
                        let win = &self.window_all_cache[next_idx];
                        self.position_picker.target_window_id = Some(win.id.clone());
                        self.status = format!(
                            "{}: {} — {}",
                            i18n::text("Window"),
                            win.app_name,
                            win.title
                        );
                    }
                }
                Action::WindowPositionCycleDisplay => {
                    let active_desktops =
                        xcast_core::window_layouts::usable_active_desktops(&self.desktop_cache);
                    if active_desktops.len() < 2 {
                        self.status = i18n::text("Only one active display is available");
                    } else {
                        let current_idx = self
                            .position_picker
                            .target_desktop_id
                            .as_deref()
                            .and_then(|tid| active_desktops.iter().position(|d| d.id == tid))
                            .unwrap_or(0);
                        let next_idx = (current_idx + 1) % active_desktops.len();
                        let next = &active_desktops[next_idx];
                        self.position_picker.target_desktop_id = Some(next.id.clone());
                        self.status = format!(
                            "{}: {}",
                            i18n::text("Display"),
                            xcast_launcher::window_tiling::format_display_label(
                                next,
                                next_idx,
                                active_desktops.len()
                            )
                        );
                    }
                }
                Action::WindowPositionCycleFamily => {
                    let total =
                        xcast_launcher::window_tiling::GRID_POSITION_FAMILIES.len() + 1;
                    self.position_picker.family_index =
                        (self.position_picker.family_index + 1) % total;
                    let family_label = self
                        .position_picker
                        .family_index
                        .checked_sub(1)
                        .and_then(|i| {
                            xcast_launcher::window_tiling::GRID_POSITION_FAMILIES.get(i)
                        })
                        .map(|layout| layout.title())
                        .unwrap_or_else(|| i18n::text("All Grids"));
                    self.selected = 0;
                    self.scroll.scroll_to_item(0, ScrollStrategy::Top);
                    self.status = format!("{}: {family_label}", i18n::text("Grid"));
                }
                Action::WindowRefresh => {
                    self.reload_window_snapshot();
                    self.status = self
                        .window_backend_error
                        .clone()
                        .unwrap_or_else(|| i18n::text("Refreshed open windows"));
                }
                Action::WindowCaptureLayout => {
                    let raw = self.input.read(cx).text().trim().to_owned();
                    let name = if raw.is_empty() {
                        "Workspace Layout"
                    } else {
                        raw.as_str()
                    };
                    let layout = xcast_launcher::platform_ops::capture_layout_live(name)?;
                    let path = xcast_core::window_layouts::layouts_path();
                    let mut layouts = xcast_core::window_layouts::load_layouts_from(&path)?;
                    xcast_core::window_layouts::upsert_layout(&mut layouts, layout.clone())?;
                    xcast_core::window_layouts::save_layouts_to(&path, &layouts)?;
                    self.layout_cache = layouts;
                    self.status = format!(
                        "{}: {}",
                        i18n::text("Captured window layout"),
                        layout.name
                    );
                }
                Action::WindowApplyLayout => {
                    if let Some(idx) = self.selected.checked_sub(1) {
                        if let Some(layout) = self.layout_cache.get(idx) {
                            self.status = xcast_launcher::platform_ops::apply_layout_live(
                                layout,
                                self.window_gaps,
                            )?;
                        }
                    }
                }
                Action::WindowDeleteLayout => {
                    if let Some(idx) = self.selected.checked_sub(1) {
                        if let Some(layout) = self.layout_cache.get(idx).cloned() {
                            let path = xcast_core::window_layouts::layouts_path();
                            let mut layouts = xcast_core::window_layouts::load_layouts_from(&path)?;
                            layouts.retain(|l| l.id != layout.id);
                            xcast_core::window_layouts::save_layouts_to(&path, &layouts)?;
                            self.layout_cache = layouts;
                            self.status = format!(
                                "{}: {}",
                                i18n::text("Deleted window layout"),
                                layout.name
                            );
                        }
                    }
                }
                Action::KeepAwakeToggle => {
                    let (active, msg) = self.keep_awake.toggle()?;
                    self.status = if active {
                        i18n::text("Keep Awake enabled")
                    } else {
                        msg
                    };
                }
                Action::AutoQuitToggle => {
                    if let Some(entry) = self.results.get(self.selected).cloned() {
                        if entry.id == "autoquit:add-sample" {
                            let target = entry.target.trim().to_owned();
                            anyhow::ensure!(
                                !target.is_empty(),
                                "Type an application name or ID in the search box first"
                            );
                            let rule = xcast_core::auto_quit::AutoQuitRule::clamped(
                                &target, &target, 15, true,
                            )?;
                            self.auto_quit_config.upsert_rule(rule)?;
                            self.status = format!("{}: {}", i18n::text("Added Auto Quit rule"), target);
                        } else if let Some(app_id) = entry.id.strip_prefix("autoquit:toggle:") {
                            if let Some(rule) = self
                                .auto_quit_config
                                .rules
                                .iter_mut()
                                .find(|r| r.app_id.eq_ignore_ascii_case(app_id))
                            {
                                rule.enabled = !rule.enabled;
                                self.status = format!(
                                    "{}: {}",
                                    rule.app_name,
                                    if rule.enabled { "On" } else { "Off" }
                                );
                            }
                        }
                        self.auto_quit_config
                            .save_to(&xcast_core::auto_quit::AutoQuitConfig::default_path())?;
                    }
                }
                Action::FallbackToggle => {
                    if let Some((id, target)) =
                        self.results.get(self.selected).map(|e| (e.id.clone(), e.target.clone()))
                    {
                        if id == "fallback:__global__" {
                            self.fallback_config.enabled = !self.fallback_config.enabled;
                            self.fallback_config.save_to(
                                &xcast_core::fallback_commands::FallbackConfig::default_path(),
                            )?;
                            self.status = i18n::text(if self.fallback_config.enabled {
                                "Fallback Commands enabled"
                            } else {
                                "Fallback Commands disabled"
                            });
                        } else if id.starts_with("fallback:cmd:")
                            && self.fallback_config.toggle_command(&target)
                        {
                            let enabled = self
                                .fallback_config
                                .commands
                                .iter()
                                .find(|c| c.id == target.trim())
                                .is_some_and(|c| c.enabled);
                            self.fallback_config.save_to(
                                &xcast_core::fallback_commands::FallbackConfig::default_path(),
                            )?;
                            self.status = format!(
                                "{}: {}",
                                i18n::text("Fallback command"),
                                if enabled { "On" } else { "Off" }
                            );
                        }
                    }
                }
                Action::FallbackMoveUp | Action::FallbackMoveDown => {
                    let move_up = matches!(action, Action::FallbackMoveUp);
                    let in_root = self.subview.is_none();
                    if let Some(cmd_id) = self
                        .results
                        .get(self.selected)
                        .and_then(fallback_command_id_from_entry)
                    {
                        if reorder_fallback_command(&mut self.fallback_config, &cmd_id, move_up, in_root) {
                            self.fallback_config.save_to(
                                &xcast_core::fallback_commands::FallbackConfig::default_path(),
                            )?;
                            self.status = i18n::text(if move_up {
                                "Moved fallback command up"
                            } else {
                                "Moved fallback command down"
                            });
                        } else {
                            self.status = i18n::text(if move_up {
                                "Fallback command is already first"
                            } else {
                                "Fallback command is already last"
                            });
                        }
                    }
                }
                Action::FallbackDisable => {
                    if let Some(cmd_id) = self
                        .results
                        .get(self.selected)
                        .and_then(fallback_command_id_from_entry)
                    {
                        if let Some(cmd) = self
                            .fallback_config
                            .commands
                            .iter_mut()
                            .find(|c| c.id == cmd_id)
                        {
                            cmd.enabled = false;
                            let title = cmd.title.clone();
                            self.fallback_config.save_to(
                                &xcast_core::fallback_commands::FallbackConfig::default_path(),
                            )?;
                            self.status = format!(
                                "{}: {title}",
                                i18n::text("Disabled fallback command")
                            );
                        }
                    }
                }
                Action::FallbackRemove => {
                    if let Some(cmd_id) = self
                        .results
                        .get(self.selected)
                        .and_then(fallback_command_id_from_entry)
                    {
                        if self.fallback_config.remove_command(&cmd_id) {
                            self.fallback_config.save_to(
                                &xcast_core::fallback_commands::FallbackConfig::default_path(),
                            )?;
                            self.status = i18n::text("Removed fallback command");
                        }
                    }
                }
                Action::FallbackAddCustom => {
                    let title = cx.new(TextInput::new);
                    title.update(cx, |input, cx| {
                        input.set_placeholder(&i18n::text("Fallback title (e.g. Search MDN)"), cx);
                    });
                    let url_template = cx.new(TextInput::new);
                    url_template.update(cx, |input, cx| {
                        input.set_placeholder(
                            &i18n::text("https://example.com/search?q={query}"),
                            cx,
                        );
                    });
                    window.focus(&title.focus_handle(cx));
                    self.fallback_editor = Some(FallbackEditorDialog {
                        title,
                        url_template,
                    });
                }
                Action::FallbackSaveCustom => {
                    if let Some(dlg) = &self.fallback_editor {
                        let title = dlg.title.read(cx).text().to_owned();
                        let template = dlg.url_template.read(cx).text().to_owned();
                        let added = self.fallback_config.add_custom(&title, &template)?;
                        self.fallback_config.save_to(
                            &xcast_core::fallback_commands::FallbackConfig::default_path(),
                        )?;
                        self.fallback_editor = None;
                        self.status = format!(
                            "{}: {}",
                            i18n::text("Added fallback command"),
                            added.title
                        );
                        window.focus(&self.input.focus_handle(cx));
                    }
                }
                Action::FallbackManageAll => {
                    self.enter_subview(
                        SubView::FallbackCommands,
                        "Search Fallback Commands",
                        window,
                        cx,
                    );
                }
                Action::RegionReset => {
                    let updated = xcast_core::GeneralSettings { region: None };
                    updated.save_to(&xcast_core::GeneralSettings::default_path())?;
                    self.general_settings = updated;
                    self.status = format!(
                        "{}: {}",
                        i18n::text("Region updated"),
                        format_region_summary(&self.general_settings)
                    );
                }
                Action::OnlineCalcToggle => {
                    let selected_id = self.results.get(self.selected).map(|e| e.id.as_str());
                    if selected_id == Some("ocalc:metric") {
                        self.online_calc_settings.metric = !self.online_calc_settings.metric;
                    } else if selected_id == Some("ocalc:stocks-toggle") {
                        self.online_calc_settings.enable_stock_quotes =
                            !self.online_calc_settings.enable_stock_quotes;
                    } else if selected_id == Some("ocalc:stocks-config") {
                        self.action(Action::OnlineCalcConfigureStocks, window, cx);
                        return Ok(());
                    } else {
                        self.online_calc_settings.enabled = !self.online_calc_settings.enabled;
                    }
                    self.online_calc_query.clear();
                    self.online_calc_entry = None;
                    self.online_calc_status = None;
                    self.online_calc_settings.save_to(
                        &xcast_core::calculator_online::OnlineCalculatorSettings::default_path(),
                    )?;
                    self.status = i18n::text(if self.online_calc_settings.enabled {
                        "Online calculator opted in"
                    } else {
                        "Online calculator disabled (offline only)"
                    });
                }
                Action::OnlineCalcToggleStocks => {
                    self.online_calc_settings.enable_stock_quotes =
                        !self.online_calc_settings.enable_stock_quotes;
                    self.online_calc_query.clear();
                    self.online_calc_entry = None;
                    self.online_calc_status = None;
                    self.online_calc_settings.save_to(
                        &xcast_core::calculator_online::OnlineCalculatorSettings::default_path(),
                    )?;
                    self.status = i18n::text(if self.online_calc_settings.enable_stock_quotes {
                        "BYO Stock Quotes opted in (requires Online Calculator enabled + HTTPS endpoint)"
                    } else {
                        "BYO Stock Quotes disabled"
                    });
                }
                Action::OnlineCalcConfigureStocks => {
                    let stock_api_url = cx.new(TextInput::new);
                    stock_api_url.update(cx, |input, cx| {
                        input.set_placeholder(
                            &i18n::text("https://quotes.example.com/quote (leave empty to clear)"),
                            cx,
                        );
                        if let Some(existing) = &self.online_calc_settings.stock_api_url {
                            input.set_text(existing, cx);
                        }
                    });
                    let stock_api_key = cx.new(TextInput::new);
                    stock_api_key.update(cx, |input, cx| {
                        input.set_masked(true, cx);
                        input.set_placeholder(
                            &i18n::text(if self.online_calc_settings.stock_api_key.is_some() {
                                "API key configured (enter new key, or type CLEAR to remove)"
                            } else {
                                "Optional BYO stock API key (sent via HTTPS auth header)"
                            }),
                            cx,
                        );
                    });
                    window.focus(&stock_api_url.focus_handle(cx));
                    self.online_calc_editor = Some(OnlineCalcConfigDialog {
                        stock_api_url,
                        stock_api_key,
                    });
                }
                Action::OnlineCalcSaveConfig => {
                    if let Some(dlg) = &self.online_calc_editor {
                        let raw_url = dlg.stock_api_url.read(cx).text().trim().to_owned();
                        let raw_key = dlg.stock_api_key.read(cx).text().trim().to_owned();
                        let mut next = self.online_calc_settings.clone();
                        next.stock_api_url = (!raw_url.is_empty()).then_some(raw_url);
                        if raw_key.eq_ignore_ascii_case("CLEAR") {
                            next.stock_api_key = None;
                        } else if !raw_key.is_empty() {
                            next.stock_api_key = Some(raw_key);
                        }
                        next.save_to(
                            &xcast_core::calculator_online::OnlineCalculatorSettings::default_path(),
                        )?;
                        self.online_calc_settings = next;
                        self.online_calc_query.clear();
                        self.online_calc_entry = None;
                        self.online_calc_status = None;
                        if let Some(closed) = self.online_calc_editor.take() {
                            closed.stock_api_key.update(cx, |i, cx| i.set_text("", cx));
                        }
                        self.status = i18n::text("Saved BYO Stock Quote settings");
                        window.focus(&self.input.focus_handle(cx));
                    }
                }
                Action::ExtensionOpen => {
                    if let Some(ext_id) = self
                        .results
                        .get(self.selected)
                        .and_then(|e| e.id.strip_prefix("ext:group:"))
                        .map(str::to_owned)
                    {
                        self.subview = Some(SubView::Extensions {
                            selected_extension: Some(ext_id),
                        });
                        self.input.update(cx, |input, cx| {
                            input.set_placeholder(&i18n::text("Filter extension commands"), cx);
                            input.set_text("", cx);
                        });
                        self.selected = 0;
                    }
                }
                Action::ExtensionBack => {
                    self.pending_extension_disable = None;
                    self.subview = Some(SubView::Extensions {
                        selected_extension: None,
                    });
                    self.input.update(cx, |input, cx| {
                        input.set_placeholder(&i18n::text("Filter extensions and commands"), cx);
                        input.set_text("", cx);
                    });
                    self.selected = 0;
                }
                Action::ExtensionCommandToggle => {
                    if let Some(cmd_id) = self
                        .results
                        .get(self.selected)
                        .and_then(|e| e.id.strip_prefix("ext:cmd:"))
                        .map(str::to_owned)
                    {
                        if is_always_enabled_command(&cmd_id) {
                            self.status = i18n::text("Settings command is always enabled");
                        } else {
                            let mut pref = self
                                .store
                                .launcher_preferences()?
                                .remove(&cmd_id)
                                .unwrap_or_default();
                            pref.disabled = !pref.disabled;
                            self.store.set_launcher_preference(&cmd_id, &pref)?;
                            self.status = i18n::text(if pref.disabled {
                                "Command disabled"
                            } else {
                                "Command enabled"
                            });
                        }
                    }
                }
                Action::ExtensionToggleAll => {
                    let ext_id = match &self.subview {
                        Some(SubView::Extensions {
                            selected_extension: Some(id),
                        }) => Some(id.clone()),
                        Some(SubView::Extensions {
                            selected_extension: None,
                        }) => self
                            .results
                            .get(self.selected)
                            .and_then(|e| e.id.strip_prefix("ext:group:"))
                            .map(str::to_owned),
                        _ => None,
                    };
                    if let Some(ext_id) = ext_id {
                        let groups = self.collect_extension_groups();
                        if let Some(group) = groups.into_iter().find(|g| g.id == ext_id) {
                            let prefs = self.store.launcher_preferences()?;
                            let toggleable_ids: Vec<String> = group
                                .commands
                                .iter()
                                .filter(|c| !is_always_enabled_command(&c.id))
                                .map(|c| c.id.clone())
                                .collect();
                            let any_enabled = toggleable_ids
                                .iter()
                                .any(|id| !prefs.get(id).is_some_and(|p| p.disabled));
                            if any_enabled {
                                self.pending_extension_disable = Some(PendingExtensionDisable {
                                    extension_id: group.id,
                                    title: group.title,
                                    command_ids: toggleable_ids,
                                });
                            } else {
                                let count = set_extension_commands_disabled(
                                    &self.store,
                                    &toggleable_ids,
                                    false,
                                )?;
                                self.status = format!(
                                    "{} ({count} {})",
                                    i18n::text("Extension enabled"),
                                    i18n::text("commands")
                                );
                            }
                        }
                    }
                }
                Action::ConfirmExtensionDisable => {
                    if let Some(pending) = self.pending_extension_disable.take() {
                        let count = set_extension_commands_disabled(
                            &self.store,
                            &pending.command_ids,
                            true,
                        )?;
                        self.status = format!(
                            "{}: {} ({count} {})",
                            i18n::text("Extension disabled"),
                            pending.title,
                            i18n::text("commands")
                        );
                    }
                }
                Action::BackupScheduleCycle => {
                    let path = xcast_core::BackupScheduleConfig::default_path();
                    let mut cfg = xcast_core::BackupScheduleConfig::load_from(&path)?;
                    cfg.frequency = cfg.frequency.next();
                    cfg.save_to(&path)?;
                    self.backup_schedule_enabled = cfg.frequency.interval_secs().is_some();
                    self.status = format!(
                        "{}: {}",
                        i18n::text("Scheduled Backups"),
                        cfg.frequency.label()
                    );
                }
                Action::CycleSnippetFormat => {
                    if let Some(editor) = &mut self.editor {
                        editor.snippet_format = match editor.snippet_format {
                            xcast_core::SnippetFormat::Plain => xcast_core::SnippetFormat::Markdown,
                            xcast_core::SnippetFormat::Markdown => xcast_core::SnippetFormat::Html,
                            xcast_core::SnippetFormat::Html => xcast_core::SnippetFormat::Plain,
                        };
                    }
                }
                Action::EditorInsertHighlight => {
                    if let Some(editor) = &self.editor {
                        if editor.kind == EntryKind::Note {
                            let body_text = editor.body.read(cx).text().to_owned();
                            let next = xcast_core::notes::insert_formatting(
                                &body_text,
                                xcast_core::notes::MarkdownInsert::Highlight,
                            );
                            editor.body.update(cx, |input, cx| input.set_text(&next, cx));
                        }
                    }
                }
                Action::EditorToggleNotePreview => {
                    if let Some(editor) = &mut self.editor {
                        if editor.kind == EntryKind::Note {
                            editor.note_preview_mode = !editor.note_preview_mode;
                        }
                    }
                }
                Action::EditorToggleNoteHeading(heading_index) => {
                    if let Some(editor) = &mut self.editor {
                        if editor.kind == EntryKind::Note {
                            popout_windows::toggle_heading_collapsed(
                                &mut editor.note_collapsed_headings,
                                heading_index,
                            );
                        }
                    }
                }
                Action::TranslateCycleSource => {
                    if let Some(dlg) = &mut self.translator_dialog {
                        let len = xcast_core::translator::TRANSLATION_LANGUAGES.len();
                        dlg.source_idx = (dlg.source_idx + 1) % len;
                        let next_src = xcast_core::translator::TRANSLATION_LANGUAGES[dlg.source_idx].id;
                        if next_src != "auto" {
                            dlg.previous_source_lang = Some(next_src.to_owned());
                        }
                        dlg.pending_choice = None;
                    }
                }
                Action::TranslateCycleTarget => {
                    if let Some(dlg) = &mut self.translator_dialog {
                        let len = xcast_core::translator::TRANSLATION_TARGET_LANGUAGES.len();
                        dlg.target_idx = (dlg.target_idx + 1) % len;
                        dlg.pending_choice = None;
                    }
                }
                Action::TranslateSwap => {
                    if let Some(dlg) = &mut self.translator_dialog {
                        let src_id = xcast_core::translator::TRANSLATION_LANGUAGES[dlg.source_idx].id;
                        let tgt_id =
                            xcast_core::translator::TRANSLATION_TARGET_LANGUAGES[dlg.target_idx].id;
                        if tgt_id == xcast_core::translator::BIDIRECTIONAL_ZH_EN_ID {
                            self.status = i18n::text(
                                "Chinese ↔ English mode detects direction automatically",
                            );
                        } else if src_id != "auto" {
                            if let (Some(new_src), Some(new_tgt)) = (
                                xcast_core::translator::TRANSLATION_LANGUAGES
                                    .iter()
                                    .position(|l| l.id == tgt_id),
                                xcast_core::translator::TRANSLATION_TARGET_LANGUAGES
                                    .iter()
                                    .position(|l| l.id == src_id),
                            ) {
                                dlg.source_idx = new_src;
                                dlg.target_idx = new_tgt;
                                dlg.pending_choice = None;
                            }
                        }
                    }
                }
                Action::TranslateRun | Action::TranslateRunToEn | Action::TranslateRunToZh => {
                    let forced_target = match action {
                        Action::TranslateRunToEn => Some("en"),
                        Action::TranslateRunToZh => Some(if i18n::emoji_locale()
                            == xcast_core::emoji_symbols::EmojiLocale::TraditionalChinese
                        {
                            "zh-TW"
                        } else {
                            "zh-CN"
                        }),
                        _ => None,
                    };
                    if let Some(dlg) = &mut self.translator_dialog {
                        anyhow::ensure!(!dlg.running, "Translation already running");
                        let typed = dlg.input.read(cx).text().to_owned();
                        let text = if typed.trim().is_empty() && !dlg.result_source_text.trim().is_empty() {
                            dlg.result_source_text.clone()
                        } else {
                            typed
                        };
                        let raw_src = xcast_core::translator::TRANSLATION_LANGUAGES[dlg.source_idx]
                            .id
                            .to_owned();
                        let raw_tgt =
                            xcast_core::translator::TRANSLATION_TARGET_LANGUAGES[dlg.target_idx]
                                .id
                                .to_owned();
                        let chinese_target = if i18n::emoji_locale()
                            == xcast_core::emoji_symbols::EmojiLocale::TraditionalChinese
                        {
                            "zh-TW"
                        } else {
                            "zh-CN"
                        };
                        let (src, tgt) = if let Some(forced) = forced_target {
                            let eff_src = if raw_src == forced
                                || (forced.starts_with("zh") && raw_src.starts_with("zh"))
                            {
                                "auto".to_owned()
                            } else {
                                raw_src
                            };
                            xcast_core::translator::validate_translation_request(&eff_src, forced, &text)?;
                            (eff_src, forced.to_owned())
                        } else {
                            match xcast_core::translator::resolve_translation_pair_with_fallback(
                                &raw_src,
                                &raw_tgt,
                                &text,
                                chinese_target,
                                dlg.previous_source_lang.as_deref(),
                            )? {
                                xcast_core::translator::BidirectionalResolution::NeedsChoice {
                                    detected,
                                } => {
                                    dlg.pending_choice = Some(detected);
                                    dlg.showing_result = false;
                                    self.status = i18n::text(
                                        if detected == xcast_core::translator::ZhEnDetection::Mixed
                                        {
                                            "Both Chinese and English detected — choose target language"
                                        } else {
                                            "Could not detect Chinese or English — choose target language"
                                        },
                                    );
                                    cx.notify();
                                    return Ok(());
                                }
                                xcast_core::translator::BidirectionalResolution::Resolved {
                                    source_lang,
                                    target_lang,
                                    ..
                                } => (source_lang, target_lang),
                            }
                        };
                        if src != "auto" {
                            dlg.previous_source_lang = Some(src.clone());
                        }
                        dlg.pending_choice = None;
                        dlg.last_pair = (src.clone(), tgt.clone());
                        dlg.showing_result = true;
                        dlg.result_source_text = text.clone();
                        dlg.result.clear();
                        dlg.error = None;
                        let (settings, _, _) = ai::resolve_launcher_settings()?;
                        let planned_total =
                            xcast_core::translator::plan_translation_segments(&text).len();
                        let gen = dlg.generation.fetch_add(1, Ordering::Relaxed) + 1;
                        let guard = dlg.generation.clone();
                        let (tx, rx) = std::sync::mpsc::sync_channel::<TranslatorStreamMsg>(64);
                        dlg.running = true;
                        dlg.segment_progress = (planned_total > 1).then_some((1, planned_total));
                        dlg.receiver = Some(rx);
                        self.status = if planned_total > 1 {
                            format!("{} 1/{planned_total}…", i18n::text("Translating segment"))
                        } else {
                            i18n::text("Translating…")
                        };
                        spawn_translator_stream(
                            TranslatorStreamRequest {
                                settings,
                                source_lang: src,
                                target_lang: tgt,
                                text,
                                tone: xcast_core::translator::ReplyTone::Natural,
                                reference_context: None,
                            },
                            guard,
                            gen,
                            tx,
                        );
                    }
                }
                Action::TranslateBackToInput => {
                    if let Some(dlg) = &mut self.translator_dialog {
                        dlg.showing_result = false;
                        dlg.error = None;
                        window.focus(&dlg.input.focus_handle(cx));
                    }
                }
                Action::TranslateCopy => {
                    if let Some(dlg) = &self.translator_dialog {
                        if !dlg.result.is_empty() {
                            cx.write_to_clipboard(ClipboardItem::new_string(dlg.result.clone()));
                            self.status = i18n::text("Copied");
                        }
                    }
                }
                Action::TranslateTabTranslation => {
                    if let Some(dlg) = &mut self.translator_dialog {
                        dlg.reply_mode = false;
                        if !dlg.showing_result {
                            window.focus(&dlg.input.focus_handle(cx));
                        }
                    }
                }
                Action::TranslateTabReply => {
                    if let Some(dlg) = &mut self.translator_dialog {
                        dlg.reply_mode = true;
                        window.focus(&dlg.reply_input.focus_handle(cx));
                    }
                }
                Action::TranslateReplyRun
                | Action::TranslateReplyRunToEn
                | Action::TranslateReplyRunToZh => {
                    let forced_target = match action {
                        Action::TranslateReplyRunToEn => Some("en"),
                        Action::TranslateReplyRunToZh => Some(if i18n::emoji_locale()
                            == xcast_core::emoji_symbols::EmojiLocale::TraditionalChinese
                        {
                            "zh-TW"
                        } else {
                            "zh-CN"
                        }),
                        _ => None,
                    };
                    self.run_reply_translation(forced_target, cx)?;
                    cx.notify();
                }
                Action::TranslateReplyCopy => {
                    if let Some(dlg) = &self.translator_dialog {
                        if !dlg.reply_result.is_empty() {
                            cx.write_to_clipboard(ClipboardItem::new_string(dlg.reply_result.clone()));
                            self.status = i18n::text("Copied translation");
                        }
                    }
                }
                Action::TranslateReplySetTone(tone) => {
                    let retranslate = if let Some(dlg) = &mut self.translator_dialog {
                        dlg.reply_tone = tone;
                        self.status = format!("{}: {}", i18n::text("Tone"), i18n::text(tone.label()));
                        (!dlg.reply_running && !dlg.reply_result.trim().is_empty())
                            .then(|| dlg.reply_last_pair.1.clone())
                    } else {
                        None
                    };
                    if let Some(target) = retranslate {
                        self.run_reply_translation(
                            (!target.is_empty()).then_some(target.as_str()),
                            cx,
                        )?;
                    }
                    cx.notify();
                }
                Action::TranslateReplyToggleContext => {
                    let retranslate = if let Some(dlg) = &mut self.translator_dialog {
                        dlg.reply_use_context = !dlg.reply_use_context;
                        self.status = i18n::text(if dlg.reply_use_context {
                            "With Context"
                        } else {
                            "No Context"
                        });
                        (!dlg.reply_running && !dlg.reply_result.trim().is_empty())
                            .then(|| dlg.reply_last_pair.1.clone())
                    } else {
                        None
                    };
                    if let Some(target) = retranslate {
                        self.run_reply_translation(
                            (!target.is_empty()).then_some(target.as_str()),
                            cx,
                        )?;
                    }
                    cx.notify();
                }
                Action::DictateStyleCycle => {
                    let mut cfg = xcast_core::dictation::load_dictation_settings().unwrap_or_default();
                    cfg.style = cfg.style.next();
                    xcast_core::dictation::save_dictation_settings(&cfg)?;
                    self.status = format!("{}: {}", i18n::text("Dictation Style"), cfg.style.label());
                }
                Action::DictateAiCleanupToggle => {
                    let mut cfg = xcast_core::dictation::load_dictation_settings().unwrap_or_default();
                    cfg.ai_cleanup = !cfg.ai_cleanup;
                    xcast_core::dictation::save_dictation_settings(&cfg)?;
                    self.status = format!(
                        "{}: {}",
                        i18n::text("AI Post-Processing"),
                        if cfg.ai_cleanup { "On" } else { "Off" }
                    );
                }
                Action::DictateFormat => {
                    let query = self.input.read(cx).text().to_owned();
                    let draft = if !query.trim().is_empty() {
                        query
                    } else {
                        self.dictation_preview.clone()
                    };
                    anyhow::ensure!(!draft.trim().is_empty(), "Enter draft text above to format");
                    let cfg = xcast_core::dictation::load_dictation_settings().unwrap_or_default();
                    if cfg.ai_cleanup {
                        if let Ok((settings, _, _)) = ai::resolve_launcher_settings() {
                            let (tx, rx) = std::sync::mpsc::channel();
                            self.dictation_rx = Some(rx);
                            self.status = i18n::text("Formatting transcript with AI…");
                            let style = cfg.style;
                            cx.background_executor()
                                .spawn(async move {
                                    let formatted = match xcast_core::dictation::post_process_transcript(
                                        &settings, &draft, style, || true,
                                    ) {
                                        Ok(cleaned) if !cleaned.trim().is_empty() => cleaned,
                                        _ => xcast_core::dictation::format_transcript_offline(
                                            &draft, style,
                                        ),
                                    };
                                    let _ = tx.send(Ok((draft, formatted, style)));
                                })
                                .detach();
                            return Ok(());
                        }
                    }
                    let formatted = xcast_core::dictation::format_transcript_offline(&draft, cfg.style);
                    self.dictation_preview = formatted.clone();
                    if cfg.history_enabled {
                        let _ = xcast_core::dictation::record_dictation(&draft, &formatted, cfg.style, false);
                    }
                    cx.write_to_clipboard(ClipboardItem::new_string(formatted));
                    self.status = i18n::text("Copied formatted dictation");
                }
                Action::DictateClearHistory => {
                    xcast_core::dictation::clear_dictation_history()?;
                    self.status = i18n::text("Cleared dictation history");
                }
                Action::CliProviderInstallPreset => {
                    let Some(entry) = self.results.get(self.selected) else {
                        return Ok(());
                    };
                    if let Some(preset) = xcast_core::ai::starter_presets()
                        .into_iter()
                        .find(|p| p.id == entry.target)
                    {
                        let name = preset.name.clone();
                        xcast_core::ai::upsert_profile(preset, true)?;
                        self.status = format!("{}: {name}", i18n::text("Activated AI profile"));
                    }
                }
                Action::ImageGenRun => {
                    let prompt = self.input.read(cx).text().to_owned();
                    anyhow::ensure!(!prompt.trim().is_empty(), "Enter an image generation prompt");
                    let size = self
                        .results
                        .get(self.selected)
                        .map(|e| e.target.clone())
                        .filter(|s| matches!(s.as_str(), "1024x1024" | "1792x1024" | "1024x1792" | "512x512"))
                        .unwrap_or_else(|| "1024x1024".into());
                    let (settings, _, _) = ai::resolve_launcher_settings()?;
                    let (tx, rx) = std::sync::mpsc::channel();
                    self.image_gen_rx = Some(rx);
                    self.status = i18n::text("Generating image…");
                    cx.background_executor()
                        .spawn(async move {
                            let res = (|| -> Result<(String, Option<String>)> {
                                let img = xcast_core::ai::generate_image(&settings, &prompt, &size, || true)?;
                                let dir = std::env::var_os("HOME")
                                    .map(|h| std::path::PathBuf::from(h).join("Pictures"))
                                    .filter(|p| p.exists())
                                    .unwrap_or_else(std::env::temp_dir);
                                let saved = xcast_core::ai::save_generated_image(&img, &dir)?;
                                Ok((saved.to_string_lossy().into_owned(), img.revised_prompt))
                            })();
                            let _ = tx.send(res);
                        })
                        .detach();
                }
                Action::ScriptRegisterFolder => {
                    let raw = self.input.read(cx).text().trim().to_owned();
                    if raw.is_empty() {
                        anyhow::bail!("Enter an existing directory path in the search bar first");
                    }
                    let count = xcast_core::script_commands::register_folder(
                        &self.store,
                        Path::new(&raw),
                    )?;
                    self.input.update(cx, |input, cx| input.set_text("", cx));
                    self.status = format!(
                        "{}: {} ({count})",
                        i18n::text("Registered script folder"),
                        raw
                    );
                }
                Action::ScriptRescanFolders => {
                    let count = xcast_core::script_commands::rescan_all_folders(&self.store)?;
                    self.status = format!(
                        "{}: {count}",
                        i18n::text("Rescanned script commands")
                    );
                }
                Action::ScriptRemoveFolder => {
                    if let Some(entry) = self
                        .results
                        .get(self.selected)
                        .filter(|e| e.id.starts_with("scripts:folder:"))
                    {
                        let folder = entry.target.clone();
                        xcast_core::script_commands::remove_folder(&self.store, &folder)?;
                        self.status = format!("{}: {folder}", i18n::text("Removed script folder"));
                    }
                }
                Action::ScriptRun => {
                    if let Some(entry) = self
                        .results
                        .get(self.selected)
                        .filter(|e| e.kind == EntryKind::ScriptCommand)
                        .cloned()
                    {
                        self.activate_script_entry(&entry, window, cx);
                        return Ok(());
                    }
                }
                Action::ScriptDialogSubmit => {
                    if let Some(dialog) = self.script_dialog.take() {
                        let values: Vec<String> = dialog
                            .inputs
                            .iter()
                            .map(|(_, _, input)| input.read(cx).text().to_owned())
                            .collect();
                        self.spawn_script_run(dialog.script, values, true, cx);
                        window.focus(&self.input.focus_handle(cx));
                        return Ok(());
                    }
                }
                Action::ScriptCancelRun => {
                    self.script_generation.fetch_add(1, Ordering::Relaxed);
                    self.script_running = false;
                    self.script_rx = None;
                    self.status = i18n::text("Script cancelled");
                }
                Action::ScriptCopyOutput => {
                    if let Some((_, text, _)) = &self.script_output {
                        cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                        self.status = i18n::text("Copied script output");
                    }
                }
                Action::ScriptDismissOutput => {
                    self.script_output = None;
                }
                Action::SyncCategoryToggle => {
                    if let Some(col) = self
                        .results
                        .get(self.selected)
                        .and_then(|e| e.id.strip_prefix("sync-cat:"))
                        .map(str::to_owned)
                    {
                        if let Some(cat) = xcast_core::SyncCategory::from_collection_name(&col) {
                            let mut settings = xcast_core::SyncCategorySettings::load();
                            let next = !settings.is_enabled(cat);
                            settings.set_enabled(cat, next);
                            settings.save()?;
                            self.status = format!(
                                "{}: {}",
                                i18n::text(cat.label()),
                                i18n::text(if next { "Enabled" } else { "Disabled" })
                            );
                        }
                    }
                }
                Action::SyncCategoryReset => {
                    let defaults = xcast_core::SyncCategorySettings::default();
                    defaults.save()?;
                    self.status = i18n::text("Sync categories reset to defaults");
                }
                Action::SyncNow => {
                    match self.spawn_cloud_sync(true, cx) {
                        Ok(()) => {
                            if let Some(dlg) = &mut self.cloud_dialog {
                                if self.sync_rx.is_some() {
                                    dlg.pending = true;
                                    dlg.status_note = i18n::text("Synchronizing cloud data…");
                                }
                            }
                        }
                        Err(err) => {
                            if let Some(dlg) = &mut self.cloud_dialog {
                                dlg.pending = false;
                                dlg.status_note = err.to_string();
                            }
                            return Err(err);
                        }
                    }
                }
                Action::SyncToggleBackground => {
                    let next = !self.store.sync_enabled()?;
                    self.store.set_sync_enabled(next)?;
                    if let Some(dlg) = &mut self.cloud_dialog {
                        dlg.background_sync = next;
                    }
                    self.status = format!(
                        "{}: {}",
                        i18n::text("Background Sync"),
                        i18n::text(if next { "Enabled" } else { "Disabled" })
                    );
                }
                Action::SyncCloudAccount => {
                    self.open_cloud_dialog(cx)?;
                }
                Action::CloudSetMode(mode) => {
                    if let Some(dlg) = &mut self.cloud_dialog {
                        dlg.mode = mode;
                        dlg.password_input.update(cx, |i, cx| i.set_text("", cx));
                        dlg.totp_input.update(cx, |i, cx| i.set_text("", cx));
                        dlg.recovery_input.update(cx, |i, cx| i.set_text("", cx));
                        dlg.totp_setup = None;
                    }
                    self.focus_cloud_mode(window, cx);
                }
                Action::CloudSaveUrl => {
                    let Some(dlg) = &mut self.cloud_dialog else {
                        return Ok(());
                    };
                    let raw = dlg.url_input.read(cx).text().trim().to_owned();
                    let dir = data_dir()?;
                    let mut settings = xcast_core::cloud_sync::load_cloud_settings(&dir);
                    settings.url = raw.clone();
                    xcast_core::cloud_sync::save_cloud_settings(&dir, &settings)?;
                    let resolved = xcast_core::cloud_sync::resolve_sync_url(&dir);
                    dlg.cloud_url = resolved
                        .as_ref()
                        .map(|u| u.as_str().trim_end_matches('/').to_owned())
                        .unwrap_or(raw);
                    dlg.signed_in =
                        xcast_core::cloud_sync::has_saved_session(&dir, resolved.as_ref().ok());
                    dlg.mode = CloudDialogMode::Overview;
                    dlg.status_note = if dlg.cloud_url.is_empty() {
                        i18n::text("Cloud URL cleared")
                    } else {
                        format!("{}: {}", i18n::text("Saved cloud URL"), dlg.cloud_url)
                    };
                    self.status = dlg.status_note.clone();
                }
                Action::CloudSubmitPasswordLogin => {
                    let Some(dlg) = &self.cloud_dialog else {
                        return Ok(());
                    };
                    let email = dlg.email_input.read(cx).text().trim().to_owned();
                    let password = dlg.password_input.read(cx).text().to_owned();
                    let totp = dlg.totp_input.read(cx).text().trim().to_owned();
                    dlg.password_input.update(cx, |i, cx| i.set_text("", cx));
                    dlg.totp_input.update(cx, |i, cx| i.set_text("", cx));
                    let dir = data_dir()?;
                    let base = xcast_core::cloud_sync::resolve_sync_url(&dir)?;
                    let db_path = default_db_path();
                    let url_display = base.as_str().trim_end_matches('/').to_owned();
                    self.spawn_cloud_op(cx, move || {
                        let totp_opt = (!totp.is_empty()).then_some(totp.as_str());
                        xcast_core::cloud_sync::login_with_password_and_totp(
                            &dir,
                            &base,
                            &email,
                            &password,
                            totp_opt,
                        )?;
                        let token = xcast_core::cloud_sync::load_session_token(&dir, &base)?;
                        let store = Store::open(&db_path)?;
                        let st =
                            xcast_core::cloud_sync::encryption_status(&dir, &store, &base, &token)?;
                        Ok(CloudOpOutcome::Status {
                            message: i18n::text("Signed in to cloud account"),
                            url: url_display,
                            signed_in: true,
                            key_id: st.key_id,
                            key_verified: Some(st.key_verified),
                        })
                    })?;
                }
                Action::CloudSubmitOidcLogin => {
                    self.spawn_cloud_sso_login(false, cx)?;
                }
                Action::CloudSubmitSamlLogin => {
                    self.spawn_cloud_sso_login(true, cx)?;
                }
                Action::CloudLogout => {
                    let dir = data_dir()?;
                    let base = xcast_core::cloud_sync::resolve_sync_url(&dir).ok();
                    let db_path = default_db_path();
                    let url_display = base
                        .as_ref()
                        .map(|u| u.as_str().trim_end_matches('/').to_owned())
                        .unwrap_or_default();
                    self.spawn_cloud_op(cx, move || {
                        let store = Store::open(&db_path)?;
                        xcast_core::cloud_sync::logout(&dir, &store, base.as_ref())?;
                        Ok(CloudOpOutcome::Status {
                            message: i18n::text("Logged out; local data preserved"),
                            url: url_display,
                            signed_in: false,
                            key_id: store.encryption_key_id().unwrap_or(None),
                            key_verified: None,
                        })
                    })?;
                }
                Action::CloudEnableE2ee => {
                    let dir = data_dir()?;
                    let base = xcast_core::cloud_sync::resolve_sync_url(&dir)?;
                    let token = xcast_core::cloud_sync::load_session_token(&dir, &base)?;
                    let categories =
                        xcast_core::SyncCategorySettings::load_from(&dir.join("sync-categories.json"))?;
                    let db_path = default_db_path();
                    self.spawn_cloud_op(cx, move || {
                        let store = Store::open(&db_path)?;
                        let recovery_key = xcast_core::cloud_sync::enable_encryption(
                            &dir,
                            &store,
                            &base,
                            &token,
                            &categories,
                        )?;
                        let key_id = store.encryption_key_id().unwrap_or(None);
                        Ok(CloudOpOutcome::CopyKey {
                            message: i18n::text(
                                "E2EE enabled; recovery key copied to clipboard once — store it safely",
                            ),
                            recovery_key,
                            key_id,
                        })
                    })?;
                }
                Action::CloudImportKey => {
                    let Some(dlg) = &self.cloud_dialog else {
                        return Ok(());
                    };
                    let recovery = dlg.recovery_input.read(cx).text().to_owned();
                    dlg.recovery_input.update(cx, |i, cx| i.set_text("", cx));
                    let dir = data_dir()?;
                    let base = xcast_core::cloud_sync::resolve_sync_url(&dir)?;
                    let token = xcast_core::cloud_sync::load_session_token(&dir, &base)?;
                    let db_path = default_db_path();
                    let url_display = base.as_str().trim_end_matches('/').to_owned();
                    self.spawn_cloud_op(cx, move || {
                        let store = Store::open(&db_path)?;
                        xcast_core::cloud_sync::import_recovery_key(
                            &dir, &store, &base, &token, &recovery,
                        )?;
                        let st =
                            xcast_core::cloud_sync::encryption_status(&dir, &store, &base, &token)?;
                        Ok(CloudOpOutcome::Status {
                            message: i18n::text("Recovery key imported and verified"),
                            url: url_display,
                            signed_in: true,
                            key_id: st.key_id,
                            key_verified: Some(st.key_verified),
                        })
                    })?;
                }
                Action::CloudExportKey => {
                    let dir = data_dir()?;
                    let base = xcast_core::cloud_sync::resolve_sync_url(&dir)?;
                    let token = xcast_core::cloud_sync::load_session_token(&dir, &base)?;
                    let db_path = default_db_path();
                    self.spawn_cloud_op(cx, move || {
                        let recovery_key =
                            xcast_core::cloud_sync::export_recovery_key(&dir, &base, &token)?;
                        let key_id = Store::open(&db_path)?.encryption_key_id().unwrap_or(None);
                        Ok(CloudOpOutcome::CopyKey {
                            message: i18n::text("Recovery key copied to clipboard"),
                            recovery_key,
                            key_id,
                        })
                    })?;
                }
                Action::CloudRotateKey => {
                    let dir = data_dir()?;
                    let base = xcast_core::cloud_sync::resolve_sync_url(&dir)?;
                    let token = xcast_core::cloud_sync::load_session_token(&dir, &base)?;
                    let db_path = default_db_path();
                    self.spawn_cloud_op(cx, move || {
                        let store = Store::open(&db_path)?;
                        let recovery_key = xcast_core::cloud_sync::rotate_recovery_key(
                            &dir, &store, &base, &token,
                        )?;
                        let key_id = store.encryption_key_id().unwrap_or(None);
                        Ok(CloudOpOutcome::CopyKey {
                            message: i18n::text(
                                "Recovery key rotated; new key copied to clipboard — update backups",
                            ),
                            recovery_key,
                            key_id,
                        })
                    })?;
                }
                Action::CloudConfirmWipe => {
                    let dir = data_dir()?;
                    let base = xcast_core::cloud_sync::resolve_sync_url(&dir)?;
                    let token = xcast_core::cloud_sync::load_session_token(&dir, &base)?;
                    let db_path = default_db_path();
                    self.spawn_cloud_op(cx, move || {
                        let store = Store::open(&db_path)?;
                        xcast_core::cloud_sync::wipe_cloud_sync(&dir, &store, &base, &token)?;
                        Ok(CloudOpOutcome::Wiped)
                    })?;
                }
                Action::CloudTotpManage => {
                    if self.cloud_dialog.is_none() {
                        self.open_cloud_dialog(cx)?;
                    }
                    self.action(Action::CloudSetMode(CloudDialogMode::TotpManage), window, cx);
                }
                Action::CloudTotpSetup => {
                    let current = self
                        .cloud_dialog
                        .as_ref()
                        .map(|d| d.totp_input.read(cx).text().trim().to_owned())
                        .filter(|s| !s.is_empty());
                    if let Some(dlg) = &self.cloud_dialog {
                        dlg.totp_input.update(cx, |i, cx| i.set_text("", cx));
                    }
                    let (_, base, token) = resolve_cloud_credentials()?;
                    self.spawn_cloud_op(cx, move || {
                        let info = xcast_core::cloud_sync::totp_setup(
                            &base,
                            &token,
                            current.as_deref(),
                        )?;
                        Ok(CloudOpOutcome::TotpSetup {
                            message: i18n::text(
                                "2FA setup generated; enter authenticator code to confirm",
                            ),
                            info,
                        })
                    })?;
                }
                Action::CloudTotpConfirm => {
                    let Some(dlg) = &self.cloud_dialog else {
                        return Ok(());
                    };
                    let code = dlg.totp_input.read(cx).text().trim().to_owned();
                    dlg.totp_input.update(cx, |i, cx| i.set_text("", cx));
                    let (dir, base, token) = resolve_cloud_credentials()?;
                    let db_path = default_db_path();
                    let url_display = base.as_str().trim_end_matches('/').to_owned();
                    self.spawn_cloud_op(cx, move || {
                        xcast_core::cloud_sync::totp_confirm(&base, &token, &code)?;
                        let st = xcast_core::cloud_sync::encryption_status(
                            &dir,
                            &Store::open(&db_path)?,
                            &base,
                            &token,
                        )?;
                        Ok(CloudOpOutcome::Status {
                            message: i18n::text("Two-factor authentication enabled"),
                            url: url_display,
                            signed_in: true,
                            key_id: st.key_id,
                            key_verified: Some(st.key_verified),
                        })
                    })?;
                }
                Action::CloudTotpDisable => {
                    let Some(dlg) = &self.cloud_dialog else {
                        return Ok(());
                    };
                    let code = dlg.totp_input.read(cx).text().trim().to_owned();
                    dlg.totp_input.update(cx, |i, cx| i.set_text("", cx));
                    let (dir, base, token) = resolve_cloud_credentials()?;
                    let db_path = default_db_path();
                    let url_display = base.as_str().trim_end_matches('/').to_owned();
                    self.spawn_cloud_op(cx, move || {
                        xcast_core::cloud_sync::totp_disable(&base, &token, &code)?;
                        let st = xcast_core::cloud_sync::encryption_status(
                            &dir,
                            &Store::open(&db_path)?,
                            &base,
                            &token,
                        )?;
                        Ok(CloudOpOutcome::Status {
                            message: i18n::text("Two-factor authentication disabled"),
                            url: url_display,
                            signed_in: true,
                            key_id: st.key_id,
                            key_verified: Some(st.key_verified),
                        })
                    })?;
                }
                Action::CloudTotpClear => {
                    if let Some(dlg) = &mut self.cloud_dialog {
                        dlg.totp_setup = None;
                        dlg.status_note = i18n::text("Cleared temporary 2FA secret display");
                    }
                }
                Action::CloudSessionsRefresh => {
                    let dir = data_dir()?;
                    let Ok(base) = xcast_core::cloud_sync::resolve_sync_url(&dir) else {
                        self.cloud_sessions.clear();
                        self.status = i18n::text("Local account-free mode active");
                        return Ok(());
                    };
                    let Ok(token) = xcast_core::cloud_sync::load_session_token(&dir, &base) else {
                        self.cloud_sessions.clear();
                        self.status = i18n::text("Local account-free mode active");
                        return Ok(());
                    };
                    self.spawn_cloud_op(cx, move || {
                        let sessions = xcast_core::cloud_sync::list_sessions(&base, &token)?;
                        Ok(CloudOpOutcome::SessionsLoaded {
                            message: format!("{} ({})", i18n::text("Loaded device sessions"), sessions.len()),
                            sessions,
                        })
                    })?;
                }
                Action::CloudSessionRename => {
                    let (_, base, token) = resolve_cloud_credentials()?;
                    let query = self.input.read(cx).text().trim().to_owned();
                    let new_name = if query.is_empty() {
                        format!("XCast {}", std::env::consts::OS)
                    } else {
                        query
                    };
                    self.spawn_cloud_op(cx, move || {
                        xcast_core::cloud_sync::rename_current_session(&base, &token, &new_name)?;
                        let sessions = xcast_core::cloud_sync::list_sessions(&base, &token)?;
                        Ok(CloudOpOutcome::SessionsLoaded {
                            message: format!("{}: {new_name}", i18n::text("Renamed this device")),
                            sessions,
                        })
                    })?;
                }
                Action::CloudSessionRevoke => {
                    let Some(sess_id) = self
                        .results
                        .get(self.selected)
                        .and_then(|e| e.id.strip_prefix("session:"))
                        .map(str::to_owned)
                    else {
                        anyhow::bail!("Select a device session first");
                    };
                    let (_, base, token) = resolve_cloud_credentials()?;
                    self.spawn_cloud_op(cx, move || {
                        xcast_core::cloud_sync::revoke_session(&base, &token, &sess_id)?;
                        let sessions = xcast_core::cloud_sync::list_sessions(&base, &token)?;
                        Ok(CloudOpOutcome::SessionsLoaded {
                            message: i18n::text("Session revoked"),
                            sessions,
                        })
                    })?;
                }
                Action::CloudSessionRevokeOthers => {
                    let (_, base, token) = resolve_cloud_credentials()?;
                    self.spawn_cloud_op(cx, move || {
                        xcast_core::cloud_sync::revoke_other_sessions(&base, &token)?;
                        let sessions = xcast_core::cloud_sync::list_sessions(&base, &token)?;
                        Ok(CloudOpOutcome::SessionsLoaded {
                            message: i18n::text("Revoked all other device sessions"),
                            sessions,
                        })
                    })?;
                }
                Action::CloudTeamRefresh | Action::CloudTeamCycle => {
                    let dir = data_dir()?;
                    let Ok(base) = xcast_core::cloud_sync::resolve_sync_url(&dir) else {
                        self.cloud_teams.clear();
                        self.cloud_active_team = None;
                        self.status = i18n::text("Local account-free mode active");
                        return Ok(());
                    };
                    let Ok(token) = xcast_core::cloud_sync::load_session_token(&dir, &base) else {
                        self.cloud_teams.clear();
                        self.cloud_active_team = None;
                        self.status = i18n::text("Local account-free mode active");
                        return Ok(());
                    };
                    let cycle = matches!(action, Action::CloudTeamCycle);
                    let desired = self.cloud_active_team.clone();
                    self.spawn_cloud_op(cx, move || {
                        load_team_snapshot(
                            &base,
                            &token,
                            desired.as_deref(),
                            cycle,
                            i18n::text("Loaded team sharing catalog"),
                        )
                    })?;
                }
                Action::CloudTeamImportItem => {
                    let Some(team_id) = self.cloud_active_team.clone() else {
                        anyhow::bail!("No active team selected");
                    };
                    let Some(share_id) = self
                        .results
                        .get(self.selected)
                        .and_then(|e| e.id.strip_prefix("team-item:"))
                        .map(str::to_owned)
                    else {
                        anyhow::bail!("Select a shared item first");
                    };
                    let (_, base, token) = resolve_cloud_credentials()?;
                    let db_path = default_db_path();
                    self.spawn_cloud_op(cx, move || {
                        let store = Store::open(&db_path)?;
                        let (document, src) =
                            xcast_core::cloud_sharing::fetch_tracked(&base, &token, &team_id, &share_id)?;
                        let imported =
                            store.import_shared_content_document(&src, &team_id, document)?;
                        load_team_snapshot(
                            &base,
                            &token,
                            Some(&team_id),
                            false,
                            format!("{}: {}", i18n::text("Imported shared item"), imported.entry.title),
                        )
                    })?;
                }
                Action::CloudTeamSyncTracked => {
                    let (_, base, token) = resolve_cloud_credentials()?;
                    let db_path = default_db_path();
                    let desired = self.cloud_active_team.clone();
                    self.spawn_cloud_op(cx, move || {
                        let store = Store::open(&db_path)?;
                        let res = xcast_core::cloud_sharing::sync_tracked_imports(&store, &base, &token)?;
                        load_team_snapshot(
                            &base,
                            &token,
                            desired.as_deref(),
                            false,
                            format!(
                                "{} (removed={}, preserved={})",
                                i18n::text("Synchronized tracked imports"),
                                res.removed,
                                res.preserved
                            ),
                        )
                    })?;
                }
                Action::CloudTeamRemoveItem => {
                    let Some(team_id) = self.cloud_active_team.clone() else {
                        anyhow::bail!("No active team selected");
                    };
                    let Some(share_id) = self
                        .results
                        .get(self.selected)
                        .and_then(|e| e.id.strip_prefix("team-item:"))
                        .map(str::to_owned)
                    else {
                        anyhow::bail!("Select a shared item first");
                    };
                    let (_, base, token) = resolve_cloud_credentials()?;
                    self.spawn_cloud_op(cx, move || {
                        xcast_core::cloud_sharing::remove(&base, &token, &team_id, &share_id)?;
                        load_team_snapshot(
                            &base,
                            &token,
                            Some(&team_id),
                            false,
                            i18n::text("Removed shared item"),
                        )
                    })?;
                }
                Action::CloudTeamCreateInvite => {
                    let Some(team_id) = self.cloud_active_team.clone() else {
                        anyhow::bail!("No active team selected");
                    };
                    let query = self.input.read(cx).text().trim().to_owned();
                    let (email, role) = parse_invite_query(&query);
                    anyhow::ensure!(
                        !email.is_empty(),
                        "Type invitee email (and optional role) in the search box first"
                    );
                    let (email, role) = (email.to_owned(), role.to_owned());
                    let (_, base, token) = resolve_cloud_credentials()?;
                    self.spawn_cloud_op(cx, move || {
                        let created = xcast_core::cloud_sharing::create_invitation(
                            &base, &token, &team_id, &email, &role,
                        )?;
                        let tok = created["token"].as_str().unwrap_or_default();
                        let msg = if tok.is_empty() {
                            format!("{}: {email}", i18n::text("Invitation sent"))
                        } else {
                            format!("{}: {email} (token={tok})", i18n::text("Invitation created"))
                        };
                        load_team_snapshot(&base, &token, Some(&team_id), false, msg)
                    })?;
                }
                Action::CloudTeamRevokeInvite => {
                    let Some(team_id) = self.cloud_active_team.clone() else {
                        anyhow::bail!("No active team selected");
                    };
                    let Some(inv_id) = self
                        .results
                        .get(self.selected)
                        .and_then(|e| e.id.strip_prefix("team-invite:"))
                        .map(str::to_owned)
                    else {
                        anyhow::bail!("Select a pending invitation first");
                    };
                    let (_, base, token) = resolve_cloud_credentials()?;
                    self.spawn_cloud_op(cx, move || {
                        xcast_core::cloud_sharing::revoke_invitation(
                            &base, &token, &team_id, &inv_id,
                        )?;
                        load_team_snapshot(
                            &base,
                            &token,
                            Some(&team_id),
                            false,
                            i18n::text("Invitation revoked"),
                        )
                    })?;
                }
                Action::CloudTeamAcceptInvite => {
                    let invite_tok = self.input.read(cx).text().trim().to_owned();
                    anyhow::ensure!(
                        !invite_tok.is_empty(),
                        "Paste the 64-hex invitation token into the search box first"
                    );
                    let (_, base, token) = resolve_cloud_credentials()?;
                    let desired = self.cloud_active_team.clone();
                    self.spawn_cloud_op(cx, move || {
                        let accepted =
                            xcast_core::cloud_sharing::accept_invitation(&base, &token, &invite_tok)?;
                        let joined_team = accepted["team_id"]
                            .as_str()
                            .map(str::to_owned)
                            .or(desired);
                        load_team_snapshot(
                            &base,
                            &token,
                            joined_team.as_deref(),
                            false,
                            i18n::text("Joined team via invitation"),
                        )
                    })?;
                }
                Action::CloudTeamRemoveAsset => {
                    let Some(team_id) = self.cloud_active_team.clone() else {
                        anyhow::bail!("No active team selected");
                    };
                    let Some(asset_id) = self
                        .results
                        .get(self.selected)
                        .and_then(|e| e.id.strip_prefix("team-asset:"))
                        .map(str::to_owned)
                    else {
                        anyhow::bail!("Select a shared asset first");
                    };
                    let (_, base, token) = resolve_cloud_credentials()?;
                    self.spawn_cloud_op(cx, move || {
                        xcast_core::cloud_sharing::remove_shared_asset(
                            &base, &token, &team_id, &asset_id,
                        )?;
                        load_team_snapshot(
                            &base,
                            &token,
                            Some(&team_id),
                            false,
                            i18n::text("Removed shared asset"),
                        )
                    })?;
                }
                Action::CloudAuditRefresh | Action::CloudAuditCycleTeam => {
                    let dir = data_dir()?;
                    let Ok(base) = xcast_core::cloud_sync::resolve_sync_url(&dir) else {
                        self.cloud_audit_logs.clear();
                        self.status = i18n::text("Local account-free mode active");
                        return Ok(());
                    };
                    let Ok(token) = xcast_core::cloud_sync::load_session_token(&dir, &base) else {
                        self.cloud_audit_logs.clear();
                        self.status = i18n::text("Local account-free mode active");
                        return Ok(());
                    };
                    let cycle = matches!(action, Action::CloudAuditCycleTeam);
                    let desired = self.cloud_active_team.clone();
                    self.spawn_cloud_op(cx, move || {
                        load_audit_snapshot(&base, &token, desired.as_deref(), cycle)
                    })?;
                }
                Action::CloudEnterpriseRefresh | Action::CloudEnterpriseCycleTeam => {
                    let dir = data_dir()?;
                    let Ok(base) = xcast_core::cloud_sync::resolve_sync_url(&dir) else {
                        self.cloud_enterprise_sso = None;
                        self.cloud_enterprise_domains.clear();
                        self.cloud_enterprise_scim.clear();
                        self.cloud_enterprise_policy = None;
                        self.status = i18n::text("Local account-free mode active");
                        return Ok(());
                    };
                    let Ok(token) = xcast_core::cloud_sync::load_session_token(&dir, &base) else {
                        self.cloud_enterprise_sso = None;
                        self.cloud_enterprise_domains.clear();
                        self.cloud_enterprise_scim.clear();
                        self.cloud_enterprise_policy = None;
                        self.status = i18n::text("Local account-free mode active");
                        return Ok(());
                    };
                    let cycle = matches!(action, Action::CloudEnterpriseCycleTeam);
                    let desired = self.cloud_active_team.clone();
                    let msg = i18n::text("Loaded enterprise configuration");
                    self.spawn_cloud_op(cx, move || {
                        load_enterprise_snapshot(&base, &token, desired.as_deref(), cycle, msg, None)
                    })?;
                }
                Action::CloudEnterpriseCopySamlMetadata => {
                    let team_id = self
                        .cloud_active_team
                        .clone()
                        .context("No active team selected")?;
                    let (_, base, token) = resolve_cloud_credentials()?;
                    self.spawn_cloud_op(cx, move || {
                        let xml = xcast_core::cloud_sync::get_saml_metadata(&base, &team_id)?;
                        load_enterprise_snapshot(
                            &base,
                            &token,
                            Some(&team_id),
                            false,
                            i18n::text("Copied SAML SP metadata to clipboard"),
                            Some(xml),
                        )
                    })?;
                }
                Action::CloudEnterpriseImportSamlMetadata => {
                    let team_id = self
                        .cloud_active_team
                        .clone()
                        .context("No active team selected")?;
                    let (_, base, token) = resolve_cloud_credentials()?;
                    let raw = self.input.read(cx).text().trim().to_owned();
                    if raw.is_empty() {
                        let dialog_guard = self.enter_native_dialog();
                        let receiver = cx.prompt_for_paths(PathPromptOptions {
                            files: true,
                            directories: false,
                            multiple: false,
                            prompt: Some(i18n::text("Choose SAML IdP Metadata XML").into()),
                        });
                        cx.spawn_in(window, async move |this, cx| {
                            let receiver_result = receiver.await;
                            drop(dialog_guard);
                            let Ok(Ok(Some(paths))) = receiver_result else {
                                return;
                            };
                            let Some(path) = paths.into_iter().next() else {
                                return;
                            };
                            let _ = this.update(cx, |this, cx| {
                                if let Err(err) = this.spawn_cloud_op(cx, move || {
                                    let xml =
                                        xcast_core::cloud_sync::read_saml_metadata_xml_file(&path)?;
                                    xcast_core::cloud_sync::import_saml_idp_metadata(
                                        &base,
                                        &token,
                                        &team_id,
                                        &xml,
                                        &xcast_core::cloud_sync::SamlIdpMetadataImportOptions::default(),
                                    )?;
                                    load_enterprise_snapshot(
                                        &base,
                                        &token,
                                        Some(&team_id),
                                        false,
                                        i18n::text("SAML IdP metadata imported"),
                                        None,
                                    )
                                }) {
                                    this.status = err.to_string();
                                    cx.notify();
                                }
                            });
                        })
                        .detach();
                    } else {
                        self.spawn_cloud_op(cx, move || {
                            let xml = if raw.starts_with('<') {
                                raw
                            } else {
                                let expanded = if let Some(rest) = raw.strip_prefix("~/") {
                                    std::env::var_os("HOME")
                                        .or_else(|| std::env::var_os("USERPROFILE"))
                                        .map(|h| PathBuf::from(h).join(rest))
                                        .unwrap_or_else(|| PathBuf::from(&raw))
                                } else {
                                    PathBuf::from(&raw)
                                };
                                xcast_core::cloud_sync::read_saml_metadata_xml_file(&expanded)?
                            };
                            xcast_core::cloud_sync::import_saml_idp_metadata(
                                &base,
                                &token,
                                &team_id,
                                &xml,
                                &xcast_core::cloud_sync::SamlIdpMetadataImportOptions::default(),
                            )?;
                            load_enterprise_snapshot(
                                &base,
                                &token,
                                Some(&team_id),
                                false,
                                i18n::text("SAML IdP metadata imported"),
                                None,
                            )
                        })?;
                    }
                }
                Action::CloudEnterpriseDomainAdd => {
                    let team_id = self
                        .cloud_active_team
                        .clone()
                        .context("No active team selected")?;
                    let domain = self.input.read(cx).text().trim().to_owned();
                    anyhow::ensure!(
                        !domain.is_empty(),
                        "Type a domain (e.g. corp.example) into the search box first"
                    );
                    let (_, base, token) = resolve_cloud_credentials()?;
                    self.spawn_cloud_op(cx, move || {
                        xcast_core::cloud_sync::add_domain(
                            &base,
                            &token,
                            &team_id,
                            &domain,
                            "enforce_sso",
                        )?;
                        load_enterprise_snapshot(
                            &base,
                            &token,
                            Some(&team_id),
                            false,
                            i18n::text("Domain claimed"),
                            None,
                        )
                    })?;
                }
                Action::CloudEnterpriseDomainVerify | Action::CloudEnterpriseDomainRemove => {
                    let team_id = self
                        .cloud_active_team
                        .clone()
                        .context("No active team selected")?;
                    let selected = self
                        .results
                        .get(self.selected)
                        .and_then(|e| e.id.strip_prefix("ent:domain:").map(|id| (id.to_owned(), e.target.clone())))
                        .context("Select a domain first")?;
                    let remove = matches!(action, Action::CloudEnterpriseDomainRemove);
                    let (_, base, token) = resolve_cloud_credentials()?;
                    self.spawn_cloud_op(cx, move || {
                        let msg = if remove {
                            xcast_core::cloud_sync::remove_domain(&base, &token, &team_id, &selected.0)?;
                            i18n::text("Domain removed")
                        } else {
                            xcast_core::cloud_sync::verify_domain(
                                &base,
                                &token,
                                &team_id,
                                &selected.0,
                                Some(&selected.1),
                            )?;
                            i18n::text("Domain verified")
                        };
                        load_enterprise_snapshot(&base, &token, Some(&team_id), false, msg, None)
                    })?;
                }
                Action::CloudEnterpriseScimCreate => {
                    let team_id = self
                        .cloud_active_team
                        .clone()
                        .context("No active team selected")?;
                    let label = self.input.read(cx).text().trim().to_owned();
                    anyhow::ensure!(
                        !label.is_empty(),
                        "Type a SCIM token label into the search box first"
                    );
                    let (_, base, token) = resolve_cloud_credentials()?;
                    self.spawn_cloud_op(cx, move || {
                        let created =
                            xcast_core::cloud_sync::create_scim_token(&base, &token, &team_id, &label)?;
                        load_enterprise_snapshot(
                            &base,
                            &token,
                            Some(&team_id),
                            false,
                            i18n::text("SCIM token created and copied to clipboard"),
                            Some(created.token),
                        )
                    })?;
                }
                Action::CloudEnterpriseScimRevoke => {
                    let team_id = self
                        .cloud_active_team
                        .clone()
                        .context("No active team selected")?;
                    let tok_id = self
                        .results
                        .get(self.selected)
                        .and_then(|e| e.id.strip_prefix("ent:scim:").map(str::to_owned))
                        .context("Select a SCIM token first")?;
                    let (_, base, token) = resolve_cloud_credentials()?;
                    self.spawn_cloud_op(cx, move || {
                        xcast_core::cloud_sync::revoke_scim_token(&base, &token, &team_id, &tok_id)?;
                        load_enterprise_snapshot(
                            &base,
                            &token,
                            Some(&team_id),
                            false,
                            i18n::text("SCIM token revoked"),
                            None,
                        )
                    })?;
                }
                Action::CloudEnterpriseToggleRequireSso
                | Action::CloudEnterpriseToggleRequire2fa
                | Action::CloudEnterpriseToggleRequireE2ee => {
                    let team_id = self
                        .cloud_active_team
                        .clone()
                        .context("No active team selected")?;
                    let (_, base, token) = resolve_cloud_credentials()?;
                    self.spawn_cloud_op(cx, move || {
                        let mut pol =
                            xcast_core::cloud_sync::get_team_policy(&base, &token, &team_id)?
                                .policy;
                        match action {
                            Action::CloudEnterpriseToggleRequireSso => {
                                pol.require_sso = !pol.require_sso;
                            }
                            Action::CloudEnterpriseToggleRequire2fa => {
                                pol.require_2fa = !pol.require_2fa;
                            }
                            _ => {
                                pol.sync_require_e2ee = !pol.sync_require_e2ee;
                            }
                        }
                        xcast_core::cloud_sync::put_team_policy(&base, &token, &team_id, &pol)?;
                        load_enterprise_snapshot(
                            &base,
                            &token,
                            Some(&team_id),
                            false,
                            i18n::text("Enterprise policy updated"),
                            None,
                        )
                    })?;
                }
                Action::CloudEnterpriseAuditPrune => {
                    let team_id = self
                        .cloud_active_team
                        .clone()
                        .context("No active team selected")?;
                    let (_, base, token) = resolve_cloud_credentials()?;
                    self.spawn_cloud_op(cx, move || {
                        let res = xcast_core::cloud_sync::prune_audit_logs(&base, &token, &team_id)?;
                        let msg = format!(
                            "{}: {} ({}d)",
                            i18n::text("Expired audit logs pruned"),
                            res.pruned,
                            res.retention_days
                        );
                        load_enterprise_snapshot(&base, &token, Some(&team_id), false, msg, None)
                    })?;
                }
                Action::CloudHostedAiRefresh | Action::CloudHostedAiCycleTeam => {
                    let dir = data_dir()?;
                    let Ok(base) = xcast_core::cloud_sync::resolve_sync_url(&dir) else {
                        self.cloud_hosted_ai_models.clear();
                        self.cloud_hosted_ai_billing = None;
                        self.cloud_hosted_ai_ledger = None;
                        self.status = i18n::text("Local account-free mode active");
                        return Ok(());
                    };
                    let Ok(token) = xcast_core::cloud_sync::load_session_token(&dir, &base) else {
                        self.cloud_hosted_ai_models.clear();
                        self.cloud_hosted_ai_billing = None;
                        self.cloud_hosted_ai_ledger = None;
                        self.status = i18n::text("Local account-free mode active");
                        return Ok(());
                    };
                    let cycle = matches!(action, Action::CloudHostedAiCycleTeam);
                    let desired_team = self.cloud_active_team.clone();
                    let desired_model = self.cloud_hosted_ai_selected_model.clone();
                    let msg = i18n::text("Loaded hosted team AI & billing");
                    self.spawn_cloud_op(cx, move || {
                        load_hosted_ai_snapshot(
                            &base,
                            &token,
                            desired_team.as_deref(),
                            cycle,
                            desired_model.as_deref(),
                            msg,
                        )
                    })?;
                }
                Action::CloudHostedAiCycleModel => {
                    let next = select_hosted_ai_model(
                        &self.cloud_hosted_ai_models,
                        self.cloud_hosted_ai_selected_model.as_deref(),
                        true,
                    );
                    if let Some(ref model) = next {
                        self.cloud_hosted_ai_selected_model = Some(model.clone());
                        self.status = format!("Selected hosted AI model: {model}");
                    } else {
                        self.status = i18n::text("No hosted AI models available");
                    }
                    self.refresh(cx);
                }
                Action::CloudHostedAiSendPrompt => {
                    let team_id = self
                        .cloud_active_team
                        .clone()
                        .context("No active team selected; refresh Hosted Team AI first")?;
                    let prompt_box = self.cloud_hosted_ai_prompt.read(cx).text().trim().to_owned();
                    let prompt = if prompt_box.is_empty() {
                        self.input.read(cx).text().trim().to_owned()
                    } else {
                        prompt_box
                    };
                    anyhow::ensure!(
                        !prompt.is_empty(),
                        "Type a prompt in the Hosted AI prompt box first"
                    );
                    let model = self
                        .cloud_hosted_ai_selected_model
                        .clone()
                        .or_else(|| self.cloud_hosted_ai_models.first().cloned());
                    let (dir, base, token) = resolve_cloud_credentials()?;
                    self.status = i18n::text("Sending hosted team AI request…");
                    cx.notify();
                    self.spawn_cloud_op(cx, move || {
                        let policy_model = model.as_deref().unwrap_or("");
                        xcast_core::cloud_sync::enforce_hosted_ai_policy(
                            &dir,
                            &base,
                            policy_model,
                        )?;
                        let reply = xcast_core::cloud_sync::send_hosted_team_ai_chat(
                            &base,
                            &token,
                            &team_id,
                            model.as_deref(),
                            &[xcast_core::cloud_sync::HostedAiMessage {
                                role: "user".into(),
                                content: prompt,
                            }],
                        )?;
                        let billing =
                            xcast_core::cloud_sync::get_team_billing(&base, &token, &team_id).ok();
                        let ledger =
                            xcast_core::cloud_sync::get_team_ai_ledger(&base, &token, &team_id)
                                .ok();
                        let used_model = reply
                            .model
                            .or(model)
                            .unwrap_or_else(|| "default".to_owned());
                        Ok(CloudOpOutcome::HostedAiReplied {
                            message: format!("Hosted AI replied ({used_model})"),
                            model: used_model,
                            content: reply.content,
                            billing: billing.map(Box::new),
                            ledger: ledger.map(Box::new),
                        })
                    })?;
                }
                Action::CloudHostedAiCopyReply => {
                    let (_, content) = self
                        .cloud_hosted_ai_reply
                        .as_ref()
                        .context("No hosted AI reply to copy")?;
                    cx.write_to_clipboard(ClipboardItem::new_string(content.clone()));
                    self.status = i18n::text("Copied hosted AI reply to clipboard");
                }
                Action::StoreRefresh => {
                    let dir = data_dir()?;
                    let Ok(base) = xcast_core::cloud_sync::resolve_store_url(&dir) else {
                        self.store_index = None;
                        self.store_safety = None;
                        self.store_safety_error = None;
                        self.store_publishers.clear();
                        self.status = i18n::text(
                            "Configure a cloud/store server URL to browse the public Extension Store",
                        );
                        return Ok(());
                    };
                    let pub_key = xcast_core::cloud_sync::resolve_store_public_key(&dir);
                    self.spawn_cloud_op(cx, move || load_store_snapshot(&base, pub_key.as_deref()))?;
                }
                Action::StoreCopyDigest => {
                    let entry = self
                        .results
                        .get(self.selected)
                        .filter(|e| {
                            e.id.starts_with("store:archive:")
                                || e.id.starts_with("store:container:")
                        })
                        .context("Select a store package first")?;
                    cx.write_to_clipboard(ClipboardItem::new_string(entry.target.clone()));
                    self.status = format!("Copied package digest: {}", entry.target);
                }
                Action::StoreCopyPublisher => {
                    let entry = self
                        .results
                        .get(self.selected)
                        .context("Select a store item first")?;
                    let pub_id = store_entry_publisher_id(
                        &entry.id,
                        self.store_index.as_ref().map(|r| &r.index),
                        self.store_safety.as_ref().map(|r| &r.safety),
                    )
                    .context("No publisher ID on selected item")?;
                    cx.write_to_clipboard(ClipboardItem::new_string(pub_id.clone()));
                    self.status = format!("Copied publisher ID: {pub_id}");
                }
                Action::ConfirmDelete => {
                    if let Some(entry) = &self.pending_delete {
                        if let Some(registry) = &mut self.hotkeys {
                            registry.delete(&self.store, &entry.id)?;
                        } else {
                            self.store.delete(&entry.id)?;
                        }
                        self.pending_delete = None;
                    }
                }
                Action::Favorite => {
                    if let Some(entry) = self.results.get(self.selected) {
                        self.store.set_launcher_favorite(
                            &entry.id,
                            !self
                                .usage
                                .get(&entry.id)
                                .is_some_and(|usage| usage.favorite),
                        )?;
                    }
                }
                Action::Refresh => {
                    self.clipboard_cache_dirty = true;
                    self.clipboard_rows_dirty = true;
                    self.clipboard_selected_preview = None;
                    self.scan(cx);
                }
                Action::OpenPreferences => {
                    if !matches!(self.subview, Some(SubView::Preferences)) {
                        self.enter_subview(
                            SubView::Preferences,
                            "Search preferences",
                            window,
                            cx,
                        );
                    }
                    return Ok(());
                }
                Action::Language => {
                    let languages = ["system", "en", "zh-CN", "zh-TW", "ja"];
                    let position = languages
                        .iter()
                        .position(|v| *v == i18n::preference())
                        .unwrap_or(0);
                    i18n::save(languages[(position + 1) % languages.len()])?;
                    self.input.update(cx, |input, cx| {
                        input.set_placeholder(&i18n::text(if self.in_calculator_history() { "Search calculator history" } else if self.emoji_picker { "Search Emoji & Symbols" } else { "Search apps and commands" }), cx)
                    });
                    self.action_input.update(cx, |input, cx| {
                        input.set_placeholder(&i18n::text("Search actions"), cx)
                    });
                    self.clipboard_rows_dirty = true;
                    self.refresh_inline_emoji(cx);
                    self.root_snapshot_dirty = true;
                    if !cfg!(target_os = "macos") {
                        self.scan(cx);
                    }
                }
                Action::Theme => {
                    let appearance = match cx.global::<theme::Theme>().appearance {
                        theme::Appearance::System => theme::Appearance::Dark,
                        theme::Appearance::Dark => theme::Appearance::Light,
                        theme::Appearance::Light => theme::Appearance::System,
                    };
                    appearance.save(&default_db_path().with_file_name("appearance.json"))?;
                    cx.global_mut::<theme::Theme>().appearance = appearance;
                }
                Action::ToggleActionPanel => {
                    self.toggle_action_panel(window, cx);
                    return Ok(());
                }
                Action::ToggleAutostart => {
                    let next = !self.lifecycle.autostart;
                    let executable =
                        std::env::current_exe().context("Locate current XCast executable")?;
                    xcast_launcher::lifecycle::set_autostart(next, &executable)?;
                    let mut updated = self.lifecycle.clone();
                    updated.autostart = next;
                    xcast_launcher::lifecycle::save(&data_dir()?, &updated)?;
                    self.lifecycle = updated;
                    self.status = i18n::text(if next {
                        "Start at login enabled"
                    } else {
                        "Start at login disabled"
                    });
                }
                Action::ToggleBackgroundClose => {
                    let next = !self.lifecycle.close_to_background;
                    let mut updated = self.lifecycle.clone();
                    updated.close_to_background = next;
                    xcast_launcher::lifecycle::save(&data_dir()?, &updated)?;
                    self.lifecycle = updated;
                    self.close_to_background.store(next, Ordering::Relaxed);
                    self.status = i18n::text(if next {
                        "Close window to background enabled"
                    } else {
                        "Close window quits XCast"
                    });
                }
                Action::Quit => {
                    self.quit_requested.store(true, Ordering::Relaxed);
                    cx.quit();
                    return Ok(());
                }
            }
            Ok(())
        })();
        if let Err(error) = result {
            self.status = error.to_string();
        }
        if !matches!(action, Action::Theme) {
            self.root_snapshot_dirty = true;
        }
        self.refresh(cx);
        if let Some(id) = snippet_selection {
            self.selected = selection_after_refresh(&self.results, Some(&id), self.selected);
            self.scroll.scroll_to_item(self.selected, ScrollStrategy::Top);
        }
        if matches!(action, Action::Save | Action::Cancel) && self.editor.is_none() {
            if let Some((is_ai, id)) = self.emoji_editor_selection.take() {
                let (start, end) = emoji_section_bounds(if is_ai { self.emoji_local_count } else { 0 }, self.results.len(), self.emoji_local_count, self.emoji_ai_showing);
                self.selected = start + selection_after_refresh(&self.results[start..end], Some(&id), 0);
                self.scroll.scroll_to_item(self.selected_scroll_index(), ScrollStrategy::Top);
            }
        }
        if pinned_id.is_some() {
            let start = if selected_ai && self.emoji_ai_showing { self.emoji_local_count } else { 0 };
            let end = if !selected_ai && self.emoji_ai_showing { self.emoji_local_count } else { self.results.len() };
            self.selected = start + selection_after_refresh(&self.results[start..end], pinned_id.as_deref(), self.selected.saturating_sub(start));
            self.scroll.scroll_to_item(self.selected_scroll_index(), ScrollStrategy::Top);
        } else if matches!(action, Action::EmojiColumnsDecrease | Action::EmojiColumnsIncrease | Action::EmojiColumnsReset) {
            self.scroll.scroll_to_item(self.selected_scroll_index(), ScrollStrategy::Top);
        }
    }

    fn clear_argument_option(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = &self.snippet_arguments else { return; };
        if form.fields.iter().any(|(_, input)| input.read(cx).is_composing()) { return; }
        if self.launching { cx.stop_propagation(); return; }
        if let Some((argument, input)) = form.fields.iter().find(|(_, input)| input.focus_handle(cx).is_focused(window)) {
            if !argument.options.is_empty() {
                input.update(cx, |input, cx| input.set_text("", cx));
                cx.stop_propagation();
                cx.notify();
            }
        }
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        if (key.modifiers.control || key.modifiers.platform) && key.key == "q" {
            self.quit_requested.store(true, Ordering::Relaxed);
            cx.quit();
            return;
        }
        if self.action_panel_open {
            if self.action_input.read(cx).is_composing() {
                return;
            }
            if key.key == "escape"
                || ((key.modifiers.control || key.modifiers.platform)
                    && !key.modifiers.alt
                    && !key.modifiers.shift
                    && key.key == "k")
            {
                self.close_action_panel(window, cx);
                cx.stop_propagation();
                return;
            }
            let items = self.current_panel_actions();
            if let Some(panel_action) = actions::match_shortcut(&items, key, true) {
                self.run_panel_action(panel_action, window, cx);
                cx.stop_propagation();
                return;
            }
            let filtered =
                actions::filter_actions(&items, self.action_input.read(cx).text(), i18n::text);
            let macos_nav = cfg!(target_os = "macos")
                && key.modifiers.control
                && !key.modifiers.platform
                && !key.modifiers.alt
                && !key.modifiers.shift
                && matches!(key.key.as_str(), "n" | "p");
            if (!key.modifiers.control && !key.modifiers.platform && !key.modifiers.alt)
                || macos_nav
            {
                match key.key.as_str() {
                    "up" | "down" | "tab" | "n" | "p" => {
                        let backwards = key.key == "up"
                            || key.key == "p"
                            || (key.key == "tab" && key.modifiers.shift);
                        self.action_selected =
                            actions::step_selection(&filtered, self.action_selected, backwards);
                        let child =
                            actions::scroll_child_index(&items, &filtered, self.action_selected);
                        self.action_scroll.scroll_to_item(child);
                        cx.stop_propagation();
                        cx.notify();
                    }
                    "enter" if filtered.contains(&self.action_selected) => {
                        let chosen = items[self.action_selected].action;
                        self.run_panel_action(chosen, window, cx);
                        cx.stop_propagation();
                    }
                    _ => {}
                }
            }
            return;
        }
        if let Some(dlg) = &self.fallback_editor {
            if dlg.title.read(cx).is_composing() || dlg.url_template.read(cx).is_composing() {
                return;
            }
            if key.key == "escape" {
                self.action(Action::Cancel, window, cx);
                cx.stop_propagation();
            } else if key.key == "tab" {
                let target = if dlg.title.focus_handle(cx).is_focused(window) {
                    dlg.url_template.focus_handle(cx)
                } else {
                    dlg.title.focus_handle(cx)
                };
                window.focus(&target);
                cx.stop_propagation();
            } else if key.key == "enter" {
                self.action(Action::FallbackSaveCustom, window, cx);
                cx.stop_propagation();
            }
            return;
        }
        if let Some(dlg) = &self.online_calc_editor {
            if dlg.stock_api_url.read(cx).is_composing()
                || dlg.stock_api_key.read(cx).is_composing()
            {
                return;
            }
            if key.key == "escape" {
                self.action(Action::Cancel, window, cx);
                cx.stop_propagation();
            } else if key.key == "tab" {
                let target = if dlg.stock_api_url.focus_handle(cx).is_focused(window) {
                    dlg.stock_api_key.focus_handle(cx)
                } else {
                    dlg.stock_api_url.focus_handle(cx)
                };
                window.focus(&target);
                cx.stop_propagation();
            } else if key.key == "enter" {
                self.action(Action::OnlineCalcSaveConfig, window, cx);
                cx.stop_propagation();
            }
            return;
        }
        if self.snippet_transfer.is_some() {
            if matches!(self.snippet_transfer, Some(SnippetTransfer::Importing(_) | SnippetTransfer::Exporting(_))) { return; }
            if key.key == "escape" { self.action(Action::Cancel, window, cx); cx.stop_propagation(); }
            else if key.key == "enter" && (key.modifiers.control || key.modifiers.platform) {
                if matches!(self.snippet_transfer, Some(SnippetTransfer::Review(_))) { self.action(Action::ConfirmSnippetImport, window, cx); }
                else if matches!(self.snippet_transfer, Some(SnippetTransfer::ExportDisclosure(_))) { self.action(Action::ChooseSnippetExport, window, cx); }
                cx.stop_propagation();
            }
            return;
        }
        if let Some(form) = &self.snippet_arguments {
            if form.fields.iter().any(|(_, input)| input.read(cx).is_composing()) || form.selection.as_ref().is_some_and(|input| input.read(cx).is_composing()) { return; }
            if self.launching { cx.stop_propagation(); return; }
            if matches!(key.key.as_str(), "up" | "down") && !key.modifiers.control && !key.modifiers.platform && !key.modifiers.alt && !key.modifiers.shift {
                if let Some((argument, input)) = form.fields.iter().find(|(_, input)| input.focus_handle(cx).is_focused(window)) {
                    if !argument.options.is_empty() {
                        let next = next_argument_option(&argument.options, input.read(cx).text(), key.key == "down");
                        input.update(cx, |input, cx| input.set_text(next, cx));
                        cx.stop_propagation(); cx.notify(); return;
                    }
                }
            }
            let selection_focused = form.selection.as_ref().is_some_and(|input| input.focus_handle(cx).is_focused(window));
            if selection_focused && key.key == "enter" && !key.modifiers.control && !key.modifiers.platform && !key.modifiers.alt {
                form.selection.as_ref().unwrap().update(cx, |input, cx| input.insert_newline(cx));
                cx.stop_propagation();
                return;
            }
            if key.key == "escape" || (key.key == "enter" && !key.modifiers.alt && !key.modifiers.shift && (!selection_focused || key.modifiers.control || key.modifiers.platform)) {
                self.action(if key.key == "escape" { Action::Cancel } else { Action::Save }, window, cx);
                cx.stop_propagation();
            } else if key.key == "tab" && (!form.fields.is_empty() || form.selection.is_some()) {
                let inputs: Vec<_> = form.fields.iter().map(|(_, input)| input).chain(form.selection.iter()).collect();
                let current = inputs.iter().position(|input| input.focus_handle(cx).is_focused(window)).unwrap_or(0);
                let len = inputs.len();
                let next = if key.modifiers.shift { (current + len - 1) % len } else { (current + 1) % len };
                window.focus(&inputs[next].focus_handle(cx));
                cx.stop_propagation();
            }
            return;
        }
        if !key.modifiers.control && !key.modifiers.platform && !key.modifiers.alt && !key.modifiers.shift {
            let input = if let Some(state) = &self.ai {
                Some(state.prompt.clone())
            } else if self.emoji_keyword_editor.is_some()
                || self.alias_editor.is_some()
                || self.emoji_picker
                || self.pending_delete.is_some()
                || self.pending_system_command.is_some()
                || self.run_command_dialog.is_some()
                || self.backup_transfer.is_some()
                || self.translator_dialog.is_some()
                || self.script_dialog.is_some()
                || self.cloud_dialog.is_some()
            {
                None
            } else if let Some(editor) = &self.editor {
                if editor.title.focus_handle(cx).is_focused(window) { Some(editor.title.clone()) }
                else if editor.body.focus_handle(cx).is_focused(window) { Some(editor.body.clone()) }
                else { None }
            } else { Some(self.input.clone()) };
            if let Some(input) = input {
                if input.read(cx).focus_handle(cx).is_focused(window)
                    && input.update(cx, |input, cx| input.inline_emoji_key(&key.key, window, cx)).is_some() {
                    cx.stop_propagation();
                    return;
                }
            }
        }
        if self.ai.is_some() {
            if key.modifiers.control || key.modifiers.platform {
                let action = match key.key.as_str() {
                    "l" if key.modifiers.shift => Some(Action::Language),
                    "t" if !key.modifiers.shift && !key.modifiers.alt => Some(Action::Theme),
                    _ => None,
                };
                if let Some(action) = action {
                    self.action(action, window, cx);
                    cx.stop_propagation();
                    return;
                }
            }
            ai::key(self, event, window, cx);
            return;
        }
        if let Some(editor) = &self.emoji_keyword_editor {
            if editor.input.read(cx).is_composing() { return; }
            let action = if key.key == "escape" { Some(Action::Cancel) }
                else if key.key == "enter" && key.modifiers.control && !key.modifiers.alt && !key.modifiers.platform { Some(Action::Save) }
                else { None };
            if let Some(action) = action { self.action(action, window, cx); cx.stop_propagation(); }
            return;
        }
        if self.editor.is_some() && self.emoji_picker {
            let editor = self.editor.as_ref().unwrap();
            if editor.is_composing(cx) { return; }
            if key.key == "escape" || (key.key == "enter" && (key.modifiers.control || key.modifiers.platform) && !key.modifiers.alt) {
                self.action(if key.key == "escape" { Action::Cancel } else { Action::Save }, window, cx);
                cx.stop_propagation();
                return;
            }
            if key.key == "tab" {
                editor.tab(key.modifiers.shift, window, cx);
                cx.stop_propagation();
            }
            return;
        }
        if let Some(dialog) = &self.run_command_dialog {
            if dialog.input.read(cx).is_composing() {
                return;
            }
            if key.key == "escape" {
                self.action(Action::Cancel, window, cx);
                cx.stop_propagation();
            } else if key.key == "enter" {
                if dialog.pending_shell.is_some() {
                    self.action(Action::ConfirmShellCommand, window, cx);
                } else {
                    self.action(Action::SubmitRunCommand, window, cx);
                }
                cx.stop_propagation();
            }
            return;
        }
        if let Some(dlg) = &self.translator_dialog {
            let composing = if dlg.reply_mode {
                dlg.reply_input.read(cx).is_composing()
            } else {
                dlg.input.read(cx).is_composing()
            };
            if composing {
                return;
            }
            let showing_result = dlg.showing_result;
            let reply_mode = dlg.reply_mode;
            if (key.modifiers.control || key.modifiers.platform)
                && !key.modifiers.alt
                && !key.modifiers.shift
                && key.key == "k"
            {
                self.action(Action::ToggleActionPanel, window, cx);
                cx.stop_propagation();
            } else if key.key == "escape" {
                if reply_mode {
                    self.action(Action::TranslateTabTranslation, window, cx);
                } else if showing_result {
                    self.action(Action::TranslateBackToInput, window, cx);
                } else {
                    self.action(Action::Cancel, window, cx);
                }
                cx.stop_propagation();
            } else if (key.modifiers.control || key.modifiers.platform)
                && !key.modifiers.alt
                && !key.modifiers.shift
                && key.key == "1"
            {
                self.action(Action::TranslateTabTranslation, window, cx);
                cx.stop_propagation();
            } else if (key.modifiers.control || key.modifiers.platform)
                && !key.modifiers.alt
                && !key.modifiers.shift
                && key.key == "2"
            {
                self.action(Action::TranslateTabReply, window, cx);
                cx.stop_propagation();
            } else if key.key == "enter" && (key.modifiers.control || key.modifiers.platform) {
                self.action(
                    if reply_mode {
                        Action::TranslateReplyRun
                    } else {
                        Action::TranslateRun
                    },
                    window,
                    cx,
                );
                cx.stop_propagation();
            }
            return;
        }
        if let Some(dlg) = &self.cloud_dialog {
            if dlg.is_composing(cx) {
                return;
            }
            if key.key == "escape" {
                if cloud_dialog_escape_should_step_back(dlg.mode) {
                    dlg.password_input.update(cx, |i, cx| i.set_text("", cx));
                    dlg.totp_input.update(cx, |i, cx| i.set_text("", cx));
                    dlg.recovery_input.update(cx, |i, cx| i.set_text("", cx));
                    self.action(Action::CloudSetMode(CloudDialogMode::Overview), window, cx);
                } else {
                    self.action(Action::Cancel, window, cx);
                }
                cx.stop_propagation();
            } else if key.key == "tab" && dlg.mode == CloudDialogMode::PasswordLogin {
                let fields = [
                    dlg.email_input.focus_handle(cx),
                    dlg.password_input.focus_handle(cx),
                    dlg.totp_input.focus_handle(cx),
                ];
                let current = fields
                    .iter()
                    .position(|f| f.is_focused(window))
                    .unwrap_or(0);
                let next = if key.modifiers.shift {
                    (current + fields.len() - 1) % fields.len()
                } else {
                    (current + 1) % fields.len()
                };
                window.focus(&fields[next]);
                cx.stop_propagation();
            } else if key.key == "enter" {
                let submit = match dlg.mode {
                    CloudDialogMode::Url => Some(Action::CloudSaveUrl),
                    CloudDialogMode::PasswordLogin => Some(Action::CloudSubmitPasswordLogin),
                    CloudDialogMode::OidcSso => Some(Action::CloudSubmitOidcLogin),
                    CloudDialogMode::SamlSso => Some(Action::CloudSubmitSamlLogin),
                    CloudDialogMode::ImportKey => Some(Action::CloudImportKey),
                    CloudDialogMode::Overview
                    | CloudDialogMode::ConfirmWipe
                    | CloudDialogMode::TotpManage => None,
                };
                if let Some(act) = submit {
                    self.action(act, window, cx);
                    cx.stop_propagation();
                }
            }
            return;
        }
        if let Some(dialog) = &self.script_dialog {
            if dialog.inputs.iter().any(|(_, _, input)| input.read(cx).is_composing()) {
                return;
            }
            if key.key == "escape" {
                self.action(Action::Cancel, window, cx);
                cx.stop_propagation();
            } else if key.key == "enter" && !key.modifiers.alt && !key.modifiers.shift {
                self.action(Action::ScriptDialogSubmit, window, cx);
                cx.stop_propagation();
            } else if key.key == "tab" && !dialog.inputs.is_empty() {
                let current = dialog
                    .inputs
                    .iter()
                    .position(|(_, _, input)| input.focus_handle(cx).is_focused(window))
                    .unwrap_or(0);
                let len = dialog.inputs.len();
                let next = if key.modifiers.shift {
                    (current + len - 1) % len
                } else {
                    (current + 1) % len
                };
                window.focus(&dialog.inputs[next].2.focus_handle(cx));
                cx.stop_propagation();
            }
            return;
        }
        if self.backup_transfer.is_some() {
            if key.key == "escape" {
                self.action(Action::Cancel, window, cx);
                cx.stop_propagation();
            } else if key.key == "enter" && (key.modifiers.control || key.modifiers.platform) {
                match &self.backup_transfer {
                    Some(BackupTransfer::ExportOptions { .. }) => {
                        self.action(Action::ConfirmBackupExport, window, cx);
                    }
                    Some(BackupTransfer::ReviewImport { .. }) => {
                        self.action(Action::ConfirmBackupImport, window, cx);
                    }
                    None => {}
                }
                cx.stop_propagation();
            }
            return;
        }
        let composing = self.alias_editor.as_ref().map_or_else(
            || {
                self.editor.as_ref().map_or_else(
                    || {
                        self.input.read(cx).is_composing()
                            || (matches!(self.subview, Some(SubView::CloudHostedAi))
                                && self.cloud_hosted_ai_prompt.read(cx).is_composing())
                    },
                    |e| e.is_composing(cx),
                )
            },
            |e| e.input.read(cx).is_composing(),
        );
        if composing {
            return;
        }
        if key.modifiers.control || key.modifiers.platform {
            if !key.modifiers.alt
                && !key.modifiers.shift
                && key.key == "k"
                && self.action_panel_allowed()
            {
                self.action(Action::ToggleActionPanel, window, cx);
                cx.stop_propagation();
                return;
            }
            if !key.modifiers.alt
                && !key.modifiers.shift
                && key.key == ","
                && self.action_panel_allowed()
            {
                self.action(Action::OpenPreferences, window, cx);
                cx.stop_propagation();
                return;
            }
            if cfg!(target_os = "macos")
                && key.modifiers.control
                && !key.modifiers.platform
                && !key.modifiers.alt
                && !key.modifiers.shift
                && matches!(key.key.as_str(), "n" | "p")
                && self.editor.is_none()
                && self.alias_editor.is_none()
            {
                let dir = if key.key == "p" { "up" } else { "down" };
                if self.emoji_picker {
                    self.selected = emoji_grid_move(
                        self.selected,
                        self.emoji_navigation_len(),
                        self.emoji_local_count,
                        self.emoji_ai_showing,
                        self.emoji_preferences.grid_columns as usize,
                        dir,
                    );
                } else if dir == "up" {
                    self.selected = self.selected.saturating_sub(1);
                    self.sync_selected_file_preview();
                    self.sync_selected_clipboard_preview();
                } else {
                    self.selected = (self.selected + 1).min(self.results.len().saturating_sub(1));
                    self.sync_selected_file_preview();
                    self.sync_selected_clipboard_preview();
                }
                self.scroll
                    .scroll_to_item(self.selected_scroll_index(), ScrollStrategy::Top);
                cx.stop_propagation();
                cx.notify();
                return;
            }
            if matches!(self.subview, Some(SubView::CloudHostedAi))
                && key.key == "enter"
                && !key.modifiers.alt
            {
                self.action(Action::CloudHostedAiSendPrompt, window, cx);
                cx.stop_propagation();
                return;
            }
            if self.emoji_picker {
                if key.key == "c" && !key.modifiers.alt && ((cfg!(target_os = "macos") && key.modifiers.control && key.modifiers.platform && !key.modifiers.shift)
                    || (!cfg!(target_os = "macos") && key.modifiers.control && !key.modifiers.platform && key.modifiers.shift)) {
                    self.action(Action::EmojiCopySection, window, cx);
                    cx.stop_propagation();
                    return;
                }
                if key.key == "s" && !key.modifiers.alt && !key.modifiers.shift && (if cfg!(target_os = "macos") { key.modifiers.platform && !key.modifiers.control } else { key.modifiers.control && !key.modifiers.platform }) {
                    self.action(Action::EmojiSaveSnippet, window, cx);
                    cx.stop_propagation();
                    return;
                }
                if !key.modifiers.control || key.modifiers.platform { return; }
                let action = if key.modifiers.alt && key.modifiers.shift && key.key == "c"
                    && self.editor.is_none() && self.alias_editor.is_none() && self.pending_delete.is_none() {
                    Some(Action::EmojiCopyUnicode)
                } else if key.modifiers.alt && !key.modifiers.shift && key.key == "left" && self.emoji_variant_source.is_none() {
                    Some(Action::EmojiCategoryPrevious)
                } else if key.modifiers.alt && !key.modifiers.shift && key.key == "right" && self.emoji_variant_source.is_none() {
                    Some(Action::EmojiCategoryNext)
                } else if !key.modifiers.alt && !key.modifiers.shift && key.key == "-" { Some(Action::EmojiColumnsDecrease)
                } else if !key.modifiers.alt && (key.key == "+" || (key.modifiers.shift && key.key == "=")) { Some(Action::EmojiColumnsIncrease)
                } else if !key.modifiers.alt && !key.modifiers.shift && key.key == "0" { Some(Action::EmojiColumnsReset)
                } else if !key.modifiers.alt && !key.modifiers.shift && key.key == "." && self.emoji_variant_source.is_none() {
                    Some(Action::EmojiPin)
                } else if key.key == "c" && key.modifiers.alt && !key.modifiers.shift && self.emoji_variant_source.is_none() {
                    Some(Action::EmojiVariants)
                } else if key.key == "t" && key.modifiers.shift && !key.modifiers.alt && self.emoji_variant_source.is_none() {
                    Some(Action::EmojiDefaultTone)
                } else if key.key == "e" && !key.modifiers.shift && !key.modifiers.alt && self.emoji_variant_source.is_none() {
                    Some(Action::EmojiKeywords)
                } else { None };
                if let Some(action) = action {
                    self.action(action, window, cx);
                    cx.stop_propagation();
                    return;
                }
                if !(key.key == "t" || (key.key == "l" && key.modifiers.shift)) { return; }
            }
            if self.editor.is_none() && self.alias_editor.is_none() {
                if let Some(subview) = &self.subview {
                    let has_selection = match subview {
                        SubView::WindowSwitcher => self
                            .results
                            .get(self.selected)
                            .is_some_and(|e| e.id.starts_with("winswitch:")),
                        _ => self.results.get(self.selected).is_some(),
                    };
                    if let Some(win_action) = window_subview_shortcut_action(
                        subview,
                        key,
                        has_selection,
                        self.window_undo.batch_count() > 0,
                    ) {
                        self.action(win_action, window, cx);
                        cx.stop_propagation();
                        return;
                    }
                }
            }
            let action = match key.key.as_str() {
                "q" => {
                    self.quit_requested.store(true, Ordering::Relaxed);
                    cx.quit();
                    return;
                }
                "enter" if self.editor.is_some() || self.alias_editor.is_some() => {
                    Some(Action::Save)
                }
                "l" if key.modifiers.shift => Some(Action::Language),
                "t" if self.editor.is_none() && self.alias_editor.is_none() => Some(Action::Theme),
                "l" if self.editor.is_none() && self.alias_editor.is_none() => Some(Action::Link),
                "s" if self.editor.is_none() && self.alias_editor.is_none() => {
                    Some(Action::Snippet)
                }
                "n" if self.editor.is_none() && self.alias_editor.is_none() => Some(Action::Note),
                "e" if self.subview.is_none() && self.editor.is_none() && self.alias_editor.is_none() => Some(Action::Edit),
                "d" if key.modifiers.shift && self.in_calculator_history() && self.editor.is_none() && self.alias_editor.is_none() => Some(Action::ClearCalculatorHistory),
                "d" if (self.subview.is_none()
                    || self.in_calculator_history()
                    || matches!(self.subview, Some(SubView::ClipboardHistory { .. })))
                    && self.editor.is_none()
                    && self.alias_editor.is_none() => Some(Action::Delete),
                "f" if self.subview.is_none() && self.editor.is_none() && self.alias_editor.is_none() => {
                    Some(Action::Favorite)
                }
                "a" if self.subview.is_none() && key.modifiers.shift && self.editor.is_none() && self.alias_editor.is_none() => {
                    Some(Action::Alias)
                }
                "h" if self.subview.is_none() && key.modifiers.shift && self.editor.is_none() && self.alias_editor.is_none() => Some(Action::Shortcut),
                "r" if (self.subview.is_none() || matches!(self.subview, Some(SubView::Games))) && self.editor.is_none() && self.alias_editor.is_none() => {
                    Some(if matches!(self.subview, Some(SubView::Games)) { Action::GameRefresh } else { Action::Refresh })
                }
                _ => None,
            };
            if let Some(action) = action {
                self.action(action, window, cx);
                cx.stop_propagation();
            } else if self.subview.is_some() && self.editor.is_none() && self.alias_editor.is_none() {
                let items = self.current_panel_actions();
                if let Some(panel_action) = actions::match_shortcut(&items, key, false) {
                    self.run_panel_action(panel_action, window, cx);
                    cx.stop_propagation();
                }
            }
            return;
        }
        if key.key == "escape" {
            if self.emoji_picker && self.emoji_variant_source.is_some() {
                self.leave_emoji_variants(cx);
            } else if self.emoji_picker {
                self.status.clear();
                self.leave_emoji_picker(window, cx);
            } else if self.pending_extension_disable.is_some() {
                self.action(Action::Cancel, window, cx);
            } else if matches!(self.subview, Some(SubView::TagBrowser { selected_tag: Some(_) })) {
                self.action(Action::TagBack, window, cx);
            } else if matches!(
                self.subview,
                Some(SubView::Extensions {
                    selected_extension: Some(_)
                })
            ) {
                self.action(Action::ExtensionBack, window, cx);
            } else if self.subview.is_some() {
                self.status.clear();
                self.leave_subview(window, cx);
            } else if self.editor.is_some()
                || self.alias_editor.is_some()
                || self.pending_delete.is_some()
                || self.pending_system_command.is_some()
            {
                self.action(Action::Cancel, window, cx);
            } else if !self.input.read(cx).text().is_empty() {
                self.input.update(cx, |input, cx| input.set_text("", cx));
            } else {
                dismiss_launcher_window(window, cx);
            }
            cx.stop_propagation();
            return;
        }
        if self.alias_editor.is_some() {
            return;
        }
        if let Some(editor) = &self.editor {
            if key.key == "tab" {
                editor.tab(key.modifiers.shift, window, cx);
                cx.stop_propagation();
            }
            return;
        }
        if self.pending_extension_disable.is_some() {
            if key.key == "enter" {
                self.action(Action::ConfirmExtensionDisable, window, cx);
            }
            cx.stop_propagation();
            return;
        }
        if self.pending_system_command.is_some() {
            if key.key == "enter" {
                self.action(Action::ConfirmSystemCommand, window, cx);
            }
            cx.stop_propagation();
            return;
        }
        if self.pending_delete.is_some() {
            if key.key == "enter" {
                self.action(Action::ConfirmDelete, window, cx);
            }
            cx.stop_propagation();
            return;
        }
        if matches!(self.subview, Some(SubView::CloudHostedAi)) {
            let prompt_focused = self.cloud_hosted_ai_prompt.focus_handle(cx).is_focused(window);
            if key.key == "tab" && !key.modifiers.control && !key.modifiers.platform && !key.modifiers.alt {
                if prompt_focused {
                    window.focus(&self.input.focus_handle(cx));
                } else {
                    window.focus(&self.cloud_hosted_ai_prompt.focus_handle(cx));
                }
                cx.stop_propagation();
                return;
            }
            if prompt_focused {
                if key.key == "enter" && !key.modifiers.shift && !key.modifiers.alt {
                    self.action(Action::CloudHostedAiSendPrompt, window, cx);
                    cx.stop_propagation();
                }
                return;
            }
        }
        if self.emoji_picker && (key.modifiers.alt || key.modifiers.shift)
            && matches!(key.key.as_str(), "up" | "down" | "left" | "right") { return; }
        if self.emoji_picker && self.emoji_variant_source.is_none() && self.emoji_preferences.ai_results
            && key.key == "tab" && !key.modifiers.alt && !key.modifiers.shift
            && !key.modifiers.control && !key.modifiers.platform
            && self.input.read(cx).focus_handle(cx).is_focused(window)
        {
            let query = self.input.read(cx).text().to_owned();
            if !query.trim().is_empty() {
                self.emoji_ai.clear();
                self.emoji_ai_alternatives = true;
                self.emoji_ai_showing = true;
                self.selected = 0;
                self.scroll.scroll_to_item(0, ScrollStrategy::Top);
                self.refresh(cx);
                cx.stop_propagation();
            }
            return;
        }
        if self.subview.is_none()
            && !self.emoji_picker
            && self.editor.is_none()
            && self.alias_editor.is_none()
            && self.ai.is_none()
            && key.key == "tab"
            && !key.modifiers.control
            && !key.modifiers.platform
            && !key.modifiers.alt
            && !key.modifiers.shift
        {
            let query = self.input.read(cx).text().trim().to_owned();
            if !query.is_empty() {
                self.open_local_ai_with_query(&query, window, cx);
                cx.stop_propagation();
                cx.notify();
                return;
            }
        }
        match key.key.as_str() {
            "enter" => self.run_selected(window, cx),
            "up" | "down" | "left" | "right" if self.emoji_picker => {
                self.selected = emoji_grid_move(self.selected, self.emoji_navigation_len(), self.emoji_local_count, self.emoji_ai_showing, self.emoji_preferences.grid_columns as usize, &key.key);
            }
            "up" => {
                self.selected = self.selected.saturating_sub(1);
                self.pending_force_kill_pid = None;
                self.sync_selected_file_preview();
                self.sync_selected_clipboard_preview();
            }
            "down" => {
                self.selected = (self.selected + 1).min(self.results.len().saturating_sub(1));
                self.pending_force_kill_pid = None;
                self.sync_selected_file_preview();
                self.sync_selected_clipboard_preview();
            }
            _ => return,
        }
        self.scroll
            .scroll_to_item(self.selected_scroll_index(), ScrollStrategy::Top);
        cx.stop_propagation();
        cx.notify();
    }

    fn selected_scroll_index(&self) -> usize {
        if self.emoji_picker { emoji_scroll_index(self.selected, self.emoji_local_count, self.emoji_ai_showing, self.emoji_preferences.grid_columns as usize) } else { self.selected }
    }

    fn button(&self, label: &'static str, action: Action, cx: &Context<Self>) -> impl IntoElement {
        self.dynamic_button(label, i18n::text(label), action, cx)
    }

    fn dynamic_button(&self, id: &str, text: String, action: Action, cx: &Context<Self>) -> impl IntoElement {
        let colors = theme::palette(cx);
        div()
            .id(gpui::SharedString::from(id.to_owned()))
            .px_3()
            .py_2()
            .rounded_md()
            .cursor_pointer()
            .bg(colors.surface)
            .hover(move |style| style.bg(colors.selected))
            .child(text)
            .on_click(cx.listener(move |this, _, window, cx| this.action(action, window, cx)))
    }

    fn render_translator_markdown_blocks(
        source: &str,
        colors: theme::Palette,
    ) -> Vec<gpui::Div> {
        let normalized = xcast_core::translator::format_markdown_preserving_linebreaks(source);
        let mut out = Vec::new();
        let mut in_code = false;
        let mut code_lines: Vec<&str> = Vec::new();
        let mut para_lines: Vec<&str> = Vec::new();

        let flush_para = |para: &mut Vec<&str>, out: &mut Vec<gpui::Div>| {
            if para.is_empty() {
                return;
            }
            let text = para
                .iter()
                .map(|line| line.trim_end_matches("  "))
                .collect::<Vec<_>>()
                .join("\n");
            para.clear();
            out.push(div().text_sm().text_color(colors.text).child(text));
        };

        for line in normalized.split('\n') {
            let trimmed = line.trim_start();
            if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
                flush_para(&mut para_lines, &mut out);
                if in_code {
                    let body = code_lines.join("\n");
                    code_lines.clear();
                    in_code = false;
                    out.push(
                        div()
                            .p_2()
                            .rounded_md()
                            .bg(colors.code)
                            .border_1()
                            .border_color(colors.border)
                            .font_family("Menlo")
                            .text_xs()
                            .text_color(colors.text)
                            .child(body),
                    );
                } else {
                    in_code = true;
                }
                continue;
            }
            if in_code {
                code_lines.push(line);
                continue;
            }
            if trimmed.is_empty() {
                flush_para(&mut para_lines, &mut out);
                continue;
            }
            if trimmed.starts_with('#') {
                flush_para(&mut para_lines, &mut out);
                let heading = trimmed.trim_start_matches('#').trim();
                if !heading.is_empty() {
                    out.push(
                        div()
                            .text_base()
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(colors.text)
                            .child(heading.to_owned()),
                    );
                }
            } else if let Some(rest) = trimmed
                .strip_prefix("- ")
                .or_else(|| trimmed.strip_prefix("* "))
                .or_else(|| trimmed.strip_prefix("+ "))
            {
                flush_para(&mut para_lines, &mut out);
                out.push(
                    div()
                        .pl_2()
                        .text_sm()
                        .text_color(colors.text)
                        .child(format!("• {rest}")),
                );
            } else if trimmed.starts_with('>') {
                flush_para(&mut para_lines, &mut out);
                let quote = trimmed.trim_start_matches('>').trim_start();
                out.push(
                    div()
                        .pl_3()
                        .py_1()
                        .border_l_1()
                        .border_color(colors.divider)
                        .text_sm()
                        .text_color(colors.secondary)
                        .child(quote.to_owned()),
                );
            } else if trimmed == "---" || trimmed == "***" || trimmed == "___" {
                flush_para(&mut para_lines, &mut out);
                out.push(div().my_1().h(px(1.)).bg(colors.divider));
            } else {
                para_lines.push(line);
            }
        }
        if in_code && !code_lines.is_empty() {
            out.push(
                div()
                    .p_2()
                    .rounded_md()
                    .bg(colors.code)
                    .border_1()
                    .border_color(colors.border)
                    .font_family("Menlo")
                    .text_xs()
                    .text_color(colors.text)
                    .child(code_lines.join("\n")),
            );
        }
        flush_para(&mut para_lines, &mut out);
        out
    }

    fn render_subview_preview_pane(&self, colors: theme::Palette) -> Option<gpui::AnyElement> {
        let shell = || {
            div()
                .w(px(300.))
                .flex_shrink_0()
                .h_full()
                .border_l_1()
                .border_color(colors.border)
                .p_4()
                .flex()
                .flex_col()
                .gap_2()
                .overflow_hidden()
        };
        match &self.subview {
            Some(SubView::ClipboardHistory { .. }) => {
                let item = self.clipboard_cache.get(self.selected)?;
                let kind_label = if item.is_file() {
                    i18n::text("File")
                } else if item.is_link() {
                    i18n::text("Link")
                } else if item.is_image() {
                    i18n::text("Image")
                } else {
                    i18n::text("Text")
                };
                let file_availability = self.clipboard_file_status.get(&item.id).copied();
                let missing_badge = file_availability.and_then(clipboard_file_badge_label);
                let body: String = self
                    .clipboard_selected_preview
                    .as_ref()
                    .filter(|(cached_id, _)| cached_id == &item.id)
                    .map(|(_, cached_body)| cached_body.clone())
                    .unwrap_or_else(|| {
                        if item.is_file() && !item.has_plain_text {
                            clipboard_item_paths(item)
                                .iter()
                                .map(|p| p.display().to_string())
                                .collect::<Vec<_>>()
                                .join("\n")
                        } else if item.has_plain_text {
                            item.preview_text.clone()
                        } else {
                            item.display_title()
                                .unwrap_or("")
                                .chars()
                                .take(1_500)
                                .collect()
                        }
                    });
                let chars = item.char_count;
                let lines = item.line_count;
                let queue_pos = self
                    .clipboard_queue
                    .iter()
                    .position(|id| id == &item.id)
                    .map(|idx| format!("Queue #{}", idx + 1));
                let meta = [
                    Some(kind_label),
                    missing_badge.clone(),
                    item.source_app.clone(),
                    (chars > 0).then(|| format!("{chars} chars · {lines} lines")),
                    item.pinned.then(|| i18n::text("Pinned")),
                    queue_pos,
                ]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" · ");
                Some(
                    shell()
                        .child(div().text_xs().text_color(colors.muted).child(meta))
                        .when_some(missing_badge, |el, badge| {
                            el.child(
                                div()
                                    .px_2()
                                    .py_1()
                                    .rounded_md()
                                    .bg(colors.badge)
                                    .border_1()
                                    .border_color(colors.danger)
                                    .text_xs()
                                    .text_color(colors.danger)
                                    .child(format!(
                                        "{badge} · {}",
                                        i18n::text("Original file was deleted or moved")
                                    )),
                            )
                        })
                        .child(
                            div()
                                .flex_1()
                                .min_h_0()
                                .p_2()
                                .rounded_md()
                                .bg(colors.surface)
                                .text_sm()
                                .text_color(colors.text)
                                .overflow_hidden()
                                .child(body),
                        )
                        .into_any_element(),
                )
            }
            Some(SubView::FileSearch) => {
                let (_, info) = self.file_preview_cache.as_ref()?;
                let meta_row = |label: &'static str, value: String| {
                    div()
                        .flex()
                        .justify_between()
                        .gap_2()
                        .text_xs()
                        .child(div().text_color(colors.muted).child(i18n::text(label)))
                        .child(div().text_color(colors.text).truncate().child(value))
                };
                let access = if info.readonly { "Read-only" } else { "Writable" };
                let mut pane = shell()
                    .child(div().text_sm().text_color(colors.text).truncate().child(info.name.clone()))
                    .child(meta_row("Kind", i18n::text(info.kind)))
                    .child(meta_row("Size", info.size_label.clone()))
                    .child(meta_row("Access", i18n::text(access)))
                    .child(
                        div()
                            .text_xs()
                            .text_color(colors.muted)
                            .truncate()
                            .child(info.path.clone()),
                    );
                if let Some(excerpt) = &info.text_excerpt {
                    pane = pane.child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .mt_1()
                            .p_2()
                            .rounded_md()
                            .bg(colors.surface)
                            .text_xs()
                            .text_color(colors.text)
                            .overflow_hidden()
                            .child(excerpt.clone()),
                    );
                }
                Some(pane.into_any_element())
            }
            Some(SubView::TileAppWindows) => {
                if self
                    .results
                    .get(self.selected)
                    .is_some_and(|e| e.id == "tile:restore-batch")
                {
                    let mut pane = shell().child(
                        div()
                            .text_sm()
                            .text_color(colors.text)
                            .child(i18n::text("Restore Last Tiled Windows")),
                    );
                    if let Some(batch) = self.window_undo.peek_batch() {
                        pane = pane.child(
                            div()
                                .text_xs()
                                .text_color(colors.muted)
                                .child(format!(
                                    "{} · {} {}",
                                    batch.label,
                                    batch.entries.len(),
                                    i18n::text("windows")
                                )),
                        );
                        for (idx, (win_id, snap)) in batch.entries.iter().take(8).enumerate() {
                            let win_title = self
                                .window_all_cache
                                .iter()
                                .find(|w| w.id == *win_id)
                                .map(|w| {
                                    if w.title.trim().is_empty() {
                                        w.app_name.clone()
                                    } else {
                                        w.title.clone()
                                    }
                                })
                                .unwrap_or_else(|| win_id.clone());
                            let rect_note = match snap.bounds {
                                xcast_core::window_layouts::SavedBounds::Rect(r) => format!(
                                    "{}×{} @ ({},{})",
                                    r.width as i64, r.height as i64, r.x as i64, r.y as i64
                                ),
                                xcast_core::window_layouts::SavedBounds::Fullscreen => {
                                    i18n::text("Fullscreen")
                                }
                            };
                            pane = pane.child(
                                div()
                                    .text_xs()
                                    .text_color(colors.text)
                                    .truncate()
                                    .child(format!("#{} {win_title} · {rect_note}", idx + 1)),
                            );
                        }
                    }
                    return Some(pane.into_any_element());
                }

                let layout = *self.tile_picker.layouts.get(self.selected)?;
                let target_app = self
                    .tile_picker
                    .target_app
                    .clone()
                    .unwrap_or(xcast_core::window_layouts::AppMatch::ActiveApp);
                let plan_res = if self.window_backend_error.is_some() {
                    Err(anyhow::anyhow!(
                        "{}",
                        self.window_backend_error.as_deref().unwrap_or("")
                    ))
                } else {
                    xcast_core::window_layouts::plan_app_window_tiling(
                        &self.window_all_cache,
                        &self.desktop_cache,
                        &target_app,
                        self.tile_picker.target_desktop_id.as_deref(),
                        self.tile_picker.scope,
                        layout,
                        self.window_gaps,
                    )
                };

                let preview_w: f32 = 260.0;
                let preview_h: f32 = 126.0;
                let mut canvas = div()
                    .relative()
                    .w(px(preview_w))
                    .h(px(preview_h))
                    .rounded_md()
                    .border_1()
                    .border_color(colors.border)
                    .bg(colors.surface)
                    .overflow_hidden();

                if let Ok(plan) = &plan_res {
                    let frame = self
                        .desktop_cache
                        .iter()
                        .find(|d| d.id == plan.target_desktop_id)
                        .map(|d| d.frame)
                        .unwrap_or(xcast_core::window_layouts::WindowRect {
                            x: 0.0,
                            y: 0.0,
                            width: 1920.0,
                            height: 1080.0,
                        });
                    let fw = frame.width.max(1.0);
                    let fh = frame.height.max(1.0);
                    for (idx, a) in plan.assignments.iter().take(12).enumerate() {
                        let left = (((a.target.x - frame.x) / fw) as f32 * preview_w)
                            .clamp(0.0, preview_w - 6.0);
                        let top = (((a.target.y - frame.y) / fh) as f32 * preview_h)
                            .clamp(0.0, preview_h - 6.0);
                        let w = ((a.target.width / fw) as f32 * preview_w)
                            .clamp(6.0, preview_w - left);
                        let h = ((a.target.height / fh) as f32 * preview_h)
                            .clamp(6.0, preview_h - top);
                        canvas = canvas.child(
                            div()
                                .absolute()
                                .left(px(left + 1.0))
                                .top(px(top + 1.0))
                                .w(px((w - 2.0).max(4.0)))
                                .h(px((h - 2.0).max(4.0)))
                                .rounded(px(3.))
                                .border_1()
                                .border_color(if idx == 0 { colors.focus } else { colors.border })
                                .bg(if idx == 0 { colors.selected } else { colors.card })
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_xs()
                                .text_color(colors.text)
                                .child(format!("{}", idx + 1)),
                        );
                    }
                } else if let Some((cols, rows)) = layout.grid_dimensions() {
                    let cw = preview_w / f32::from(cols);
                    let ch = preview_h / f32::from(rows);
                    for row in 0..rows {
                        for col in 0..cols {
                            let idx = usize::from(row) * usize::from(cols) + usize::from(col);
                            canvas = canvas.child(
                                div()
                                    .absolute()
                                    .left(px(f32::from(col) * cw + 1.0))
                                    .top(px(f32::from(row) * ch + 1.0))
                                    .w(px((cw - 2.0).max(4.0)))
                                    .h(px((ch - 2.0).max(4.0)))
                                    .rounded(px(3.))
                                    .border_1()
                                    .border_color(colors.border)
                                    .bg(colors.card)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_xs()
                                    .text_color(colors.muted)
                                    .child(format!("{}", idx + 1)),
                            );
                        }
                    }
                } else {
                    let schematic: Vec<(f32, f32, f32, f32, &str)> = match layout {
                        xcast_core::window_layouts::AppTileLayout::MasterStackHalf => vec![
                            (0.0, 0.0, 0.5, 1.0, "1"),
                            (0.5, 0.0, 0.5, 0.5, "2"),
                            (0.5, 0.5, 0.5, 0.5, "3"),
                        ],
                        xcast_core::window_layouts::AppTileLayout::MasterStackTwoThirds => vec![
                            (0.0, 0.0, 0.666, 1.0, "1"),
                            (0.666, 0.0, 0.334, 0.5, "2"),
                            (0.666, 0.5, 0.334, 0.5, "3"),
                        ],
                        xcast_core::window_layouts::AppTileLayout::Cascade => vec![
                            (0.04, 0.05, 0.68, 0.68, "1"),
                            (0.16, 0.16, 0.68, 0.68, "2"),
                            (0.28, 0.27, 0.68, 0.68, "3"),
                        ],
                        _ => vec![
                            (0.0, 0.0, 0.5, 0.5, "1"),
                            (0.5, 0.0, 0.5, 0.5, "2"),
                            (0.0, 0.5, 0.5, 0.5, "3"),
                            (0.5, 0.5, 0.5, 0.5, "4"),
                        ],
                    };
                    for (idx, (rx, ry, rw, rh, label)) in schematic.into_iter().enumerate() {
                        canvas = canvas.child(
                            div()
                                .absolute()
                                .left(px(rx * preview_w + 1.0))
                                .top(px(ry * preview_h + 1.0))
                                .w(px((rw * preview_w - 2.0).max(4.0)))
                                .h(px((rh * preview_h - 2.0).max(4.0)))
                                .rounded(px(3.))
                                .border_1()
                                .border_color(if idx == 0 { colors.focus } else { colors.border })
                                .bg(if idx == 0 { colors.selected } else { colors.card })
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_xs()
                                .text_color(colors.muted)
                                .child(label),
                        );
                    }
                }

                let mut pane = shell()
                    .child(div().text_sm().text_color(colors.text).truncate().child(layout.title()))
                    .child(div().text_xs().text_color(colors.muted).truncate().child(layout.subtitle()))
                    .child(canvas);

                match plan_res {
                    Ok(plan) => {
                        let scope_label = match plan.scope {
                            xcast_core::window_layouts::TileScope::ActiveDisplay => {
                                i18n::text("Current Display")
                            }
                            xcast_core::window_layouts::TileScope::AllDisplays => {
                                i18n::text("All Displays")
                            }
                        };
                        pane = pane.child(
                            div()
                                .text_xs()
                                .text_color(colors.muted)
                                .child(format!(
                                    "{} · {} {} · {scope_label}",
                                    plan.app_name,
                                    plan.assignments.len(),
                                    i18n::text("windows")
                                )),
                        );
                        pane = pane.child(
                            div()
                                .text_xs()
                                .text_color(colors.muted)
                                .child(i18n::text("Slot Assignments")),
                        );
                        for (idx, a) in plan.assignments.iter().take(7).enumerate() {
                            let title = if a.window_title.trim().is_empty() {
                                plan.app_name.as_str()
                            } else {
                                a.window_title.as_str()
                            };
                            let mut tags = Vec::new();
                            if a.wrapped {
                                tags.push(i18n::text("wrapped"));
                            }
                            if a.desktop_id.is_some() {
                                tags.push(i18n::text("move display"));
                            }
                            let suffix = if tags.is_empty() {
                                String::new()
                            } else {
                                format!(" [{}]", tags.join(", "))
                            };
                            pane = pane.child(
                                div()
                                    .text_xs()
                                    .text_color(colors.text)
                                    .truncate()
                                    .child(format!("#{} {} → {title}{suffix}", idx + 1, a.slot_label)),
                            );
                        }
                        if plan.assignments.len() > 7 {
                            pane = pane.child(
                                div()
                                    .text_xs()
                                    .text_color(colors.muted)
                                    .child(format!(
                                        "+{} {}",
                                        plan.assignments.len() - 7,
                                        i18n::text("more")
                                    )),
                            );
                        }
                        if plan.skipped_fullscreen > 0 || plan.skipped_unpositionable > 0 {
                            pane = pane.child(
                                div()
                                    .text_xs()
                                    .text_color(colors.muted)
                                    .child(format!(
                                        "{}: {} {}, {} {}",
                                        i18n::text("Skipped"),
                                        plan.skipped_fullscreen,
                                        i18n::text("fullscreen"),
                                        plan.skipped_unpositionable,
                                        i18n::text("unpositionable")
                                    )),
                            );
                        }
                    }
                    Err(err) => {
                        pane = pane.child(
                            div()
                                .p_2()
                                .rounded_md()
                                .bg(colors.surface)
                                .text_xs()
                                .text_color(colors.muted)
                                .child(err.to_string()),
                        );
                    }
                }
                Some(pane.into_any_element())
            }
            Some(SubView::PositionWindow) => {
                let slot = self.position_picker.slots.get(self.selected)?;
                let preview_w: f32 = 260.0;
                let preview_h: f32 = 126.0;
                let cols = slot.cell.cols.max(1);
                let rows = slot.cell.rows.max(1);
                let cw = preview_w / f32::from(cols);
                let ch = preview_h / f32::from(rows);

                let mut canvas = div()
                    .relative()
                    .w(px(preview_w))
                    .h(px(preview_h))
                    .rounded_md()
                    .border_1()
                    .border_color(colors.border)
                    .bg(colors.surface)
                    .overflow_hidden();
                for row in 0..rows {
                    for col in 0..cols {
                        let highlighted = col >= slot.cell.col
                            && col < slot.cell.col.saturating_add(slot.cell.col_span)
                            && row >= slot.cell.row
                            && row < slot.cell.row.saturating_add(slot.cell.row_span);
                        let cell_num = usize::from(row) * usize::from(cols) + usize::from(col) + 1;
                        canvas = canvas.child(
                            div()
                                .absolute()
                                .left(px(f32::from(col) * cw + 1.0))
                                .top(px(f32::from(row) * ch + 1.0))
                                .w(px((cw - 2.0).max(4.0)))
                                .h(px((ch - 2.0).max(4.0)))
                                .rounded(px(3.))
                                .border_1()
                                .border_color(if highlighted {
                                    colors.focus
                                } else {
                                    colors.border
                                })
                                .bg(if highlighted {
                                    colors.selected
                                } else {
                                    colors.card
                                })
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_xs()
                                .text_color(if highlighted {
                                    colors.text
                                } else {
                                    colors.muted
                                })
                                .child(format!("{cell_num}")),
                        );
                    }
                }

                let target_win = self
                    .position_picker
                    .target_window_id
                    .as_deref()
                    .and_then(|id| self.window_all_cache.iter().find(|w| w.id == id))
                    .or_else(|| self.window_all_cache.iter().find(|w| w.active))
                    .or_else(|| self.window_all_cache.first());

                let mut pane = shell()
                    .child(div().text_sm().text_color(colors.text).truncate().child(slot.label.clone()))
                    .child(
                        div()
                            .text_xs()
                            .text_color(colors.muted)
                            .truncate()
                            .child(format!(
                                "{} · {}×{} · R{}C{}",
                                slot.layout.title(),
                                slot.cell.cols,
                                slot.cell.rows,
                                slot.cell.row + 1,
                                slot.cell.col + 1
                            )),
                    )
                    .child(canvas);

                if let Some(err) = &self.window_backend_error {
                    pane = pane.child(
                        div()
                            .p_2()
                            .rounded_md()
                            .bg(colors.surface)
                            .text_xs()
                            .text_color(colors.muted)
                            .child(err.clone()),
                    );
                } else if let Some(win) = target_win {
                    pane = pane.child(
                        div()
                            .text_xs()
                            .text_color(colors.text)
                            .truncate()
                            .child(format!(
                                "{}: {} — {}",
                                i18n::text("Target Window"),
                                win.app_name,
                                win.title
                            )),
                    );
                    match xcast_core::window_layouts::compute_grid_cell_target(
                        win,
                        &self.desktop_cache,
                        self.window_gaps,
                        slot.cell,
                        self.position_picker.target_desktop_id.as_deref(),
                    ) {
                        Ok(target) => {
                            pane = pane.child(
                                div()
                                    .text_xs()
                                    .text_color(colors.muted)
                                    .child(format!(
                                        "{}: {}×{} @ ({}, {})",
                                        i18n::text("Target Bounds"),
                                        target.rect.width as i64,
                                        target.rect.height as i64,
                                        target.rect.x as i64,
                                        target.rect.y as i64,
                                    )),
                            );
                        }
                        Err(err) => {
                            pane = pane.child(
                                div()
                                    .text_xs()
                                    .text_color(colors.danger)
                                    .child(err.to_string()),
                            );
                        }
                    }
                } else {
                    pane = pane.child(
                        div()
                            .text_xs()
                            .text_color(colors.muted)
                            .child(i18n::text("No external desktop windows available")),
                    );
                }
                Some(pane.into_any_element())
            }
            _ => None,
        }
    }
}

impl Render for Launcher {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        cx.global_mut::<theme::Theme>().system = window.appearance();
        let colors = theme::palette(cx);
        if let Some(ai_state) = &self.ai {
            let focus = ai_state.focus_handle.clone();
            return div()
                .size_full()
                .track_focus(&focus)
                .on_key_down(cx.listener(Self::key))
                .child(ai::render(self, cx));
        }
        let mut content = div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(colors.background)
            .text_color(colors.text)
            .capture_action(cx.listener(|this, _: &input::Backspace, window, cx| this.clear_argument_option(window, cx)))
            .capture_action(cx.listener(|this, _: &input::Delete, window, cx| this.clear_argument_option(window, cx)))
            .on_key_down(cx.listener(Self::key))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px_4()
                    .py_3()
                    .border_b_1()
                    .border_color(colors.divider)
                    .child(div().text_lg().child("XCast"))
                    .when(self.snippet_arguments.is_none() && self.snippet_transfer.is_none(), |header| header.child(
                        div()
                            .flex()
                            .gap_2()
                            .text_sm()
                            .child(self.button("Language", Action::Language, cx))
                            .child(i18n::preference())
                            .child(self.button("Appearance", Action::Theme, cx)),
                    )),
            );
        if let Some(dlg) = &self.cloud_dialog {
            let mut panel = div()
                .id("cloud-account-dialog")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .p_4()
                .flex()
                .flex_col()
                .gap_3()
                .child(i18n::text("Cloud Account & E2EE Sync"))
                .child(
                    div()
                        .p_3()
                        .rounded_md()
                        .bg(colors.card)
                        .flex()
                        .flex_col()
                        .gap_1()
                        .text_sm()
                        .child(format!(
                            "{}: {}",
                            i18n::text("Server URL"),
                            if dlg.cloud_url.is_empty() {
                                i18n::text("Not configured (local mode)")
                            } else {
                                dlg.cloud_url.clone()
                            }
                        ))
                        .child(format!(
                            "{}: {} · {}: {}",
                            i18n::text("Session"),
                            i18n::text(if dlg.signed_in { "Signed in" } else { "Local only" }),
                            i18n::text("Background Sync"),
                            i18n::text(if dlg.background_sync { "Enabled" } else { "Disabled" })
                        ))
                        .child(format!(
                            "{}: {}{}",
                            i18n::text("E2EE Key"),
                            dlg.key_id.as_deref().unwrap_or("None"),
                            match dlg.key_verified {
                                Some(true) => " (verified)",
                                Some(false) => " (verification required)",
                                None => "",
                            }
                        ))
                        .when(!dlg.status_note.is_empty(), |d| d.child(dlg.status_note.clone())),
                );
            match dlg.mode {
                CloudDialogMode::Overview => {
                    let auth_row = div()
                        .flex()
                        .flex_wrap()
                        .gap_2()
                        .child(self.button("Configure URL", Action::CloudSetMode(CloudDialogMode::Url), cx))
                        .when(!dlg.signed_in, |d| {
                            d.child(self.button("Sign In (Password)", Action::CloudSetMode(CloudDialogMode::PasswordLogin), cx))
                                .child(self.button("Sign In (OIDC SSO)", Action::CloudSetMode(CloudDialogMode::OidcSso), cx))
                                .child(self.button("Sign In (SAML SSO)", Action::CloudSetMode(CloudDialogMode::SamlSso), cx))
                        })
                        .when(dlg.signed_in, |d| {
                            d.child(self.button("Sync Now", Action::SyncNow, cx))
                                .child(self.dynamic_button(
                                    "cloud-toggle-bg",
                                    format!(
                                        "{}: {}",
                                        i18n::text("Background Sync"),
                                        i18n::text(if dlg.background_sync { "On" } else { "Off" })
                                    ),
                                    Action::SyncToggleBackground,
                                    cx,
                                ))
                                .child(self.button("2FA (TOTP)", Action::CloudSetMode(CloudDialogMode::TotpManage), cx))
                                .child(self.button("Log Out", Action::CloudLogout, cx))
                        });
                    let key_row = div()
                        .flex()
                        .flex_wrap()
                        .gap_2()
                        .when(dlg.signed_in && dlg.key_id.is_none(), |d| {
                            d.child(self.button("Enable E2EE", Action::CloudEnableE2ee, cx))
                        })
                        .when(dlg.signed_in, |d| {
                            d.child(self.button("Import Key", Action::CloudSetMode(CloudDialogMode::ImportKey), cx))
                        })
                        .when(dlg.signed_in && dlg.key_id.is_some(), |d| {
                            d.child(self.button("Export Key", Action::CloudExportKey, cx))
                                .child(self.button("Rotate Key", Action::CloudRotateKey, cx))
                                .child(self.button("Wipe Cloud Data…", Action::CloudSetMode(CloudDialogMode::ConfirmWipe), cx))
                        })
                        .child(self.button("Close", Action::Cancel, cx));
                    panel = panel.child(auth_row).child(key_row);
                }
                CloudDialogMode::Url => {
                    panel = panel
                        .child(dlg.url_input.clone())
                        .child(
                            div()
                                .flex()
                                .gap_2()
                                .child(self.button("Save URL", Action::CloudSaveUrl, cx))
                                .child(self.button("Back", Action::CloudSetMode(CloudDialogMode::Overview), cx))
                                .child(self.button("Close", Action::Cancel, cx)),
                        );
                }
                CloudDialogMode::PasswordLogin => {
                    panel = panel
                        .child(dlg.email_input.clone())
                        .child(dlg.password_input.clone())
                        .child(dlg.totp_input.clone())
                        .child(
                            div()
                                .flex()
                                .gap_2()
                                .child(self.button("Log In", Action::CloudSubmitPasswordLogin, cx))
                                .child(self.button("Back", Action::CloudSetMode(CloudDialogMode::Overview), cx))
                                .child(self.button("Close", Action::Cancel, cx)),
                        );
                }
                CloudDialogMode::OidcSso => {
                    panel = panel
                        .child(dlg.team_input.clone())
                        .child(
                            div()
                                .flex()
                                .gap_2()
                                .child(self.button("Continue in Browser (SSO)", Action::CloudSubmitOidcLogin, cx))
                                .child(self.button("Back", Action::CloudSetMode(CloudDialogMode::Overview), cx))
                                .child(self.button("Close", Action::Cancel, cx)),
                        );
                }
                CloudDialogMode::SamlSso => {
                    panel = panel
                        .child(dlg.team_input.clone())
                        .child(
                            div()
                                .flex()
                                .gap_2()
                                .child(self.button("Continue in Browser (SAML SSO)", Action::CloudSubmitSamlLogin, cx))
                                .child(self.button("Back", Action::CloudSetMode(CloudDialogMode::Overview), cx))
                                .child(self.button("Close", Action::Cancel, cx)),
                        );
                }
                CloudDialogMode::ImportKey => {
                    panel = panel
                        .child(dlg.recovery_input.clone())
                        .child(
                            div()
                                .flex()
                                .gap_2()
                                .child(self.button("Import Recovery Key", Action::CloudImportKey, cx))
                                .child(self.button("Back", Action::CloudSetMode(CloudDialogMode::Overview), cx))
                                .child(self.button("Close", Action::Cancel, cx)),
                        );
                }
                CloudDialogMode::ConfirmWipe => {
                    panel = panel
                        .child(i18n::text(
                            "Permanently delete encrypted cloud data and reset cloud sync binding? Local items on this device stay intact.",
                        ))
                        .child(
                            div()
                                .flex()
                                .gap_2()
                                .child(self.button("Confirm Wipe Cloud Data", Action::CloudConfirmWipe, cx))
                                .child(self.button("Back", Action::CloudSetMode(CloudDialogMode::Overview), cx))
                                .child(self.button("Close", Action::Cancel, cx)),
                        );
                }
                CloudDialogMode::TotpManage => {
                    panel = panel
                        .child(i18n::text(
                            "Manage Two-Factor Authentication (enter current/new authenticator or recovery code below):",
                        ))
                        .child(dlg.totp_input.clone())
                        .when_some(dlg.totp_setup.as_ref(), |p, info| {
                            p.child(
                                div()
                                    .p_3()
                                    .rounded_md()
                                    .bg(colors.card)
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .text_sm()
                                    .child(format!("{}: {}", i18n::text("TOTP Secret"), info.secret))
                                    .child(format!("{}: {}", i18n::text("OTPAuth URL"), info.otpauth_url))
                                    .child(format!(
                                        "{}: {}",
                                        i18n::text("Recovery Codes"),
                                        info.recovery_codes.join(", ")
                                    )),
                            )
                        })
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap_2()
                                .child(self.button("Start / Rotate 2FA Setup", Action::CloudTotpSetup, cx))
                                .child(self.button("Confirm 2FA", Action::CloudTotpConfirm, cx))
                                .child(self.button("Disable 2FA", Action::CloudTotpDisable, cx))
                                .when(dlg.totp_setup.is_some(), |row| {
                                    row.child(self.button("Clear Secret Display", Action::CloudTotpClear, cx))
                                })
                                .child(self.button("Back", Action::CloudSetMode(CloudDialogMode::Overview), cx))
                                .child(self.button("Close", Action::Cancel, cx)),
                        );
                }
            }
            content = content.child(panel);
        } else if let Some(dlg) = &self.translator_dialog {
            let (tab_key_1, tab_key_2) = if cfg!(target_os = "macos") {
                ("⌘1", "⌘2")
            } else {
                ("Ctrl+1", "Ctrl+2")
            };
            let tab_bar = div()
                .flex()
                .items_center()
                .gap_2()
                .child(self.dynamic_button(
                    "translate-tab-translation",
                    if !dlg.reply_mode {
                        format!("• {} ({tab_key_1})", i18n::text("Translation"))
                    } else {
                        format!("{} ({tab_key_1})", i18n::text("Translation"))
                    },
                    Action::TranslateTabTranslation,
                    cx,
                ))
                .child(self.dynamic_button(
                    "translate-tab-reply",
                    if dlg.reply_mode {
                        format!("• {} ({tab_key_2})", i18n::text("Reply"))
                    } else {
                        format!("{} ({tab_key_2})", i18n::text("Reply"))
                    },
                    Action::TranslateTabReply,
                    cx,
                ));
            if dlg.reply_mode {
                let draft_text = dlg.reply_input.read(cx).text().to_owned();
                let source_context_available = !dlg.result_source_text.trim().is_empty()
                    || !dlg.input.read(cx).text().trim().is_empty();
                let reply_hint = if dlg.reply_pending_choice.is_none() && !draft_text.trim().is_empty() {
                    match xcast_core::translator::detect_zh_en(&draft_text) {
                        xcast_core::translator::ZhEnDetection::Chinese => Some(i18n::text(
                            "Detected Chinese → English. Press ⌘↵ or click Translate Reply.",
                        )),
                        xcast_core::translator::ZhEnDetection::English => Some(i18n::text(
                            "Detected English → Chinese. Press ⌘↵ or click Translate Reply.",
                        )),
                        xcast_core::translator::ZhEnDetection::Mixed => Some(i18n::text(
                            "Both Chinese and English detected. Press ⌘↵ to choose English or Chinese.",
                        )),
                        xcast_core::translator::ZhEnDetection::Unknown => Some(i18n::text(
                            "Could not detect Chinese or English. Press ⌘↵ to choose target language.",
                        )),
                    }
                } else {
                    Some(i18n::text(
                        "Enter Chinese to translate into English, or English to translate into Chinese.",
                    ))
                };
                let mut options_row = div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(div().text_xs().text_color(colors.muted).child(i18n::text("Tone")));
                for tone in xcast_core::translator::ReplyTone::ALL {
                    let pill_id = match tone {
                        xcast_core::translator::ReplyTone::Natural => "reply-tone-natural",
                        xcast_core::translator::ReplyTone::Formal => "reply-tone-formal",
                        xcast_core::translator::ReplyTone::Concise => "reply-tone-concise",
                    };
                    let label = if dlg.reply_tone == tone {
                        format!("• {}", i18n::text(tone.label()))
                    } else {
                        i18n::text(tone.label())
                    };
                    options_row = options_row.child(self.dynamic_button(
                        pill_id,
                        label,
                        Action::TranslateReplySetTone(tone),
                        cx,
                    ));
                }
                if source_context_available {
                    let ctx_label = if dlg.reply_use_context {
                        format!("• {}", i18n::text("With Context"))
                    } else {
                        i18n::text("No Context")
                    };
                    options_row = options_row.child(self.dynamic_button(
                        "reply-context-toggle",
                        ctx_label,
                        Action::TranslateReplyToggleContext,
                        cx,
                    ));
                }
                let mut panel = div()
                    .id("translator-dialog")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(tab_bar)
                    .child(div().text_sm().font_weight(gpui::FontWeight::BOLD).child(i18n::text("Your Reply")))
                    .child(dlg.reply_input.clone())
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_2()
                            .child(self.dynamic_button(
                                "translate-reply-run",
                                if dlg.reply_running {
                                    match dlg.reply_segment_progress.filter(|(_, tot)| *tot > 1) {
                                        Some((cur, tot)) => {
                                            format!("{} {cur}/{tot}…", i18n::text("Segment"))
                                        }
                                        None => i18n::text("Translating…"),
                                    }
                                } else {
                                    i18n::text("Translate Reply")
                                },
                                Action::TranslateReplyRun,
                                cx,
                            ))
                            .child(self.button("Copy Translation", Action::TranslateReplyCopy, cx))
                            .child(self.button("Cancel", Action::Cancel, cx)),
                    )
                    .child(options_row);
                if let Some(err) = &dlg.reply_error {
                    panel = panel.child(
                        div()
                            .p_3()
                            .rounded_md()
                            .bg(colors.card)
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(colors.danger)
                                    .child(i18n::text("Translation Failed")),
                            )
                            .child(div().text_sm().text_color(colors.text).child(err.clone())),
                    );
                } else if let Some(detected) = dlg.reply_pending_choice {
                    let prompt = i18n::text(
                        if detected == xcast_core::translator::ZhEnDetection::Mixed {
                            "Both Chinese and English were detected. Choose Translate to English or Translate to Chinese."
                        } else {
                            "Could not detect Chinese or English. Choose Translate to English or Translate to Chinese."
                        },
                    );
                    panel = panel.child(
                        div()
                            .p_3()
                            .rounded_md()
                            .bg(colors.card)
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(prompt)
                            .child(
                                div()
                                    .flex()
                                    .gap_2()
                                    .child(self.button(
                                        "Translate to English",
                                        Action::TranslateReplyRunToEn,
                                        cx,
                                    ))
                                    .child(self.button(
                                        "Translate to Chinese",
                                        Action::TranslateReplyRunToZh,
                                        cx,
                                    )),
                            ),
                    );
                } else if let Some(hint) = reply_hint {
                    panel = panel.child(div().text_xs().text_color(colors.muted).child(hint));
                }
                if !dlg.reply_result.is_empty() {
                    panel = panel.child(
                        div()
                            .p_3()
                            .rounded_md()
                            .bg(colors.card)
                            .flex()
                            .flex_col()
                            .gap_2()
                            .children(Self::render_translator_markdown_blocks(
                                &dlg.reply_result,
                                colors,
                            )),
                    );
                }
                content = content.child(panel);
            } else if dlg.showing_result {
                let (resolved_src, resolved_tgt) = &dlg.last_pair;
                let lang_label = |id: &str| {
                    xcast_core::translator::find_translation_language(id)
                        .map(|l| format!("{} ({})", i18n::text(l.name), l.native_name))
                        .unwrap_or_else(|| id.to_owned())
                };
                let status_text = if dlg.error.is_some() {
                    i18n::text("Failed")
                } else if dlg.running {
                    match dlg.segment_progress.filter(|(_, tot)| *tot > 1) {
                        Some((cur, tot)) => format!("{} {cur}/{tot}…", i18n::text("Segment")),
                        None => i18n::text("Translating…"),
                    }
                } else if let Some((_, tot)) = dlg.segment_progress.filter(|(_, tot)| *tot > 1) {
                    format!("{} · {tot} {}", i18n::text("Completed"), i18n::text("segments"))
                } else {
                    i18n::text("Completed")
                };
                let (alt_label, alt_action) = if resolved_tgt == "en" {
                    ("Translate to Chinese", Action::TranslateRunToZh)
                } else {
                    ("Translate to English", Action::TranslateRunToEn)
                };
                let mut panel = div()
                    .id("translator-dialog")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(tab_bar)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_base()
                                    .child(i18n::text("Translator")),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(colors.muted)
                                    .child(format!(
                                        "{} → {} · {}",
                                        lang_label(resolved_src),
                                        lang_label(resolved_tgt),
                                        status_text
                                    )),
                            ),
                    );
                if let Some(err) = &dlg.error {
                    panel = panel.child(
                        div()
                            .p_3()
                            .rounded_md()
                            .bg(colors.card)
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(colors.danger)
                                    .child(i18n::text("Translation Failed")),
                            )
                            .child(div().text_sm().text_color(colors.text).child(err.clone())),
                    );
                } else if dlg.running && dlg.result.is_empty() {
                    panel = panel.child(
                        div()
                            .p_3()
                            .rounded_md()
                            .bg(colors.card)
                            .text_sm()
                            .text_color(colors.muted)
                            .child(i18n::text("Translating…")),
                    );
                }
                if !dlg.result.is_empty() {
                    panel = panel.child(
                        div()
                            .p_3()
                            .rounded_md()
                            .bg(colors.card)
                            .flex()
                            .flex_col()
                            .gap_2()
                            .children(Self::render_translator_markdown_blocks(&dlg.result, colors)),
                    );
                }
                if !dlg.result_source_text.trim().is_empty() {
                    panel = panel.child(
                        div()
                            .pl_3()
                            .py_1()
                            .border_l_1()
                            .border_color(colors.divider)
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(colors.secondary)
                                    .child(i18n::text("Original")),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(colors.secondary)
                                    .child(dlg.result_source_text.clone()),
                            ),
                    );
                }
                panel = panel.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_2()
                        .child(self.button("Copy Translation", Action::TranslateCopy, cx))
                        .child(self.button(alt_label, alt_action, cx))
                        .child(self.button("Edit Input", Action::TranslateBackToInput, cx))
                        .child(self.button("Close", Action::Cancel, cx)),
                );
                content = content.child(panel);
            } else {
            let src = &xcast_core::translator::TRANSLATION_LANGUAGES[dlg.source_idx];
            let tgt = &xcast_core::translator::TRANSLATION_TARGET_LANGUAGES[dlg.target_idx];
            let draft_text = dlg.input.read(cx).text().to_owned();
            let auto_hint = if dlg.pending_choice.is_none()
                && tgt.id == xcast_core::translator::BIDIRECTIONAL_ZH_EN_ID
                && src.id == "auto"
                && !draft_text.trim().is_empty()
            {
                match xcast_core::translator::detect_zh_en(&draft_text) {
                    xcast_core::translator::ZhEnDetection::Chinese => {
                        Some(i18n::text("Detected Chinese → English. Press ⌘↵ or choose Translate."))
                    }
                    xcast_core::translator::ZhEnDetection::English => {
                        Some(i18n::text("Detected English → Chinese. Press ⌘↵ or choose Translate."))
                    }
                    xcast_core::translator::ZhEnDetection::Mixed => Some(i18n::text(
                        "Both Chinese and English detected. Press ⌘↵ to choose English or Chinese.",
                    )),
                    xcast_core::translator::ZhEnDetection::Unknown => Some(i18n::text(
                        "Could not detect Chinese or English. Press ⌘↵ to choose target language.",
                    )),
                }
            } else {
                None
            };
            let mut panel = div()
                .id("translator-dialog")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .p_4()
                .flex()
                .flex_col()
                .gap_3()
                .child(tab_bar)
                .child(i18n::text("Translate"))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(self.dynamic_button(
                            "translate-source",
                            format!("{}: {} ({})", i18n::text("Source Language"), i18n::text(src.name), src.native_name),
                            Action::TranslateCycleSource,
                            cx,
                        ))
                        .child(self.button("Swap Languages", Action::TranslateSwap, cx))
                        .child(self.dynamic_button(
                            "translate-target",
                            format!("{}: {} ({})", i18n::text("Target Language"), i18n::text(tgt.name), tgt.native_name),
                            Action::TranslateCycleTarget,
                            cx,
                        )),
                )
                .child(dlg.input.clone())
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .child(self.button(
                            if dlg.running { "Translating…" } else { "Translate" },
                            Action::TranslateRun,
                            cx,
                        ))
                        .child(self.button("Copy Translation", Action::TranslateCopy, cx))
                        .child(self.button("Cancel", Action::Cancel, cx)),
                );
            if let Some(detected) = dlg.pending_choice {
                let prompt = i18n::text(
                    if detected == xcast_core::translator::ZhEnDetection::Mixed {
                        "Both Chinese and English were detected. Choose Translate to English or Translate to Chinese."
                    } else {
                        "Could not detect Chinese or English. Choose Translate to English or Translate to Chinese."
                    },
                );
                panel = panel.child(
                    div()
                        .p_3()
                        .rounded_md()
                        .bg(colors.card)
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(prompt)
                        .child(
                            div()
                                .flex()
                                .gap_2()
                                .child(self.button(
                                    "Translate to English",
                                    Action::TranslateRunToEn,
                                    cx,
                                ))
                                .child(self.button(
                                    "Translate to Chinese",
                                    Action::TranslateRunToZh,
                                    cx,
                                )),
                        ),
                );
            } else if let Some(hint) = auto_hint {
                panel = panel.child(div().text_xs().text_color(colors.muted).child(hint));
            }
            if !dlg.result.is_empty() {
                panel = panel.child(
                    div()
                        .p_3()
                        .rounded_md()
                        .bg(colors.card)
                        .child(dlg.result.clone()),
                );
            }
            content = content.child(panel);
            }
        } else if let Some(dialog) = &self.run_command_dialog {
            let mut panel = div()
                .id("run-command-dialog")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .p_4()
                .flex()
                .flex_col()
                .gap_3()
                .child(i18n::text("Run Command"))
                .child(dialog.input.clone())
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .child(self.button("Run", Action::SubmitRunCommand, cx))
                        .child(self.button("Cancel", Action::Cancel, cx)),
                );
            if let Some(pending) = &dialog.pending_shell {
                panel = panel.child(
                    div()
                        .p_3()
                        .rounded_md()
                        .bg(colors.card)
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(format!(
                            "{}: `{}`",
                            i18n::text("Confirm shell execution"),
                            pending
                        ))
                        .child(
                            div()
                                .flex()
                                .gap_2()
                                .child(self.button("Execute Shell Command", Action::ConfirmShellCommand, cx))
                                .child(self.button("Cancel", Action::Cancel, cx)),
                        ),
                );
            }
            if let Some(out) = &dialog.output {
                panel = panel.child(
                    div()
                        .p_3()
                        .rounded_md()
                        .bg(colors.card)
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(format!(
                            "Exit {} · {}{}",
                            out.exit_code,
                            if out.timed_out { "timed out · " } else { "" },
                            if out.truncated { "truncated at 256 KiB" } else { "complete" }
                        ))
                        .child(out.stdout.clone())
                        .when(!out.stderr.is_empty(), |d| d.child(format!("stderr:\n{}", out.stderr))),
                );
            }
            content = content.child(panel);
        } else if let Some(backup) = &self.backup_transfer {
            let selection = match backup {
                BackupTransfer::ExportOptions { selection } => *selection,
                BackupTransfer::ReviewImport { selection, .. } => *selection,
            };
            let is_export = matches!(backup, BackupTransfer::ExportOptions { .. });
            let mut panel = div()
                .id("backup-transfer")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .p_4()
                .flex()
                .flex_col()
                .gap_3()
                .child(i18n::text(if is_export {
                    "Export Local Backup"
                } else {
                    "Import Local Backup"
                }));
            if let BackupTransfer::ReviewImport { doc, .. } = backup {
                let s = backup_document_summary(doc);
                panel = panel.child(format!(
                    "{} snippets · {} quicklinks · {} notes · {} prefs · {} favorites",
                    s.snippets, s.quicklinks, s.notes, s.launcher_preferences, s.favorites
                ));
            }
            for (idx, label, checked) in [
                (0usize, "Snippets", selection.snippets),
                (1usize, "Quicklinks", selection.quicklinks),
                (2usize, "Notes", selection.notes),
                (3usize, "Launcher Preferences", selection.launcher_preferences),
                (4usize, "Favorites", selection.favorites),
            ] {
                panel = panel.child(self.dynamic_button(
                    &format!("backup-toggle-{idx}"),
                    format!("[{}] {}", if checked { "x" } else { " " }, i18n::text(label)),
                    Action::BackupToggle(idx),
                    cx,
                ));
            }
            panel = panel.child(
                div()
                    .flex()
                    .gap_2()
                    .child(self.button(
                        if is_export { "Choose Backup File…" } else { "Restore Selected Categories" },
                        if is_export { Action::ConfirmBackupExport } else { Action::ConfirmBackupImport },
                        cx,
                    ))
                    .child(self.button("Cancel", Action::Cancel, cx)),
            );
            content = content.child(panel);
        } else if let Some(dialog) = &self.script_dialog {
            let mut panel = div()
                .id("script-dialog")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .p_4()
                .flex()
                .flex_col()
                .gap_3()
                .child(format!(
                    "{}: {}",
                    i18n::text("Script Command"),
                    dialog.script.entry.title
                ));
            if dialog.script.needs_confirmation {
                panel = panel.child(
                    div()
                        .p_2()
                        .rounded_md()
                        .bg(colors.card)
                        .text_sm()
                        .child(i18n::text(
                            "This script requires explicit confirmation before execution.",
                        )),
                );
            }
            for (idx, (arg, kind, input)) in dialog.inputs.iter().enumerate() {
                let title = if arg.placeholder.is_empty() {
                    arg.name.clone()
                } else {
                    format!("{} · {}", arg.name, arg.placeholder)
                };
                panel = panel.child(title).child(input.clone());
                if let xcast_core::script_commands::ScriptArgumentKind::Dropdown(options) = kind {
                    let mut choices = div().flex().flex_wrap().gap_2();
                    for (opt_idx, option) in options.iter().enumerate() {
                        let selected = input.read(cx).text() == option.value;
                        let val = option.value.clone();
                        choices = choices.child(
                            div()
                                .id(gpui::SharedString::from(format!(
                                    "script-arg-{idx}-opt-{opt_idx}"
                                )))
                                .px_3()
                                .py_1()
                                .rounded_md()
                                .cursor_pointer()
                                .bg(if selected { colors.selected } else { colors.surface })
                                .child(option.title.clone())
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    if let Some((_, _, inp)) = this
                                        .script_dialog
                                        .as_ref()
                                        .and_then(|d| d.inputs.get(idx))
                                    {
                                        let inp = inp.clone();
                                        inp.update(cx, |i, cx| i.set_text(&val, cx));
                                        window.focus(&inp.focus_handle(cx));
                                        cx.notify();
                                    }
                                })),
                        );
                    }
                    panel = panel.child(choices);
                }
            }
            panel = panel.child(
                div()
                    .flex()
                    .gap_2()
                    .child(self.button("Confirm & Run Script", Action::ScriptDialogSubmit, cx))
                    .child(self.button("Cancel", Action::Cancel, cx)),
            );
            content = content.child(panel);
        } else if let Some(dlg) = &self.fallback_editor {
            content = content.child(
                div()
                    .id("fallback-editor")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .font_weight(gpui::FontWeight::BOLD)
                            .child(i18n::text("Add Custom Fallback Command")),
                    )
                    .child(i18n::text("Title"))
                    .child(dlg.title.clone())
                    .child(i18n::text("URL Template (must include {query})"))
                    .child(dlg.url_template.clone())
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(self.button("Add Fallback", Action::FallbackSaveCustom, cx))
                            .child(self.button("Cancel", Action::Cancel, cx)),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(colors.muted)
                            .child(i18n::text("Enter · Save    Tab · Next Field    Esc · Cancel")),
                    ),
            );
        } else if let Some(dlg) = &self.online_calc_editor {
            content = content.child(
                div()
                    .id("online-calc-config-editor")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .font_weight(gpui::FontWeight::BOLD)
                            .child(i18n::text("BYO Stock Quote Settings (Opt-In)")),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(colors.muted)
                            .child(i18n::text("Provide your own HTTPS stock quote endpoint (SSRF-pinned, no redirects). API keys are sent via HTTPS auth headers and never placed in URLs.")),
                    )
                    .child(i18n::text("Stock API Endpoint (https://…)"))
                    .child(dlg.stock_api_url.clone())
                    .child(i18n::text("Optional API Key (leave blank to keep current, or type CLEAR)"))
                    .child(dlg.stock_api_key.clone())
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(self.button("Save Stock Settings", Action::OnlineCalcSaveConfig, cx))
                            .child(self.button("Cancel", Action::Cancel, cx)),
                    ),
            );
        } else if let Some(transfer) = &self.snippet_transfer {
            let mut view = div().id("snippet-json-transfer").track_focus(&self.snippet_transfer_focus).flex_1().min_h_0().overflow_y_scroll().p_4().flex().flex_col().gap_3();
            match transfer {
                SnippetTransfer::Review(items) => {
                    match items {
                        TransferItems::Snippets { items, source_label } => {
                            view = view.child(format!("Review {} snippets ({source_label})", items.len()));
                            for item in items { view = view.child(div().flex().flex_col().gap_2().child(format!("Name: {}", item.name)).child(format!("Content: {}", item.text)).child(format!("Keyword: {}", item.keyword.as_deref().unwrap_or("")))); }
                        }
                        TransferItems::Quicklinks(items) => {
                            view = view.child(format!("Review {} quicklinks", items.len())).child("Supports HTTP(S) URLs, local paths, placeholders, and Open With. Icon and application metadata are retained.");
                            for item in items { view = view.child(div().flex().flex_col().gap_2().child(format!("Name: {}", item.name)).child(format!("Link: {}", item.link)).child(format!("Icon: {}", item.icon_name.as_deref().unwrap_or(""))).child(format!("Open With: {}", item.open_with.as_deref().unwrap_or("")))); }
                        }
                    }
                    view = view.child(div().flex().gap_2().child(self.button("Confirm Import", Action::ConfirmSnippetImport, cx)).child(self.button("Cancel", Action::Cancel, cx)));
                }
                SnippetTransfer::ExportDisclosure(kind) => {
                    view = view.child(match kind { TransferKind::Snippets(_) => "Exports plaintext JSON containing snippet names, content and keywords. This is not a full backup; local expansion settings are excluded. Tagged snippets cannot be exported in this format.", TransferKind::Quicklinks => "Exports unencrypted plaintext JSON containing quicklink names, links, icons and Open With settings. This is not a full backup. Quicklinks with tags or custom subtitles cannot be exported in this format." })
                        .child(div().flex().gap_2().child(self.button("Choose Export File", Action::ChooseSnippetExport, cx)).child(self.button("Cancel", Action::Cancel, cx)));
                }
                SnippetTransfer::Importing(_) | SnippetTransfer::Exporting(_) => { view = view.child("Working…"); }
                _ => { view = view.child("Waiting for file…").child(self.button("Cancel", Action::Cancel, cx)); }
            }
            content = content.child(view);
        } else if let Some(form) = &self.snippet_arguments {
            let mut view = div().id("snippet-arguments").flex_1().min_h_0().overflow_y_scroll().p_4().flex().flex_col().gap_3()
                .child(form.entry.title.clone());
            for (field_index, (argument, input)) in form.fields.iter().enumerate() {
                let label = match &argument.default {
                    Some(default) => format!("{} (default: {default})", argument.name),
                    None => argument.name.clone(),
                };
                view = view.child(label).child(input.clone());
                if !argument.options.is_empty() {
                    let mut choices = div().flex().flex_wrap().gap_2();
                    for (option_index, option) in argument.options.iter().enumerate() {
                        let selected = input.read(cx).text() == option;
                        let value = option.clone();
                        choices = choices.child(div().id(gpui::SharedString::from(format!("argument-{field_index}-option-{option_index}")))
                            .px_3().py_2().rounded_md().cursor_pointer()
                            .bg(if selected { colors.selected } else { colors.surface })
                            .child(option.clone()).on_click(cx.listener(move |this, _, window, cx| {
                                if this.launching { return; }
                                if let Some((_, input)) = this.snippet_arguments.as_ref().and_then(|form| form.fields.get(field_index)) {
                                    let input = input.clone();
                                    input.update(cx, |input, cx| input.set_text(&value, cx));
                                    window.focus(&input.focus_handle(cx)); cx.notify();
                                }
                            })));
                    }
                    choices = choices.child(div().id(gpui::SharedString::from(format!("argument-{field_index}-clear")))
                        .px_3().py_2().rounded_md().cursor_pointer().bg(colors.surface)
                        .child(if argument.default.is_some() { "Use default" } else { "Clear selection" })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if this.launching { return; }
                            if let Some((_, input)) = this.snippet_arguments.as_ref().and_then(|form| form.fields.get(field_index)) {
                                let input = input.clone();
                                input.update(cx, |input, cx| input.set_text("", cx));
                                window.focus(&input.focus_handle(cx)); cx.notify();
                            }
                        })));
                    view = view.child(div().text_sm().text_color(colors.muted).child(if argument.default.is_some() { "Choose an option or use ↑/↓; Backspace/Delete uses the default." } else { "Choose an option or use ↑/↓; Backspace/Delete clears the selection." })).child(choices);
                }
            }
            if let Some(selection) = &form.selection {
                view = view.child(i18n::text("Selection text (provided explicitly; no system selection is read)" )).child(selection.clone());
            }
            content = content.child(view.child(div().flex().gap_2().child(self.button(if form.entry.kind == EntryKind::Quicklink { "Open" } else { "Copy" }, Action::Save, cx)).child(self.button("Cancel", Action::Cancel, cx))));
        } else if let Some(editor) = &self.emoji_keyword_editor {
            content = content.child(div().id("emoji-keyword-editor").flex_1().p_4().flex().flex_col().gap_3()
                .child(format!("{}: {}", i18n::text("Custom Keywords"), editor.title))
                .child(editor.input.clone())
                .child(div().flex().gap_2().child(self.button("Save", Action::Save, cx)).child(self.button("Cancel", Action::Cancel, cx)))
                .child(div().text_sm().text_color(colors.muted).child(format!("Ctrl+Enter · {}    Esc · {}", i18n::text("Save"), i18n::text("Cancel")))));
        } else if let Some(editor) = &self.alias_editor {
            content = content.child(
                div()
                    .id("alias-editor")
                    .flex_1()
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(format!("{}: {}", i18n::text(if editor.shortcut { "Global Shortcut" } else { "Alias" }), editor.title))
                    .child(editor.input.clone())
                    .child(
                        div()
                            .text_sm()
                            .text_color(colors.muted)
                            .child(i18n::text(if editor.shortcut { "Leave blank to remove the shortcut" } else { "Leave blank to remove the alias" })),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(self.button("Save", Action::Save, cx))
                            .child(self.button("Cancel", Action::Cancel, cx)),
                    )
                    .child(div().text_sm().text_color(colors.muted).child(format!(
                        "Ctrl+Enter · {}    Esc · {}",
                        i18n::text("Save"),
                        i18n::text("Cancel")
                    ))),
            );
        } else if let Some(editor) = &self.editor {
            content = content.child(
                div()
                    .id("editor")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(i18n::text("Title"))
                    .child(editor.title.clone())
                    .child(i18n::text(if editor.kind == EntryKind::Quicklink {
                        "URL"
                    } else {
                        "Content"
                    }))
                    .when(editor.kind == EntryKind::Note, |view| {
                        view.child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(self.dynamic_button(
                                    "note-editor-insert-highlight",
                                    i18n::text("Highlight"),
                                    Action::EditorInsertHighlight,
                                    cx,
                                ))
                                .child(self.dynamic_button(
                                    "note-editor-toggle-preview",
                                    i18n::text(if editor.note_preview_mode {
                                        "Edit Markdown"
                                    } else {
                                        "Preview"
                                    }),
                                    Action::EditorToggleNotePreview,
                                    cx,
                                )),
                        )
                    })
                    .child(if editor.kind == EntryKind::Note && editor.note_preview_mode {
                        let raw_body = editor.body.read(cx).text().to_owned();
                        let sections = xcast_core::notes::parse_heading_sections(&raw_body);
                        let mut collapsed = editor.note_collapsed_headings.clone();
                        popout_windows::prune_collapsed_headings(&mut collapsed, sections.len());
                        let highlight_bg = popout_windows::highlight_tint(colors);
                        let lines = popout_windows::build_note_preview_lines(&raw_body, &collapsed);
                        let mut preview = div()
                            .id("note-editor-preview")
                            .p_3()
                            .rounded_md()
                            .bg(colors.card)
                            .border_1()
                            .border_color(colors.divider)
                            .flex()
                            .flex_col()
                            .gap_1();
                        if lines.is_empty() {
                            preview = preview.child(
                                div()
                                    .text_xs()
                                    .text_color(colors.muted)
                                    .child(i18n::text("Empty note preview")),
                            );
                        }
                        for line in lines {
                            match line {
                                popout_windows::NotePreviewLine::Heading { section, collapsed } => {
                                    let h_idx = section.index;
                                    let can_fold = section.hidden_line_count > 0;
                                    let chevron = if !can_fold {
                                        "•"
                                    } else if collapsed {
                                        "▸"
                                    } else {
                                        "▾"
                                    };
                                    let mut row = div()
                                        .id(gpui::SharedString::from(format!(
                                            "note-editor-heading:{h_idx}"
                                        )))
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .px_1()
                                        .py_0p5()
                                        .rounded_sm()
                                        .when(can_fold, |el| {
                                            el.cursor_pointer()
                                                .hover(move |style| style.bg(colors.hover))
                                                .on_click(cx.listener(move |this, _, window, cx| {
                                                    this.action(
                                                        Action::EditorToggleNoteHeading(h_idx),
                                                        window,
                                                        cx,
                                                    );
                                                }))
                                        })
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(colors.muted)
                                                .child(chevron),
                                        )
                                        .child(
                                            div()
                                                .text_sm()
                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                .child(popout_windows::build_highlighted_styled_text(
                                                    &section.title,
                                                    highlight_bg,
                                                )),
                                        );
                                    if collapsed && can_fold {
                                        row = row.child(
                                            div()
                                                .ml_1()
                                                .px_1()
                                                .rounded_sm()
                                                .bg(colors.badge)
                                                .text_xs()
                                                .text_color(colors.muted)
                                                .child(format!(
                                                    "+{} {}",
                                                    section.hidden_line_count,
                                                    i18n::text("lines")
                                                )),
                                        );
                                    }
                                    preview = preview.child(row);
                                }
                                popout_windows::NotePreviewLine::CodeLine(code) => {
                                    preview = preview.child(
                                        div()
                                            .px_2()
                                            .py_0p5()
                                            .rounded_sm()
                                            .bg(colors.code)
                                            .text_xs()
                                            .child(code),
                                    );
                                }
                                popout_windows::NotePreviewLine::QuoteLine(quote) => {
                                    preview = preview.child(
                                        div()
                                            .pl_2()
                                            .border_l_2()
                                            .border_color(colors.focus)
                                            .text_sm()
                                            .text_color(colors.secondary)
                                            .child(popout_windows::build_highlighted_styled_text(
                                                &quote,
                                                highlight_bg,
                                            )),
                                    );
                                }
                                popout_windows::NotePreviewLine::ChecklistLine { checked, text } => {
                                    preview = preview.child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_1()
                                            .text_sm()
                                            .child(
                                                div()
                                                    .text_color(if checked {
                                                        colors.focus
                                                    } else {
                                                        colors.muted
                                                    })
                                                    .child(if checked { "☑" } else { "☐" }),
                                            )
                                            .child(popout_windows::build_highlighted_styled_text(
                                                &text,
                                                highlight_bg,
                                            )),
                                    );
                                }
                                popout_windows::NotePreviewLine::BulletLine(item) => {
                                    preview = preview.child(
                                        div()
                                            .flex()
                                            .items_start()
                                            .gap_1()
                                            .text_sm()
                                            .child(div().text_color(colors.muted).child("•"))
                                            .child(popout_windows::build_highlighted_styled_text(
                                                &item,
                                                highlight_bg,
                                            )),
                                    );
                                }
                                popout_windows::NotePreviewLine::ParagraphLine(text) => {
                                    preview = preview.child(
                                        div()
                                            .text_sm()
                                            .child(popout_windows::build_highlighted_styled_text(
                                                &text,
                                                highlight_bg,
                                            )),
                                    );
                                }
                                popout_windows::NotePreviewLine::Blank => {
                                    preview = preview.child(div().h(px(6.)));
                                }
                            }
                        }
                        preview.into_any_element()
                    } else {
                        editor.body.clone().into_any_element()
                    })
                    .when_some(editor.keyword.as_ref(), |view, keyword| view.child(i18n::text("Keyword")).child(keyword.clone()))
                    .when(editor.kind == EntryKind::Snippet, |view| {
                        view.child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(self.dynamic_button(
                                    "snippet-format-cycle",
                                    format!(
                                        "{}: {}",
                                        i18n::text("Format"),
                                        editor.snippet_format.as_str()
                                    ),
                                    Action::CycleSnippetFormat,
                                    cx,
                                )),
                        )
                    })
                    .when_some(editor.tags.as_ref(), |view, tags| view.child(i18n::text("Tags")).child(tags.clone()))
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(self.button("Save", Action::Save, cx))
                            .child(self.button("Cancel", Action::Cancel, cx)),
                    )
                    .child(
                        div()
                            .px_4()
                            .text_sm()
                            .text_color(colors.muted)
                            .child(format!(
                                "Ctrl+Enter · {}    Esc · {}",
                                i18n::text("Save"),
                                i18n::text("Cancel")
                            )),
                    ),
            );
        } else {
            content = content
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .px_4()
                        .py_3()
                        .border_b_1()
                        .border_color(colors.divider)
                        .child(div().flex_1().min_w_0().child(self.input.clone()))
                        .when(
                            self.subview.is_none()
                                && !self.emoji_picker
                                && self.editor.is_none()
                                && self.alias_editor.is_none()
                                && !self.input.read(cx).text().trim().is_empty(),
                            |row| {
                                row.child(
                                    div()
                                        .id("quick-ai-tab")
                                        .flex_shrink_0()
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .px_2()
                                        .py(px(2.))
                                        .rounded_md()
                                        .cursor_pointer()
                                        .bg(colors.surface)
                                        .border_1()
                                        .border_color(colors.border)
                                        .text_xs()
                                        .text_color(colors.muted)
                                        .hover(move |s| s.bg(colors.selected))
                                        .child(i18n::text("Ask AI"))
                                        .child("· Tab")
                                        .on_mouse_down(
                                            gpui::MouseButton::Left,
                                            cx.listener(|this, _, window, cx| {
                                                let query = this.input.read(cx).text().to_owned();
                                                if !query.trim().is_empty() {
                                                    this.open_local_ai_with_query(&query, window, cx);
                                                    cx.notify();
                                                }
                                            }),
                                        ),
                                )
                            },
                        ),
                )
                .when(!self.emoji_picker && self.subview.is_none(), |content| content.child(
                    div()
                        .flex()
                        .gap_2()
                        .px_4()
                        .py_2()
                        .text_sm()
                        .child(self.button("Quicklink", Action::Link, cx))
                        .child(self.button("Snippet", Action::Snippet, cx))
                        .child(self.button("Note", Action::Note, cx))
                        .child(self.button("Refresh", Action::Refresh, cx)),
                ))
                .when(matches!(self.subview, Some(SubView::TileAppWindows)), |content| {
                    let active_desktops =
                        xcast_core::window_layouts::usable_active_desktops(&self.desktop_cache);
                    let app_label = self
                        .tile_picker
                        .target_app
                        .as_ref()
                        .and_then(|target| {
                            self.tile_picker
                                .app_groups
                                .iter()
                                .find(|g| g.to_app_match() == *target)
                                .map(|g| {
                                    format!(
                                        "{} ({}/{})",
                                        g.display_name,
                                        g.on_target_display_count,
                                        g.total_window_count
                                    )
                                })
                        })
                        .unwrap_or_else(|| i18n::text("Active Application"));
                    let display_label = self
                        .tile_picker
                        .target_desktop_id
                        .as_deref()
                        .and_then(|tid| {
                            active_desktops
                                .iter()
                                .enumerate()
                                .find(|(_, d)| d.id == tid)
                                .map(|(idx, d)| {
                                    xcast_launcher::window_tiling::format_display_label(
                                        d,
                                        idx,
                                        active_desktops.len(),
                                    )
                                })
                        })
                        .unwrap_or_else(|| i18n::text("Active Display"));
                    let scope_label = match self.tile_picker.scope {
                        xcast_core::window_layouts::TileScope::ActiveDisplay => {
                            i18n::text("Current Display")
                        }
                        xcast_core::window_layouts::TileScope::AllDisplays => {
                            i18n::text("All Displays")
                        }
                    };
                    content.child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .px_4()
                            .py_2()
                            .text_xs()
                            .border_b_1()
                            .border_color(colors.divider)
                            .child(self.dynamic_button(
                                "tile-chip-app",
                                format!("{}: {app_label}", i18n::text("App")),
                                Action::WindowTileCycleApp,
                                cx,
                            ))
                            .child(self.dynamic_button(
                                "tile-chip-display",
                                display_label,
                                Action::WindowTileCycleDisplay,
                                cx,
                            ))
                            .child(self.dynamic_button(
                                "tile-chip-scope",
                                format!("{}: {scope_label}", i18n::text("Scope")),
                                Action::WindowTileToggleScope,
                                cx,
                            )),
                    )
                })
                .when(matches!(self.subview, Some(SubView::PositionWindow)), |content| {
                    let active_desktops =
                        xcast_core::window_layouts::usable_active_desktops(&self.desktop_cache);
                    let win_label = self
                        .position_picker
                        .target_window_id
                        .as_deref()
                        .and_then(|id| self.window_all_cache.iter().find(|w| w.id == id))
                        .or_else(|| self.window_all_cache.iter().find(|w| w.active))
                        .map(|w| {
                            let title: String = w.title.chars().take(24).collect();
                            if title.is_empty() {
                                w.app_name.clone()
                            } else {
                                format!("{} — {title}", w.app_name)
                            }
                        })
                        .unwrap_or_else(|| i18n::text("Active Window"));
                    let display_label = self
                        .position_picker
                        .target_desktop_id
                        .as_deref()
                        .and_then(|tid| {
                            active_desktops
                                .iter()
                                .enumerate()
                                .find(|(_, d)| d.id == tid)
                                .map(|(idx, d)| {
                                    xcast_launcher::window_tiling::format_display_label(
                                        d,
                                        idx,
                                        active_desktops.len(),
                                    )
                                })
                        })
                        .unwrap_or_else(|| i18n::text("Active Display"));
                    let family_label = self
                        .position_picker
                        .family_index
                        .checked_sub(1)
                        .and_then(|i| {
                            xcast_launcher::window_tiling::GRID_POSITION_FAMILIES.get(i)
                        })
                        .map(|layout| layout.title())
                        .unwrap_or_else(|| i18n::text("All Grids"));
                    content.child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .px_4()
                            .py_2()
                            .text_xs()
                            .border_b_1()
                            .border_color(colors.divider)
                            .child(self.dynamic_button(
                                "pos-chip-window",
                                format!("{}: {win_label}", i18n::text("Window")),
                                Action::WindowPositionCycleWindow,
                                cx,
                            ))
                            .child(self.dynamic_button(
                                "pos-chip-display",
                                display_label,
                                Action::WindowPositionCycleDisplay,
                                cx,
                            ))
                            .child(self.dynamic_button(
                                "pos-chip-family",
                                format!("{}: {family_label}", i18n::text("Grid")),
                                Action::WindowPositionCycleFamily,
                                cx,
                            )),
                    )
                });
            if self.emoji_picker {
                let columns = self.emoji_preferences.grid_columns as usize;
                let sections = self.emoji_ai_showing && self.emoji_variant_source.is_none();
                let local_count = self.emoji_local_count;
                let local_rows = local_count.div_ceil(columns);
                let local_header = usize::from(local_count > 0);
                let rows = if sections { local_header + local_rows + 1 + (self.emoji_navigation_len() - local_count).div_ceil(columns) } else { self.results.len().div_ceil(columns) };
                content = content.child(uniform_list("emoji-grid", rows,
                    cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                        let colors = theme::palette(cx);
                        range.map(|row| {
                            if sections && ((local_header > 0 && row == 0) || row == local_header + local_rows) {
                                let label = if local_header > 0 && row == 0 { format!("{} {}", i18n::text("Results"), local_count) }
                                    else if this.emoji_ai.loading() { format!("{} · {}", i18n::text("AI Results"), i18n::text("Finding AI suggestions…")) }
                                    else if let Some(error) = this.emoji_ai.error() { format!("{} · {}: {error}", i18n::text("AI Results"), i18n::text("AI suggestions unavailable")) }
                                    else if this.results.len() == local_count { format!("{} · {}", i18n::text("AI Results"), i18n::text("No AI suggestions")) }
                                    else { format!("{} {}", i18n::text("AI Results"), this.results.len() - local_count) };
                                return div().id(row).w_full().h(px(64.)).px_4().flex().items_center().text_sm().text_color(colors.muted).child(label);
                            }
                            let start = if !sections { row * columns } else if row < local_header + local_rows { (row - local_header) * columns } else { local_count + (row - local_header - local_rows - 1) * columns };
                            let end = if sections && row < local_header + local_rows { local_count } else { this.results.len() };
                            let mut line = div().id(row).w_full().h(px(64.)).flex();
                            for column in 0..columns {
                                let index = start + column;
                                if let Some(entry) = this.results.get(index).filter(|_| index < end) {
                                    let selected = index == this.selected;
                                    let pinned = this.emoji_preferences.favorites.contains(&entry.target);
                                    line = line.child(div().id(index).relative().flex_1().min_w_0().h_full().flex().items_center().justify_center()
                                        .text_2xl().cursor_pointer().bg(if selected { colors.selected } else { colors.background })
                                        .hover(move |style| style.bg(colors.surface))
                                        .child(entry.target.clone())
                                        .when(pinned, |cell| cell.child(div().absolute().top(px(2.)).right(px(4.)).text_sm().child("★")))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.selected = index;
                                            this.run_selected(window, cx);
                                        })));
                                } else if this.emoji_loading_tile() && row > local_header + local_rows && index == this.results.len() {
                                    line = line.child(div().id(index).flex_1().min_w_0().h_full().flex().items_center().justify_center()
                                        .text_2xl().text_color(colors.muted)
                                        .bg(if index == this.selected { colors.selected } else { colors.background })
                                        .child("…"));
                                } else {
                                    line = line.child(div().flex_1().min_w_0());
                                }
                            }
                            line
                        }).collect::<Vec<_>>()
                    })).w_full().flex_1().min_h_0().track_scroll(self.scroll.clone()));
                if let Some(entry) = self.results.get(self.selected) {
                    content = content.child(div().flex().items_center().justify_between().gap_2().px_4().py_2().text_sm()
                        .child(div().flex_1().min_w_0().truncate().child(format!("{} · {}", entry.title, entry.subtitle)))
                        .when(self.emoji_variant_source.is_none(), |row| row.child(self.button("Edit Custom Keywords", Action::EmojiKeywords, cx))));
                }
            } else {
            let list_el = uniform_list(
                "results",
                self.results.len(),
                cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                        let colors = theme::palette(cx);
                        range
                            .map(|index| {
                                let entry = &this.results[index];
                                let selected = this.selected == index;
                                let favorite = this
                                    .usage
                                    .get(&entry.id)
                                    .is_some_and(|usage| usage.favorite);
                                let note_record = this.root_notes_cache.get(&entry.id);
                                let symbol = if this.emoji_picker {
                                    entry.target.clone()
                                } else if favorite || note_record.is_some_and(|n| n.pinned) {
                                    "★".into()
                                } else {
                                    entry
                                        .title
                                        .chars()
                                        .next()
                                        .unwrap_or('X')
                                        .to_uppercase()
                                        .to_string()
                                };
                                let subtitle_text = if this.emoji_picker || this.subview.is_some() {
                                    entry.subtitle.clone()
                                } else {
                                    format_root_subtitle_with_checklist(
                                        entry,
                                        this.root_tags_cache.get(&entry.id).map(Vec::as_slice).unwrap_or(&[]),
                                        note_record,
                                        this.root_note_checklists.get(&entry.id).copied(),
                                    )
                                };
                                if this.subview.is_none()
                                    && !this.emoji_picker
                                    && entry.kind == EntryKind::Calculator
                                {
                                    let expression = {
                                        let q = this.input.read(cx).text();
                                        let q = q.trim().trim_start_matches('=').trim();
                                        if q.is_empty() {
                                            entry.subtitle.clone()
                                        } else {
                                            q.to_owned()
                                        }
                                    };
                                    let result_value = i18n::entry_title(entry);
                                    div()
                                        .id(index)
                                        .w_full()
                                        .h(px(64.))
                                        .px_4()
                                        .py_1()
                                        .flex()
                                        .items_center()
                                        .cursor_pointer()
                                        .bg(if selected {
                                            colors.selected
                                        } else {
                                            colors.background
                                        })
                                        .hover(move |style| style.bg(colors.surface))
                                        .child(
                                            div()
                                                .w_full()
                                                .h_full()
                                                .rounded_md()
                                                .border_1()
                                                .border_color(if selected {
                                                    colors.focus
                                                } else {
                                                    colors.border
                                                })
                                                .bg(colors.card)
                                                .flex()
                                                .items_center()
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .h_full()
                                                        .px_3()
                                                        .flex()
                                                        .flex_col()
                                                        .justify_center()
                                                        .child(
                                                            div()
                                                                .text_xs()
                                                                .text_color(colors.muted)
                                                                .child(i18n::text("Expression")),
                                                        )
                                                        .child(
                                                            div()
                                                                .text_base()
                                                                .text_color(colors.text)
                                                                .truncate()
                                                                .child(expression),
                                                        ),
                                                )
                                                .child(div().w(px(1.)).h_full().bg(colors.border))
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .h_full()
                                                        .px_3()
                                                        .flex()
                                                        .flex_col()
                                                        .justify_center()
                                                        .child(
                                                            div()
                                                                .text_xs()
                                                                .text_color(colors.muted)
                                                                .child(i18n::text("Result")),
                                                        )
                                                        .child(
                                                            div()
                                                                .text_base()
                                                                .text_color(colors.text)
                                                                .truncate()
                                                                .child(result_value),
                                                        ),
                                                ),
                                        )
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.selected = index;
                                            this.run_selected(window, cx);
                                        }))
                                } else {
                                    div()
                                        .id(index)
                                        .w_full()
                                        .h(px(64.))
                                        .px_4()
                                        .flex()
                                        .items_center()
                                        .gap_3()
                                        .cursor_pointer()
                                        .bg(if selected {
                                            colors.selected
                                        } else {
                                            colors.background
                                        })
                                        .hover(move |style| style.bg(colors.surface))
                                        .child(
                                            if let Some(Some(path)) = this.entry_icons.get(&entry.id) {
                                                let fallback = symbol.clone();
                                                img(path.clone())
                                                    .size_8()
                                                    .rounded_md()
                                                    .with_fallback(move || {
                                                        application_marker(fallback.clone(), colors)
                                                            .into_any()
                                                    })
                                                    .into_any()
                                            } else {
                                                application_marker(symbol, colors).into_any()
                                            },
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .flex()
                                                .flex_col()
                                                .child(
                                                    div()
                                                        .flex()
                                                        .items_center()
                                                        .gap_2()
                                                        .child(
                                                            div()
                                                                .flex_1()
                                                                .min_w_0()
                                                                .truncate()
                                                                .child(i18n::entry_title(entry)),
                                                        )
                                                        .when_some(
                                                            matches!(
                                                                this.subview,
                                                                Some(SubView::ClipboardHistory { .. })
                                                            )
                                                            .then(|| {
                                                                this.clipboard_file_status
                                                                    .get(&entry.target)
                                                                    .copied()
                                                                    .and_then(clipboard_file_badge_label)
                                                            })
                                                            .flatten(),
                                                            |row, badge| {
                                                                row.child(
                                                                    div()
                                                                        .flex_shrink_0()
                                                                        .px_1p5()
                                                                        .py_0p5()
                                                                        .rounded_sm()
                                                                        .bg(colors.badge)
                                                                        .border_1()
                                                                        .border_color(colors.danger)
                                                                        .text_xs()
                                                                        .text_color(colors.danger)
                                                                        .child(badge),
                                                                )
                                                            },
                                                        ),
                                                )
                                                .child(
                                                    div()
                                                        .text_sm()
                                                        .text_color(colors.muted)
                                                        .truncate()
                                                        .child(subtitle_text),
                                                ),
                                        )
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.selected = index;
                                            this.pending_force_kill_pid = None;
                                            this.sync_selected_file_preview();
                                            this.sync_selected_clipboard_preview();
                                            this.run_selected(window, cx);
                                        }))
                                }
                            })
                            .collect::<Vec<_>>()
                    }),
                )
                .flex_1()
                .min_h_0()
                .min_w_0()
                .track_scroll(self.scroll.clone());
            let side_preview = self.render_subview_preview_pane(colors);
            content = content.child(if let Some(preview_pane) = side_preview {
                div()
                    .w_full()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(list_el.h_full())
                    .child(preview_pane)
                    .into_any_element()
            } else {
                list_el.w_full().into_any_element()
            });
            }
            if self.results.is_empty() && !(self.emoji_picker && self.emoji_ai_showing) {
                let message = if self.emoji_picker && self.emoji_ai_showing && self.emoji_ai.loading() {
                    i18n::text("Finding AI suggestions…")
                } else if self.emoji_picker && self.emoji_ai_showing {
                    self.emoji_ai.error().map(|error| format!("{}: {error}", i18n::text("AI suggestions unavailable")))
                        .unwrap_or_else(|| i18n::text("No AI suggestions"))
                } else if self.scanning { i18n::text("Scanning applications") }
                else { i18n::text("No results") };
                content = content.child(div().p_4().text_color(colors.muted).child(message));
            }
            if self.emoji_picker && self.results.get(self.selected).is_some() {
                content = content.child(div().flex().gap_2().px_4().py_2().text_sm()
                    .child(self.button("Copy Unicode", Action::EmojiCopyUnicode, cx))
                    .child(self.button("Copy All Emojis from Section", Action::EmojiCopySection, cx))
                    .child(self.button("Save as Snippet", Action::EmojiSaveSnippet, cx)));
            }
            if self.emoji_picker && self.emoji_variant_source.is_none() {
                content = content.child(div().flex().gap_2().px_4().py_1().text_sm()
                    .child(self.button(if self.emoji_preferences.ai_results { "Disable AI Suggestions" } else { "Enable AI Suggestions" }, Action::EmojiAiToggle, cx))
                    .child(self.button(if self.emoji_preferences.save_ai_keywords { "Stop Saving AI Keywords" } else { "Save AI Keywords" }, Action::EmojiAiSaveToggle, cx)));
                content = content.child(div().px_4().text_xs().text_color(colors.muted).child(i18n::text("AI suggestions send your search to your configured AI provider. Tab generates new suggestions.")));
                let selected = self.results.get(self.selected);
                let pinned = selected.is_some_and(|entry| self.emoji_preferences.favorites.contains(&entry.target));
                let supports_tone = selected.is_some_and(|entry| xcast_core::emoji_symbols::variants(&entry.target).len() > 1);
                content = content.child(div().flex().gap_2().px_4().py_2().text_sm()
                    .child(self.button("Previous Category", Action::EmojiCategoryPrevious, cx))
                    .child(div().py_2().child(format!("{}: {}", i18n::text("Category"), self.emoji_category.as_deref().map(str::to_owned).unwrap_or_else(|| i18n::text("All Categories")))))
                    .child(self.button("Next Category", Action::EmojiCategoryNext, cx)));
                content = content.child(div().flex().gap_2().px_4().py_2().text_sm()
                    .child(self.button("Decrease Columns", Action::EmojiColumnsDecrease, cx))
                    .child(div().py_2().child(format!("{}: {}", i18n::text("Grid Columns"), self.emoji_preferences.grid_columns)))
                    .child(self.button("Increase Columns", Action::EmojiColumnsIncrease, cx))
                    .child(self.button("Reset Columns", Action::EmojiColumnsReset, cx)));
                content = content.child(div().flex().flex_wrap().items_center().gap_2().px_4().py_2().text_sm()
                    .child(self.button(if pinned { "Unpin" } else { "Pin" }, Action::EmojiPin, cx))
                    .when(supports_tone, |row| row.child(self.button("Copy with Skin Tone", Action::EmojiVariants, cx)))
                    .child(self.button("Default Skin Tone", Action::EmojiDefaultTone, cx))
                    .child(div().py_2().child(i18n::text(emoji_tone_name(self.emoji_preferences.default_skin_tone))))
                    .child(div().ml_auto().flex().items_center().gap_2()
                        .child(self.button("Actions", Action::ToggleActionPanel, cx))
                        .child(div().py_2().text_color(colors.muted).child("Ctrl+K"))));
            }
            match &self.subview {
                Some(SubView::CalculatorHistory) => {
                    let selected_pinned = self
                        .results
                        .get(self.selected)
                        .is_some_and(|entry| self.calculator_pinned_ids.contains(&entry.id));
                    content = content.child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .px_4()
                            .py_2()
                            .text_sm()
                            .border_t_1()
                            .border_color(colors.divider)
                            .child(self.button("Copy Equation", Action::CalculatorCopyEquation, cx))
                            .child(self.button(
                                if selected_pinned {
                                    "Unpin Calculation"
                                } else {
                                    "Pin Calculation"
                                },
                                Action::CalculatorPin,
                                cx,
                            ))
                            .child(self.button("Delete Calculation", Action::Delete, cx))
                            .child(self.button("Delete Unpinned", Action::CalculatorDeleteUnpinned, cx))
                            .child(self.button("Clear Calculator History", Action::ClearCalculatorHistory, cx))
                            .child(div().ml_auto().flex().items_center().gap_2()
                                .child(self.button("Actions", Action::ToggleActionPanel, cx))
                                .child(div().py_2().text_color(colors.muted).child("Ctrl+K"))),
                    );
                }
                Some(SubView::ClipboardHistory { filter }) => {
                    content = content.child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .px_4()
                            .py_2()
                            .text_sm()
                            .border_t_1()
                            .border_color(colors.divider)
                            .child(self.button(
                                if self.clipboard_capture_enabled {
                                    "Pause Clipboard History"
                                } else {
                                    "Enable Clipboard History"
                                },
                                Action::ClipboardToggleCapture,
                                cx,
                            ))
                            .child(self.button("Capture Clipboard", Action::ClipboardCaptureCurrent, cx))
                            .child(self.dynamic_button(
                                "clipboard-cycle-filter",
                                format!("{}: {}", i18n::text("Filter"), clipboard_filter_label(*filter)),
                                Action::ClipboardCycleFilter,
                                cx,
                            ))
                            .child(self.button("Pin / Unpin", Action::ClipboardPin, cx))
                            .child(self.button("Queue / Unqueue", Action::ClipboardQueueToggle, cx))
                            .when(!self.clipboard_queue.is_empty(), |row| {
                                row.child(self.dynamic_button(
                                    "clipboard-next-queued",
                                    format!("{} ({})", i18n::text("Copy Next Queued"), self.clipboard_queue.len()),
                                    Action::ClipboardCopyNextQueued,
                                    cx,
                                ))
                                .child(self.button("Clear Paste Queue", Action::ClipboardClearQueue, cx))
                            })
                            .child(self.button("Delete Unpinned Items", Action::ClipboardClearUnpinned, cx))
                            .child(div().ml_auto().flex().items_center().gap_2()
                                .child(self.button("Actions", Action::ToggleActionPanel, cx))
                                .child(div().py_2().text_color(colors.muted).child("Ctrl+K"))),
                    );
                }
                Some(SubView::FileSearch) => {
                    let selected_is_dir = self
                        .file_search_results
                        .get(self.selected)
                        .is_some_and(|f| f.is_dir);
                    content = content.child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .px_4()
                            .py_2()
                            .text_sm()
                            .border_t_1()
                            .border_color(colors.divider)
                            .child(self.button("Open", Action::FileOpen, cx))
                            .child(self.button("Reveal in File Manager", Action::FileReveal, cx))
                            .child(self.button("Copy Path", Action::FileCopyPath, cx))
                            .when(selected_is_dir, |row| {
                                row.child(self.button("Browse Folder", Action::FileBrowseFolder, cx))
                            })
                            .when(self.file_browse_dir.is_some(), |row| {
                                row.child(self.button("Parent Folder", Action::FileParentFolder, cx))
                            })
                            .child(self.dynamic_button(
                                "file-cycle-sort",
                                format!("{}: {}", i18n::text("Sort"), i18n::text(self.file_sort.label())),
                                Action::FileCycleSort,
                                cx,
                            ))
                            .child(div().ml_auto().flex().items_center().gap_2()
                                .child(self.button("Actions", Action::ToggleActionPanel, cx))
                                .child(div().py_2().text_color(colors.muted).child("Ctrl+K"))),
                    );
                }
                Some(SubView::Processes) => {
                    content = content.child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .px_4()
                            .py_2()
                            .text_sm()
                            .border_t_1()
                            .border_color(colors.divider)
                            .child(self.button("Quit Process", Action::ProcessQuit, cx))
                            .child(self.button(
                                if self.pending_force_kill_pid.is_some() {
                                    "Confirm Force Kill"
                                } else {
                                    "Force Kill"
                                },
                                Action::ProcessForceQuit,
                                cx,
                            ))
                            .child(self.button("Refresh Processes", Action::ProcessRefresh, cx))
                            .child(div().ml_auto().flex().items_center().gap_2()
                                .child(self.button("Actions", Action::ToggleActionPanel, cx))
                                .child(div().py_2().text_color(colors.muted).child("Ctrl+K"))),
                    );
                }
                Some(SubView::Games) => {
                    content = content.child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .px_4()
                            .py_2()
                            .text_sm()
                            .border_t_1()
                            .border_color(colors.divider)
                            .child(self.button("Launch Game", Action::GameLaunch, cx))
                            .child(self.button("Reveal Install Folder", Action::GameReveal, cx))
                            .child(self.button("Refresh Game Library", Action::GameRefresh, cx))
                            .child(div().ml_auto().flex().items_center().gap_2()
                                .child(self.button("Actions", Action::ToggleActionPanel, cx))
                                .child(div().py_2().text_color(colors.muted).child("Ctrl+K"))),
                    );
                }
                Some(SubView::QuicklinkLibrary) => {
                    content = content.child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .px_4()
                            .py_2()
                            .text_sm()
                            .border_t_1()
                            .border_color(colors.divider)
                            .child(self.button("Install Quicklink Preset", Action::QuicklinkInstallPreset, cx))
                            .child(div().ml_auto().flex().items_center().gap_2()
                                .child(self.button("Actions", Action::ToggleActionPanel, cx))
                                .child(div().py_2().text_color(colors.muted).child("Ctrl+K"))),
                    );
                }
                Some(SubView::WindowSwitcher) => {
                    let has_window = self.window_cache.get(self.selected).is_some();
                    content = content.child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .px_4()
                            .py_2()
                            .text_sm()
                            .border_t_1()
                            .border_color(colors.divider)
                            .child(self.button("Focus Window", Action::WindowFocus, cx))
                            .when(has_window, |row| {
                                row.child(self.button(
                                    "Position on Grid…",
                                    Action::WindowPositionOnGrid,
                                    cx,
                                ))
                                .child(self.button(
                                    "Tile All App Windows…",
                                    Action::WindowTileApp,
                                    cx,
                                ))
                            })
                            .child(self.button("Restore Last Window", Action::WindowRestore, cx))
                            .when(self.window_undo.batch_count() > 0, |row| {
                                row.child(self.button(
                                    "Restore Last Tiled Windows",
                                    Action::WindowRestoreBatch,
                                    cx,
                                ))
                            })
                            .child(div().ml_auto().flex().items_center().gap_2()
                                .child(self.button("Actions", Action::ToggleActionPanel, cx))
                                .child(div().py_2().text_color(colors.muted).child("Ctrl+K"))),
                    );
                }
                Some(SubView::TileAppWindows) => {
                    content = content.child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .px_4()
                            .py_2()
                            .text_sm()
                            .border_t_1()
                            .border_color(colors.divider)
                            .child(self.button("Tile Windows", Action::WindowTileApply, cx))
                            .child(self.button("Switch Application", Action::WindowTileCycleApp, cx))
                            .child(self.button("Switch Display", Action::WindowTileCycleDisplay, cx))
                            .child(self.button(
                                "Toggle Display Scope",
                                Action::WindowTileToggleScope,
                                cx,
                            ))
                            .child(self.button(
                                "Move Tiled Windows to Next Display",
                                Action::WindowMoveTiledNextDisplay,
                                cx,
                            ))
                            .when(self.window_undo.batch_count() > 0, |row| {
                                row.child(self.button(
                                    "Restore Last Tiled Windows",
                                    Action::WindowRestoreBatch,
                                    cx,
                                ))
                            })
                            .child(div().ml_auto().flex().items_center().gap_2()
                                .child(self.button("Actions", Action::ToggleActionPanel, cx))
                                .child(div().py_2().text_color(colors.muted).child("Ctrl+K"))),
                    );
                }
                Some(SubView::PositionWindow) => {
                    content = content.child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .px_4()
                            .py_2()
                            .text_sm()
                            .border_t_1()
                            .border_color(colors.divider)
                            .child(self.button("Position Window", Action::WindowPositionApply, cx))
                            .child(self.button(
                                "Switch Window",
                                Action::WindowPositionCycleWindow,
                                cx,
                            ))
                            .child(self.button(
                                "Switch Display",
                                Action::WindowPositionCycleDisplay,
                                cx,
                            ))
                            .child(self.button(
                                "Cycle Grid Family",
                                Action::WindowPositionCycleFamily,
                                cx,
                            ))
                            .child(self.button("Restore Last Window", Action::WindowRestore, cx))
                            .child(div().ml_auto().flex().items_center().gap_2()
                                .child(self.button("Actions", Action::ToggleActionPanel, cx))
                                .child(div().py_2().text_color(colors.muted).child("Ctrl+K"))),
                    );
                }
                Some(SubView::WindowLayouts) => {
                    content = content.child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .px_4()
                            .py_2()
                            .text_sm()
                            .border_t_1()
                            .border_color(colors.divider)
                            .child(self.button("Capture Current Layout", Action::WindowCaptureLayout, cx))
                            .child(self.button("Apply Layout", Action::WindowApplyLayout, cx))
                            .child(self.button("Delete Layout", Action::WindowDeleteLayout, cx))
                            .child(div().ml_auto().flex().items_center().gap_2()
                                .child(self.button("Actions", Action::ToggleActionPanel, cx))
                                .child(div().py_2().text_color(colors.muted).child("Ctrl+K"))),
                    );
                }
                Some(SubView::Scripts) => {
                    content = content.child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .px_4()
                            .py_2()
                            .text_sm()
                            .border_t_1()
                            .border_color(colors.divider)
                            .child(self.button("Register Folder", Action::ScriptRegisterFolder, cx))
                            .child(self.button("Rescan", Action::ScriptRescanFolders, cx))
                            .when(self.script_running, |row| {
                                row.child(self.button("Cancel Run", Action::ScriptCancelRun, cx))
                            })
                            .when(self.script_output.is_some(), |row| {
                                row.child(self.button("Copy Output", Action::ScriptCopyOutput, cx))
                                    .child(self.button("Dismiss Output", Action::ScriptDismissOutput, cx))
                            })
                            .child(div().ml_auto().flex().items_center().gap_2()
                                .child(self.button("Actions", Action::ToggleActionPanel, cx))
                                .child(div().py_2().text_color(colors.muted).child("Ctrl+K"))),
                    );
                }
                Some(SubView::CloudHostedAi) => {
                    let active_model = self
                        .cloud_hosted_ai_selected_model
                        .as_deref()
                        .or_else(|| self.cloud_hosted_ai_models.first().map(String::as_str))
                        .unwrap_or("default");
                    let mut panel = div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .px_4()
                        .py_2()
                        .text_sm()
                        .border_t_1()
                        .border_color(colors.divider);
                    if let Some((model, reply)) = &self.cloud_hosted_ai_reply {
                        panel = panel.child(
                            div()
                                .id("hosted-ai-reply")
                                .max_h(px(140.))
                                .overflow_y_scroll()
                                .p_2()
                                .rounded_md()
                                .bg(colors.card)
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(colors.muted)
                                        .child(format!("Hosted Team AI Reply ({model})")),
                                )
                                .child(reply.clone()),
                        );
                    }
                    panel = panel
                        .child(self.cloud_hosted_ai_prompt.clone())
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap_2()
                                .child(self.button("Send Prompt", Action::CloudHostedAiSendPrompt, cx))
                                .child(self.button("Switch Team", Action::CloudHostedAiCycleTeam, cx))
                                .child(self.dynamic_button(
                                    "hosted-ai-cycle-model",
                                    format!("Model: {active_model}"),
                                    Action::CloudHostedAiCycleModel,
                                    cx,
                                ))
                                .child(self.button("Refresh", Action::CloudHostedAiRefresh, cx))
                                .when(self.cloud_hosted_ai_reply.is_some(), |row| {
                                    row.child(self.button(
                                        "Copy Reply",
                                        Action::CloudHostedAiCopyReply,
                                        cx,
                                    ))
                                })
                                .child(
                                    div()
                                        .ml_auto()
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .child(self.button("Actions", Action::ToggleActionPanel, cx))
                                        .child(div().py_2().text_color(colors.muted).child("Ctrl+K")),
                                ),
                        );
                    content = content.child(panel);
                }
                Some(SubView::ExtensionStore) => {
                    let sig_text = match &self.store_index {
                        Some(idx) if idx.signature_verified => "Catalog signature verified",
                        Some(_) => "Catalog signature unverified (configure store_public_key to pin)",
                        None => "Catalog not yet loaded",
                    };
                    let safety_text = match (&self.store_safety, &self.store_safety_error) {
                        (Some(s), _) => format!(
                            "Safety rev {} ({} restriction(s))",
                            s.safety.revision,
                            s.safety.restrictions.len()
                        ),
                        (None, Some(err)) => format!("Safety unavailable: {err}"),
                        (None, None) => "Safety not yet loaded".to_owned(),
                    };
                    content = content.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .px_4()
                            .py_2()
                            .text_sm()
                            .border_t_1()
                            .border_color(colors.divider)
                            .child(
                                div()
                                    .p_2()
                                    .rounded_md()
                                    .bg(colors.card)
                                    .text_xs()
                                    .text_color(colors.muted)
                                    .child(
                                        "Untrusted Extension Boundary (Read-Only): Extensions are untrusted processes and are NOT OS-sandboxed; catalog signatures verify metadata only, not code safety. Windows/Linux local extension runtime execution (Node/Docker) is not yet enabled on xcast-launcher.",
                                    ),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(colors.muted)
                                    .child(format!("{sig_text} · {safety_text}")),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap_2()
                                    .child(self.button("Refresh Store", Action::StoreRefresh, cx))
                                    .child(self.button("Copy Digest", Action::StoreCopyDigest, cx))
                                    .child(self.button(
                                        "Server URL",
                                        Action::SyncCloudAccount,
                                        cx,
                                    ))
                                    .child(
                                        div()
                                            .ml_auto()
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .child(self.button(
                                                "Actions",
                                                Action::ToggleActionPanel,
                                                cx,
                                            ))
                                            .child(
                                                div()
                                                    .py_2()
                                                    .text_color(colors.muted)
                                                    .child("Ctrl+K"),
                                            ),
                                    ),
                            ),
                    );
                }
                Some(
                    SubView::Focus
                    | SubView::SystemCommands
                    | SubView::Preferences
                    | SubView::Themes
                    | SubView::TagBrowser { .. }
                    | SubView::AutoQuit
                    | SubView::FallbackCommands
                    | SubView::Region
                    | SubView::OnlineCalculator
                    | SubView::Extensions { .. }
                    | SubView::BackupSchedule
                    | SubView::Dictation
                    | SubView::CliProviders
                    | SubView::ImageGeneration
                    | SubView::SyncCategories
                    | SubView::EnterprisePolicy
                    | SubView::CloudSessions
                    | SubView::CloudTeam
                    | SubView::CloudAuditLogs
                    | SubView::CloudEnterpriseAdmin,
                ) => {
                    content = content.child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .px_4()
                            .py_2()
                            .text_sm()
                            .border_t_1()
                            .border_color(colors.divider)
                            .when(matches!(self.subview, Some(SubView::TagBrowser { selected_tag: Some(_) })), |row| {
                                row.child(self.button("All Tags", Action::TagBack, cx))
                            })
                            .when(matches!(self.subview, Some(SubView::Extensions { selected_extension: Some(_) })), |row| {
                                row.child(self.button("All Extensions", Action::ExtensionBack, cx))
                            })
                            .when(matches!(self.subview, Some(SubView::Extensions { .. })), |row| {
                                row.child(self.button("Toggle Extension", Action::ExtensionToggleAll, cx))
                            })
                            .when(matches!(self.subview, Some(SubView::FallbackCommands)), |row| {
                                row.child(self.button("Add Custom Fallback", Action::FallbackAddCustom, cx))
                            })
                            .when(matches!(self.subview, Some(SubView::Region)), |row| {
                                row.child(self.button("Use System Default", Action::RegionReset, cx))
                            })
                            .when(matches!(self.subview, Some(SubView::Themes)), |row| {
                                row.child(self.button("Reset Custom Theme", Action::ThemeReset, cx))
                            })
                            .child(div().ml_auto().flex().items_center().gap_2()
                                .child(self.button("Actions", Action::ToggleActionPanel, cx))
                                .child(shortcut_badges("Ctrl+K", colors))),
                    );
                }
                None if !self.emoji_picker => {
                    let selected_entry = self.results.get(self.selected);
                    let primary_label = if selected_entry
                        .is_some_and(|entry| entry.id.starts_with("xcast:fallback:"))
                    {
                        "Open in Browser"
                    } else {
                        match selected_entry.map(|entry| entry.kind) {
                            Some(EntryKind::Calculator) => "Copy Result",
                            Some(EntryKind::Snippet) => "Copy Snippet",
                            Some(EntryKind::Note) => "Edit Note",
                            Some(EntryKind::Command | EntryKind::ScriptCommand) => "Run Command",
                            _ => "Open",
                        }
                    };
                    let has_selection = !self.results.is_empty();
                    content = content.child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .px_4()
                            .py_2()
                            .text_sm()
                            .border_t_1()
                            .border_color(colors.divider)
                            .child(
                                div()
                                    .id("launcher-preferences-pill")
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .px_2()
                                    .py_1()
                                    .rounded_md()
                                    .cursor_pointer()
                                    .hover(move |style| style.bg(colors.surface))
                                    .child(div().text_color(colors.muted).child("XCast"))
                                    .child(shortcut_badges("Ctrl+,", colors))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.action(Action::OpenPreferences, window, cx);
                                    })),
                            )
                            .child(
                                div()
                                    .ml_auto()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .when(has_selection, |row| {
                                        row.child(
                                            div()
                                                .id("launcher-primary-action")
                                                .flex()
                                                .items_center()
                                                .gap_2()
                                                .px_2()
                                                .py_1()
                                                .rounded_md()
                                                .cursor_pointer()
                                                .hover(move |style| style.bg(colors.surface))
                                                .child(i18n::text(primary_label))
                                                .child(shortcut_badges("Enter", colors))
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    this.run_selected(window, cx);
                                                })),
                                        )
                                        .child(div().w(px(1.)).h(px(16.)).bg(colors.divider))
                                    })
                                    .child(
                                        div()
                                            .id("launcher-actions-toggle")
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .px_2()
                                            .py_1()
                                            .rounded_md()
                                            .cursor_pointer()
                                            .hover(move |style| style.bg(colors.surface))
                                            .child(i18n::text("Actions"))
                                            .child(shortcut_badges("Ctrl+K", colors))
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.action(Action::ToggleActionPanel, window, cx);
                                            })),
                                    ),
                            ),
                    );
                }
                None => {}
            }
            if let Some(pending) = &self.pending_extension_disable {
                content = content.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .p_3()
                        .bg(colors.card)
                        .border_t_1()
                        .border_color(colors.danger)
                        .child(format!(
                            "{} {} ({} {})?",
                            i18n::text("Disable all commands in extension"),
                            pending.title,
                            pending.command_ids.len(),
                            i18n::text("commands")
                        ))
                        .child(self.button(
                            "Confirm Disable",
                            Action::ConfirmExtensionDisable,
                            cx,
                        ))
                        .child(self.button("Cancel", Action::Cancel, cx)),
                );
            }
            if let Some(spec) = &self.pending_system_command {
                content = content.child(
                    div()
                        .flex()
                        .gap_2()
                        .p_3()
                        .bg(colors.card)
                        .child(format!(
                            "{} {}?",
                            i18n::text("Confirm"),
                            i18n::text(spec.title)
                        ))
                        .child(self.button("Confirm", Action::ConfirmSystemCommand, cx))
                        .child(self.button("Cancel", Action::Cancel, cx)),
                );
            }
            if self.pending_delete.is_some() {
                content = content.child(
                    div()
                        .flex()
                        .gap_2()
                        .p_3()
                        .bg(colors.card)
                        .child(format!(
                            "{} {}",
                            i18n::text("Delete selected item?"),
                            self.pending_delete
                                .as_ref()
                                .map(|e| e.title.as_str())
                                .unwrap_or_default()
                        ))
                        .child(self.button("Confirm", Action::ConfirmDelete, cx))
                        .child(self.button("Cancel", Action::Cancel, cx)),
                );
            }
            if let Some((title, output, _mode)) = &self.script_output {
                content = content.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .p_3()
                        .mx_4()
                        .rounded_md()
                        .bg(colors.card)
                        .child(div().text_sm().child(format!("{}: {}", i18n::text("Script Output"), title)))
                        .child(div().text_xs().child(output.clone())),
                );
            }
        }
        if !self.status.is_empty() {
            content = content.child(div().px_4().py_2().text_sm().child(self.status.clone()));
        }
        if self.emoji_keyword_editor.is_none() { content = content.child(
            div()
                .px_4()
                .pb_2()
                .text_xs()
                .text_color(colors.muted)
                .child(if matches!(self.snippet_transfer, Some(SnippetTransfer::Importing(_) | SnippetTransfer::Exporting(_))) {
                    "Working…".to_string()
                } else if self.snippet_transfer.is_some() {
                    "Ctrl+Enter · Continue   Esc · Cancel".to_string()
                } else if self.snippet_arguments.is_some() {
                    format!("Tab / Shift+Tab   {} · {}   Esc · {}", if self.snippet_arguments.as_ref().is_some_and(|form| form.selection.is_some()) { "Ctrl+Enter" } else { "Enter" }, i18n::text(if self.snippet_arguments.as_ref().is_some_and(|form| form.entry.kind == EntryKind::Quicklink) { "Open" } else { "Copy" }), i18n::text("Cancel"))
                } else if self.emoji_picker {
                    format!("{}\n{}\n{} · {}   {} · {}", i18n::text("←→↑↓ · Select   Enter · Copy   Esc · Back   Ctrl+. · Pin/Unpin   Ctrl+Alt+←/→ · Category   Ctrl+-/+ · Columns   Ctrl+0 · Reset"), i18n::text("Ctrl+Alt+C · Skin Tone   Ctrl+Shift+T · Default Skin Tone"), if cfg!(target_os = "macos") { "Ctrl+Cmd+C" } else { "Ctrl+Shift+C" }, i18n::text("Copy All Emojis from Section"), if cfg!(target_os = "macos") { "Cmd+S" } else { "Ctrl+S" }, i18n::text("Save as Snippet"))
                } else if self.in_calculator_history() {
                    format!(
                        "↑↓ · {}   Enter · {}   Ctrl+D · {}   Ctrl+Shift+D · {}   Esc · {}",
                        i18n::text("Select"),
                        i18n::text("Copy Result"),
                        i18n::text("Delete"),
                        i18n::text("Clear"),
                        i18n::text("Back")
                    )
                } else if self.subview.is_some() {
                    format!(
                        "↑↓ · {}   Enter · {}   Ctrl+K · {}   Esc · {}",
                        i18n::text("Select"),
                        i18n::text("Open"),
                        i18n::text("Actions"),
                        i18n::text("Back")
                    )
                } else { format!(
                    "Ctrl+L/S/N · {} / {} / {}   ↑↓ · {}   Enter · {}",
                    i18n::text("Quicklink"),
                    i18n::text("Snippet"),
                    i18n::text("Note"),
                    i18n::text("Select"),
                    i18n::text("Open")
                ) }),
        ); }
        content = content.child(
            div()
                .px_4()
                .py_2()
                .text_sm()
                .text_color(colors.muted)
                .border_t_1()
                .border_color(colors.divider)
                .truncate()
                .child(format!(
                    "{} · {} · {}{}",
                    self.results.len(),
                    i18n::text(if self.scanning {
                        "Scanning applications"
                    } else {
                        "Local · No account required"
                    }),
                    self.hotkey_status,
                    if self.tray_status.active {
                        format!(" · {}", i18n::text("Tray"))
                    } else if !self.tray_status.note.is_empty() {
                        format!(" · {}", i18n::text(&self.tray_status.note))
                    } else {
                        String::new()
                    }
                )),
        );
        if self.action_panel_open {
            let items = self.current_panel_actions();
            let filtered =
                actions::filter_actions(&items, self.action_input.read(cx).text(), i18n::text);
            let panel_title = self
                .results
                .get(self.selected)
                .map(i18n::entry_title)
                .unwrap_or_else(|| i18n::text("Actions"));
            let mut list = div()
                .id("action-panel-scroll")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(&self.action_scroll)
                .flex()
                .flex_col();
            if filtered.is_empty() {
                list = list.child(
                    div()
                        .p_3()
                        .text_color(colors.muted)
                        .child(i18n::text("No matching actions")),
                );
            } else {
                let mut previous_section: Option<&'static str> = None;
                for index in filtered {
                    let item = items[index];
                    if !item.section.is_empty() && previous_section != Some(item.section) {
                        list = list.child(
                            div()
                                .px_2()
                                .pt_2()
                                .pb_1()
                                .text_xs()
                                .text_color(colors.muted)
                                .child(i18n::text(item.section)),
                        );
                        previous_section = Some(item.section);
                    }
                    let selected = index == self.action_selected;
                    let row_action = item.action;
                    list = list.child(
                        div()
                            .id(("launcher-action", index))
                            .px_2()
                            .h(px(34.))
                            .rounded_md()
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .bg(if selected {
                                colors.selected
                            } else {
                                colors.surface
                            })
                            .hover(move |style| style.bg(colors.selected))
                            .text_color(if item.destructive {
                                colors.danger
                            } else {
                                colors.text
                            })
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .truncate()
                                    .child(i18n::text(item.title)),
                            )
                            .when(!item.shortcut.is_empty(), |row| {
                                row.child(shortcut_badges(item.shortcut, colors).flex_shrink_0())
                            })
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(move |this, _, window, cx| {
                                    this.run_panel_action(row_action, window, cx);
                                }),
                            ),
                    );
                }
            }
            content = content.child(
                div()
                    .id("action-panel")
                    .absolute()
                    .right_4()
                    .bottom(px(56.))
                    .w(px(340.))
                    .max_w_full()
                    .max_h(px(340.))
                    .p_2()
                    .rounded_lg()
                    .border_1()
                    .border_color(colors.border)
                    .bg(colors.surface)
                    .shadow_lg()
                    .text_sm()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .occlude()
                    .on_mouse_down_out(cx.listener(
                        |this, event: &gpui::MouseDownEvent, window, cx| {
                            if event.position.y >= window.viewport_size().height - px(120.) {
                                return;
                            }
                            this.close_action_panel(window, cx);
                        },
                    ))
                    .child(
                        div()
                            .px_2()
                            .pb_1()
                            .text_xs()
                            .text_color(colors.muted)
                            .truncate()
                            .child(panel_title),
                    )
                    .child(list)
                    .child(
                        div()
                            .pt_1()
                            .border_t_1()
                            .border_color(colors.divider)
                            .child(self.action_input.clone()),
                    ),
            );
        }
        content
    }
}

fn next_argument_option<'a>(options: &'a [String], current: &str, forward: bool) -> &'a str {
    let unique: Vec<_> = options.iter().enumerate()
        .filter(|(index, option)| !options[..*index].contains(option))
        .map(|(_, option)| option.as_str()).collect();
    let index = unique.iter().position(|option| *option == current);
    let next = match (index, forward) {
        (Some(index), true) => (index + 1) % unique.len(),
        (Some(index), false) => (index + unique.len() - 1) % unique.len(),
        (None, true) => 0,
        (None, false) => unique.len() - 1,
    };
    unique[next]
}

fn emoji_entry(symbol: &xcast_core::emoji_symbols::EmojiSymbol, locale: xcast_core::emoji_symbols::EmojiLocale) -> Entry {
    Entry {
        id: format!("emoji:{}", symbol.value),
        kind: EntryKind::Command,
        title: if locale == xcast_core::emoji_symbols::EmojiLocale::English { symbol.name.clone() }
            else { xcast_core::emoji_symbols::localized_name(&symbol.value, locale).unwrap_or(&symbol.name).to_owned() },
        subtitle: symbol.category.clone(),
        target: symbol.value.clone(),
    }
}

fn emoji_variant_ai_keyword<'a>(query: Option<&'a str>, source: &str, copied: &str) -> Option<&'a str> {
    query.filter(|_| xcast_core::emoji_symbols::variants(source).iter().any(|symbol| symbol.value == copied))
}

fn should_show_emoji_ai(enabled: bool, composing: bool, query: &str, no_local: bool, showing: bool, alternatives: bool) -> bool {
    enabled && !composing && !query.trim().is_empty() && (no_local || showing || alternatives)
}

fn emoji_ai_entries(values: &[String], locale: xcast_core::emoji_symbols::EmojiLocale) -> Vec<Entry> {
    values.iter().filter_map(|value| xcast_core::emoji_symbols::entries().iter().find(|symbol| &symbol.value == value))
        .map(|symbol| emoji_entry(symbol, locale)).collect()
}

fn emoji_results(query: &str, preferences: &xcast_core::emoji_symbols::EmojiPreferences, category: Option<&str>, locale: xcast_core::emoji_symbols::EmojiLocale) -> Vec<Entry> {
    xcast_core::emoji_symbols::search_in_category_locale(query, usize::MAX, preferences, category, locale)
        .into_iter().map(|symbol| emoji_entry(symbol, locale)).collect()
}

fn grid_move(selected: usize, len: usize, columns: usize, key: &str) -> usize {
    if len == 0 { return 0; }
    let selected = selected.min(len - 1);
    match key {
        "left" if !selected.is_multiple_of(columns) => selected - 1,
        "right" if selected % columns + 1 < columns && selected + 1 < len => selected + 1,
        "up" if selected >= columns => selected - columns,
        "down" if selected / columns < (len - 1) / columns => (selected + columns).min(len - 1),
        _ => selected,
    }
}

fn emoji_grid_move(selected: usize, len: usize, local: usize, sections: bool, columns: usize, key: &str) -> usize {
    if key == "left" { return selected.saturating_sub(1).min(len.saturating_sub(1)); }
    if key == "right" { return selected.saturating_add(1).min(len.saturating_sub(1)); }
    if !sections || local == 0 || local >= len { return grid_move(selected, len, columns, key); }
    let selected = selected.min(len - 1);
    if selected < local {
        let next = grid_move(selected, local, columns, key);
        if key == "down" && next == selected { local + (selected % columns).min(len - local - 1) } else { next }
    } else {
        let index = selected - local;
        let next = grid_move(index, len - local, columns, key);
        if key == "up" && next == index { ((local - 1) / columns * columns + index % columns).min(local - 1) } else { local + next }
    }
}

fn emoji_scroll_index(selected: usize, local: usize, sections: bool, columns: usize) -> usize {
    if !sections { selected / columns }
    else if selected < local { 1 + selected / columns }
    else { usize::from(local > 0) + 1 + local.div_ceil(columns) + (selected - local) / columns }
}

fn emoji_ai_selection(results: &[Entry], local: usize, id: &str) -> Option<usize> {
    results.get(local..)?.iter().position(|entry| entry.id == id).map(|index| local + index)
}

fn emoji_source_selection(results: &[Entry], local: usize, sections: bool, source_ai: bool, id: Option<&str>) -> usize {
    let (start, end) = emoji_section_bounds(if source_ai { local } else { 0 }, results.len(), local, sections);
    (start + selection_after_refresh(&results[start..end], id, 0)).min(results.len().saturating_sub(1))
}

fn emoji_section_bounds(selected: usize, len: usize, local: usize, sections: bool) -> (usize, usize) {
    let local = local.min(len);
    if !sections { (0, len) } else if selected < local { (0, local) } else { (local, len) }
}

fn emoji_section_text(results: &[Entry]) -> String {
    results.iter().map(|entry| entry.target.as_str()).collect::<Vec<_>>().join(" ")
}

fn emoji_tone_name(tone: Option<xcast_core::emoji_symbols::SkinTone>) -> &'static str {
    use xcast_core::emoji_symbols::SkinTone;
    match tone {
        None => "Default",
        Some(SkinTone::Light) => "Light",
        Some(SkinTone::MediumLight) => "Medium-Light",
        Some(SkinTone::Medium) => "Medium",
        Some(SkinTone::MediumDark) => "Medium-Dark",
        Some(SkinTone::Dark) => "Dark",
    }
}

const BACKGROUND_SCAN_INTERVAL: Duration = Duration::from_secs(60);

fn input_observation_changed(
    last_query: &str,
    last_composing: bool,
    query: &str,
    composing: bool,
    emoji_picker: bool,
) -> bool {
    query != last_query || (emoji_picker && composing != last_composing)
}

fn should_apply_catalog_update(
    prev_entries: &[Entry],
    prev_icons: &HashMap<String, String>,
    next_entries: &[Entry],
    next_icons: &HashMap<String, String>,
) -> bool {
    prev_entries != next_entries || prev_icons != next_icons
}

fn resolve_scan_status(
    current: &str,
    last_warning: Option<&str>,
    warnings: &[String],
) -> (String, Option<String>) {
    if !warnings.is_empty() {
        let joined = warnings.join(" · ");
        (joined.clone(), Some(joined))
    } else if last_warning.is_some_and(|prev| current == prev) {
        (String::new(), None)
    } else {
        (current.to_owned(), None)
    }
}

fn should_run_background_scan(
    elapsed: Duration,
    interval: Duration,
    window_active: bool,
    has_applications: bool,
) -> bool {
    elapsed >= interval && (window_active || !has_applications)
}

fn note_checklist_counts(body: &str) -> Option<(usize, usize)> {
    let checks = xcast_core::notes::parse_checklists(body);
    if checks.is_empty() {
        None
    } else {
        let done = checks.iter().filter(|c| c.checked).count();
        Some((done, checks.len()))
    }
}

fn compute_note_checklist_counts(
    notes: &HashMap<String, xcast_core::notes::NoteRecord>,
) -> HashMap<String, (usize, usize)> {
    notes
        .iter()
        .filter_map(|(id, rec)| note_checklist_counts(&rec.entry.target).map(|c| (id.clone(), c)))
        .collect()
}

fn selection_after_refresh(results: &[Entry], selected_id: Option<&str>, fallback: usize) -> usize {
    selected_id.and_then(|id| results.iter().position(|entry| entry.id == id))
        .unwrap_or_else(|| fallback.min(results.len().saturating_sub(1)))
}

fn window_subview_shortcut_action(
    subview: &SubView,
    key: &gpui::Keystroke,
    has_selection: bool,
    has_undo_batch: bool,
) -> Option<Action> {
    if !(key.modifiers.control || key.modifiers.platform)
        || key.modifiers.alt
        || key.modifiers.shift
        || key.modifiers.function
    {
        return None;
    }
    match (subview, key.key.to_ascii_lowercase().as_str()) {
        (SubView::WindowSwitcher, "g") if has_selection => Some(Action::WindowPositionOnGrid),
        (SubView::WindowSwitcher, "m") if has_selection => Some(Action::WindowTileApp),
        (SubView::WindowSwitcher, "u") if has_undo_batch => Some(Action::WindowRestoreBatch),

        (SubView::TileAppWindows, "e") => Some(Action::WindowTileCycleApp),
        (SubView::TileAppWindows, "d") => Some(Action::WindowTileCycleDisplay),
        (SubView::TileAppWindows, "o") => Some(Action::WindowTileToggleScope),
        (SubView::TileAppWindows, "m") => Some(Action::WindowMoveTiledNextDisplay),
        (SubView::TileAppWindows, "u") if has_undo_batch => Some(Action::WindowRestoreBatch),
        (SubView::TileAppWindows, "r") => Some(Action::WindowRefresh),

        (SubView::PositionWindow, "w") => Some(Action::WindowPositionCycleWindow),
        (SubView::PositionWindow, "d") => Some(Action::WindowPositionCycleDisplay),
        (SubView::PositionWindow, "g") => Some(Action::WindowPositionCycleFamily),
        (SubView::PositionWindow, "u") => Some(Action::WindowRestore),
        (SubView::PositionWindow, "r") => Some(Action::WindowRefresh),

        _ => None,
    }
}

fn apply_inline_window_root_entry(
    query: &str,
    results: &mut Vec<Entry>,
    preferences: &HashMap<String, xcast_core::LauncherPreference>,
) {
    let tile_pref = preferences.get("xcast:tile-app-windows");
    let pos_pref = preferences.get("xcast:position-window");
    let move_pref = preferences.get("xcast:move-tiled-to-display");
    let tile_enabled = !tile_pref.is_some_and(|p| p.disabled);
    let pos_enabled = !pos_pref.is_some_and(|p| p.disabled);
    let move_enabled = !move_pref.is_some_and(|p| p.disabled);
    let tile_alias = tile_pref.map(|p| p.alias.as_str());
    let pos_alias = pos_pref.map(|p| p.alias.as_str());
    let move_alias = move_pref.map(|p| p.alias.as_str());

    if let Some(arg) = xcast_launcher::window_tiling::resolve_inline_move_tiled_query(
        query,
        move_enabled,
        move_alias,
    ) {
        let entry = Entry {
            id: "xcast:move-tiled-to-display".into(),
            kind: EntryKind::Command,
            title: format!("{}: {arg}", i18n::text("Move Tiled Windows to Display")),
            subtitle: i18n::text("Move tiled windows and their layout to target display"),
            target: arg,
        };
        results.retain(|existing| !(existing.id == entry.id && existing.target.is_empty()));
        let insert_at = usize::from(
            results
                .first()
                .is_some_and(|first| first.kind == EntryKind::Calculator),
        );
        results.insert(insert_at, entry);
        return;
    }

    let Some(cmd) = xcast_launcher::window_tiling::resolve_inline_root_window_command(
        query,
        tile_enabled,
        tile_alias,
        pos_enabled,
        pos_alias,
    ) else {
        return;
    };

    let entry = match cmd {
        xcast_launcher::window_tiling::InlineWindowCommand::TileApp {
            layout,
            scope,
            raw_arg,
        } => {
            let scope_label = match scope {
                xcast_core::window_layouts::TileScope::ActiveDisplay => {
                    i18n::text("Current Display")
                }
                xcast_core::window_layouts::TileScope::AllDisplays => i18n::text("All Displays"),
            };
            Entry {
                id: "xcast:tile-app-windows".into(),
                kind: EntryKind::Command,
                title: format!("{}: {}", i18n::text("Tile App Windows"), layout.title()),
                subtitle: format!("{scope_label} · {}", layout.subtitle()),
                target: raw_arg,
            }
        }
        xcast_launcher::window_tiling::InlineWindowCommand::PositionWindow {
            layout,
            cell,
            slot_label,
            raw_arg,
        } => Entry {
            id: "xcast:position-window".into(),
            kind: EntryKind::Command,
            title: format!(
                "{}: {slot_label}",
                i18n::text("Position Window on Display")
            ),
            subtitle: format!(
                "{} · {}×{} · R{}C{}",
                layout.title(),
                cell.cols,
                cell.rows,
                cell.row + 1,
                cell.col + 1
            ),
            target: raw_arg,
        },
    };

    results.retain(|existing| !(existing.id == entry.id && existing.target.is_empty()));
    let insert_at = usize::from(
        results
            .first()
            .is_some_and(|first| first.kind == EntryKind::Calculator),
    );
    results.insert(insert_at, entry);
}

fn apply_root_fallbacks(
    query: &str,
    results: &mut Vec<Entry>,
    config: &xcast_core::fallback_commands::FallbackConfig,
) {
    let trimmed = query.trim();
    let has_calculator = results.iter().any(|entry| entry.kind == EntryKind::Calculator);
    if !trimmed.is_empty() && !trimmed.starts_with('=') && !has_calculator {
        results.extend(config.render_entries(trimmed));
    }
}

fn save_alias(store: &Store, id: &str, alias: &str) -> Result<()> {
    let mut preference = store.launcher_preferences()?.remove(id).unwrap_or_default();
    preference.alias = alias.into();
    store.set_launcher_preference(id, &preference)
}

fn application_marker(symbol: String, colors: theme::Palette) -> gpui::Div {
    div()
        .size_8()
        .flex()
        .items_center()
        .justify_center()
        .rounded_md()
        .bg(colors.card)
        .child(symbol)
}

fn shortcut_keycaps(label: &str) -> Vec<String> {
    if label.is_empty() {
        return Vec::new();
    }
    label
        .split('+')
        .filter(|part| !part.is_empty())
        .map(|part| match part {
            "Enter" => "↵".to_owned(),
            other => other.to_owned(),
        })
        .collect()
}

fn shortcut_badges(label: &str, colors: theme::Palette) -> gpui::Div {
    div()
        .flex()
        .gap(px(3.))
        .items_center()
        .children(shortcut_keycaps(label).into_iter().map(|key| {
            div()
                .min_w(px(16.))
                .h(px(18.))
                .px(px(4.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(4.))
                .border_1()
                .border_color(colors.keycap)
                .text_size(px(11.))
                .text_color(colors.muted)
                .child(key)
        }))
}

fn activate_launcher(this: &mut Launcher, window: &mut Window, cx: &mut Context<Launcher>) {
    cx.activate(true);
    window.activate_window();
    this.root_snapshot_dirty = true;
    if this.subview.is_none()
        && !this.emoji_picker
        && this.ai.is_none()
        && this.editor.is_none()
        && this.alias_editor.is_none()
        && this.snippet_arguments.is_none()
    {
        let selected_id = this.results.get(this.selected).map(|entry| entry.id.clone());
        this.refresh(cx);
        this.selected =
            selection_after_refresh(&this.results, selected_id.as_deref(), this.selected);
    }
    if !this.scanning && this.last_scan.elapsed() >= BACKGROUND_SCAN_INTERVAL {
        this.scan(cx);
    }
    // An open editor keeps its current title/body focus; only the root search
    // field (or open Action Panel search) is refocused explicitly. Applies to
    // the hotkey, tray, and single-instance activation alike.
    if this.action_panel_open {
        window.focus(&this.action_input.focus_handle(cx));
    } else if this.ai.is_none()
        && this.editor.is_none()
        && this.alias_editor.is_none()
        && this.snippet_arguments.is_none()
    {
        window.focus(&this.input.focus_handle(cx));
    }
}

fn data_dir() -> Result<PathBuf> {
    default_db_path()
        .parent()
        .map(Path::to_path_buf)
        .context("XCast data directory is missing")
}

#[derive(Debug, PartialEq, Eq)]
enum LifecycleCli {
    Status,
    BackgroundClose(bool),
    Autostart(bool),
}

fn parse_bool_toggle(value: &str) -> Option<bool> {
    match value {
        "on" | "true" | "enable" | "enabled" => Some(true),
        "off" | "false" | "disable" | "disabled" => Some(false),
        _ => None,
    }
}

fn parse_lifecycle_cli(args: &[String]) -> Result<LifecycleCli> {
    match args {
        [command] if command == "status" => Ok(LifecycleCli::Status),
        [command, value] if command == "background-close" => parse_bool_toggle(value)
            .map(LifecycleCli::BackgroundClose)
            .ok_or_else(|| {
                anyhow::anyhow!("Usage: xcast-launcher lifecycle background-close on|off")
            }),
        [command, value] if command == "autostart" => parse_bool_toggle(value)
            .map(LifecycleCli::Autostart)
            .ok_or_else(|| anyhow::anyhow!("Usage: xcast-launcher lifecycle autostart on|off")),
        _ => anyhow::bail!(
            "Usage: xcast-launcher lifecycle status | background-close on|off | autostart on|off"
        ),
    }
}

fn run_lifecycle_cli(args: &[String]) -> Result<()> {
    let dir = data_dir()?;
    let mut settings = xcast_launcher::lifecycle::load(&dir)?;
    match parse_lifecycle_cli(args)? {
        LifecycleCli::Status => {
            println!("{}", serde_json::to_string_pretty(&settings)?);
        }
        LifecycleCli::BackgroundClose(enabled) => {
            settings.close_to_background = enabled;
            xcast_launcher::lifecycle::save(&dir, &settings)?;
            println!("{}", serde_json::to_string_pretty(&settings)?);
        }
        LifecycleCli::Autostart(enabled) => {
            let executable = std::env::current_exe().context("Locate current XCast executable")?;
            xcast_launcher::lifecycle::set_autostart(enabled, &executable)?;
            settings.autostart = enabled;
            xcast_launcher::lifecycle::save(&dir, &settings)?;
            println!("{}", serde_json::to_string_pretty(&settings)?);
        }
    }
    Ok(())
}


#[cfg(target_os = "windows")]
fn show_activation_error(error: &anyhow::Error) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};

    let message: Vec<u16> = format!("XCast single-instance activation failed:\n{error:#}")
        .encode_utf16()
        .chain(Some(0))
        .collect();
    let title: Vec<u16> = "XCast".encode_utf16().chain(Some(0)).collect();
    // SAFETY: both UTF-16 buffers are null-terminated and outlive the call;
    // a null owner keeps the error modal independent of any GUI window.
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            message.as_ptr(),
            title.as_ptr(),
            MB_OK | MB_ICONERROR,
        );
    }
}

#[derive(Debug, PartialEq, Eq)]
enum AiCli {
    Init,
    Models,
    Ask {
        tools: bool,
        documents: Vec<PathBuf>,
    },
}

fn parse_ai_cli(args: &[String]) -> Result<AiCli> {
    match args {
        [command] if command == "init" => Ok(AiCli::Init),
        [command] if command == "models" => Ok(AiCli::Models),
        [command, rest @ ..] if command == "ask" => {
            let tools = rest.first().is_some_and(|value| value == "--tools");
            let documents = rest[usize::from(tools)..]
                .iter()
                .map(PathBuf::from)
                .collect();
            Ok(AiCli::Ask { tools, documents })
        }
        _ => anyhow::bail!(
            "Usage: xcast-launcher ai-provider init | models | ask [--tools] [ATTACHMENT ...]"
        ),
    }
}

fn run_ai_cli(args: &[String]) -> Result<()> {
    match parse_ai_cli(args)? {
        AiCli::Init => println!("{}", xcast_core::ai::init()?.display()),
        AiCli::Models => {
            let settings = xcast_core::ai::load()?;
            println!(
                "{}",
                serde_json::to_string(&xcast_core::ai::models(&settings)?)?
            );
        }
        AiCli::Ask { tools, documents } => {
            use std::io::{Read, Write};
            let settings = xcast_core::ai::load()?;
            let documents = xcast_core::ai_attach::documents(&documents)?;
            let mut prompt = String::new();
            std::io::stdin().take(40_001).read_to_string(&mut prompt)?;
            let prompt = xcast_core::ai::prompt("ask", &prompt, "")?;
            xcast_core::ai::run(
                &settings,
                &[xcast_core::ai_history::Message {
                    role: "user".into(),
                    content: prompt,
                }],
                &documents,
                tools,
                &xcast_core::ai::RunLabels {
                    shared_sources: "Shared Sources",
                    read_only_tool: "Read-only Tool",
                },
                || true,
                |chunk| {
                    print!("{chunk}");
                    std::io::stdout().flush()?;
                    Ok(())
                },
            )?;
            println!();
        }
    }
    Ok(())
}

fn resolve_quicklink_application(store: &Store, entry: &Entry) -> Result<Option<String>> {
    if entry.kind == EntryKind::Quicklink {
        if let Some((_, Some(app))) = store
            .quicklink_metadata(&entry.id)
            .context("Could not check Quicklink settings")?
        {
            if !app.trim().is_empty() {
                return Ok(Some(xcast_launcher::validate_open_with(&app)?));
            }
        }
    }
    Ok(None)
}

fn run_cloud_cli(args: &[String]) -> Result<()> {
    let dir = data_dir()?;
    match args {
        [] => {}
        [cmd] if cmd == "show" => {}
        [cmd, url] if cmd == "set-url" => {
            let mut settings = xcast_core::cloud_sync::load_cloud_settings(&dir);
            settings.url = url.trim().to_owned();
            xcast_core::cloud_sync::save_cloud_settings(&dir, &settings)?;
            println!("Saved cloud URL: {}", settings.url);
            return Ok(());
        }
        [cmd] if cmd == "clear" => {
            xcast_core::cloud_sync::save_cloud_settings(
                &dir,
                &xcast_core::cloud_sync::CloudSettings::default(),
            )?;
            println!("Cleared cloud URL");
            return Ok(());
        }
        _ => anyhow::bail!("Usage: xcast-launcher cloud [show|set-url URL|clear]"),
    }
    let settings = xcast_core::cloud_sync::load_cloud_settings(&dir);
    let url_display = if settings.url.is_empty() {
        "(unset)"
    } else {
        settings.url.as_str()
    };
    let base = xcast_core::cloud_sync::resolve_sync_url(&dir).ok();
    let signed_in = xcast_core::cloud_sync::has_saved_session(&dir, base.as_ref());
    println!("Cloud URL: {url_display}");
    println!("Session: {}", if signed_in { "signed in" } else { "signed out" });
    Ok(())
}

fn env_sso_redirect_uri() -> Option<String> {
    std::env::var("XCAST_SSO_REDIRECT_URI")
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
}

fn run_sso_login_cli(team_id: &str, use_saml: bool) -> Result<()> {
    let dir = data_dir()?;
    let base = xcast_core::cloud_sync::resolve_sync_url(&dir)?;
    let redirect_uri = env_sso_redirect_uri();
    let open_browser = |auth_url: &str| -> Result<()> {
        if !xcast_core::cloud_sync::write_test_auth_url_if_configured(auth_url)? {
            xcast_launcher::platform_ops::open_web_url(auth_url)?;
        }
        Ok(())
    };
    if use_saml {
        xcast_core::cloud_sync::login_with_saml_loopback(
            &dir,
            &base,
            team_id,
            redirect_uri.as_deref(),
            open_browser,
        )?;
        println!("Logged in via SAML SSO successfully");
    } else {
        xcast_core::cloud_sync::login_with_oidc_loopback(
            &dir,
            &base,
            team_id,
            redirect_uri.as_deref(),
            open_browser,
        )?;
        println!("Logged in via SSO successfully");
    }
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
enum HostedAiCli {
    Models,
    Billing { team: String },
    Ledger { team: String },
    Chat {
        team: String,
        model: String,
        prompt: String,
    },
}

fn parse_hosted_ai_cli(args: &[String]) -> Result<HostedAiCli> {
    let usage = "Usage: xcast-launcher hosted-ai models | billing <TEAM_UUID> | ledger <TEAM_UUID> | chat <TEAM_UUID> <MODEL> <PROMPT>";
    match args {
        [cmd] if cmd == "models" => Ok(HostedAiCli::Models),
        [cmd, team] if cmd == "billing" => {
            let team = uuid::Uuid::parse_str(team.trim())
                .context("TEAM_UUID must be a valid UUID")?
                .to_string();
            Ok(HostedAiCli::Billing { team })
        }
        [cmd, team] if cmd == "ledger" => {
            let team = uuid::Uuid::parse_str(team.trim())
                .context("TEAM_UUID must be a valid UUID")?
                .to_string();
            Ok(HostedAiCli::Ledger { team })
        }
        [cmd, team, model, prompt_parts @ ..] if cmd == "chat" && !prompt_parts.is_empty() => {
            let team = uuid::Uuid::parse_str(team.trim())
                .context("TEAM_UUID must be a valid UUID")?
                .to_string();
            let model = model.trim().to_owned();
            anyhow::ensure!(!model.is_empty(), "{usage}");
            let prompt = prompt_parts.join(" ");
            anyhow::ensure!(!prompt.trim().is_empty(), "hosted AI prompt must not be empty");
            Ok(HostedAiCli::Chat {
                team,
                model,
                prompt,
            })
        }
        _ => anyhow::bail!("{usage}"),
    }
}

fn run_hosted_ai_cli(args: &[String]) -> Result<()> {
    let cmd = parse_hosted_ai_cli(args)?;
    let (dir, base, token) = resolve_cloud_credentials()?;
    match cmd {
        HostedAiCli::Models => {
            let models = xcast_core::cloud_sync::list_hosted_ai_models(&base, &token)?;
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({ "models": models }))?
            );
        }
        HostedAiCli::Billing { team } => {
            let billing = xcast_core::cloud_sync::get_team_billing(&base, &token, &team)?;
            println!("{}", serde_json::to_string_pretty(&billing)?);
        }
        HostedAiCli::Ledger { team } => {
            let ledger = xcast_core::cloud_sync::get_team_ai_ledger(&base, &token, &team)?;
            println!("{}", serde_json::to_string_pretty(&ledger)?);
        }
        HostedAiCli::Chat {
            team,
            model,
            prompt,
        } => {
            xcast_core::cloud_sync::enforce_hosted_ai_policy(&dir, &base, &model)?;
            let reply = xcast_core::cloud_sync::send_hosted_team_ai_chat(
                &base,
                &token,
                &team,
                Some(&model),
                &[xcast_core::cloud_sync::HostedAiMessage {
                    role: "user".into(),
                    content: prompt,
                }],
            )?;
            println!("{}", reply.content);
        }
    }
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
enum StoreCli {
    List,
    Safety,
}

fn parse_store_cli(args: &[String]) -> Result<StoreCli> {
    match args {
        [cmd] if cmd == "list" => Ok(StoreCli::List),
        [cmd] if cmd == "safety" => Ok(StoreCli::Safety),
        _ => anyhow::bail!("Usage: xcast-launcher store list | safety"),
    }
}

fn run_store_cli(args: &[String]) -> Result<()> {
    let cmd = parse_store_cli(args)?;
    let dir = data_dir()?;
    let base = xcast_core::cloud_sync::resolve_store_url(&dir)?;
    let pub_key = xcast_core::cloud_sync::resolve_store_public_key(&dir);
    match cmd {
        StoreCli::List => {
            let idx = xcast_core::cloud_sync::fetch_store_index(&base, pub_key.as_deref())?;
            let safety_resp =
                xcast_core::cloud_sync::fetch_store_safety(&base, pub_key.as_deref()).ok();
            let safety_ref = safety_resp.as_ref().map(|s| &s.safety);
            let packages: Vec<serde_json::Value> = idx
                .index
                .packages
                .iter()
                .map(|pkg| {
                    let safety_status = xcast_core::cloud_sync::evaluate_store_safety(
                        safety_ref,
                        "extensions",
                        &pkg.name,
                        pkg.publisher_account_id,
                        &pkg.version,
                    );
                    serde_json::json!({
                        "kind": "extensions",
                        "name": pkg.name,
                        "version": pkg.version,
                        "publisher_account_id": pkg.publisher_account_id,
                        "sha256": pkg.sha256,
                        "size_bytes": pkg.size_bytes,
                        "min_xcast_version": pkg.min_xcast_version,
                        "safety": safety_status,
                    })
                })
                .collect();
            let containers: Vec<serde_json::Value> = idx
                .index
                .containers
                .iter()
                .map(|ctr| {
                    let safety_status = xcast_core::cloud_sync::evaluate_store_safety(
                        safety_ref,
                        "containers",
                        &ctr.name,
                        ctr.publisher_account_id,
                        &ctr.version,
                    );
                    serde_json::json!({
                        "kind": "containers",
                        "name": ctr.name,
                        "version": ctr.version,
                        "publisher_account_id": ctr.publisher_account_id,
                        "image": ctr.image,
                        "min_xcast_version": ctr.min_xcast_version,
                        "safety": safety_status,
                    })
                })
                .collect();
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "generated_at": idx.index.generated_at,
                    "signature_verified": idx.signature_verified,
                    "packages": packages,
                    "containers": containers,
                    "safety_revision": safety_ref.map(|s| s.revision),
                    "safety_restrictions": safety_ref.map(|s| &s.restrictions),
                    "execution_boundary": "Read-only catalog inspection. Extensions are untrusted processes (not OS-sandboxed); local extension runtime execution is not yet enabled on xcast-launcher.",
                }))?
            );
        }
        StoreCli::Safety => {
            let safety = xcast_core::cloud_sync::fetch_store_safety(&base, pub_key.as_deref())?;
            println!("{}", serde_json::to_string_pretty(&safety)?);
        }
    }
    Ok(())
}

fn main() -> Result<()> {
    i18n::initialize();
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args == ["--list-apps"] {
        let catalog = scan_applications(&sys_locale::get_locale().unwrap_or_else(|| "en".into()));
        println!(
            "{}",
            serde_json::to_string_pretty(
                &serde_json::json!({ "applications": catalog.entries, "warnings": catalog.warnings })
            )?
        );
        return Ok(());
    }
    if args
        .first()
        .is_some_and(|argument| argument == "ai-provider")
    {
        return run_ai_cli(&args[1..]);
    }
    if args.first().is_some_and(|arg| arg == "quicklinks") {
        anyhow::ensure!(args.len() == 3 && matches!(args[1].as_str(), "import" | "export"), "Usage: xcast-launcher quicklinks import FILE | export NEW_FILE");
        let path = Path::new(&args[2]);
        let store = Store::open(&default_db_path())?;
        if args[1] == "import" {
            let items = xcast_core::quicklink_json::read(path)?;
            let result = store.import_quicklinks(&items)?;
            println!("Imported {} quicklinks; {} duplicates skipped", result.imported, result.skipped_duplicates);
        } else {
            let items = store.export_quicklinks()?;
            xcast_core::quicklink_json::write(path, &items)?;
            println!("Exported {} quicklinks", items.len());
        }
        return Ok(());
    }
    if args.first().is_some_and(|arg| arg == "snippets") {
        anyhow::ensure!(args.len() == 3 && matches!(args[1].as_str(), "import" | "export"), "Usage: xcast-launcher snippets import FILE | export NEW_FILE");
        let path = Path::new(&args[2]);
        let store = Store::open(&default_db_path())?;
        if args[1] == "import" {
            let (source_label, items) =
                read_snippets_for_import(path, SnippetImportSource::Auto)?;
            let result = store.import_snippets(&items)?;
            println!("Imported {} snippets ({source_label})", result.imported);
            if result.inactive_keywords > 0 { eprintln!("{} keywords inactive because they are already in use", result.inactive_keywords); }
        } else {
            let items = store.export_snippets()?;
            xcast_core::snippet_json::write(path, &items)?;
            println!("Exported {} snippets", items.len());
        }
        return Ok(());
    }
    if args.first().is_some_and(|arg| arg == "lifecycle") {
        return run_lifecycle_cli(&args[1..]);
    }
    if args.first().is_some_and(|arg| arg == "cloud") {
        return run_cloud_cli(&args[1..]);
    }
    if args.first().is_some_and(|arg| arg == "login") {
        anyhow::ensure!(args.len() == 2, "Usage: xcast-launcher login EMAIL");
        use std::io::Read;
        let dir = data_dir()?;
        let base = xcast_core::cloud_sync::resolve_sync_url(&dir)?;
        let mut password = String::new();
        std::io::stdin().take(4096).read_to_string(&mut password)?;
        let password = password.trim_end_matches(['\r', '\n']);
        let totp = std::env::var("XCAST_TOTP_CODE").ok();
        xcast_core::cloud_sync::login_with_password_and_totp(
            &dir,
            &base,
            &args[1],
            password,
            totp.as_deref(),
        )?;
        println!("Logged in successfully");
        return Ok(());
    }
    if args.first().is_some_and(|arg| arg == "sso-login") {
        anyhow::ensure!(args.len() == 2, "Usage: xcast-launcher sso-login TEAM_UUID");
        return run_sso_login_cli(&args[1], false);
    }
    if args.first().is_some_and(|arg| arg == "saml-login") {
        anyhow::ensure!(args.len() == 2, "Usage: xcast-launcher saml-login TEAM_UUID");
        return run_sso_login_cli(&args[1], true);
    }
    if args.first().is_some_and(|arg| arg == "logout") {
        anyhow::ensure!(args.len() == 1, "Usage: xcast-launcher logout");
        let dir = data_dir()?;
        let store = Store::open(&default_db_path())?;
        let base = xcast_core::cloud_sync::resolve_sync_url(&dir).ok();
        xcast_core::cloud_sync::logout(&dir, &store, base.as_ref())?;
        println!("Logged out");
        return Ok(());
    }
    if args.first().is_some_and(|arg| arg == "sync") {
        let dir = data_dir()?;
        let store = Store::open(&default_db_path())?;
        if args.len() == 1 {
            let base = xcast_core::cloud_sync::resolve_sync_url(&dir)?;
            let token = xcast_core::cloud_sync::load_session_token(&dir, &base)?;
            let categories =
                xcast_core::SyncCategorySettings::load_from(&dir.join("sync-categories.json"))?;
            let report =
                xcast_core::cloud_sync::run_sync(&dir, &store, &base, &token, &categories)?;
            for col in &report.collections {
                println!("{col}: synchronized");
            }
            println!(
                "Sync complete (downloaded={}, uploaded={})",
                report.downloaded, report.uploaded
            );
            return Ok(());
        }
        anyhow::ensure!(
            args.len() == 2 && matches!(args[1].as_str(), "enable" | "disable" | "status"),
            "Usage: xcast-launcher sync [enable|disable|status]"
        );
        match args[1].as_str() {
            "enable" => store.set_sync_enabled(true)?,
            "disable" => store.set_sync_enabled(false)?,
            _ => {}
        }
        println!(
            "Background private sync: {}",
            if store.sync_enabled()? { "enabled" } else { "disabled" }
        );
        return Ok(());
    }
    if args.first().is_some_and(|arg| arg == "encryption") {
        use std::io::Read;
        anyhow::ensure!(
            args.len() == 2
                && matches!(
                    args[1].as_str(),
                    "enable" | "import" | "export" | "rotate" | "wipe" | "status"
                ),
            "Usage: xcast-launcher encryption [enable|import|export|rotate|wipe|status]"
        );
        let dir = data_dir()?;
        let store = Store::open(&default_db_path())?;
        let base = xcast_core::cloud_sync::resolve_sync_url(&dir)?;
        let token = xcast_core::cloud_sync::load_session_token(&dir, &base)?;
        match args[1].as_str() {
            "enable" => {
                let categories =
                    xcast_core::SyncCategorySettings::load_from(&dir.join("sync-categories.json"))?;
                let recovery = xcast_core::cloud_sync::enable_encryption(
                    &dir,
                    &store,
                    &base,
                    &token,
                    &categories,
                )?;
                println!("{recovery}");
            }
            "import" => {
                let mut recovery = String::new();
                std::io::stdin().take(4096).read_to_string(&mut recovery)?;
                xcast_core::cloud_sync::import_recovery_key(
                    &dir,
                    &store,
                    &base,
                    &token,
                    &recovery,
                )?;
                println!("Recovery key imported");
            }
            "export" => {
                println!(
                    "{}",
                    xcast_core::cloud_sync::export_recovery_key(&dir, &base, &token)?
                );
            }
            "rotate" => {
                println!(
                    "{}",
                    xcast_core::cloud_sync::rotate_recovery_key(&dir, &store, &base, &token)?
                );
            }
            "wipe" => {
                xcast_core::cloud_sync::wipe_cloud_sync(&dir, &store, &base, &token)?;
                println!("Cloud sync data wiped; local data on this device was preserved.");
            }
            _ => {
                let st =
                    xcast_core::cloud_sync::encryption_status(&dir, &store, &base, &token)?;
                println!(
                    "Private sync encryption: {}",
                    if st.enabled { "enabled" } else { "disabled" }
                );
                if let Some(id) = st.key_id {
                    println!("Key ID: {id}");
                    println!("Recovery key verified: {}", st.key_verified);
                }
            }
        }
        return Ok(());
    }
    if args.first().is_some_and(|arg| arg == "sharing") {
        let dir = data_dir()?;
        let store = Store::open(&default_db_path())?;
        let base = xcast_core::cloud_sync::resolve_sync_url(&dir)?;
        let token = xcast_core::cloud_sync::load_session_token(&dir, &base)?;
        xcast_core::cloud_sharing::run_cli(&store, &base, &token, &args[1..])?;
        return Ok(());
    }
    if args.first().is_some_and(|arg| arg == "sessions") {
        let (_, base, token) = resolve_cloud_credentials()?;
        match args.get(1).map(String::as_str) {
            Some("list") if args.len() == 2 => {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&xcast_core::cloud_sync::list_sessions(
                        &base, &token
                    )?)?
                );
            }
            Some("rename") if args.len() == 3 => {
                xcast_core::cloud_sync::rename_current_session(&base, &token, &args[2])?;
                println!("Device renamed");
            }
            Some("revoke") if args.len() == 3 => {
                xcast_core::cloud_sync::revoke_session(&base, &token, &args[2])?;
                println!("Session revoked");
            }
            Some("revoke-others") if args.len() == 2 => {
                xcast_core::cloud_sync::revoke_other_sessions(&base, &token)?;
                println!("Other sessions revoked");
            }
            _ => anyhow::bail!(
                "Usage: xcast-launcher sessions [list | rename NAME | revoke SESSION_UUID | revoke-others]"
            ),
        }
        return Ok(());
    }
    if args.first().is_some_and(|arg| arg == "2fa") {
        let (_, base, token) = resolve_cloud_credentials()?;
        match args.get(1).map(String::as_str) {
            Some("setup") if args.len() == 2 || args.len() == 3 => {
                let info = xcast_core::cloud_sync::totp_setup(
                    &base,
                    &token,
                    args.get(2).map(String::as_str),
                )?;
                println!("{}", serde_json::to_string_pretty(&info)?);
            }
            Some("confirm") if args.len() == 3 => {
                xcast_core::cloud_sync::totp_confirm(&base, &token, &args[2])?;
                println!("Two-factor authentication enabled");
            }
            Some("disable") if args.len() == 3 => {
                xcast_core::cloud_sync::totp_disable(&base, &token, &args[2])?;
                println!("Two-factor authentication disabled");
            }
            _ => anyhow::bail!(
                "Usage: xcast-launcher 2fa [setup [CURRENT_CODE] | confirm CODE | disable CODE]"
            ),
        }
        return Ok(());
    }
    if args.first().is_some_and(|arg| arg == "enterprise") {
        let Some(sub) = args.get(1..) else {
            anyhow::bail!("Usage: xcast-launcher enterprise TEAM_UUID <subcommand>");
        };
        let Some((team_raw, rest)) = sub.split_first() else {
            anyhow::bail!("Usage: xcast-launcher enterprise TEAM_UUID sso|sso-set|sso-import-metadata|saml-metadata|domains|domain-add|domain-verify|domain-remove|scim-list|scim-create|scim-revoke|policy|policy-set|audit-prune ...");
        };
        let dir = data_dir()?;
        let base = xcast_core::cloud_sync::resolve_sync_url(&dir)?;
        let read_stdin_json = |label: &str| -> Result<serde_json::Value> {
            use std::io::Read;
            let mut raw = String::new();
            std::io::stdin().take(262_144).read_to_string(&mut raw)?;
            anyhow::ensure!(!raw.trim().is_empty(), "{label} JSON required on stdin");
            Ok(serde_json::from_str(&raw)?)
        };
        if matches!(rest, [op] if op == "saml-metadata") {
            println!("{}", xcast_core::cloud_sync::get_saml_metadata(&base, team_raw)?);
            return Ok(());
        }
        let token = xcast_core::cloud_sync::load_session_token(&dir, &base)?;
        match rest {
            [op] if op == "sso" => println!(
                "{}",
                serde_json::to_string_pretty(&xcast_core::cloud_sync::get_team_sso(
                    &base, &token, team_raw
                )?)?
            ),
            [op] if op == "sso-set" => {
                let body = read_stdin_json("SSO configuration")?;
                xcast_core::cloud_sync::configure_team_sso(&base, &token, team_raw, &body)?;
                println!("SSO configuration updated");
            }
            [op, tail @ ..] if op == "sso-import-metadata" => {
                let (file_path, opts) =
                    xcast_core::cloud_sync::parse_saml_metadata_import_cli_args(tail)?;
                let xml = match file_path {
                    Some(path) => xcast_core::cloud_sync::read_saml_metadata_xml_file(&path)?,
                    None => xcast_core::cloud_sync::read_saml_metadata_xml_reader(std::io::stdin())?,
                };
                println!(
                    "{}",
                    serde_json::to_string_pretty(
                        &xcast_core::cloud_sync::import_saml_idp_metadata(
                            &base, &token, team_raw, &xml, &opts,
                        )?
                    )?
                );
            }
            [op] if op == "domains" => println!(
                "{}",
                serde_json::to_string_pretty(&xcast_core::cloud_sync::list_domains(
                    &base, &token, team_raw
                )?)?
            ),
            [op, domain, mode] if op == "domain-add" => println!(
                "{}",
                serde_json::to_string_pretty(&xcast_core::cloud_sync::add_domain(
                    &base, &token, team_raw, domain, mode
                )?)?
            ),
            [op, domain_id] if op == "domain-verify" => {
                xcast_core::cloud_sync::verify_domain(&base, &token, team_raw, domain_id, None)?;
                println!("Domain verified");
            }
            [op, domain_id, proof] if op == "domain-verify" => {
                xcast_core::cloud_sync::verify_domain(
                    &base,
                    &token,
                    team_raw,
                    domain_id,
                    Some(proof),
                )?;
                println!("Domain verified");
            }
            [op, domain_id] if op == "domain-remove" => {
                xcast_core::cloud_sync::remove_domain(&base, &token, team_raw, domain_id)?;
                println!("Domain removed");
            }
            [op] if op == "scim-list" => println!(
                "{}",
                serde_json::to_string_pretty(&xcast_core::cloud_sync::list_scim_tokens(
                    &base, &token, team_raw
                )?)?
            ),
            [op, label] if op == "scim-create" => println!(
                "{}",
                serde_json::to_string_pretty(&xcast_core::cloud_sync::create_scim_token(
                    &base, &token, team_raw, label
                )?)?
            ),
            [op, token_id] if op == "scim-revoke" => {
                xcast_core::cloud_sync::revoke_scim_token(&base, &token, team_raw, token_id)?;
                println!("SCIM token revoked");
            }
            [op] if op == "policy" => println!(
                "{}",
                serde_json::to_string_pretty(&xcast_core::cloud_sync::get_team_policy(
                    &base, &token, team_raw
                )?)?
            ),
            [op] if op == "policy-set" => {
                let pol: xcast_core::enterprise_policy::EnterprisePolicy =
                    serde_json::from_value(read_stdin_json("Enterprise policy")?)?;
                println!(
                    "{}",
                    serde_json::to_string_pretty(&xcast_core::cloud_sync::put_team_policy(
                        &base, &token, team_raw, &pol
                    )?)?
                );
            }
            [op] if op == "audit-prune" => println!(
                "{}",
                serde_json::to_string_pretty(&xcast_core::cloud_sync::prune_audit_logs(
                    &base, &token, team_raw
                )?)?
            ),
            _ => anyhow::bail!("Usage: xcast-launcher enterprise TEAM_UUID sso|sso-set|sso-import-metadata|saml-metadata|domains|domain-add|domain-verify|domain-remove|scim-list|scim-create|scim-revoke|policy|policy-set|audit-prune ..."),
        }
        return Ok(());
    }
    if args.first().is_some_and(|arg| arg == "hosted-ai") {
        return run_hosted_ai_cli(&args[1..]);
    }
    if args.first().is_some_and(|arg| arg == "store") {
        return run_store_cli(&args[1..]);
    }
    anyhow::ensure!(args.is_empty(), "Usage: xcast-launcher [--list-apps | cloud | login | sso-login | saml-login | logout | sync | encryption | sharing | sessions | 2fa | enterprise | hosted-ai | store | lifecycle]");
    let data_dir = data_dir()?;
    let primary = match xcast_launcher::instance::claim(&data_dir) {
        Ok(Claim::Primary(primary)) => primary,
        Ok(Claim::Forwarded) => return Ok(()),
        Err(error) => {
            #[cfg(target_os = "windows")]
            show_activation_error(&error);
            return Err(error);
        }
    };
    let lifecycle = match xcast_launcher::lifecycle::load(&data_dir) {
        Ok(settings) => settings,
        Err(error) => {
            eprintln!("xcast: could not read lifecycle settings ({error:#}); using defaults");
            LifecycleSettings::default()
        }
    };
    let (tray, tray_rx, tray_status) = xcast_launcher::tray::start(&data_dir);
    let store = Store::open(&default_db_path())?;
    let application = Application::new();
    let reopen_view = std::rc::Rc::new(std::cell::Cell::new(
        None::<gpui::WindowHandle<Launcher>>,
    ));
    let reopen_handle = reopen_view.clone();
    application.on_reopen(move |cx| {
        if let Some(view) = reopen_handle.get() {
            let _ = view.update(cx, |this, window, cx| {
                activate_launcher(this, window, cx);
            });
        }
    });
    application.run(move |cx: &mut App| {
        let _tray = tray;
        input::bind_keys(cx);
        cx.set_global(theme::Theme {
            appearance: theme::Appearance::load(
                &default_db_path().with_file_name("appearance.json"),
            ),
            system: gpui::WindowAppearance::Dark,
            custom: theme::CustomTheme::load_active(),
        });
        cx.on_window_closed(|cx| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let close_to_background = Arc::new(AtomicBool::new(lifecycle.close_to_background));
        let quit_requested = Arc::new(AtomicBool::new(false));
        let bounds = Bounds::centered(None, size(px(750.), px(760.)), cx);
        let handle = match cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(620.), px(760.))),
                titlebar: Some(gpui::TitlebarOptions {
                    title: Some("XCast".into()),
                    ..Default::default()
                }),
                app_id: Some("cc.corrin.xcast".into()),
                ..Default::default()
            },
            |window, cx| {
                cx.new(|cx| {
                    Launcher::new(
                        store,
                        lifecycle,
                        tray_status,
                        Arc::clone(&close_to_background),
                        Arc::clone(&quit_requested),
                        window,
                        cx,
                    )
                })
            },
        ) {
            Ok(handle) => handle,
            Err(error) => {
                eprintln!("Cannot open XCast: {error:#}");
                cx.quit();
                return;
            }
        };
        reopen_view.set(Some(handle));
        let close_flag = Arc::clone(&close_to_background);
        let quit_flag = Arc::clone(&quit_requested);
        let _ = handle.update(cx, |_, window, cx| {
            window.on_window_should_close(cx, move |window, cx| {
                if close_flag.load(Ordering::Relaxed) && !quit_flag.load(Ordering::Relaxed) {
                    dismiss_launcher_window(window, cx);
                    false
                } else {
                    true
                }
            });
        });
        let shortcut_view = handle.entity(cx).expect("read launcher entity");
        cx.intercept_keystrokes(move |event, window, cx| {
            let key = &event.keystroke;
            if window.window_handle() != handle.into() || !window.is_window_active()
                || !matches!(key.key.as_str(), "left" | "right")
                || key.modifiers.control || key.modifiers.platform || key.modifiers.alt || key.modifiers.shift
            { return; }
            let handled = shortcut_view.update(cx, |this, cx| {
                if this.action_panel_open
                    || !this.emoji_picker
                    || this.input.read(cx).is_composing()
                    || !this.input.read(cx).focus_handle(cx).is_focused(window)
                {
                    return false;
                }
                this.selected = emoji_grid_move(this.selected, this.emoji_navigation_len(), this.emoji_local_count, this.emoji_ai_showing, this.emoji_preferences.grid_columns as usize, &key.key);
                this.scroll.scroll_to_item(this.selected_scroll_index(), ScrollStrategy::Top);
                cx.notify();
                true
            });
            if handled { cx.stop_propagation(); }
        }).detach();
        cx.spawn(async move |cx| {
            loop {
                Timer::after(Duration::from_millis(100)).await;
                if handle
                    .update(cx, |this, window, cx| {
                        let mut activate = primary.activation_pending();
                        let mut tray_quit = false;
                        while let Ok(command) = tray_rx.try_recv() {
                            match command {
                                TrayCommand::Show => activate = true,
                                TrayCommand::Quit => tray_quit = true,
                            }
                        }
                        if tray_quit {
                            this.quit_requested.store(true, Ordering::Relaxed);
                            cx.quit();
                            return;
                        }
                        while let Ok(event) = GlobalHotKeyEvent::receiver().try_recv() {
                            if event.state == HotKeyState::Pressed {
                                if let Some(registry) = &this.hotkeys {
                                    if registry.is_launcher(event.id) {
                                        if launcher_hotkey_should_hide(window.is_window_active()) {
                                            activate = false;
                                            dismiss_launcher_window(window, cx);
                                        } else {
                                            activate = true;
                                        }
                                    }
                                    else if let Some(id) = registry.command(event.id) {
                                        if this.action_panel_open
                                            || this.editor.is_some()
                                            || this.alias_editor.is_some()
                                            || this.snippet_arguments.is_some()
                                            || this.ai.is_some()
                                            || this.emoji_picker
                                        {
                                            this.status = "Finish editing before running a shortcut".into();
                                            activate = true;
                                            cx.notify();
                                        } else if let Some(entry) = this.index.entries().iter().find(|entry| entry.id == id).cloned() {
                                            if this.subview.is_some() {
                                                this.root_query.clear();
                                                this.root_selected_id = None;
                                                this.leave_subview(window, cx);
                                            }
                                            let should_activate = command_hotkey_should_activate_window(&this.store, &entry);
                                            if should_activate {
                                                cx.activate(true);
                                                window.activate_window();
                                            }
                                            this.status.clear();
                                            this.run_entry(entry, window, cx);
                                            if !should_activate
                                                && !this.launching
                                                && (!this.status.is_empty() || this.snippet_arguments.is_some())
                                            {
                                                activate = true;
                                            }
                                        } else {
                                            this.status = format!("Shortcut target is no longer available: {id}");
                                            activate = true;
                                            cx.notify();
                                        }
                                    }
                                }
                            }
                        }
                        if activate {
                            activate_launcher(this, window, cx);
                        }
                        if ai::drain(this, window, cx) {
                            cx.notify();
                        }
                        if let Some(rx) = &this.currency_rx {
                            if let Ok(result) = rx.try_recv() {
                                this.currency_rx = None;
                                this.currency.finish(result);
                                this.refresh(cx);
                            }
                        }
                        if let Some(rx) = &this.clipboard_file_check_rx {
                            let mut any_updated = false;
                            while let Ok((gen, requested_ids, updates)) = rx.try_recv() {
                                any_updated |= apply_clipboard_file_check_result(
                                    this.clipboard_file_check_gen,
                                    gen,
                                    requested_ids,
                                    updates,
                                    &mut this.clipboard_file_inflight_ids,
                                    &mut this.clipboard_file_status,
                                );
                            }
                            if any_updated {
                                this.clipboard_rows_dirty = true;
                                if matches!(this.subview, Some(SubView::ClipboardHistory { .. })) {
                                    this.refresh(cx);
                                } else {
                                    cx.notify();
                                }
                            }
                        }
                        if let Some(rx) = &this.clipboard_prune_rx {
                            match rx.try_recv() {
                                Ok(deleted) => {
                                    this.clipboard_prune_rx = None;
                                    if deleted > 0 {
                                        if let Ok(ids) = this.store.clipboard_item_ids() {
                                            let remaining: HashSet<String> =
                                                ids.into_iter().collect();
                                            this.clipboard_queue
                                                .retain(|id| remaining.contains(id));
                                            this.clipboard_file_status
                                                .retain(|id, _| remaining.contains(id));
                                            this.clipboard_file_inflight_ids
                                                .retain(|id| remaining.contains(id));
                                        }
                                        this.clipboard_cache_dirty = true;
                                        this.clipboard_rows_dirty = true;
                                        this.clipboard_selected_preview = None;
                                        if matches!(
                                            this.subview,
                                            Some(SubView::ClipboardHistory { .. })
                                        ) {
                                            this.refresh(cx);
                                        }
                                    }
                                }
                                Err(std::sync::mpsc::TryRecvError::Empty) => {}
                                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                                    this.clipboard_prune_rx = None;
                                }
                            }
                        }
                        if let Some(rx) = &this.online_calc_rx {
                            if let Ok((q, result)) = rx.try_recv() {
                                this.online_calc_rx = None;
                                if this.online_calc_query == q {
                                    match result {
                                        Ok(Some(res)) => {
                                            this.online_calc_entry =
                                                Some(build_online_calc_entry(&res));
                                            this.online_calc_status = None;
                                        }
                                        Ok(None) => {
                                            this.online_calc_entry = None;
                                            this.online_calc_status = Some(i18n::text(
                                                "No online calculator match found",
                                            ));
                                        }
                                        Err(err) => {
                                            this.online_calc_entry = None;
                                            this.online_calc_status = Some(err.to_string());
                                        }
                                    }
                                    this.refresh(cx);
                                }
                            }
                        }
                        if let Some(dlg) = &mut this.translator_dialog {
                            let (r_src, r_tgt) = dlg.reply_last_pair.clone();
                            let reply_source = dlg.reply_source_text.clone();
                            let mut changed = drain_translator_stream(
                                &mut dlg.reply_receiver,
                                &mut dlg.reply_running,
                                &mut dlg.reply_result,
                                &mut dlg.reply_error,
                                &mut dlg.reply_segment_progress,
                                &r_src,
                                &r_tgt,
                                &reply_source,
                                &mut this.status,
                            );
                            let (src, tgt) = dlg.last_pair.clone();
                            let source_text = if dlg.result_source_text.trim().is_empty() {
                                dlg.input.read(cx).text().to_owned()
                            } else {
                                dlg.result_source_text.clone()
                            };
                            changed |= drain_translator_stream(
                                &mut dlg.receiver,
                                &mut dlg.running,
                                &mut dlg.result,
                                &mut dlg.error,
                                &mut dlg.segment_progress,
                                &src,
                                &tgt,
                                &source_text,
                                &mut this.status,
                            );
                            if changed {
                                cx.notify();
                            }
                        }
                        if let Some(rx) = &this.dictation_rx {
                            if let Ok(res) = rx.try_recv() {
                                this.dictation_rx = None;
                                match res {
                                    Ok((draft, formatted, style)) => {
                                        this.dictation_preview = formatted.clone();
                                        let _ = xcast_core::dictation::record_dictation(&draft, &formatted, style, true);
                                        cx.write_to_clipboard(ClipboardItem::new_string(formatted));
                                        this.status = i18n::text("Copied formatted dictation");
                                    }
                                    Err(err) => this.status = err.to_string(),
                                }
                                this.refresh(cx);
                            }
                        }
                        if let Some(rx) = &this.image_gen_rx {
                            if let Ok(res) = rx.try_recv() {
                                this.image_gen_rx = None;
                                match res {
                                    Ok((saved_path, revised)) => {
                                        this.last_generated_image_path = Some(saved_path.clone());
                                        cx.write_to_clipboard(ClipboardItem::new_string(saved_path.clone()));
                                        let note = revised.map(|r| format!(" · {r}")).unwrap_or_default();
                                        this.status = format!("{}: {saved_path}{note}", i18n::text("Image saved"));
                                        let _ = xcast_launcher::platform_ops::open_local_path(
                                            std::path::Path::new(&saved_path),
                                        );
                                    }
                                    Err(err) => this.status = err.to_string(),
                                }
                                this.refresh(cx);
                            }
                        }
                        if let Some(rx) = &this.script_rx {
                            if let Ok((run_gen, mode, script_id, res)) = rx.try_recv() {
                                if run_gen == this.script_generation.load(Ordering::Relaxed) {
                                    this.script_rx = None;
                                    this.script_running = false;
                                    match res {
                                        Ok(output) => {
                                            use xcast_core::script_commands::OutputMode;
                                            let one_line = output
                                                .lines()
                                                .find(|l| !l.trim().is_empty())
                                                .unwrap_or("")
                                                .trim()
                                                .to_owned();
                                            match mode {
                                                OutputMode::Silent => {
                                                    this.status = if one_line.is_empty() {
                                                        i18n::text("Script finished")
                                                    } else {
                                                        one_line
                                                    };
                                                }
                                                OutputMode::Inline => {
                                                    this.script_inline_outputs.insert(
                                                        script_id,
                                                        (one_line.clone(), Instant::now()),
                                                    );
                                                    if !one_line.is_empty() {
                                                        this.status = one_line;
                                                    }
                                                }
                                                OutputMode::Compact => {
                                                    this.status = if one_line.is_empty() {
                                                        i18n::text("Script finished")
                                                    } else {
                                                        one_line
                                                    };
                                                }
                                                OutputMode::Full => {
                                                    let title = this
                                                        .store
                                                        .get(&script_id)
                                                        .ok()
                                                        .flatten()
                                                        .map(|e| e.title)
                                                        .unwrap_or_else(|| "Script".into());
                                                    this.script_output = Some((title, output, mode));
                                                    this.status = i18n::text("Script output ready");
                                                }
                                            }
                                        }
                                        Err(err) => this.status = err.to_string(),
                                    }
                                    this.refresh(cx);
                                }
                            }
                        }
                        if let Some(rx) = &this.script_refresh_rx {
                            match rx.try_recv() {
                                Ok(maybe_script) => {
                                    this.script_refresh_rx = None;
                                    if matches!(this.subview, Some(SubView::Scripts))
                                        && !this.script_running
                                    {
                                        if let Some(script) = maybe_script {
                                            let still_due = script
                                                .automatic_refresh_interval()
                                                .is_some_and(|interval| {
                                                    this.script_inline_outputs
                                                        .get(&script.entry.id)
                                                        .is_none_or(|(_, at)| {
                                                            at.elapsed() >= interval
                                                        })
                                                });
                                            if still_due {
                                                let gen = this
                                                    .script_generation
                                                    .fetch_add(1, Ordering::Relaxed)
                                                    + 1;
                                                this.script_running = true;
                                                let cancel = this.script_generation.clone();
                                                let (tx, rx) = std::sync::mpsc::channel();
                                                this.script_rx = Some(rx);
                                                let id = script.entry.id.clone();
                                                let mode = script.mode;
                                                cx.background_executor()
                                                    .spawn(async move {
                                                        let res = xcast_core::script_commands::run_portable_script(
                                                            &script,
                                                            &[],
                                                            cancel,
                                                            gen,
                                                            false,
                                                            xcast_core::script_commands::DEFAULT_SCRIPT_TIMEOUT,
                                                        );
                                                        let _ = tx.send((gen, mode, id, res));
                                                    })
                                                    .detach();
                                            }
                                        }
                                    }
                                }
                                Err(std::sync::mpsc::TryRecvError::Empty) => {}
                                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                                    this.script_refresh_rx = None;
                                }
                            }
                        }
                        if matches!(this.subview, Some(SubView::Scripts))
                            && !this.script_running
                            && this.script_refresh_rx.is_none()
                            && this.script_refresh_last_check.elapsed() >= Duration::from_secs(5)
                        {
                            this.script_refresh_last_check = Instant::now();
                            let db_path = default_db_path();
                            let last_runs: HashMap<String, Instant> = this
                                .script_inline_outputs
                                .iter()
                                .map(|(id, (_, at))| (id.clone(), *at))
                                .collect();
                            let (tx, rx) = std::sync::mpsc::channel();
                            this.script_refresh_rx = Some(rx);
                            cx.background_executor()
                                .spawn(async move {
                                    let due_script = Store::open(&db_path)
                                        .ok()
                                        .and_then(|store| {
                                            find_due_auto_refresh_script(&store, &last_runs)
                                        });
                                    let _ = tx.send(due_script);
                                })
                                .detach();
                        }
                        if let Some(session) = &this.focus_session {
                            let now = xcast_core::focus::unix_now();
                            if session.is_expired(now) {
                                if let Some(done) = this.focus_session.take() {
                                    let _ = xcast_core::focus::record_history(
                                        &xcast_core::focus::history_path(),
                                        done.into_history_entry(now, true),
                                    );
                                    let _ = xcast_core::focus::FocusSession::clear_file(
                                        &xcast_core::focus::session_path(),
                                    );
                                    this.status = i18n::text("Focus session completed");
                                    if matches!(this.subview, Some(SubView::Focus)) {
                                        this.refresh(cx);
                                    }
                                    cx.notify();
                                }
                            } else if should_enforce_focus_session(session, now)
                                && this.focus_last_enforce.elapsed() >= Duration::from_secs(5)
                            {
                                if let Some(guard) = try_begin_inflight(&this.focus_enforce_inflight)
                                {
                                    this.focus_last_enforce = Instant::now();
                                    let session = session.clone();
                                    cx.background_executor()
                                        .spawn(async move {
                                            let _guard = guard;
                                            let _ = xcast_launcher::platform_ops::enforce_focus_windows(
                                                &session,
                                            );
                                        })
                                        .detach();
                                }
                            }
                        }
                        if has_active_auto_quit_rules(&this.auto_quit_config)
                            && this.auto_quit_last_check.elapsed() >= Duration::from_secs(30)
                        {
                            if let Some(guard) = try_begin_inflight(&this.auto_quit_inflight) {
                                this.auto_quit_last_check = Instant::now();
                                let config = this.auto_quit_config.clone();
                                let tracker = Arc::clone(&this.auto_quit_tracker);
                                let now = xcast_core::focus::unix_now();
                                cx.background_executor()
                                    .spawn(async move {
                                        let _guard = guard;
                                        if let Ok((running, frontmost)) =
                                            xcast_launcher::platform_ops::running_app_ids_and_frontmost()
                                        {
                                            let due = tracker
                                                .lock()
                                                .map(|mut t| {
                                                    t.due_to_quit(
                                                        &config,
                                                        now,
                                                        frontmost.as_deref(),
                                                        &running,
                                                    )
                                                })
                                                .unwrap_or_default();
                                            if !due.is_empty() {
                                                let _ =
                                                    xcast_launcher::platform_ops::polite_quit_apps(
                                                        &due,
                                                    );
                                            }
                                        }
                                    })
                                    .detach();
                            }
                        }
                        if this.backup_schedule_enabled
                            && this.backup_last_check.elapsed() >= Duration::from_secs(300)
                        {
                            if let Some(guard) = try_begin_inflight(&this.backup_inflight) {
                                this.backup_last_check = Instant::now();
                                let db_path = default_db_path();
                                let config_path = xcast_core::BackupScheduleConfig::default_path();
                                let now = xcast_core::focus::unix_now();
                                cx.background_executor()
                                    .spawn(async move {
                                        let _guard = guard;
                                        if let Ok(store) = Store::open(&db_path) {
                                            let _ = xcast_core::run_scheduled_backup_if_due(
                                                &store,
                                                &config_path,
                                                now,
                                                false,
                                            );
                                        }
                                    })
                                    .detach();
                            }
                        }
                        if let Some(rx) = &this.cloud_op_rx {
                            match rx.try_recv() {
                                Ok(Ok(outcome)) => {
                                    this.cloud_op_rx = None;
                                    match outcome {
                                        CloudOpOutcome::Status {
                                            message,
                                            url,
                                            signed_in,
                                            key_id,
                                            key_verified,
                                        } => {
                                            if let Some(dlg) = &mut this.cloud_dialog {
                                                dlg.pending = false;
                                                dlg.mode = CloudDialogMode::Overview;
                                                dlg.cloud_url = url;
                                                dlg.signed_in = signed_in;
                                                dlg.key_id = key_id;
                                                dlg.key_verified = key_verified;
                                                dlg.status_note = message.clone();
                                            }
                                            this.status = message;
                                        }
                                        CloudOpOutcome::CopyKey {
                                            message,
                                            recovery_key,
                                            key_id,
                                        } => {
                                            cx.write_to_clipboard(ClipboardItem::new_string(
                                                recovery_key,
                                            ));
                                            if let Some(dlg) = &mut this.cloud_dialog {
                                                dlg.pending = false;
                                                dlg.mode = CloudDialogMode::Overview;
                                                dlg.key_id = key_id;
                                                dlg.key_verified = Some(true);
                                                dlg.status_note = message.clone();
                                            }
                                            this.status = message;
                                        }
                                        CloudOpOutcome::Wiped => {
                                            if let Some(dlg) = &mut this.cloud_dialog {
                                                dlg.pending = false;
                                                dlg.mode = CloudDialogMode::Overview;
                                                dlg.key_id = None;
                                                dlg.key_verified = None;
                                                dlg.background_sync = false;
                                                dlg.status_note = i18n::text(
                                                    "Cloud sync data wiped; local data on this device was preserved.",
                                                );
                                            }
                                            this.status = i18n::text(
                                                "Cloud sync data wiped; local data on this device was preserved.",
                                            );
                                        }
                                        CloudOpOutcome::TotpSetup { message, info } => {
                                            if let Some(dlg) = &mut this.cloud_dialog {
                                                dlg.pending = false;
                                                dlg.mode = CloudDialogMode::TotpManage;
                                                dlg.totp_setup = Some(info);
                                                dlg.status_note = message.clone();
                                            }
                                            this.status = message;
                                        }
                                        CloudOpOutcome::SessionsLoaded { message, sessions } => {
                                            this.cloud_sessions = sessions;
                                            this.status = message;
                                            if matches!(this.subview, Some(SubView::CloudSessions)) {
                                                this.refresh(cx);
                                            }
                                        }
                                        CloudOpOutcome::TeamLoaded {
                                            message,
                                            teams,
                                            selected_team,
                                            shared_items,
                                            assets,
                                            invitations,
                                        } => {
                                            this.cloud_teams = teams;
                                            this.cloud_active_team = selected_team;
                                            this.cloud_shared_items = shared_items;
                                            this.cloud_shared_assets = assets;
                                            this.cloud_invitations = invitations;
                                            this.status = message;
                                            if matches!(this.subview, Some(SubView::CloudTeam)) {
                                                this.refresh(cx);
                                            }
                                        }
                                        CloudOpOutcome::AuditLoaded {
                                            message,
                                            teams,
                                            selected_team,
                                            entries,
                                        } => {
                                            this.cloud_teams = teams;
                                            this.cloud_active_team = selected_team;
                                            this.cloud_audit_logs = entries;
                                            this.status = message;
                                            if matches!(this.subview, Some(SubView::CloudAuditLogs)) {
                                                this.refresh(cx);
                                            }
                                        }
                                        CloudOpOutcome::EnterpriseLoaded {
                                            message,
                                            teams,
                                            selected_team,
                                            sso,
                                            domains,
                                            scim_tokens,
                                            policy,
                                            clipboard_secret,
                                        } => {
                                            if let Some(secret) = clipboard_secret {
                                                cx.write_to_clipboard(ClipboardItem::new_string(
                                                    secret,
                                                ));
                                            }
                                            this.cloud_teams = teams;
                                            this.cloud_active_team = selected_team;
                                            this.cloud_enterprise_sso = sso.map(|b| *b);
                                            this.cloud_enterprise_domains = domains;
                                            this.cloud_enterprise_scim = scim_tokens;
                                            this.cloud_enterprise_policy = policy.map(|b| *b);
                                            this.status = message;
                                            if matches!(
                                                this.subview,
                                                Some(SubView::CloudEnterpriseAdmin)
                                            ) {
                                                this.refresh(cx);
                                            }
                                        }
                                        CloudOpOutcome::HostedAiLoaded {
                                            message,
                                            teams,
                                            selected_team,
                                            models,
                                            selected_model,
                                            billing,
                                            ledger,
                                        } => {
                                            this.cloud_teams = teams;
                                            this.cloud_active_team = selected_team;
                                            this.cloud_hosted_ai_models = models;
                                            this.cloud_hosted_ai_selected_model = selected_model;
                                            this.cloud_hosted_ai_billing = billing.map(|b| *b);
                                            this.cloud_hosted_ai_ledger = ledger.map(|l| *l);
                                            this.status = message;
                                            if matches!(this.subview, Some(SubView::CloudHostedAi)) {
                                                this.refresh(cx);
                                            }
                                        }
                                        CloudOpOutcome::HostedAiReplied {
                                            message,
                                            model,
                                            content,
                                            billing,
                                            ledger,
                                        } => {
                                            this.cloud_hosted_ai_reply = Some((model, content));
                                            if let Some(b) = billing {
                                                this.cloud_hosted_ai_billing = Some(*b);
                                            }
                                            if let Some(l) = ledger {
                                                this.cloud_hosted_ai_ledger = Some(*l);
                                            }
                                            this.cloud_hosted_ai_prompt
                                                .update(cx, |input, cx| input.set_text("", cx));
                                            this.status = message;
                                            if matches!(this.subview, Some(SubView::CloudHostedAi)) {
                                                this.refresh(cx);
                                            }
                                        }
                                        CloudOpOutcome::StoreLoaded {
                                            message,
                                            index,
                                            safety,
                                            safety_error,
                                            publishers,
                                        } => {
                                            this.store_index = Some(*index);
                                            this.store_safety = safety.map(|s| *s);
                                            this.store_safety_error = safety_error;
                                            this.store_publishers = publishers;
                                            this.status = message;
                                            if matches!(this.subview, Some(SubView::ExtensionStore))
                                            {
                                                this.refresh(cx);
                                            }
                                        }
                                    }
                                    if matches!(this.subview, Some(SubView::SyncCategories)) {
                                        this.refresh(cx);
                                    }
                                    cx.notify();
                                }
                                Ok(Err(err)) => {
                                    this.cloud_op_rx = None;
                                    let msg = err.to_string();
                                    if let Some(dlg) = &mut this.cloud_dialog {
                                        dlg.pending = false;
                                        dlg.status_note = msg.clone();
                                    }
                                    this.status = msg;
                                    cx.notify();
                                }
                                Err(std::sync::mpsc::TryRecvError::Empty) => {}
                                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                                    this.cloud_op_rx = None;
                                    if let Some(dlg) = &mut this.cloud_dialog {
                                        dlg.pending = false;
                                    }
                                }
                            }
                        }
                        if let Some(rx) = &this.sync_rx {
                            match rx.try_recv() {
                                Ok(Ok(report)) => {
                                    this.sync_rx = None;
                                    this.sync_last_run = Instant::now();
                                    if report.downloaded > 0 {
                                        this.clipboard_cache_dirty = true;
                                        this.root_snapshot_dirty = true;
                                        this.refresh(cx);
                                    }
                                    let note = format!(
                                        "{} ({}/{})",
                                        i18n::text("Cloud sync complete"),
                                        report.downloaded,
                                        report.uploaded
                                    );
                                    if let Some(dlg) = &mut this.cloud_dialog {
                                        dlg.pending = false;
                                        dlg.status_note = note.clone();
                                    }
                                    if report.downloaded > 0 || report.uploaded > 0 {
                                        this.status = note;
                                    }
                                    cx.notify();
                                }
                                Ok(Err(err)) => {
                                    this.sync_rx = None;
                                    this.sync_last_run = Instant::now();
                                    let msg = err.to_string();
                                    if let Some(dlg) = &mut this.cloud_dialog {
                                        dlg.pending = false;
                                        dlg.status_note = msg.clone();
                                    }
                                    this.status = msg;
                                    cx.notify();
                                }
                                Err(std::sync::mpsc::TryRecvError::Empty) => {}
                                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                                    this.sync_rx = None;
                                }
                            }
                        } else if this.sync_last_run.elapsed() >= Duration::from_secs(60)
                            && this.store.sync_enabled().unwrap_or(false)
                        {
                            this.sync_last_run = Instant::now();
                            let _ = this.spawn_cloud_sync(false, cx);
                        }
                        if this.clipboard_capture_enabled
                            && this.clipboard_last_poll.elapsed() >= Duration::from_millis(500)
                        {
                            this.clipboard_last_poll = Instant::now();
                            let current_change_count = system_clipboard_change_count();
                            if should_poll_clipboard(
                                this.clipboard_last_change_count,
                                current_change_count,
                            ) {
                                if let Some(count) = current_change_count {
                                    this.clipboard_last_change_count = Some(count);
                                }
                                match cx.read_from_clipboard().and_then(|item| item.text()) {
                                    Some(text) if !text.is_empty() => {
                                        if text.len() > MAX_CLIPBOARD_POLL_TEXT_BYTES {
                                            this.clipboard_last_text = None;
                                        } else if should_capture_clipboard_text(
                                            this.clipboard_last_text.as_deref(),
                                            &text,
                                        ) {
                                            this.clipboard_last_text = Some(text.clone());
                                            let clip = xcast_core::ClipboardItem {
                                                text: Some(text),
                                                ..Default::default()
                                            };
                                            if let Ok(true) = this.store.capture_clipboard(
                                                &clip,
                                                xcast_core::focus::unix_now(),
                                            ) {
                                                this.clipboard_cache_dirty = true;
                                                this.clipboard_selected_preview = None;
                                                if matches!(
                                                    this.subview,
                                                    Some(SubView::ClipboardHistory { .. })
                                                ) {
                                                    this.refresh(cx);
                                                }
                                            }
                                        }
                                    }
                                    _ => {
                                        this.clipboard_last_text = None;
                                    }
                                }
                            }
                        }
                        if (this.clipboard_capture_enabled
                            || matches!(this.subview, Some(SubView::ClipboardHistory { .. })))
                            && this.clipboard_last_prune.elapsed() >= Duration::from_secs(60)
                        {
                            this.spawn_clipboard_prune(cx);
                        }
                        if this.emoji_ai.poll() && this.emoji_picker {
                            this.refresh(cx);
                            if this.emoji_ai_showing && this.editor.is_none() && this.emoji_keyword_editor.is_none() && this.emoji_variant_source.is_none() && this.results.len() > this.emoji_local_count {
                                this.selected = this.emoji_local_count;
                                this.scroll.scroll_to_item(this.selected_scroll_index(), ScrollStrategy::Top);
                                cx.notify();
                            }
                        }
                        if should_run_background_scan(
                            this.last_scan.elapsed(),
                            BACKGROUND_SCAN_INTERVAL,
                            this.window_was_active,
                            !this.applications.is_empty(),
                        ) {
                            this.scan(cx);
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        cx.activate(true);
    });
    Ok(())
}

fn format_region_summary(settings: &xcast_core::GeneralSettings) -> String {
    let defaults = settings.region_defaults();
    let date_order = if defaults.day_first {
        "DD/MM/YYYY"
    } else {
        "MM/DD/YYYY"
    };
    let units = if defaults.metric { "Metric" } else { "Imperial" };
    match settings.region.as_deref() {
        Some(code) => {
            let name = xcast_core::SUPPORTED_REGIONS
                .iter()
                .find(|r| r.code == code)
                .map(|r| r.name)
                .unwrap_or(code);
            format!("{code} — {name} · {date_order} · {units} · {}", defaults.currency)
        }
        None => format!(
            "{} · {date_order} · {units} · {}",
            i18n::text("System Default"),
            defaults.currency
        ),
    }
}

fn format_stock_endpoint_summary(
    settings: &xcast_core::calculator_online::OnlineCalculatorSettings,
) -> String {
    let endpoint = settings
        .stock_api_url
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|raw| {
            url::Url::parse(raw)
                .ok()
                .and_then(|u| u.host_str().map(str::to_owned))
                .unwrap_or_else(|| raw.to_owned())
        })
        .unwrap_or_else(|| i18n::text("Endpoint not configured"));
    let key_state = if settings
        .stock_api_key
        .as_deref()
        .is_some_and(|k| !k.trim().is_empty())
    {
        i18n::text("API key: Configured (hidden)")
    } else {
        i18n::text("API key: None")
    };
    format!("{endpoint} · {key_state}")
}

/// Rewrites ambiguous numeric date tokens (`DD/MM/YYYY` or `DD-MM-YYYY` where both day and month
/// are `1..=12` and year is 4 digits) to European dot format (`DD.MM.YYYY`), which
/// `xcast_core::calculator_dates::parse_numeric_date` always interprets as day-first.
fn rewrite_day_first_date_tokens(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;
    let mut changed = false;

    while i < bytes.len() {
        let at_boundary = i == 0 || !bytes[i - 1].is_ascii_alphanumeric();
        if at_boundary && bytes[i].is_ascii_digit() {
            if let Some((end, replacement)) = try_rewrite_numeric_date_at(input, i) {
                out.push_str(&replacement);
                i = end;
                changed = true;
                continue;
            }
        }
        let ch = input[i..].chars().next()?;
        out.push(ch);
        i += ch.len_utf8();
    }

    changed.then_some(out)
}

fn try_rewrite_numeric_date_at(input: &str, start: usize) -> Option<(usize, String)> {
    let bytes = input.as_bytes();
    let mut p = start;
    while p < bytes.len() && bytes[p].is_ascii_digit() {
        p += 1;
    }
    let first_len = p - start;
    if !(1..=2).contains(&first_len) || p >= bytes.len() {
        return None;
    }
    let sep = bytes[p];
    if sep != b'/' && sep != b'-' {
        return None;
    }
    let second_start = p + 1;
    let mut q = second_start;
    while q < bytes.len() && bytes[q].is_ascii_digit() {
        q += 1;
    }
    let second_len = q - second_start;
    if !(1..=2).contains(&second_len) || q >= bytes.len() || bytes[q] != sep {
        return None;
    }
    let year_start = q + 1;
    let mut r = year_start;
    while r < bytes.len() && bytes[r].is_ascii_digit() {
        r += 1;
    }
    if r - year_start != 4 {
        return None;
    }
    if r < bytes.len()
        && (bytes[r].is_ascii_alphanumeric() || bytes[r] == sep || bytes[r] == b'.')
    {
        return None;
    }
    let first: u32 = input[start..p].parse().ok()?;
    let second: u32 = input[second_start..q].parse().ok()?;
    if (1..=12).contains(&first) && (1..=12).contains(&second) {
        let dot_date = format!(
            "{}.{}.{}",
            &input[start..p],
            &input[second_start..q],
            &input[year_start..r]
        );
        return Some((r, dot_date));
    }
    None
}

fn evaluate_calculator_for_region(query: &str, day_first: bool) -> Option<Entry> {
    if day_first {
        let trimmed = query.trim();
        let original = trimmed.strip_prefix('=').unwrap_or(trimmed).trim();
        if let Some(rewritten) = rewrite_day_first_date_tokens(trimmed) {
            if let Some(mut entry) = xcast_core::calculator_entry(&rewritten) {
                entry.id = format!("calculator:{original}");
                entry.subtitle = format!("Copy result · {original}");
                return Some(entry);
            }
        }
    }
    xcast_core::calculator_entry(query)
}

fn online_calc_query_allowed(
    query: &str,
    settings: &xcast_core::calculator_online::OnlineCalculatorSettings,
) -> bool {
    match xcast_core::calculator_online::parse_online_query(query) {
        Some(xcast_core::calculator_online::OnlineCalcQuery::Stock { .. }) => {
            settings.enabled && settings.enable_stock_quotes
        }
        Some(_) => settings.enabled,
        None => false,
    }
}

fn evaluate_root_online_calc_offline_guard(
    query: &str,
    settings: &xcast_core::calculator_online::OnlineCalculatorSettings,
) -> Option<&'static str> {
    match xcast_core::calculator_online::parse_online_query(query)? {
        xcast_core::calculator_online::OnlineCalcQuery::Stock { .. } => {
            if !settings.enabled || !settings.enable_stock_quotes {
                Some("Stock quotes are disabled — open Online Calculator Settings to opt in with a BYO HTTPS endpoint")
            } else {
                None
            }
        }
        _ => {
            if !settings.enabled {
                Some("Online calculator is disabled — open Online Calculator Settings to opt in")
            } else {
                None
            }
        }
    }
}

fn fallback_command_id_from_entry(entry: &Entry) -> Option<String> {
    if let Some(id) = entry.id.strip_prefix("xcast:fallback:") {
        return Some(id.to_owned());
    }
    if entry.id.starts_with("fallback:cmd:") && !entry.target.trim().is_empty() {
        return Some(entry.target.trim().to_owned());
    }
    None
}

fn reorder_fallback_command(
    config: &mut xcast_core::fallback_commands::FallbackConfig,
    id: &str,
    move_up: bool,
    enabled_only: bool,
) -> bool {
    let Some(pos) = config.commands.iter().position(|c| c.id == id) else {
        return false;
    };
    let swap_pos = if move_up {
        config.commands[..pos]
            .iter()
            .rposition(|c| !enabled_only || c.enabled)
    } else {
        config.commands[pos + 1..]
            .iter()
            .position(|c| !enabled_only || c.enabled)
            .map(|offset| pos + 1 + offset)
    };
    let Some(target) = swap_pos else {
        return false;
    };
    config.commands.swap(pos, target);
    true
}

fn read_snippets_for_import(
    path: &Path,
    source: SnippetImportSource,
) -> Result<(String, Vec<xcast_core::snippet_json::SnippetJson>)> {
    const MAX_SNIPPET_IMPORT_BYTES: usize = 8 * 1024 * 1024;
    let read_regular_bounded = |p: &Path| -> Result<Vec<u8>> {
        let meta = std::fs::symlink_metadata(p)?;
        anyhow::ensure!(
            !meta.file_type().is_symlink(),
            "Refusing to follow symlink when importing snippets"
        );
        anyhow::ensure!(
            meta.is_file(),
            "Snippet import path must be a regular file"
        );
        use std::io::Read as _;
        let mut bytes = Vec::new();
        std::fs::File::open(p)?
            .take((MAX_SNIPPET_IMPORT_BYTES + 1) as u64)
            .read_to_end(&mut bytes)?;
        anyhow::ensure!(
            bytes.len() <= MAX_SNIPPET_IMPORT_BYTES,
            "Snippet import file exceeds 8 MiB limit"
        );
        Ok(bytes)
    };
    match source {
        SnippetImportSource::Alfred => {
            let items = xcast_core::snippet_json::read_alfred_snippets(path)?;
            Ok(("Alfred Snippets".to_owned(), items))
        }
        SnippetImportSource::MacosTextReplacements => {
            let meta = std::fs::symlink_metadata(path)?;
            anyhow::ensure!(
                !meta.file_type().is_symlink(),
                "Refusing to follow symlink when importing snippets"
            );
            anyhow::ensure!(
                meta.is_file(),
                "Snippet import path must be a regular file"
            );
            let items = xcast_core::snippet_json::read_macos_text_replacements_plist(path)?;
            Ok(("macOS Text Replacements".to_owned(), items))
        }
        SnippetImportSource::Auto => {
            let meta = std::fs::symlink_metadata(path)?;
            anyhow::ensure!(
                !meta.file_type().is_symlink(),
                "Refusing to follow symlink when importing snippets"
            );
            if meta.is_dir() {
                let items = xcast_core::snippet_json::read_alfred_snippets(path)?;
                return Ok(("Alfred Snippets".to_owned(), items));
            }
            anyhow::ensure!(
                meta.is_file(),
                "Snippet import path must be a regular file or Alfred snippet directory"
            );
            let bytes = read_regular_bounded(path)?;
            if path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("plist"))
            {
                let items = xcast_core::snippet_json::parse_macos_text_replacements_plist(&bytes)?;
                return Ok(("macOS Text Replacements".to_owned(), items));
            }
            let trimmed = bytes
                .iter()
                .copied()
                .skip_while(|b| b.is_ascii_whitespace())
                .take(16)
                .collect::<Vec<_>>();
            if trimmed.starts_with(b"<?xml") || trimmed.starts_with(b"<plist") {
                let items =
                    xcast_core::snippet_json::parse_macos_text_replacements_plist(&bytes)?;
                return Ok(("macOS Text Replacements".to_owned(), items));
            }
            if let Ok(items) = xcast_core::snippet_json::parse(&bytes) {
                return Ok(("XCast / Raycast JSON".to_owned(), items));
            }
            if let Ok(items) = xcast_core::snippet_json::parse_alfred_snippet_json(&bytes) {
                return Ok(("Alfred Snippets".to_owned(), items));
            }
            xcast_core::snippet_json::parse(&bytes)
                .map(|items| ("XCast / Raycast JSON".to_owned(), items))
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ExtensionCommandRef {
    id: String,
    title: String,
    subtitle: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ExtensionGroup {
    id: String,
    title: String,
    description: String,
    commands: Vec<ExtensionCommandRef>,
}

fn is_always_enabled_command(id: &str) -> bool {
    matches!(id, "xcast:settings" | "xcast:extensions")
}

fn extension_group_counts(
    group: &ExtensionGroup,
    prefs: &HashMap<String, xcast_core::LauncherPreference>,
) -> (usize, usize) {
    let total = group.commands.len();
    let enabled = group
        .commands
        .iter()
        .filter(|c| is_always_enabled_command(&c.id) || !prefs.get(&c.id).is_some_and(|p| p.disabled))
        .count();
    (enabled, total)
}

fn set_extension_commands_disabled(
    store: &Store,
    command_ids: &[String],
    disabled: bool,
) -> Result<usize> {
    let existing = store.launcher_preferences()?;
    let mut updated = 0usize;
    for id in command_ids {
        if is_always_enabled_command(id) {
            continue;
        }
        let mut pref = existing.get(id).cloned().unwrap_or_default();
        pref.disabled = disabled;
        store.set_launcher_preference(id, &pref)?;
        updated += 1;
    }
    Ok(updated)
}

fn collect_extension_groups_for_entries(
    scripts: &[Entry],
    ai_commands: &[xcast_core::ai_commands::AiCommand],
) -> Vec<ExtensionGroup> {
    let cmd = |id: &str, title: &str, subtitle: &str| ExtensionCommandRef {
        id: id.to_owned(),
        title: title.to_owned(),
        subtitle: subtitle.to_owned(),
    };
    let mut window_cmds = vec![
        cmd("xcast:window-switcher", "Switch Windows", "List and focus open desktop windows"),
        cmd("xcast:window-layouts", "Window Layouts", "Capture and apply multi-window layouts"),
        cmd("xcast:win-restore", "Window: Restore Last Position", "Undo last window resize or move"),
    ];
    for spec in xcast_launcher::window_tiling::BUILTIN_WINDOW_TILING_COMMANDS {
        window_cmds.push(cmd(spec.id, spec.title, spec.subtitle));
    }
    for preset in xcast_core::window_layouts::WindowPreset::ALL {
        window_cmds.push(ExtensionCommandRef {
            id: format!("xcast:win:{}", preset.id()),
            title: preset.title().to_owned(),
            subtitle: preset.subtitle().to_owned(),
        });
    }

    let mut ai_cmds = vec![
        cmd("xcast:ai-commands", "AI Commands", "Ask, summarize, translate and rewrite"),
        cmd("xcast:popout-ai-chat", "Open AI Chat Window", "Pop out standalone AI Chat workspace"),
        cmd("xcast:translate", "Translate", "Translate text with your configured AI provider"),
        cmd("xcast:dictate", "Dictate", "Format transcripts with styles and AI cleanup"),
        cmd("xcast:generate-image", "Generate Image", "Generate AI images locally"),
        cmd("xcast:cli-providers", "CLI AI Providers", "Detect Claude Code / Codex CLI profiles"),
    ];
    for c in ai_commands {
        let entry = c.root_entry();
        ai_cmds.push(ExtensionCommandRef {
            id: entry.id,
            title: entry.title,
            subtitle: entry.subtitle,
        });
    }

    let mut groups = vec![
        ExtensionGroup {
            id: "builtin:window-management".into(),
            title: "Window Management".into(),
            description: "Window presets, switcher, and saved layouts".into(),
            commands: window_cmds,
        },
        ExtensionGroup {
            id: "builtin:ai-translator".into(),
            title: "AI & Translator".into(),
            description: "AI chat, commands, translation, dictation, and image generation".into(),
            commands: ai_cmds,
        },
        ExtensionGroup {
            id: "builtin:utilities".into(),
            title: "Productivity & Utilities".into(),
            description: "Clipboard history, notes, calculator, emoji, and focus".into(),
            commands: vec![
                cmd("xcast:clipboard-history", "Clipboard History", "Browse, search, pin and copy clips"),
                cmd("xcast:popout-notes", "Open Notes Window", "Standalone Markdown & Checklist Notes"),
                cmd("xcast:create-daily-note", "Create Daily Note", "Open or create today's dated Daily Note"),
                cmd("xcast:wrapped-2026", "Wrapped 2026", "Local account-free summary and wallpaper export"),
                cmd("xcast:import-mcp-servers", "Import MCP Servers", "Import MCP server configs from local AI clients"),
                cmd("xcast:calculator-history", "Calculator History", "Browse and manage recent calculations"),
                cmd("xcast:online-calculator", "Online Calculator Settings", "Weather, distance, flight, and BYO stock quotes"),
                cmd("xcast:emoji-symbols", "Search Emoji & Symbols", "Browse emoji and Unicode symbols"),
                cmd("xcast:focus", "Focus Mode", "Sleep-aware Focus timer"),
                cmd("xcast:keep-awake", "Keep Awake", "Prevent system and display sleep"),
                cmd("xcast:fallback-commands", "Fallback Commands", "Root Search fallback web searches"),
            ],
        },
        ExtensionGroup {
            id: "builtin:system-files".into(),
            title: "Files, Processes & System".into(),
            description: "Local file search, process manager, games, and system commands".into(),
            commands: vec![
                cmd("xcast:file-search", "File Search", "Search local files"),
                cmd("xcast:processes", "Kill Process", "Inspect and quit running processes"),
                cmd("xcast:system-commands", "System Commands", "Lock, sleep, volume, and power actions"),
                cmd("xcast:run-command", "Run Command", "Open paths/URLs or confirm shell commands"),
                cmd("xcast:auto-quit", "Auto Quit Inactive Apps", "Quit idle apps by rule"),
                cmd("xcast:games", "Search Games", "Discover and launch local games"),
            ],
        },
        ExtensionGroup {
            id: "builtin:snippets-backup".into(),
            title: "Snippets, Quicklinks & Import/Export".into(),
            description: "Snippet/Quicklink library, Alfred & macOS imports, and backups".into(),
            commands: vec![
                cmd("xcast:import-snippets", "Import Snippets", "Import XCast/Raycast, Alfred, or macOS plist snippets"),
                cmd("xcast:import-alfred-snippets", "Import Alfred Snippets", "Import Alfred snippet JSON or folder"),
                cmd("xcast:import-macos-text-replacements", "Import macOS Text Replacements", "Import macOS Text Replacements .plist"),
                cmd("xcast:export-snippets", "Export Snippets", "Export snippets JSON"),
                cmd("xcast:import-quicklinks", "Import Quicklinks", "Import quicklinks JSON"),
                cmd("xcast:export-quicklinks", "Export Quicklinks", "Export quicklinks JSON"),
                cmd("xcast:quicklink-library", "Quicklink Library", "Install curated Quicklink presets"),
                cmd("xcast:browse-tags", "Filter by Tag", "Browse Quicklinks and Snippets by tag"),
                cmd("xcast:backup-export", "Export Local Backup", "Export local backup JSON"),
                cmd("xcast:backup-import", "Import Local Backup", "Restore local backup JSON"),
                cmd("xcast:backup-schedule", "Scheduled Local Backups", "Automatic daily/weekly backups"),
                cmd("xcast:rayconfig-export", "Export Raycast Config (.rayconfig)", "Export portable bundle"),
                cmd("xcast:rayconfig-import", "Import Raycast Config (.rayconfig)", "Import portable bundle"),
            ],
        },
        ExtensionGroup {
            id: "builtin:cloud-enterprise".into(),
            title: "Cloud, Team & Store".into(),
            description: "Opt-in cloud sync, team sharing, Extension Store, and enterprise admin".into(),
            commands: vec![
                cmd("xcast:sync-categories", "Sync Categories", "Choose cloud sync categories"),
                cmd("xcast:cloud-sync", "Cloud Account & Sync", "Sign in and manage E2EE recovery keys"),
                cmd("xcast:sessions", "Device Sessions", "View and revoke device sessions"),
                cmd("xcast:team-sharing", "Team Sharing & Invitations", "Team shared items and invitations"),
                cmd("xcast:hosted-ai", "Hosted Team AI & Billing", "Team AI prompts and usage ledger"),
                cmd("xcast:extension-store", "Extension Store Catalog", "Browse extension packages (read-only)"),
                cmd("xcast:audit-logs", "Enterprise Audit Logs", "Inspect organization audit logs"),
                cmd("xcast:enterprise-admin", "Enterprise Admin", "Manage org SSO, domains, and SCIM"),
                cmd("xcast:enterprise-policy", "Enterprise Policy Status", "Inspect active policy boundaries"),
            ],
        },
    ];

    if !scripts.is_empty() {
        let mut by_pkg: HashMap<String, Vec<ExtensionCommandRef>> = HashMap::new();
        for s in scripts {
            let pkg = s
                .subtitle
                .split(" · ")
                .next()
                .map(str::trim)
                .filter(|p| !p.is_empty())
                .unwrap_or("Script Commands")
                .to_owned();
            by_pkg.entry(pkg).or_default().push(ExtensionCommandRef {
                id: s.id.clone(),
                title: s.title.clone(),
                subtitle: s.subtitle.clone(),
            });
        }
        let mut pkg_names: Vec<String> = by_pkg.keys().cloned().collect();
        pkg_names.sort();
        for pkg in pkg_names {
            if let Some(cmds) = by_pkg.remove(&pkg) {
                groups.push(ExtensionGroup {
                    id: format!("scripts:{}", pkg.to_lowercase()),
                    title: format!("Scripts: {pkg}"),
                    description: "Registered local script commands".into(),
                    commands: cmds,
                });
            }
        }
    }

    groups
}

fn build_online_calc_entry(res: &xcast_core::calculator_online::OnlineCalcResult) -> Entry {
    Entry {
        id: "calculator:online".into(),
        kind: EntryKind::Calculator,
        title: res.title.clone(),
        subtitle: res.subtitle.clone(),
        target: res.copy_value.clone(),
    }
}

fn resolve_nested_snippet_text(store: &Store, body: &str) -> Result<String> {
    if !body.contains("{snippet") || body.contains(" | ") {
        return Ok(body.to_owned());
    }
    let all_snippets = store
        .list()
        .unwrap_or_default()
        .into_iter()
        .filter(|e| e.kind == EntryKind::Snippet)
        .collect::<Vec<_>>();
    xcast_core::expand_nested_snippets_bounded(body, 8, |name| {
        let mut matches = all_snippets.iter().filter(|e| e.title == name);
        let first = matches.next();
        anyhow::ensure!(matches.next().is_none(), "Ambiguous snippet name: {name}");
        Ok(first.map(|e| e.target.clone()))
    })
}

fn next_clipboard_filter(filter: xcast_core::ClipboardFilter) -> xcast_core::ClipboardFilter {
    use xcast_core::ClipboardFilter::*;
    match filter {
        All => Text,
        Text => Images,
        Images => Links,
        Links => Files,
        Files => Pinned,
        Pinned => All,
    }
}

fn toggle_clipboard_queue(queue: &mut std::collections::VecDeque<String>, id: &str) -> bool {
    if let Some(pos) = queue.iter().position(|existing| existing == id) {
        queue.remove(pos);
        false
    } else {
        queue.push_back(id.to_owned());
        true
    }
}

fn dequeue_clipboard_queue(queue: &mut std::collections::VecDeque<String>) -> Option<String> {
    queue.pop_front()
}

fn clipboard_filter_label(filter: xcast_core::ClipboardFilter) -> String {
    use xcast_core::ClipboardFilter::*;
    i18n::text(match filter {
        All => "All",
        Text => "Text",
        Images => "Images",
        Links => "Links",
        Files => "Files",
        Pinned => "Pinned",
    })
}

const MAX_CLIPBOARD_FILE_CHECKS: usize = 64;
const MAX_CLIPBOARD_PATHS_PER_ITEM: usize = 16;
const CLIPBOARD_FILE_CHECK_BUDGET: Duration = Duration::from_secs(2);
const MAX_CLIPBOARD_POLL_TEXT_BYTES: usize = 1_048_576;

struct InflightGuard(Arc<AtomicBool>);

impl Drop for InflightGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

fn try_begin_inflight(flag: &Arc<AtomicBool>) -> Option<InflightGuard> {
    flag.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .ok()
        .map(|_| InflightGuard(Arc::clone(flag)))
}

#[cfg(target_os = "macos")]
fn system_clipboard_change_count() -> Option<isize> {
    use objc::{msg_send, rc::autoreleasepool, runtime::Class, sel, sel_impl};
    autoreleasepool(|| unsafe {
        let cls = Class::get("NSPasteboard")?;
        let board: *mut objc::runtime::Object = msg_send![cls, generalPasteboard];
        if board.is_null() {
            return None;
        }
        let count: isize = msg_send![board, changeCount];
        Some(count)
    })
}

#[cfg(not(target_os = "macos"))]
fn system_clipboard_change_count() -> Option<isize> {
    None
}

fn should_poll_clipboard(
    last_change_count: Option<isize>,
    current_change_count: Option<isize>,
) -> bool {
    match (last_change_count, current_change_count) {
        (Some(last), Some(current)) => last != current,
        _ => true,
    }
}

fn should_capture_clipboard_text(last_seen: Option<&str>, text: &str) -> bool {
    !text.is_empty() && text.len() <= MAX_CLIPBOARD_POLL_TEXT_BYTES && last_seen != Some(text)
}

fn should_reload_clipboard_cache(
    dirty: bool,
    cached_key: Option<&(String, xcast_core::ClipboardFilter)>,
    query: &str,
    filter: xcast_core::ClipboardFilter,
) -> bool {
    dirty || cached_key.is_none_or(|(q, f)| q != query || *f != filter)
}

fn should_enforce_focus_session(
    session: &xcast_core::focus::FocusSession,
    now_unix: i64,
) -> bool {
    !session.is_expired(now_unix) && !session.is_paused() && session.rules.is_effective()
}

fn has_active_auto_quit_rules(config: &xcast_core::auto_quit::AutoQuitConfig) -> bool {
    config.rules.iter().any(|rule| rule.enabled)
}

fn find_due_auto_refresh_script(
    store: &Store,
    last_runs: &HashMap<String, Instant>,
) -> Option<xcast_core::script_commands::PortableScript> {
    let all = store.list().ok()?;
    for entry in all.into_iter().filter(|e| e.kind == EntryKind::ScriptCommand) {
        if let Ok(script) = xcast_core::script_commands::load_script(store, &entry) {
            if let Some(interval) = script.automatic_refresh_interval() {
                let due = last_runs
                    .get(&entry.id)
                    .is_none_or(|at| at.elapsed() >= interval);
                if due {
                    return Some(script);
                }
            }
        }
    }
    None
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ClipboardFileAvailability {
    Available,
    PartialMissing { missing: usize, total: usize },
    Missing,
}

fn clipboard_item_paths(item: &xcast_core::ClipboardListItem) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    let mut seen = HashSet::new();
    for raw in item.file_paths.iter().chain(item.file_path.iter()) {
        let trimmed = raw.trim();
        if trimmed.is_empty() || paths.len() >= MAX_CLIPBOARD_PATHS_PER_ITEM {
            continue;
        }
        if seen.insert(trimmed.to_owned()) {
            paths.push(PathBuf::from(trimmed));
        }
    }
    paths
}

fn check_clipboard_file_batch(
    targets: Vec<(String, Vec<PathBuf>)>,
    budget: Duration,
) -> HashMap<String, ClipboardFileAvailability> {
    let started = Instant::now();
    let mut out = HashMap::new();
    for (id, paths) in targets.into_iter().take(MAX_CLIPBOARD_FILE_CHECKS) {
        if started.elapsed() >= budget {
            break;
        }
        if paths.is_empty() {
            continue;
        }
        let total = paths.len();
        let mut missing = 0usize;
        for path in paths.into_iter().take(MAX_CLIPBOARD_PATHS_PER_ITEM) {
            if started.elapsed() >= budget {
                break;
            }
            if std::fs::metadata(&path).is_err() {
                missing += 1;
            }
        }
        let state = if missing == 0 {
            ClipboardFileAvailability::Available
        } else if missing >= total {
            ClipboardFileAvailability::Missing
        } else {
            ClipboardFileAvailability::PartialMissing { missing, total }
        };
        out.insert(id, state);
    }
    out
}

fn apply_clipboard_file_check_result(
    current_gen: u64,
    msg_gen: u64,
    requested_ids: Vec<String>,
    updates: HashMap<String, ClipboardFileAvailability>,
    inflight: &mut HashSet<String>,
    status: &mut HashMap<String, ClipboardFileAvailability>,
) -> bool {
    if msg_gen != current_gen {
        return false;
    }
    for id in requested_ids {
        inflight.remove(&id);
    }
    if updates.is_empty() {
        return false;
    }
    status.extend(updates);
    true
}

fn clipboard_file_badge_label(availability: ClipboardFileAvailability) -> Option<String> {
    match availability {
        ClipboardFileAvailability::Available => None,
        ClipboardFileAvailability::Missing => Some(i18n::text("File Missing")),
        ClipboardFileAvailability::PartialMissing { missing, total } => {
            Some(format!("{} {missing}/{total}", i18n::text("Missing")))
        }
    }
}

fn clipboard_entry_row_with_availability(
    item: &xcast_core::ClipboardListItem,
    availability: Option<ClipboardFileAvailability>,
) -> Entry {
    let preview = item
        .display_title()
        .or_else(|| {
            let trimmed = item.preview_text.trim();
            (!trimmed.is_empty()).then_some(trimmed)
        })
        .or_else(|| {
            item.file_path
                .as_deref()
                .or_else(|| item.file_paths.first().map(String::as_str))
        })
        .unwrap_or("Clipboard item")
        .trim()
        .chars()
        .take(80)
        .collect::<String>();
    let title = if item.pinned {
        format!("★ {preview}")
    } else {
        preview
    };
    let mut subtitle = item
        .source_app
        .clone()
        .unwrap_or_else(|| i18n::text("Clipboard History"));
    if let Some(badge) = availability.and_then(clipboard_file_badge_label) {
        subtitle = format!("[{badge}] {subtitle}");
    }
    Entry {
        id: format!("clip:{}", item.id),
        kind: EntryKind::Command,
        title,
        subtitle,
        target: item.id.clone(),
    }
}

fn game_entry_row(game: &xcast_core::games::GameEntry) -> Entry {
    let detail = if game.available {
        game.install_dir
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| i18n::text("Ready"))
    } else {
        game.unavailable_reason
            .clone()
            .unwrap_or_else(|| i18n::text("Drive or folder unavailable"))
    };
    Entry {
        id: game.id.clone(),
        kind: EntryKind::Command,
        title: game.title.clone(),
        subtitle: format!("{} · {detail}", game.launcher.label()),
        target: game.launch_uri.clone(),
    }
}

#[cfg(test)]
fn format_root_subtitle(
    entry: &Entry,
    tags: &[String],
    note: Option<&xcast_core::notes::NoteRecord>,
) -> String {
    let checklist = note.and_then(|rec| note_checklist_counts(&rec.entry.target));
    format_root_subtitle_with_checklist(entry, tags, note, checklist)
}

fn format_root_subtitle_with_checklist(
    entry: &Entry,
    tags: &[String],
    note: Option<&xcast_core::notes::NoteRecord>,
    checklist: Option<(usize, usize)>,
) -> String {
    match entry.kind {
        EntryKind::Note => {
            let mut parts = vec![i18n::text("Note")];
            if let Some(rec) = note {
                if rec.pinned {
                    parts.push("★".into());
                }
                if let Some((done, total)) = checklist {
                    parts.push(format!("[{done}/{total}]"));
                }
            }
            parts.join(" · ")
        }
        EntryKind::Snippet => {
            let mut parts = vec![i18n::text("Snippet")];
            if !tags.is_empty() {
                parts.push(
                    tags.iter()
                        .map(|t| format!("#{t}"))
                        .collect::<Vec<_>>()
                        .join(" "),
                );
            }
            parts.join(" · ")
        }
        EntryKind::Quicklink => {
            let mut base = i18n::entry_subtitle(entry);
            if !tags.is_empty() {
                let badge = tags
                    .iter()
                    .map(|t| format!("#{t}"))
                    .collect::<Vec<_>>()
                    .join(" ");
                base = format!("{base} · {badge}");
            }
            base
        }
        _ => i18n::entry_subtitle(entry),
    }
}

fn backup_document_summary(doc: &xcast_core::BackupDocument) -> xcast_core::BackupSummary {
    let mut summary = xcast_core::BackupSummary::default();
    for item in &doc.documents {
        match item.entry.kind {
            EntryKind::Snippet => summary.snippets += 1,
            EntryKind::Quicklink => summary.quicklinks += 1,
            EntryKind::Note => summary.notes += 1,
            _ => {}
        }
    }
    summary.launcher_preferences = doc.launcher_preferences.len();
    summary.favorites = doc.favorites.len();
    summary
}

#[cfg(test)]
fn filter_calculator_history(items: &[Entry], query: &str) -> Vec<Entry> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return items.to_vec();
    }
    items
        .iter()
        .filter(|entry| {
            entry.title.to_lowercase().contains(&query)
                || entry.subtitle.to_lowercase().contains(&query)
                || entry.target.to_lowercase().contains(&query)
        })
        .cloned()
        .collect()
}

#[cfg(test)]
mod ai_cli_tests {
    #[test]
    fn shortcut_keycaps_split_modifiers_and_normalize_enter() {
        assert_eq!(super::shortcut_keycaps(""), Vec::<String>::new());
        assert_eq!(super::shortcut_keycaps("Enter"), vec!["↵"]);
        assert_eq!(super::shortcut_keycaps("Ctrl+,"), vec!["Ctrl", ","]);
        assert_eq!(
            super::shortcut_keycaps("Ctrl+Shift+C"),
            vec!["Ctrl", "Shift", "C"]
        );
        assert_eq!(super::shortcut_keycaps("Ctrl+Enter"), vec!["Ctrl", "↵"]);
    }

    #[test]
    fn hotkey_toggle_and_cloud_dialog_escape_layers() {
        use super::{cloud_dialog_escape_should_step_back, launcher_hotkey_should_hide, CloudDialogMode};
        assert!(launcher_hotkey_should_hide(true));
        assert!(!launcher_hotkey_should_hide(false));
        assert!(!cloud_dialog_escape_should_step_back(CloudDialogMode::Overview));
        for submode in [
            CloudDialogMode::Url,
            CloudDialogMode::PasswordLogin,
            CloudDialogMode::OidcSso,
            CloudDialogMode::SamlSso,
            CloudDialogMode::ImportKey,
            CloudDialogMode::ConfirmWipe,
            CloudDialogMode::TotpManage,
        ] {
            assert!(cloud_dialog_escape_should_step_back(submode));
        }
    }

    #[test]
    fn inactive_deactivation_hides_launcher_unless_dialog_active() {
        use super::{should_hide_main_window_on_deactivation, NativeDialogGuard};
        use std::sync::{
            atomic::{AtomicUsize, Ordering},
            Arc,
        };

        assert!(should_hide_main_window_on_deactivation(true, false, false));
        assert!(!should_hide_main_window_on_deactivation(false, false, false));
        assert!(!should_hide_main_window_on_deactivation(true, true, false));
        assert!(!should_hide_main_window_on_deactivation(true, false, true));

        let depth = Arc::new(AtomicUsize::new(0));
        {
            let _outer = NativeDialogGuard::new(Arc::clone(&depth));
            assert_eq!(depth.load(Ordering::Acquire), 1);
            {
                let _inner = NativeDialogGuard::new(Arc::clone(&depth));
                assert_eq!(depth.load(Ordering::Acquire), 2);
            }
            assert_eq!(depth.load(Ordering::Acquire), 1);
        }
        assert_eq!(depth.load(Ordering::Acquire), 0);
    }

    #[test]
    fn argument_option_navigation_starts_unselected_and_wraps() {
        let options = vec!["one".to_string(), "two".to_string()];
        assert_eq!(super::next_argument_option(&options, "", true), "one");
        assert_eq!(super::next_argument_option(&options, "", false), "two");
        assert_eq!(super::next_argument_option(&options, "two", true), "one");
        assert_eq!(super::next_argument_option(&options, "one", false), "two");
        let duplicates = vec!["one".to_string(), "one".to_string(), "two".to_string()];
        assert_eq!(super::next_argument_option(&duplicates, "one", true), "two");
        assert_eq!(super::next_argument_option(&duplicates, "two", false), "one");
        let same = vec!["one".to_string(), "one".to_string()];
        assert_eq!(super::next_argument_option(&same, "one", true), "one");
        assert_eq!(super::next_argument_option(&same, "one", false), "one");
        let interspersed = vec!["a".to_string(), "b".to_string(), "a".to_string(), "c".to_string()];
        assert_eq!(super::next_argument_option(&interspersed, "b", true), "c");
        assert_eq!(super::next_argument_option(&interspersed, "c", false), "b");
    }

    #[test]
    fn quicklink_open_with_is_validated_and_resolved() {
        let store = xcast_core::Store::open(std::path::Path::new(":memory:")).unwrap();
        let entry = xcast_core::Entry { id: "link:test".into(), kind: xcast_core::EntryKind::Quicklink, title: "Test".into(), subtitle: String::new(), target: "https://example.com".into() };
        store.upsert(&entry).unwrap();
        assert_eq!(super::resolve_quicklink_application(&store, &entry).unwrap(), None);
        store.set_quicklink_metadata(&entry.id, Some("star"), Some("Safari")).unwrap();
        assert_eq!(super::resolve_quicklink_application(&store, &entry).unwrap().as_deref(), Some("Safari"));
        store.set_quicklink_metadata(&entry.id, Some("star"), Some("-unsafe-flag")).unwrap();
        assert!(super::resolve_quicklink_application(&store, &entry).is_err());
    }

    use super::*;

    #[test]
    fn ai_variant_keyword_uses_original_query_only_for_family_members() {
        assert_eq!(emoji_variant_ai_keyword(Some("approval"), "👍", "👍🏿"), Some("approval"));
        assert_eq!(emoji_variant_ai_keyword(Some("approval"), "👍", "🚀"), None);
        assert_eq!(emoji_variant_ai_keyword(None, "👍", "👍🏿"), None);
    }

    #[test]
    fn emoji_ai_display_is_opt_in_and_stable_after_saved_keyword_matches() {
        assert!(!should_show_emoji_ai(false, false, "sunny mood", true, false, false));
        assert!(!should_show_emoji_ai(true, false, " ", true, false, false));
        assert!(!should_show_emoji_ai(true, true, "sunny mood", true, false, false));
        assert!(!should_show_emoji_ai(true, true, "sunny mood", false, true, true));
        assert!(should_show_emoji_ai(true, false, "sunny mood", true, false, false));
        assert!(!should_show_emoji_ai(true, false, "sun", false, false, false));
        assert!(should_show_emoji_ai(true, false, "sun", false, false, true));
        assert!(should_show_emoji_ai(true, false, "sunny mood", false, true, false));
        assert!(!should_show_emoji_ai(true, false, "sunny mood", false, false, false));
    }

    #[test]
    fn emoji_ai_entries_preserve_catalog_identity_and_order() {
        use xcast_core::emoji_symbols::EmojiLocale::English;
        let values = vec!["🚀".to_owned(), "not a symbol".to_owned(), "👍🏿".to_owned()];
        let entries = emoji_ai_entries(&values, English);
        assert_eq!(entries.iter().map(|entry| entry.target.as_str()).collect::<Vec<_>>(), ["🚀", "👍🏿"]);
    }

    #[test]
    fn emoji_grid_navigation_respects_section_boundaries() {
        assert_eq!(emoji_grid_move(2, 9, 3, true, 4, "down"), 5);
        assert_eq!(emoji_grid_move(5, 9, 3, true, 4, "up"), 2);
        assert_eq!(emoji_grid_move(2, 9, 3, true, 4, "right"), 3);
        assert_eq!(emoji_scroll_index(3, 3, true, 4), 3);
        assert_eq!(emoji_scroll_index(0, 0, true, 4), 1);
    }

    #[test]
    fn emoji_horizontal_navigation_wraps_rows_and_sections_but_not_ends() {
        assert_eq!(emoji_grid_move(0, 12, 4, true, 8, "left"), 0);
        assert_eq!(emoji_grid_move(3, 12, 4, true, 8, "right"), 4);
        assert_eq!(emoji_grid_move(4, 12, 4, true, 8, "left"), 3);
        assert_eq!(emoji_grid_move(11, 12, 4, true, 8, "right"), 11);
        assert_eq!(emoji_grid_move(7, 18, 18, false, 8, "right"), 8);
        assert_eq!(emoji_grid_move(8, 18, 18, false, 8, "left"), 7);
        assert_eq!(emoji_grid_move(0, 0, 0, false, 8, "right"), 0);
    }

    #[test]
    fn emoji_loading_virtual_tile_navigates_without_a_catalog_entry() {
        let entries = emoji_ai_entries(&["🚀".into(), "👍".into(), "🎉".into(), "😀".into()], xcast_core::emoji_symbols::EmojiLocale::English);
        let tile = entries.len();
        assert!(entries.get(tile).is_none());
        assert_eq!(emoji_grid_move(tile, tile + 1, tile, true, 8, "left"), 3);
        assert_eq!(emoji_grid_move(tile, tile + 1, tile, true, 8, "up"), 0);
        assert_eq!(emoji_grid_move(0, 1, 0, true, 8, "left"), 0);
        assert_eq!(emoji_scroll_index(tile, tile, true, 8), 3);
    }

    #[test]
    fn learned_local_duplicate_keeps_ai_selection() {
        use xcast_core::emoji_symbols::EmojiLocale::English;
        let values = vec!["🚀".to_owned(), "👍".to_owned()];
        let mut results = emoji_ai_entries(&values[..1], English);
        results.extend(emoji_ai_entries(&values, English));
        assert_eq!(emoji_ai_selection(&results, 1, &results[0].id), Some(1));
        assert_eq!(emoji_ai_selection(&results, 1, "missing"), None);
    }

    #[test]
    fn variant_source_returns_to_its_original_section() {
        use xcast_core::emoji_symbols::EmojiLocale::English;
        let results = emoji_ai_entries(&["👍".into(), "👍".into(), "👍🏻".into()], English);
        let id = Some(results[0].id.as_str());
        assert_eq!(emoji_source_selection(&results, 1, true, false, id), 0);
        assert_eq!(emoji_source_selection(&results, 1, true, true, id), 1);
        assert_eq!(emoji_source_selection(&results[..1], 1, true, true, id), 0);
        assert_eq!(emoji_source_selection(&[], 0, true, true, None), 0);
    }

    #[test]
    fn emoji_section_copy_preserves_order_and_section_identity() {
        use xcast_core::emoji_symbols::EmojiLocale::English;
        let values = vec!["🚀".to_owned(), "👍🏻".to_owned(), "🚀".to_owned()];
        let results = emoji_ai_entries(&values, English);
        let (start, end) = emoji_section_bounds(0, results.len(), 1, true);
        assert_eq!(emoji_section_text(&results[start..end]), "🚀");
        let (start, end) = emoji_section_bounds(2, results.len(), 1, true);
        assert_eq!(emoji_section_text(&results[start..end]), "👍🏻 🚀");
        assert_eq!(emoji_section_bounds(0, 3, 0, false), (0, 3));
    }

    #[test]
    fn emoji_results_preserve_complete_unicode_sequences() {
        use xcast_core::emoji_symbols::EmojiLocale::English;
        let results = emoji_results("woman technologist", &Default::default(), None, English);
        let symbol = results.iter().find(|entry| entry.target == "👩‍💻").unwrap();
        assert!(!symbol.title.is_empty());
        assert!(!symbol.subtitle.is_empty());
        assert_eq!(emoji_results("👩‍💻", &Default::default(), None, English)[0].target, "👩‍💻");
    }

    #[test]
    fn grid_navigation_respects_rows_and_partial_last_row() {
        assert_eq!(grid_move(0, 10, 8, "left"), 0);
        assert_eq!(grid_move(7, 10, 8, "right"), 7);
        assert_eq!(grid_move(1, 10, 8, "down"), 9);
        assert_eq!(grid_move(2, 10, 8, "down"), 9);
        assert_eq!(grid_move(4, 10, 8, "up"), 4);
        assert_eq!(grid_move(9, 10, 8, "up"), 1);
        assert_eq!(grid_move(0, 0, 8, "down"), 0);
    }

    #[test]
    fn emoji_results_apply_saved_pin_and_default_tone() {
        use xcast_core::emoji_symbols::{EmojiLocale::English, SkinTone};
        let preferences = xcast_core::emoji_symbols::EmojiPreferences {
            favorites: vec!["👍🏽".into()],
            default_skin_tone: Some(SkinTone::Light),
            ..Default::default()
        };
        let results = emoji_results("thumbs", &preferences, None, English);
        assert_eq!(results[0].target, "👍🏽");
        assert!(results.iter().any(|entry| entry.target == "👍🏻"));
        assert!(emoji_results("thumbs", &preferences, Some("Smileys & Emotion"), English).is_empty());
        assert!(!emoji_results("thumbs", &preferences, Some("People & Body"), English).is_empty());
        assert_eq!(emoji_results("👍", &preferences, None, English)[0].target, "👍");
        let variants: Vec<_> = xcast_core::emoji_symbols::variants("👩‍💻").into_iter().map(|symbol| emoji_entry(symbol, English)).collect();
        assert!(variants.iter().any(|entry| entry.target == "👩🏽‍💻"));
    }

    #[test]
    fn emoji_results_use_localized_query_and_title_without_changing_identity() {
        use xcast_core::emoji_symbols::EmojiLocale::{English, Japanese};
        let english = emoji_results("rocket", &Default::default(), None, English);
        let japanese = emoji_results("ロケット", &Default::default(), None, Japanese);
        let original = english.iter().find(|entry| entry.target == "🚀").unwrap();
        let translated = japanese.iter().find(|entry| entry.target == "🚀").unwrap();
        assert_eq!(translated.title, "ロケット");
        assert_eq!(translated.id, original.id);
        assert_eq!(translated.subtitle, original.subtitle);
        assert!(emoji_results("rocket", &Default::default(), None, Japanese).iter().any(|entry| entry.target == "🚀"));
    }

    #[test]
    fn catalog_refresh_keeps_selected_id_or_clamps_when_removed() {
        let entry = |id: &str| Entry {
            id: id.into(), kind: EntryKind::Application, title: id.into(),
            subtitle: String::new(), target: String::new(),
        };
        let reordered = vec![entry("c"), entry("a"), entry("b")];
        assert_eq!(selection_after_refresh(&reordered, Some("b"), 1), 2);
        assert_eq!(selection_after_refresh(&reordered[..2], Some("b"), 2), 1);
        assert_eq!(selection_after_refresh(&[], Some("b"), 2), 0);
    }

    #[test]
    fn alias_updates_keep_shortcuts_and_reject_duplicates() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("store.sqlite")).unwrap();
        store.set_launcher_preference("one", &xcast_core::LauncherPreference {
            alias: String::new(), hotkey: "alt+KeyC".into(), ..Default::default()
        }).unwrap();
        save_alias(&store, "one", "chat").unwrap();
        assert!(save_alias(&store, "two", "CHAT").is_err());
        assert_eq!(store.launcher_preferences().unwrap()["one"].hotkey, "alt+KeyC");
        save_alias(&store, "one", "").unwrap();
        let saved = &store.launcher_preferences().unwrap()["one"];
        assert_eq!(saved.alias, "");
        assert_eq!(saved.hotkey, "alt+KeyC");
        save_alias(&store, "two", "chat").unwrap();
    }

    #[test]
    fn parses_provider_commands_and_literal_attachment_paths() {
        assert_eq!(parse_ai_cli(&["init".into()]).unwrap(), AiCli::Init);
        assert_eq!(parse_ai_cli(&["models".into()]).unwrap(), AiCli::Models);
        assert_eq!(
            parse_ai_cli(&[
                "ask".into(),
                "--tools".into(),
                "folder with spaces/note.md".into()
            ])
            .unwrap(),
            AiCli::Ask {
                tools: true,
                documents: vec![PathBuf::from("folder with spaces/note.md")]
            },
        );
        assert!(parse_ai_cli(&[]).is_err());
        assert!(parse_ai_cli(&["unknown".into()]).is_err());
        assert!(parse_ai_cli(&["init".into(), "extra".into()]).is_err());
    }

    #[test]
    fn parses_lifecycle_cli_commands() {
        assert_eq!(
            parse_lifecycle_cli(&["status".into()]).unwrap(),
            LifecycleCli::Status
        );
        assert_eq!(
            parse_lifecycle_cli(&["background-close".into(), "on".into()]).unwrap(),
            LifecycleCli::BackgroundClose(true)
        );
        assert_eq!(
            parse_lifecycle_cli(&["background-close".into(), "off".into()]).unwrap(),
            LifecycleCli::BackgroundClose(false)
        );
        assert_eq!(
            parse_lifecycle_cli(&["autostart".into(), "enable".into()]).unwrap(),
            LifecycleCli::Autostart(true)
        );
        assert_eq!(
            parse_lifecycle_cli(&["autostart".into(), "false".into()]).unwrap(),
            LifecycleCli::Autostart(false)
        );
        assert!(parse_lifecycle_cli(&[]).is_err());
        assert!(parse_lifecycle_cli(&["status".into(), "extra".into()]).is_err());
        assert!(parse_lifecycle_cli(&["background-close".into(), "maybe".into()]).is_err());
        assert!(parse_lifecycle_cli(&["autostart".into()]).is_err());
    }

    #[test]
    fn calculator_history_records_filters_deletes_and_clears() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("xcast.sqlite")).unwrap();
        let date_calc = xcast_core::calculator_entry("2026-12-31 - 2026-12-02").unwrap();
        let math_calc = xcast_core::calculator_entry("21 * 2").unwrap();
        store.record_calculation(&date_calc).unwrap();
        store.record_calculation(&math_calc).unwrap();

        let history = store.calculator_history().unwrap();
        assert_eq!(history.len(), 2);
        assert_eq!(filter_calculator_history(&history, "").len(), 2);
        assert_eq!(filter_calculator_history(&history, "2026-12")[0].id, date_calc.id);
        assert_eq!(filter_calculator_history(&history, "42")[0].id, math_calc.id);
        assert!(filter_calculator_history(&history, "nonexistent").is_empty());

        let with_selection = actions::calculator_history_actions(Some(&math_calc), false);
        assert!(with_selection.iter().any(|item| item.action == actions::PanelAction::RunPrimary));
        assert!(with_selection.iter().any(|item| item.action == actions::PanelAction::CalculatorCopyEquation));
        assert!(with_selection.iter().any(|item| item.action == actions::PanelAction::CalculatorPin));
        assert!(with_selection.iter().any(|item| item.action == actions::PanelAction::Delete));
        assert!(with_selection.iter().any(|item| item.action == actions::PanelAction::CalculatorDeleteUnpinned));
        assert!(with_selection
            .iter()
            .any(|item| item.action == actions::PanelAction::ClearCalculatorHistory));

        let with_pinned = actions::calculator_history_actions(Some(&math_calc), true);
        assert!(with_pinned
            .iter()
            .any(|item| item.action == actions::PanelAction::CalculatorPin && item.title.contains("Unpin")));

        let empty_selection = actions::calculator_history_actions(None, false);
        assert_eq!(empty_selection.len(), 2);
        assert_eq!(empty_selection[0].action, actions::PanelAction::CalculatorDeleteUnpinned);
        assert_eq!(empty_selection[1].action, actions::PanelAction::ClearCalculatorHistory);

        store.delete_calculation(Some(&math_calc.id)).unwrap();
        assert_eq!(store.calculator_history().unwrap().len(), 1);
        store.delete_calculation(None).unwrap();
        assert!(store.calculator_history().unwrap().is_empty());
    }

    #[test]
    fn root_subtitles_and_game_and_clipboard_rows_surface_metadata() {
        let note = Entry {
            id: "n1".into(),
            kind: EntryKind::Note,
            title: "Plan".into(),
            subtitle: String::new(),
            target: "- [x] one\n- [ ] two".into(),
        };
        let rec = xcast_core::notes::NoteRecord {
            entry: note.clone(),
            pinned: true,
            sort_order: 0,
            updated_at: 10,
            created_at: 10,
        };
        let note_sub = format_root_subtitle(&note, &[], Some(&rec));
        assert!(note_sub.contains("★") && note_sub.contains("[1/2]"));

        let snippet = Entry {
            id: "s1".into(),
            kind: EntryKind::Snippet,
            title: "Sig".into(),
            subtitle: String::new(),
            target: "hi".into(),
        };
        let snip_sub = format_root_subtitle(&snippet, &["work".into(), "sig".into()], None);
        assert!(snip_sub.contains("#work #sig"));

        let game = xcast_core::games::GameEntry {
            id: "game:steam:123".into(),
            title: "Hades".into(),
            launcher: xcast_core::games::GameLauncher::Steam,
            app_id: "123".into(),
            install_dir: None,
            launch_uri: "steam://rungameid/123".into(),
            available: false,
            unavailable_reason: Some("Drive missing".into()),
        };
        let row = game_entry_row(&game);
        assert!(row.subtitle.contains("Steam") && row.subtitle.contains("Drive missing"));

        assert_eq!(next_clipboard_filter(xcast_core::ClipboardFilter::All), xcast_core::ClipboardFilter::Text);
        assert_eq!(next_clipboard_filter(xcast_core::ClipboardFilter::Pinned), xcast_core::ClipboardFilter::All);
    }

    #[test]
    fn p1_currency_online_calc_guard_quicklink_preset_and_nested_snippets_work() {
        assert!(xcast_core::currency::is_query("= 25 USD to EUR"));
        let disabled = xcast_core::calculator_online::OnlineCalculatorSettings::default();
        assert!(!disabled.enabled);
        assert!(evaluate_root_online_calc_offline_guard("= weather in Tokyo", &disabled).is_some());

        let enabled = xcast_core::calculator_online::OnlineCalculatorSettings {
            enabled: true,
            ..Default::default()
        };
        assert!(evaluate_root_online_calc_offline_guard("= weather in Tokyo", &enabled).is_none());

        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("store.db")).unwrap();
        let preset_id = xcast_core::quicklink_library::QUICKLINK_PRESETS[0].id;
        let first = xcast_core::quicklink_library::install_preset(&store, preset_id).unwrap();
        let second = xcast_core::quicklink_library::install_preset(&store, preset_id).unwrap();
        assert_eq!(first.id, second.id);

        store
            .upsert(&Entry {
                id: "snip-sig".into(),
                kind: EntryKind::Snippet,
                title: "sig".into(),
                subtitle: String::new(),
                target: "Best,\nTeam".into(),
            })
            .unwrap();
        let expanded = resolve_nested_snippet_text(&store, r#"Hi! {snippet name="sig"}"#).unwrap();
        assert_eq!(expanded, "Hi! Best,\nTeam");

        store
            .upsert(&Entry {
                id: "snip-loop-a".into(),
                kind: EntryKind::Snippet,
                title: "loop_a".into(),
                subtitle: String::new(),
                target: r#"{snippet name="loop_b"}"#.into(),
            })
            .unwrap();
        store
            .upsert(&Entry {
                id: "snip-loop-b".into(),
                kind: EntryKind::Snippet,
                title: "loop_b".into(),
                subtitle: String::new(),
                target: r#"{snippet name="loop_a"}"#.into(),
            })
            .unwrap();
        assert!(resolve_nested_snippet_text(&store, r#"{snippet name="loop_a"}"#).is_err());
    }

    #[test]
    fn r7_dictation_cli_presets_citations_and_image_save_work() {
        let formatted = xcast_core::dictation::format_transcript_offline(
            "um ship slice ten today",
            xcast_core::dictation::DictationStyle::Clean,
        );
        assert_eq!(formatted, "Ship slice ten today.");

        let cli_presets: Vec<_> = xcast_core::ai::starter_presets()
            .into_iter()
            .filter(|p| p.id == "claude-cli" || p.id == "codex-cli")
            .collect();
        assert_eq!(cli_presets.len(), 2);

        let docs = vec![xcast_core::ai::Document {
            name: "spec.md".into(),
            text: "first line\nverified line".into(),
        }];
        let citations = xcast_core::ai::extract_verified_citations("See [D1:L2] and [D1:L5]", &docs);
        assert_eq!(citations.len(), 2);
        assert!(citations[0].verified);
        assert!(!citations[1].verified);

        let img = xcast_core::ai::GeneratedImage {
            mime_type: "image/png".into(),
            data_base64: "iVBORw0KGgo=".into(),
            revised_prompt: None,
        };
        let dir = tempfile::tempdir().unwrap();
        let saved = xcast_core::ai::save_generated_image(&img, dir.path()).unwrap();
        assert!(saved.exists());
        assert_eq!(saved.extension().and_then(|e| e.to_str()), Some("png"));
    }

    #[cfg(unix)]
    #[test]
    fn r9_script_commands_register_list_and_execute_portably() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let scripts_dir = dir.path().join("scripts");
        std::fs::create_dir_all(&scripts_dir).unwrap();
        let script_path = scripts_dir.join("hello.sh");
        std::fs::write(
            &script_path,
            "#!/bin/sh\n# @raycast.schemaVersion 1\n# @raycast.title Portable Hello\n# @raycast.mode fullOutput\n# @raycast.platform all\necho hello-r9\n",
        )
        .unwrap();
        std::fs::set_permissions(&script_path, std::fs::Permissions::from_mode(0o755)).unwrap();

        let store = Store::open(&dir.path().join("store.db")).unwrap();
        let registered =
            xcast_core::script_commands::register_folder(&store, &scripts_dir).unwrap();
        assert_eq!(registered, 1);

        let entry = store
            .list()
            .unwrap()
            .into_iter()
            .find(|e| e.kind == EntryKind::ScriptCommand && e.title == "Portable Hello")
            .unwrap();
        let script = xcast_core::script_commands::load_script(&store, &entry).unwrap();
        let gen = Arc::new(AtomicU64::new(1));
        let out = xcast_core::script_commands::run_portable_script_with_storage(
            &script,
            &[],
            gen,
            1,
            false,
            Duration::from_secs(10),
            &dir.path().join("storage"),
        )
        .unwrap();
        assert_eq!(out, "hello-r9");
    }

    #[test]
    fn r10_sync_categories_toggle_and_persist_offline() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sync-categories.json");
        let mut settings = xcast_core::SyncCategorySettings::load_from(&path).unwrap();
        assert!(settings.is_enabled(xcast_core::SyncCategory::Quicklinks));
        assert!(!settings.is_enabled(xcast_core::SyncCategory::AiCommands));

        settings.set_enabled(xcast_core::SyncCategory::AiCommands, true);
        settings.set_enabled(xcast_core::SyncCategory::WindowLayouts, true);
        settings.save_to(&path).unwrap();

        let reloaded = xcast_core::SyncCategorySettings::load_from(&path).unwrap();
        assert!(reloaded.is_enabled(xcast_core::SyncCategory::AiCommands));
        assert!(reloaded.is_enabled(xcast_core::SyncCategory::WindowLayouts));
        assert!(!reloaded.is_enabled(xcast_core::SyncCategory::AiChats));
    }

    #[test]
    fn r12_enterprise_policy_enforces_mdm_and_allows_unmanaged() {
        let dir = tempfile::tempdir().unwrap();
        let mdm_path = dir.path().join("mdm-policy.json");
        let cache_path = dir.path().join("policy-cache.json");

        assert!(
            xcast_core::enterprise_policy::load_managed_policy_from(&mdm_path, &cache_path)
                .unwrap()
                .is_none()
        );

        let policy = xcast_core::enterprise_policy::EnterprisePolicy {
            org_id: "acme-corp".into(),
            sync_allowed: true,
            sync_require_e2ee: true,
            ai_allowed: false,
            allowed_extensions: vec!["approved-ext".into()],
            block_unlisted_extensions: true,
            require_2fa: true,
            require_sso: true,
            ..Default::default()
        };
        std::fs::write(&mdm_path, serde_json::to_vec_pretty(&policy).unwrap()).unwrap();

        let env =
            xcast_core::enterprise_policy::load_managed_policy_from(&mdm_path, &cache_path)
                .unwrap()
                .expect("mdm policy should load");
        assert_eq!(env.source, xcast_core::enterprise_policy::PolicySource::Mdm);
        let now = xcast_core::enterprise_policy::unix_now();
        assert!(env.enforce_ai_request("openai", "https://api.openai.com/v1", "gpt-5", now).is_err());
        assert!(env.enforce_extension("approved-ext", None, now).is_ok());
        assert!(env.enforce_extension("unapproved-ext", None, now).is_err());
        let cats = xcast_core::SyncCategorySettings::default();
        assert!(env.enforce_sync(false, &cats, now).is_err());
        assert!(env.enforce_sync(true, &cats, now).is_ok());

        std::fs::remove_file(&mdm_path).unwrap();
        assert!(
            xcast_core::enterprise_policy::load_managed_policy_from(&mdm_path, &cache_path)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn cloud_dialog_modes_and_sync_actions_stay_wired() {
        let modes = [
            CloudDialogMode::Overview,
            CloudDialogMode::Url,
            CloudDialogMode::PasswordLogin,
            CloudDialogMode::OidcSso,
            CloudDialogMode::SamlSso,
            CloudDialogMode::ImportKey,
            CloudDialogMode::ConfirmWipe,
            CloudDialogMode::TotpManage,
        ];
        assert_eq!(modes.len(), 8);
        assert!(actions::sync_categories_actions(false)
            .iter()
            .any(|item| item.action == PanelAction::SyncCloudAccount));
        assert!(actions::sync_categories_actions(false)
            .iter()
            .any(|item| item.action == PanelAction::CloudTotpManage));
        assert_eq!(parse_invite_query("user@acme.test"), ("user@acme.test", "member"));
        assert_eq!(parse_invite_query("lead@acme.test admin"), ("lead@acme.test", "admin"));
        let teams = vec![
            xcast_core::cloud_sharing::TeamSummary {
                id: "t1".into(),
                name: "One".into(),
                role: "owner".into(),
            },
            xcast_core::cloud_sharing::TeamSummary {
                id: "t2".into(),
                name: "Two".into(),
                role: "member".into(),
            },
        ];
        assert_eq!(select_team_id(&teams, Some("t1"), false).as_deref(), Some("t1"));
        assert_eq!(select_team_id(&teams, Some("t1"), true).as_deref(), Some("t2"));
        assert_eq!(select_team_id(&teams, Some("t2"), true).as_deref(), Some("t1"));
    }

    #[test]
    fn parses_hosted_ai_and_store_cli_subcommands() {
        let team = "11111111-2222-4333-8444-555555555555";
        assert_eq!(
            parse_hosted_ai_cli(&["models".into()]).unwrap(),
            HostedAiCli::Models
        );
        assert_eq!(
            parse_hosted_ai_cli(&["billing".into(), team.into()]).unwrap(),
            HostedAiCli::Billing { team: team.into() }
        );
        assert_eq!(
            parse_hosted_ai_cli(&["ledger".into(), team.into()]).unwrap(),
            HostedAiCli::Ledger { team: team.into() }
        );
        assert_eq!(
            parse_hosted_ai_cli(&[
                "chat".into(),
                team.into(),
                "gpt-4o-mini".into(),
                "Summarize".into(),
                "release".into(),
                "notes".into(),
            ])
            .unwrap(),
            HostedAiCli::Chat {
                team: team.into(),
                model: "gpt-4o-mini".into(),
                prompt: "Summarize release notes".into(),
            }
        );
        assert!(parse_hosted_ai_cli(&[]).is_err());
        assert!(parse_hosted_ai_cli(&["billing".into(), "not-a-uuid".into()]).is_err());
        assert!(parse_hosted_ai_cli(&["chat".into(), team.into(), "gpt-4o".into()]).is_err());
        assert!(parse_hosted_ai_cli(&[
            "chat".into(),
            team.into(),
            "gpt-4o".into(),
            "   ".into()
        ])
        .is_err());

        assert_eq!(parse_store_cli(&["list".into()]).unwrap(), StoreCli::List);
        assert_eq!(
            parse_store_cli(&["safety".into()]).unwrap(),
            StoreCli::Safety
        );
        assert!(parse_store_cli(&[]).is_err());
        assert!(parse_store_cli(&["install".into()]).is_err());
        assert!(parse_store_cli(&["list".into(), "extra".into()]).is_err());
    }

    #[test]
    fn hosted_ai_entries_and_store_catalog_safety_flagging_and_filtering_work() {
        let models = vec!["gpt-4o-mini".into(), "claude-sonnet".into()];
        assert_eq!(
            select_hosted_ai_model(&models, Some("gpt-4o-mini"), true).as_deref(),
            Some("claude-sonnet")
        );
        assert_eq!(
            select_hosted_ai_model(&models, Some("claude-sonnet"), true).as_deref(),
            Some("gpt-4o-mini")
        );

        let teams = vec![xcast_core::cloud_sharing::TeamSummary {
            id: "t1".into(),
            name: "Platform".into(),
            role: "owner".into(),
        }];
        let billing = xcast_core::cloud_sync::TeamBillingSummary {
            plan: "pro".into(),
            status: "active".into(),
            provider: "stripe".into(),
            features: serde_json::json!({"ai": true}),
            limits: xcast_core::cloud_sync::TeamEntitlementLimits {
                ai_requests_per_month: Some(1000),
                ai_spending_limit_cents: Some(2500),
                shared_assets_limit: None,
            },
            usage: xcast_core::cloud_sync::TeamEntitlementUsage {
                month: "2026-12".into(),
                ai_requests: 12,
                ai_remaining: 988,
                ai_spend_cents: 45,
            },
            credits: xcast_core::cloud_sync::TeamEntitlementCredits {
                balance_cents: 1200,
            },
        };
        let ledger = xcast_core::cloud_sync::TeamAiLedger {
            balance_cents: 1200,
            spending_limit_cents: Some(2500),
            entries: vec![xcast_core::cloud_sync::TeamAiLedgerEntry {
                id: "l1".into(),
                delta_cents: -5,
                kind: "usage".into(),
                note: "AI request (gpt-4o-mini)".into(),
                created_at: "2026-12-03T20:00:00Z".into(),
            }],
        };
        let hosted_rows = build_hosted_ai_entries(
            &teams,
            Some("t1"),
            &models,
            Some("gpt-4o-mini"),
            Some(&billing),
            Some(&ledger),
            "",
        );
        assert!(hosted_rows
            .iter()
            .any(|e| e.id == "hosted-ai:billing" && e.title.contains("$12.00") && e.title.contains("$25.00")));
        assert!(hosted_rows
            .iter()
            .any(|e| e.id == "hosted-ai:model:gpt-4o-mini" && e.title.contains("[Active]")));
        assert!(hosted_rows
            .iter()
            .any(|e| e.id == "hosted-ai:ledger:l1" && e.title.contains("-$0.05")));
        let filtered_hosted = build_hosted_ai_entries(
            &teams,
            Some("t1"),
            &models,
            Some("gpt-4o-mini"),
            Some(&billing),
            Some(&ledger),
            "claude",
        );
        assert_eq!(filtered_hosted.len(), 1);
        assert_eq!(filtered_hosted[0].id, "hosted-ai:model:claude-sonnet");

        // Extension Store catalog, safety flagging (disabled version + suspended package + hidden restriction), and filtering
        let pub_id = uuid::Uuid::parse_str("d26da655-e370-4a6b-bae1-f31b90a7b6cc").unwrap();
        let pkg_sha = "ab".repeat(32);
        let ctr_digest = "cd".repeat(32);
        let index: xcast_core::StoreIndex = serde_json::from_value(serde_json::json!({
            "generated_at": 100,
            "packages": [{
                "name": "quick-git",
                "publisher_account_id": pub_id,
                "version": "1.0.0",
                "sha256": pkg_sha,
                "size_bytes": 2048,
                "min_xcast_version": "0.1.0",
                "tarball_path": "/v1/store/extensions/quick-git/versions/1.0.0/tarball"
            }],
            "containers": [{
                "name": "ci-runner",
                "publisher_account_id": pub_id,
                "version": "2.1.0",
                "min_xcast_version": "0.1.0",
                "image": format!("registry.example/ci-runner@sha256:{ctr_digest}")
            }]
        }))
        .unwrap();
        let safety: xcast_core::StoreSafety = serde_json::from_value(serde_json::json!({
            "generated_at": 100,
            "revision": 4,
            "restrictions": [
                {
                    "kind": "extensions",
                    "name": "quick-git",
                    "publisher_account_id": pub_id,
                    "version": "1.0.0",
                    "reason": "Token leak in 1.0.0"
                },
                {
                    "kind": "containers",
                    "name": "ci-runner",
                    "publisher_account_id": pub_id,
                    "version": null,
                    "reason": "Malicious image"
                },
                {
                    "kind": "extensions",
                    "name": "pulled-pkg",
                    "publisher_account_id": pub_id,
                    "version": null,
                    "reason": "Suspended by operator"
                }
            ]
        }))
        .unwrap();
        let mut publishers = HashMap::new();
        publishers.insert(
            pub_id,
            xcast_core::cloud_sync::StorePublisherProfile {
                account_id: pub_id,
                display_name: "Acme Labs".into(),
                website: "https://acme.example".into(),
                support_url: String::new(),
            },
        );

        let store_rows = build_store_catalog_entries(Some(&index), Some(&safety), &publishers, "");
        assert_eq!(store_rows.len(), 3);
        let archive_row = store_rows
            .iter()
            .find(|e| e.id == "store:archive:quick-git:1.0.0")
            .unwrap();
        assert!(archive_row.title.contains("[Archive]"));
        assert!(archive_row.title.contains("[DISABLED VERSION]"));
        assert!(archive_row.subtitle.contains("Acme Labs"));
        assert!(archive_row.subtitle.contains(&pkg_sha));
        assert!(archive_row.subtitle.contains("Token leak in 1.0.0"));

        let container_row = store_rows
            .iter()
            .find(|e| e.id == "store:container:ci-runner:2.1.0")
            .unwrap();
        assert!(container_row.title.contains("[Container]"));
        assert!(container_row.title.contains("[SUSPENDED PACKAGE]"));
        assert!(container_row.subtitle.contains(&ctr_digest));
        assert!(container_row.subtitle.contains("Malicious image"));

        let hidden_row = store_rows
            .iter()
            .find(|e| e.id == "store:restriction:extensions:pulled-pkg:*")
            .unwrap();
        assert!(hidden_row.title.contains("[SUSPENDED PACKAGE]"));
        assert!(hidden_row.subtitle.contains("Suspended by operator"));

        assert_eq!(
            store_entry_publisher_id(&archive_row.id, Some(&index), Some(&safety)).as_deref(),
            Some("d26da655-e370-4a6b-bae1-f31b90a7b6cc")
        );
        assert_eq!(
            build_store_catalog_entries(Some(&index), Some(&safety), &publishers, "container").len(),
            1
        );
        assert_eq!(
            build_store_catalog_entries(Some(&index), Some(&safety), &publishers, "suspended").len(),
            2
        );
    }

    #[test]
    fn root_fallback_commands_append_suppress_equals_and_toggle_persist() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("fallback-commands.json");
        let mut cfg = xcast_core::fallback_commands::FallbackConfig::default();

        let mut normal_results = vec![Entry {
            id: "app:notes".into(),
            kind: EntryKind::Application,
            title: "Notes".into(),
            subtitle: "/Applications/Notes.app".into(),
            target: "/Applications/Notes.app".into(),
        }];
        apply_root_fallbacks("rust async", &mut normal_results, &cfg);
        assert!(normal_results.iter().any(|e| e.id == "xcast:fallback:google"));

        let mut eq_results = Vec::new();
        apply_root_fallbacks("=2+2", &mut eq_results, &cfg);
        assert!(eq_results.is_empty());

        let mut calc_results = vec![Entry {
            id: "calc:2+2".into(),
            kind: EntryKind::Calculator,
            title: "4".into(),
            subtitle: "2+2".into(),
            target: "4".into(),
        }];
        apply_root_fallbacks("2+2", &mut calc_results, &cfg);
        assert_eq!(calc_results.len(), 1);

        assert!(cfg.toggle_command("google"));
        cfg.save_to(&path).unwrap();
        let reloaded = xcast_core::fallback_commands::FallbackConfig::load_from(&path).unwrap();
        assert!(!reloaded.commands.iter().find(|c| c.id == "google").unwrap().enabled);

        let fallback_actions = actions::fallback_commands_actions(true, true);
        assert_eq!(fallback_actions[0].action, actions::PanelAction::FallbackToggle);
    }

    #[test]
    fn root_search_ai_command_entries_map_builtin_and_custom_commands() {
        let builtins = xcast_core::ai_commands::builtin_commands();
        assert!(!builtins.is_empty());
        let first_entry = builtins[0].root_entry();
        assert_eq!(first_entry.id, format!("xcast:ai-cmd:{}", builtins[0].id));
        assert_eq!(first_entry.kind, EntryKind::Command);
        assert_eq!(first_entry.target, builtins[0].id);

        let custom = xcast_core::ai_commands::AiCommand {
            id: "explain-diff".into(),
            title: "Explain Diff".into(),
            subtitle: String::new(),
            prompt: "Summarize diff:\n{selection}".into(),
            model_override: None,
            reasoning_effort: xcast_core::ai::ReasoningEffort::Medium,
            allow_tools: true,
            builtin: false,
            updated_at_unix: 0,
        };
        let custom_entry = custom.root_entry();
        assert_eq!(custom_entry.id, "xcast:ai-cmd:explain-diff");
        assert_eq!(custom_entry.subtitle, "AI Command");
    }

    #[test]
    fn clipboard_filter_cycle_and_fifo_queue_work_in_order() {
        use xcast_core::ClipboardFilter::*;
        let mut f = All;
        let mut visited = Vec::new();
        for _ in 0..6 {
            visited.push(f);
            f = next_clipboard_filter(f);
        }
        assert_eq!(visited, vec![All, Text, Images, Links, Files, Pinned]);
        assert_eq!(f, All);

        let mut queue = std::collections::VecDeque::new();
        assert!(toggle_clipboard_queue(&mut queue, "clip-1"));
        assert!(toggle_clipboard_queue(&mut queue, "clip-2"));
        assert!(toggle_clipboard_queue(&mut queue, "clip-3"));
        assert!(!toggle_clipboard_queue(&mut queue, "clip-2"));
        assert_eq!(dequeue_clipboard_queue(&mut queue).as_deref(), Some("clip-1"));
        assert_eq!(dequeue_clipboard_queue(&mut queue).as_deref(), Some("clip-3"));
        assert_eq!(dequeue_clipboard_queue(&mut queue), None);
    }

    #[test]
    fn async_clipboard_file_batch_detects_available_partial_and_missing_files() {
        let dir = tempfile::tempdir().unwrap();
        let existing = dir.path().join("present.txt");
        std::fs::write(&existing, b"hello").unwrap();
        let deleted = dir.path().join("deleted.txt");

        let item_ok = xcast_core::ClipboardListItem {
            id: "c-ok".into(),
            file_path: Some(existing.to_string_lossy().into_owned()),
            ..Default::default()
        };
        let item_missing = xcast_core::ClipboardListItem {
            id: "c-missing".into(),
            file_path: Some(deleted.to_string_lossy().into_owned()),
            ..Default::default()
        };
        let item_partial = xcast_core::ClipboardListItem {
            id: "c-partial".into(),
            file_paths: vec![
                existing.to_string_lossy().into_owned(),
                deleted.to_string_lossy().into_owned(),
            ],
            ..Default::default()
        };

        let results = check_clipboard_file_batch(
            vec![
                (item_ok.id.clone(), clipboard_item_paths(&item_ok)),
                (item_missing.id.clone(), clipboard_item_paths(&item_missing)),
                (item_partial.id.clone(), clipboard_item_paths(&item_partial)),
            ],
            Duration::from_secs(2),
        );
        assert_eq!(results.get("c-ok"), Some(&ClipboardFileAvailability::Available));
        assert_eq!(
            results.get("c-missing"),
            Some(&ClipboardFileAvailability::Missing)
        );
        assert_eq!(
            results.get("c-partial"),
            Some(&ClipboardFileAvailability::PartialMissing {
                missing: 1,
                total: 2,
            })
        );
        assert!(clipboard_file_badge_label(ClipboardFileAvailability::Available).is_none());
        let missing_row = clipboard_entry_row_with_availability(
            &item_missing,
            Some(ClipboardFileAvailability::Missing),
        );
        assert!(missing_row.subtitle.contains("File Missing"));

        // Concurrent batches over persistent channel never drop batch 1, and budget-skipped IDs leave inflight.
        let mut inflight: HashSet<String> = ["c-ok", "c-missing", "c-skipped"]
            .into_iter()
            .map(str::to_owned)
            .collect();
        let mut status = HashMap::new();
        let mut batch1 = HashMap::new();
        batch1.insert("c-ok".to_owned(), ClipboardFileAvailability::Available);
        assert!(apply_clipboard_file_check_result(
            1,
            1,
            vec!["c-ok".into(), "c-skipped".into()],
            batch1,
            &mut inflight,
            &mut status,
        ));
        assert!(!inflight.contains("c-ok"));
        assert!(!inflight.contains("c-skipped"));
        assert!(inflight.contains("c-missing"));
        assert!(!status.contains_key("c-skipped"));

        let mut batch2 = HashMap::new();
        batch2.insert("c-missing".to_owned(), ClipboardFileAvailability::Missing);
        assert!(apply_clipboard_file_check_result(
            1,
            1,
            vec!["c-missing".into()],
            batch2,
            &mut inflight,
            &mut status,
        ));
        assert!(inflight.is_empty());
        assert_eq!(status.get("c-ok"), Some(&ClipboardFileAvailability::Available));
        assert_eq!(
            status.get("c-missing"),
            Some(&ClipboardFileAvailability::Missing)
        );
        // Stale generation messages are ignored cleanly.
        assert!(!apply_clipboard_file_check_result(
            2,
            1,
            vec!["c-ok".into()],
            HashMap::new(),
            &mut inflight,
            &mut status,
        ));
    }

    #[test]
    fn clipboard_poll_change_count_text_dedup_and_summary_cache_guards() {
        // changeCount gate skips unchanged reads on macOS and falls back to reading when unavailable.
        assert!(!should_poll_clipboard(Some(42), Some(42)));
        assert!(should_poll_clipboard(Some(42), Some(43)));
        assert!(should_poll_clipboard(None, Some(42)));
        assert!(should_poll_clipboard(None, None));
        assert!(should_poll_clipboard(Some(42), None));

        // Raw text comparison skips empty, unchanged, and >1 MiB strings without JSON/SHA-256.
        assert!(!should_capture_clipboard_text(None, ""));
        assert!(should_capture_clipboard_text(None, "hello"));
        assert!(!should_capture_clipboard_text(Some("hello"), "hello"));
        assert!(should_capture_clipboard_text(Some("hello"), "world"));
        let oversized = "x".repeat(MAX_CLIPBOARD_POLL_TEXT_BYTES + 1);
        assert!(!should_capture_clipboard_text(None, &oversized));

        #[cfg(target_os = "macos")]
        assert!(system_clipboard_change_count().is_some());
        #[cfg(not(target_os = "macos"))]
        assert!(system_clipboard_change_count().is_none());

        // Clipboard cache guard skips redundant SQLite queries when query/filter are unchanged.
        let key = ("rust".to_owned(), xcast_core::ClipboardFilter::Text);
        assert!(!should_reload_clipboard_cache(
            false,
            Some(&key),
            "rust",
            xcast_core::ClipboardFilter::Text,
        ));
        assert!(should_reload_clipboard_cache(
            true,
            Some(&key),
            "rust",
            xcast_core::ClipboardFilter::Text,
        ));
        assert!(should_reload_clipboard_cache(
            false,
            Some(&key),
            "rusty",
            xcast_core::ClipboardFilter::Text,
        ));
        assert!(should_reload_clipboard_cache(
            false,
            Some(&key),
            "rust",
            xcast_core::ClipboardFilter::All,
        ));
        assert!(should_reload_clipboard_cache(
            false,
            None,
            "rust",
            xcast_core::ClipboardFilter::Text,
        ));

        // Wire check against xcast-core's fast clipboard summary, by-id, ids, and prune APIs.
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("store.db")).unwrap();
        store
            .set_clipboard_settings(&xcast_core::ClipboardSettings {
                enabled: true,
                max_age_days: 7,
                max_count: 50,
                excluded_apps: vec![],
            })
            .unwrap();
        let long_text = format!("First line\n{}\nLast line", "a".repeat(300));
        assert!(store
            .capture_clipboard(
                &xcast_core::ClipboardItem {
                    text: Some(long_text.clone()),
                    source_app: Some("Notes".into()),
                    ..Default::default()
                },
                1_000_000,
            )
            .unwrap());
        let summaries = store
            .clipboard_history_summaries_filtered("", xcast_core::ClipboardFilter::All, 150)
            .unwrap();
        assert_eq!(summaries.len(), 1);
        assert_eq!(summaries[0].char_count, long_text.chars().count());
        assert_eq!(summaries[0].line_count, 3);
        let row = clipboard_entry_row_with_availability(&summaries[0], None);
        assert_eq!(row.target, summaries[0].id);
        assert!(row.title.starts_with("First line"));

        let loaded = store.clipboard_item_by_id(&summaries[0].id).unwrap().unwrap();
        assert_eq!(loaded.text.as_deref(), Some(long_text.as_str()));
        assert_eq!(store.clipboard_item_ids().unwrap(), vec![summaries[0].id.clone()]);
        assert_eq!(store.prune_clipboard_count(1_000_000 + 60).unwrap(), 0);
        assert_eq!(store.prune_clipboard_count(1_000_000 + 10 * 86_400).unwrap(), 1);
        assert!(store.clipboard_item_ids().unwrap().is_empty());
    }

    #[test]
    fn periodic_background_guards_and_script_due_lookup_work() {
        // InflightGuard prevents overlapping spawns and releases on drop.
        let inflight = Arc::new(AtomicBool::new(false));
        {
            let guard = try_begin_inflight(&inflight);
            assert!(guard.is_some());
            assert!(try_begin_inflight(&inflight).is_none());
        }
        assert!(try_begin_inflight(&inflight).is_some());

        // Focus enforcement gate skips expired, paused, and empty-rule sessions.
        let mut active_session = xcast_core::focus::FocusSession::start(
            "Deep Work",
            600,
            xcast_core::focus::FocusRuleSet {
                apps: vec!["Slack".into()],
                ..Default::default()
            },
            false,
            1_000,
        )
        .unwrap();
        let mut empty_session = active_session.clone();
        empty_session.rules = xcast_core::focus::FocusRuleSet::default();
        assert!(!should_enforce_focus_session(&empty_session, 1_010));
        assert!(should_enforce_focus_session(&active_session, 1_010));
        assert!(!should_enforce_focus_session(&active_session, 1_600));
        active_session.paused_remaining_secs = Some(300);
        assert!(!should_enforce_focus_session(&active_session, 1_010));

        // Auto-quit gate skips empty or all-disabled rules.
        let mut aq = xcast_core::auto_quit::AutoQuitConfig::default();
        assert!(!has_active_auto_quit_rules(&aq));
        aq.upsert_rule(
            xcast_core::auto_quit::AutoQuitRule::clamped("com.example.App", "App", 10, false)
                .unwrap(),
        )
        .unwrap();
        assert!(!has_active_auto_quit_rules(&aq));
        aq.upsert_rule(
            xcast_core::auto_quit::AutoQuitRule::clamped("com.example.App", "App", 10, true)
                .unwrap(),
        )
        .unwrap();
        assert!(has_active_auto_quit_rules(&aq));

        // Background script auto-refresh finder respects refresh interval and last run time.
        let dir = tempfile::tempdir().unwrap();
        let scripts_dir = dir.path().join("scripts");
        std::fs::create_dir_all(&scripts_dir).unwrap();
        let script_path = scripts_dir.join("status.sh");
        std::fs::write(
            &script_path,
            "#!/bin/sh\n# @raycast.schemaVersion 1\n# @raycast.title Live Status\n# @raycast.mode inline\n# @raycast.refreshTime 1m\n# @raycast.platform all\necho ok\n",
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&script_path, std::fs::Permissions::from_mode(0o755))
                .unwrap();
        }
        let store = Store::open(&dir.path().join("store.db")).unwrap();
        assert_eq!(
            xcast_core::script_commands::register_folder(&store, &scripts_dir).unwrap(),
            1
        );
        let due = find_due_auto_refresh_script(&store, &HashMap::new());
        let found = due.expect("first run should be due");
        assert_eq!(found.entry.title, "Live Status");

        let mut last_runs = HashMap::new();
        last_runs.insert(found.entry.id.clone(), Instant::now());
        assert!(find_due_auto_refresh_script(&store, &last_runs).is_none());

        last_runs.insert(
            found.entry.id.clone(),
            Instant::now() - Duration::from_secs(120),
        );
        assert!(find_due_auto_refresh_script(&store, &last_runs).is_some());
    }

    #[test]
    fn region_day_first_calculator_and_byo_stock_quote_guards_behave_safely() {
        // US (day_first = false) vs UK/DE (day_first = true)
        let us_day = evaluate_calculator_for_region("day of week 03/04/2026", false).unwrap();
        let gb_day = evaluate_calculator_for_region("day of week 03/04/2026", true).unwrap();
        assert_eq!(us_day.title, "Wednesday (Wed, Mar 4, 2026)");
        assert_eq!(gb_day.title, "Friday (Fri, Apr 3, 2026)");
        assert_eq!(gb_day.id, "calculator:day of week 03/04/2026");

        let us_diff = evaluate_calculator_for_region("25/12/2026 - 01/12/2026", false).unwrap();
        let gb_diff = evaluate_calculator_for_region("25/12/2026 - 01/12/2026", true).unwrap();
        assert_eq!(us_diff.title, "347 days");
        assert_eq!(gb_diff.title, "24 days");

        // ISO dates and arithmetic division remain unaffected under day_first = true.
        assert_eq!(
            evaluate_calculator_for_region("day of week 2026-03-04", true)
                .unwrap()
                .title,
            "Wednesday (Wed, Mar 4, 2026)"
        );
        assert_eq!(
            evaluate_calculator_for_region("10/2/5", true).unwrap().target,
            "1"
        );

        // BYO Stock Quotes must stay off by default even when general online calculator is enabled.
        let mut settings = xcast_core::calculator_online::OnlineCalculatorSettings::default();
        assert!(!settings.enabled);
        assert!(!settings.enable_stock_quotes);
        assert!(!online_calc_query_allowed("25 $AAPL", &settings));
        assert!(evaluate_root_online_calc_offline_guard("25 $AAPL", &settings).is_some());

        settings.enabled = true;
        assert!(!online_calc_query_allowed("25 $AAPL", &settings));
        assert!(evaluate_root_online_calc_offline_guard("25 $AAPL", &settings).is_some());
        assert!(online_calc_query_allowed("= weather in Tokyo", &settings));

        settings.enable_stock_quotes = true;
        settings.stock_api_url = Some("https://quotes.example.com/v1/quote".into());
        settings.stock_api_key = Some("sk-secret-do-not-display".into());
        assert!(online_calc_query_allowed("25 $AAPL", &settings));
        assert!(evaluate_root_online_calc_offline_guard("25 $AAPL", &settings).is_none());
        // API key must never be exposed in formatted settings summary.
        let summary = format_stock_endpoint_summary(&settings);
        assert!(summary.contains("quotes.example.com"));
        assert!(!summary.contains("sk-secret-do-not-display"));
    }

    #[test]
    fn inline_fallback_reorder_alfred_plist_imports_and_extension_bulk_toggle_work() {
        // Inline fallback reorder respects enabled_only in Root Search.
        let mut cfg = xcast_core::fallback_commands::FallbackConfig::default();
        let ids_before: Vec<String> = cfg.commands.iter().map(|c| c.id.clone()).collect();
        assert!(cfg.toggle_command(&ids_before[1])); // disable #1
        assert!(reorder_fallback_command(&mut cfg, &ids_before[2], true, true));
        assert_eq!(cfg.commands[0].id, ids_before[2]);
        assert_eq!(cfg.commands[2].id, ids_before[0]);

        // Alfred JSON + folder & macOS Text Replacements plist auto-import
        let dir = tempfile::tempdir().unwrap();
        let alfred_path = dir.path().join("alfred.json");
        std::fs::write(
            &alfred_path,
            br#"{"alfredsnippet":{"snippet":"Hello {clipboard}","name":"Greet","keyword":"!hi","uid":"1"}}"#,
        )
        .unwrap();
        let (label, alfred_items) =
            read_snippets_for_import(&alfred_path, SnippetImportSource::Auto).unwrap();
        assert_eq!(label, "Alfred Snippets");
        assert_eq!(alfred_items.len(), 1);
        assert_eq!(alfred_items[0].name, "Greet");
        assert_eq!(alfred_items[0].text, "Hello {clipboard}");

        let plist_path = dir.path().join("replacements.plist");
        std::fs::write(
            &plist_path,
            br#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><array><dict><key>phrase</key><string>On my way!</string><key>shortcut</key><string>omw</string></dict></array></plist>"#,
        )
        .unwrap();
        let (plist_label, plist_items) =
            read_snippets_for_import(&plist_path, SnippetImportSource::Auto).unwrap();
        assert_eq!(plist_label, "macOS Text Replacements");
        assert_eq!(plist_items.len(), 1);
        assert_eq!(plist_items[0].text, "On my way!");
        assert_eq!(plist_items[0].keyword.as_deref(), Some("omw"));

        // Oversized (>8 MiB) snippet file is rejected cleanly.
        let oversized_path = dir.path().join("oversized.json");
        std::fs::write(&oversized_path, vec![b' '; 8 * 1024 * 1024 + 16]).unwrap();
        let oversized_err = read_snippets_for_import(&oversized_path, SnippetImportSource::Auto)
            .expect_err("oversized snippet import must fail");
        assert!(oversized_err.to_string().contains("8 MiB"));

        // Symlinks (file and directory) are strictly rejected in Auto and explicit modes.
        #[cfg(unix)]
        {
            let file_link = dir.path().join("link-alfred.json");
            std::os::unix::fs::symlink(&alfred_path, &file_link).unwrap();
            let link_err = read_snippets_for_import(&file_link, SnippetImportSource::Auto)
                .expect_err("file symlink must be rejected");
            assert!(link_err.to_string().to_lowercase().contains("symlink"));

            let plist_link = dir.path().join("link-replacements.plist");
            std::os::unix::fs::symlink(&plist_path, &plist_link).unwrap();
            let plist_link_err = read_snippets_for_import(
                &plist_link,
                SnippetImportSource::MacosTextReplacements,
            )
            .expect_err("plist symlink must be rejected");
            assert!(plist_link_err.to_string().to_lowercase().contains("symlink"));

            let sub_dir = dir.path().join("alfred-dir");
            std::fs::create_dir(&sub_dir).unwrap();
            let dir_link = dir.path().join("link-alfred-dir");
            std::os::unix::fs::symlink(&sub_dir, &dir_link).unwrap();
            let dir_link_err = read_snippets_for_import(&dir_link, SnippetImportSource::Auto)
                .expect_err("directory symlink must be rejected");
            assert!(dir_link_err.to_string().to_lowercase().contains("symlink"));
        }

        // Extension-level bulk disable/enable preserves aliases/hotkeys and skips always-enabled commands.
        let store = Store::open(&dir.path().join("ext.db")).unwrap();
        store
            .set_launcher_preference(
                "xcast:window-switcher",
                &xcast_core::LauncherPreference {
                    alias: "ws".into(),
                    hotkey: "alt+KeyW".into(),
                    disabled: false,
                },
            )
            .unwrap();
        let ids = vec![
            "xcast:window-switcher".to_owned(),
            "xcast:window-layouts".to_owned(),
            "xcast:settings".to_owned(),
        ];
        let disabled_count = set_extension_commands_disabled(&store, &ids, true).unwrap();
        assert_eq!(disabled_count, 2);
        let prefs = store.launcher_preferences().unwrap();
        assert!(prefs["xcast:window-switcher"].disabled);
        assert_eq!(prefs["xcast:window-switcher"].alias, "ws");
        assert_eq!(prefs["xcast:window-switcher"].hotkey, "alt+KeyW");
        assert!(prefs["xcast:window-layouts"].disabled);
        assert!(!prefs.contains_key("xcast:settings"));

        let enabled_count = set_extension_commands_disabled(&store, &ids, false).unwrap();
        assert_eq!(enabled_count, 2);
        let prefs_after = store.launcher_preferences().unwrap();
        assert!(!prefs_after["xcast:window-switcher"].disabled);
        assert_eq!(prefs_after["xcast:window-switcher"].alias, "ws");
        assert!(!prefs_after["xcast:window-layouts"].disabled);
    }

    #[test]
    fn window_tiling_commands_registered_and_inline_root_dispatch_works() {
        let groups = collect_extension_groups_for_entries(&[], &[]);
        let wm_group = groups
            .iter()
            .find(|g| g.id == "builtin:window-management")
            .expect("window-management extension group");
        let wm_ids: HashSet<&str> = wm_group.commands.iter().map(|c| c.id.as_str()).collect();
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
            assert!(
                wm_ids.contains(expected),
                "window-management group missing command {expected}"
            );
        }

        let mut prefs = HashMap::new();
        let mut results = vec![Entry {
            id: "xcast:tile-app-windows".into(),
            kind: EntryKind::Command,
            title: "Tile App Windows".into(),
            subtitle: String::new(),
            target: String::new(),
        }];
        apply_inline_window_root_entry("tile 4x2 all", &mut results, &prefs);
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].id, "xcast:tile-app-windows");
        assert_eq!(results[0].target, "4x2 all");
        assert!(results[0].title.contains("Eighths"));
        assert!(results[0].subtitle.contains("All Displays"));

        let mut pos_results = Vec::new();
        apply_inline_window_root_entry("eighths 3", &mut pos_results, &prefs);
        assert_eq!(pos_results.len(), 1);
        assert_eq!(pos_results[0].id, "xcast:position-window");
        assert_eq!(pos_results[0].target, "eighths 3");

        let mut tenths_results = Vec::new();
        apply_inline_window_root_entry("position window tenths 10", &mut tenths_results, &prefs);
        assert_eq!(tenths_results.len(), 1);
        assert_eq!(tenths_results[0].id, "xcast:position-window");
        assert_eq!(tenths_results[0].target, "tenths 10");

        let mut coord_results = Vec::new();
        apply_inline_window_root_entry("4x2 2,3", &mut coord_results, &prefs);
        assert_eq!(coord_results.len(), 1);
        assert_eq!(coord_results[0].id, "xcast:position-window");
        assert_eq!(coord_results[0].target, "4x2 2,3");

        // Disabled command suppresses inline root entry.
        prefs.insert(
            "xcast:position-window".to_owned(),
            xcast_core::LauncherPreference {
                alias: String::new(),
                hotkey: String::new(),
                disabled: true,
            },
        );
        let mut disabled_results = Vec::new();
        apply_inline_window_root_entry("eighths 3", &mut disabled_results, &prefs);
        assert!(disabled_results.is_empty());

        // Custom alias triggers inline tile dispatch.
        prefs.insert(
            "xcast:tile-app-windows".to_owned(),
            xcast_core::LauncherPreference {
                alias: "tw".into(),
                hotkey: String::new(),
                disabled: false,
            },
        );
        let mut alias_results = Vec::new();
        apply_inline_window_root_entry("tw 5x2", &mut alias_results, &prefs);
        assert_eq!(alias_results.len(), 1);
        assert_eq!(alias_results[0].id, "xcast:tile-app-windows");
        assert_eq!(alias_results[0].target, "5x2");

        // Move Tiled Windows inline root dispatch
        let mut move_results = Vec::new();
        apply_inline_window_root_entry("move tiled next", &mut move_results, &prefs);
        assert_eq!(move_results.len(), 1);
        assert_eq!(move_results[0].id, "xcast:move-tiled-to-display");
        assert_eq!(move_results[0].target, "next");
    }

    #[test]
    fn window_subview_keyboard_shortcuts_map_every_advertised_action_and_respect_guards() {
        let ctrl = |key: &str| gpui::Keystroke {
            modifiers: gpui::Modifiers {
                control: true,
                ..Default::default()
            },
            key: key.to_owned(),
            key_char: None,
        };
        let ctrl_shift = |key: &str| gpui::Keystroke {
            modifiers: gpui::Modifiers {
                control: true,
                shift: true,
                ..Default::default()
            },
            key: key.to_owned(),
            key_char: None,
        };
        let ctrl_alt = |key: &str| gpui::Keystroke {
            modifiers: gpui::Modifiers {
                control: true,
                alt: true,
                ..Default::default()
            },
            key: key.to_owned(),
            key_char: None,
        };

        // WindowSwitcher shortcuts
        assert_eq!(
            window_subview_shortcut_action(&SubView::WindowSwitcher, &ctrl("g"), true, true),
            Some(Action::WindowPositionOnGrid)
        );
        assert_eq!(
            window_subview_shortcut_action(&SubView::WindowSwitcher, &ctrl("m"), true, true),
            Some(Action::WindowTileApp)
        );
        assert_eq!(
            window_subview_shortcut_action(&SubView::WindowSwitcher, &ctrl("u"), true, true),
            Some(Action::WindowRestoreBatch)
        );
        assert_eq!(
            window_subview_shortcut_action(&SubView::WindowSwitcher, &ctrl("g"), false, true),
            None
        );
        assert_eq!(
            window_subview_shortcut_action(&SubView::WindowSwitcher, &ctrl("m"), false, true),
            None
        );
        assert_eq!(
            window_subview_shortcut_action(&SubView::WindowSwitcher, &ctrl("u"), true, false),
            None
        );

        // TileAppWindows shortcuts
        assert_eq!(
            window_subview_shortcut_action(&SubView::TileAppWindows, &ctrl("e"), true, true),
            Some(Action::WindowTileCycleApp)
        );
        assert_eq!(
            window_subview_shortcut_action(&SubView::TileAppWindows, &ctrl("d"), true, true),
            Some(Action::WindowTileCycleDisplay)
        );
        assert_eq!(
            window_subview_shortcut_action(&SubView::TileAppWindows, &ctrl("o"), true, true),
            Some(Action::WindowTileToggleScope)
        );
        assert_eq!(
            window_subview_shortcut_action(&SubView::TileAppWindows, &ctrl("m"), true, true),
            Some(Action::WindowMoveTiledNextDisplay)
        );
        assert_eq!(
            window_subview_shortcut_action(&SubView::TileAppWindows, &ctrl("u"), true, true),
            Some(Action::WindowRestoreBatch)
        );
        assert_eq!(
            window_subview_shortcut_action(&SubView::TileAppWindows, &ctrl("u"), true, false),
            None
        );
        assert_eq!(
            window_subview_shortcut_action(&SubView::TileAppWindows, &ctrl("r"), true, true),
            Some(Action::WindowRefresh)
        );

        // PositionWindow shortcuts
        assert_eq!(
            window_subview_shortcut_action(&SubView::PositionWindow, &ctrl("w"), true, true),
            Some(Action::WindowPositionCycleWindow)
        );
        assert_eq!(
            window_subview_shortcut_action(&SubView::PositionWindow, &ctrl("d"), true, true),
            Some(Action::WindowPositionCycleDisplay)
        );
        assert_eq!(
            window_subview_shortcut_action(&SubView::PositionWindow, &ctrl("g"), true, true),
            Some(Action::WindowPositionCycleFamily)
        );
        assert_eq!(
            window_subview_shortcut_action(&SubView::PositionWindow, &ctrl("u"), true, false),
            Some(Action::WindowRestore)
        );
        assert_eq!(
            window_subview_shortcut_action(&SubView::PositionWindow, &ctrl("r"), true, false),
            Some(Action::WindowRefresh)
        );

        // Shift/Alt modifiers and unrelated subviews are never intercepted.
        assert_eq!(
            window_subview_shortcut_action(&SubView::TileAppWindows, &ctrl_shift("d"), true, true),
            None
        );
        assert_eq!(
            window_subview_shortcut_action(&SubView::PositionWindow, &ctrl_alt("g"), true, true),
            None
        );
        assert_eq!(
            window_subview_shortcut_action(&SubView::Games, &ctrl("r"), true, true),
            None
        );
        assert_eq!(
            window_subview_shortcut_action(
                &SubView::ClipboardHistory {
                    filter: xcast_core::ClipboardFilter::All
                },
                &ctrl("d"),
                true,
                true,
            ),
            None
        );
    }

    #[test]
    fn external_launch_dismiss_and_reset_decision_covers_all_entry_kinds() {
        assert_eq!(window_dismiss_action(true), WindowDismissAction::HideApp);
        assert_eq!(
            window_dismiss_action(false),
            WindowDismissAction::MinimizeWindow
        );

        assert!(should_reset_and_dismiss_on_external_launch(
            EntryKind::Application,
            "app:/Applications/Safari.app"
        ));
        assert!(should_reset_and_dismiss_on_external_launch(
            EntryKind::Quicklink,
            "link:docs"
        ));
        assert!(should_reset_and_dismiss_on_external_launch(
            EntryKind::File,
            "imggen:open-last"
        ));
        assert!(should_reset_and_dismiss_on_external_launch(
            EntryKind::Command,
            "xcast:fallback:google"
        ));

        for (kind, id) in [
            (EntryKind::Command, "xcast:settings"),
            (EntryKind::Command, "xcast:clipboard-history"),
            (EntryKind::Command, "xcast:file-search"),
            (EntryKind::Command, "xcast:win:left-half"),
            (EntryKind::Snippet, "snip:sig"),
            (EntryKind::Note, "note:todo"),
            (EntryKind::Calculator, "calc:1+1"),
            (EntryKind::ScriptCommand, "script:hello"),
            (EntryKind::Extension, "ext:demo"),
        ] {
            assert!(
                !should_reset_and_dismiss_on_external_launch(kind, id),
                "expected {kind:?} ({id}) not to trigger external-launch reset/dismiss"
            );
        }

        assert!(is_valid_fallback_url("https://example.com/search?q=xcast"));
        assert!(is_valid_fallback_url("http://localhost:8080/test"));
        assert!(!is_valid_fallback_url(""));
        assert!(!is_valid_fallback_url("javascript:alert(1)"));
        assert!(!is_valid_fallback_url("https://example.com/has space"));
        assert!(!is_valid_fallback_url("https://example.com/\nnewline"));
    }

    #[test]
    fn command_hotkey_activation_skips_non_interactive_external_launches() {
        let store = xcast_core::Store::open(std::path::Path::new(":memory:")).unwrap();
        let make = |id: &str, kind: EntryKind, target: &str| Entry {
            id: id.into(),
            kind,
            title: id.into(),
            subtitle: String::new(),
            target: target.into(),
        };

        // External apps and non-interactive quicklinks launch without flashing the launcher window.
        let app = make(
            "app:/Applications/Safari.app",
            EntryKind::Application,
            "/Applications/Safari.app",
        );
        assert!(!command_hotkey_should_activate_window(&store, &app));

        let static_link = make("link:static", EntryKind::Quicklink, "https://example.com");
        store.upsert(&static_link).unwrap();
        assert!(!command_hotkey_should_activate_window(&store, &static_link));

        store
            .set_quicklink_metadata(&static_link.id, Some("globe"), Some("Safari"))
            .unwrap();
        assert!(!command_hotkey_should_activate_window(&store, &static_link));

        // Invalid Open With metadata must activate so the error message is shown.
        store
            .set_quicklink_metadata(&static_link.id, Some("globe"), Some("-unsafe-flag"))
            .unwrap();
        assert!(command_hotkey_should_activate_window(&store, &static_link));

        // Interactive quicklinks (arguments or selection) must activate for their input form.
        let arg_link = make(
            "link:search",
            EntryKind::Quicklink,
            "https://example.com/?q={argument name=\"query\"}",
        );
        store.upsert(&arg_link).unwrap();
        assert!(command_hotkey_should_activate_window(&store, &arg_link));

        let selection_link = make(
            "link:selection",
            EntryKind::Quicklink,
            "https://example.com/?q={selection}",
        );
        store.upsert(&selection_link).unwrap();
        assert!(command_hotkey_should_activate_window(&store, &selection_link));

        // Fallback URLs skip activation when valid, and activate when invalid so the error is shown.
        let valid_fallback = make(
            "xcast:fallback:google",
            EntryKind::Command,
            "https://www.google.com/search?q=rust",
        );
        assert!(!command_hotkey_should_activate_window(
            &store,
            &valid_fallback
        ));
        let invalid_fallback = make(
            "xcast:fallback:bad",
            EntryKind::Command,
            "file:///etc/passwd",
        );
        assert!(command_hotkey_should_activate_window(
            &store,
            &invalid_fallback
        ));

        // Interactive commands, subviews, notes, snippets, scripts, and extensions keep activation.
        for interactive in [
            make("xcast:settings", EntryKind::Command, ""),
            make("xcast:clipboard-history", EntryKind::Command, ""),
            make("xcast:emoji-symbols", EntryKind::Command, ""),
            make("note:1", EntryKind::Note, "hello"),
            make("snip:1", EntryKind::Snippet, "hello"),
            make("script:1", EntryKind::ScriptCommand, "/tmp/demo.sh"),
            make("ext:1", EntryKind::Extension, "demo"),
        ] {
            assert!(
                command_hotkey_should_activate_window(&store, &interactive),
                "expected command hotkey for {} ({:?}) to activate window",
                interactive.id,
                interactive.kind
            );
        }
    }

    #[test]
    fn input_observation_ignores_unchanged_query_outside_emoji_composing() {
        assert!(!input_observation_changed("fi", false, "fi", false, false));
        assert!(!input_observation_changed("fi", false, "fi", true, false));
        assert!(input_observation_changed("fi", false, "fin", false, false));
        assert!(!input_observation_changed("fi", true, "fi", true, true));
        assert!(input_observation_changed("fi", true, "fi", false, true));
        assert!(input_observation_changed("", false, "a", false, true));
    }

    #[test]
    fn catalog_update_and_scan_status_avoid_churn_and_preserve_errors() {
        let app = Entry {
            id: "mac:/Applications/Finder.app".into(),
            kind: EntryKind::Application,
            title: "Finder".into(),
            subtitle: "/Applications/Finder.app".into(),
            target: "/Applications/Finder.app".into(),
        };
        let mut icons = HashMap::new();
        assert!(!should_apply_catalog_update(
            std::slice::from_ref(&app),
            &icons,
            std::slice::from_ref(&app),
            &icons
        ));
        let mut renamed = app.clone();
        renamed.title = "Finder 2".into();
        assert!(should_apply_catalog_update(
            std::slice::from_ref(&app),
            &icons,
            &[renamed],
            &icons
        ));
        icons.insert(app.id.clone(), "/tmp/icon.png".into());
        assert!(should_apply_catalog_update(
            std::slice::from_ref(&app),
            &HashMap::new(),
            std::slice::from_ref(&app),
            &icons
        ));

        // Unrelated status survives a clean scan.
        assert_eq!(
            resolve_scan_status("Launch failed", None, &[]),
            ("Launch failed".into(), None)
        );
        // Warnings surface and record last_scan_warning.
        let warn = resolve_scan_status(
            "Launch failed",
            None,
            &["/bad: denied".into(), "/other: timeout".into()],
        );
        assert_eq!(
            warn,
            (
                "/bad: denied · /other: timeout".into(),
                Some("/bad: denied · /other: timeout".into())
            )
        );
        // A later clean scan clears only its own previous warning.
        assert_eq!(
            resolve_scan_status(warn.0.as_str(), warn.1.as_deref(), &[]),
            (String::new(), None)
        );
        assert_eq!(
            resolve_scan_status("New user error", warn.1.as_deref(), &[]),
            ("New user error".into(), None)
        );
    }

    #[test]
    fn background_scan_defers_while_hidden_once_catalog_is_loaded() {
        let interval = Duration::from_secs(60);
        assert!(!should_run_background_scan(
            Duration::from_secs(59),
            interval,
            true,
            false
        ));
        assert!(should_run_background_scan(
            Duration::from_secs(60),
            interval,
            true,
            true
        ));
        assert!(!should_run_background_scan(
            Duration::from_secs(60),
            interval,
            false,
            true
        ));
        assert!(should_run_background_scan(
            Duration::from_secs(60),
            interval,
            false,
            false
        ));
    }

    #[test]
    fn root_subtitle_uses_precomputed_note_checklist_counts() {
        let note = Entry {
            id: "note:1".into(),
            kind: EntryKind::Note,
            title: "Checklist".into(),
            subtitle: String::new(),
            target: "- [x] one\n- [ ] two".into(),
        };
        let rec = xcast_core::notes::NoteRecord {
            entry: note.clone(),
            pinned: true,
            sort_order: 0,
            updated_at: 0,
            created_at: 0,
        };
        let notes = HashMap::from([(note.id.clone(), rec.clone())]);
        let counts = compute_note_checklist_counts(&notes);
        assert_eq!(counts.get(&note.id).copied(), Some((1, 2)));
        assert_eq!(
            format_root_subtitle_with_checklist(&note, &[], Some(&rec), counts.get(&note.id).copied()),
            format_root_subtitle(&note, &[], Some(&rec))
        );
    }
}
