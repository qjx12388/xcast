#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
use anyhow::{Context as _, Result};
use global_hotkey::{hotkey::HotKey, GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use gpui::{
    div, img, prelude::*, px, size, uniform_list, App, Application, Bounds, ClipboardItem, Context,
    Entity, Focusable, FocusHandle, KeyDownEvent, ScrollStrategy, Subscription, Timer, UniformListScrollHandle,
    Window, WindowBounds, WindowOptions, PathPromptOptions,
};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use xcast_core::{default_db_path, Entry, EntryKind, LauncherUsage, SearchIndex, Store};
use xcast_launcher::{
    icons::{self, apply_icon_results, prune_catalog_icons},
    instance::Claim,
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
mod ai;
mod hotkeys;
mod snippet;

#[derive(Clone, Copy)]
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
    Language,
    Theme,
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
}
impl Editor {
    fn is_composing(&self, cx: &Context<Launcher>) -> bool {
        self.title.read(cx).is_composing() || self.body.read(cx).is_composing()
            || self.keyword.as_ref().is_some_and(|input| input.read(cx).is_composing())
    }

    fn tab(&self, reverse: bool, window: &mut Window, cx: &Context<Launcher>) {
        let mut fields = vec![self.title.focus_handle(cx), self.body.focus_handle(cx)];
        if let Some(keyword) = &self.keyword { fields.push(keyword.focus_handle(cx)); }
        let current = fields.iter().position(|field| field.is_focused(window)).unwrap_or(0);
        let next = if reverse { (current + fields.len() - 1) % fields.len() } else { (current + 1) % fields.len() };
        window.focus(&fields[next]);
    }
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
#[derive(Clone, Copy)]
enum TransferKind { Snippets, Quicklinks }
#[derive(Clone)]
enum TransferItems { Snippets(Vec<xcast_core::snippet_json::SnippetJson>), Quicklinks(Vec<xcast_core::quicklink_json::QuicklinkJson>) }
enum SnippetTransfer {
    ChoosingImport(u64),
    Loading(u64),
    Review(TransferItems),
    Importing(u64),
    ExportDisclosure(TransferKind),
    ChoosingExport(u64),
    Exporting(u64),
}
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
    ai: Option<ai::AiState>,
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
    launching: bool,
    hotkey_status: String,
    hotkeys: Option<hotkeys::Registry>,
    _input_observer: Subscription,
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

    fn new(store: Store, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(TextInput::new);
        input.update(cx, |input, cx| {
            input.set_placeholder(&i18n::text("Search apps and commands"), cx)
        });
        window.focus(&input.focus_handle(cx));
        let observer = cx.observe(&input, |this, _, cx| {
            this.selected = 0;
            this.scroll.scroll_to_item(0, ScrollStrategy::Top);
            this.refresh(cx);
            if let Some((source_ai, id)) = this.emoji_variant_restore.take() {
                this.selected = emoji_source_selection(&this.results, this.emoji_local_count, this.emoji_ai_showing, source_ai, Some(&id));
                this.scroll.scroll_to_item(this.selected_scroll_index(), ScrollStrategy::Top);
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
            ai: None,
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
            launching: false,
            hotkey_status,
            hotkeys,
            _input_observer: observer,
        };
        this.enable_inline_emoji(&this.input.clone(), cx);
        this.refresh(cx);
        this.scan(cx);
        this
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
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
            let mut entries = self.applications.clone();
            for (id, title, subtitle) in [
                ("xcast:import-snippets", "Import Snippets", "Review snippets from a JSON file"),
                ("xcast:export-snippets", "Export Snippets", "Export snippets as plaintext JSON"),
                ("xcast:import-quicklinks", "Import Quicklinks", "Review quicklinks from a JSON file"),
                ("xcast:export-quicklinks", "Export Quicklinks", "Export quicklinks as plaintext JSON"),
            ] {
                entries.push(Entry { id: id.into(), kind: EntryKind::Command, title: title.into(), subtitle: subtitle.into(), target: String::new() });
            }
            entries.push(Entry {
                id: "xcast:emoji-symbols".into(),
                kind: EntryKind::Command,
                title: "Search Emoji & Symbols".into(),
                subtitle: "Browse and copy emoji and Unicode symbols offline".into(),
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
            entries.extend(self.store.list()?.into_iter().filter(|e| {
                matches!(
                    e.kind,
                    EntryKind::Quicklink | EntryKind::Snippet | EntryKind::Note
                )
            }));
            self.index.update(entries);
            self.usage = self.store.launcher_usage()?;
            let query = self.input.read(cx).text();
            self.results = self.index.search(
                query,
                usize::MAX,
                &self.usage,
                &self.store.launcher_preferences()?,
            );
            for entry in i18n::search_entries(self.index.entries(), query) {
                if !self.results.iter().any(|item| item.id == entry.id) {
                    self.results.push(entry);
                }
            }
            if let Some(calculator) = xcast_core::calculator_entry(query) {
                self.results.insert(0, calculator);
            }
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
                this.status = catalog.warnings.join(" · ");
                // Keep the previous catalog when a scan fails completely.
                if !catalog.entries.is_empty() || catalog.warnings.is_empty() {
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
                }
                let selected_id = this.results.get(this.selected).map(|entry| entry.id.clone());
                let selected_loading = this.emoji_loading_tile() && this.selected == this.results.len();
                this.refresh(cx);
                this.selected = if selected_loading && this.emoji_loading_tile() { this.results.len() }
                    else { selection_after_refresh(&this.results, selected_id.as_deref(), this.selected) };
                this.scroll.scroll_to_item(this.selected_scroll_index(), ScrollStrategy::Top);
                cx.notify();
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
        self.enable_inline_emoji(&title, cx);
        if entry.kind != EntryKind::Quicklink {
            self.enable_inline_emoji(&body, cx);
        }
        window.focus(&if entry.kind == EntryKind::Snippet && editing { body.focus_handle(cx) } else { title.focus_handle(cx) });
        self.editor = Some(Editor {
            id: entry.id,
            kind: entry.kind,
            title,
            body,
            keyword,
        });
        self.pending_delete = None;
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
        if matches!(entry.id.as_str(), "xcast:import-snippets" | "xcast:import-quicklinks") {
            window.focus(&self.snippet_transfer_focus);
            self.choose_snippet_import(if entry.id == "xcast:import-snippets" { TransferKind::Snippets } else { TransferKind::Quicklinks }, window, cx);
            return;
        }
        if matches!(entry.id.as_str(), "xcast:export-snippets" | "xcast:export-quicklinks") {
            window.focus(&self.snippet_transfer_focus);
            self.status.clear();
            self.snippet_transfer = Some(SnippetTransfer::ExportDisclosure(if entry.id == "xcast:export-snippets" { TransferKind::Snippets } else { TransferKind::Quicklinks }));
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
        if entry.id == "xcast:ai-commands" {
            self.ai = Some(ai::AiState::new(cx));
            if let Some(state) = &self.ai {
                let prompt = state.prompt.clone();
                self.enable_inline_emoji(&prompt, cx);
            }
            if let Some(state) = &self.ai {
                window.focus(&state.prompt.focus_handle(cx));
            }
            cx.notify();
            return;
        }
        if entry.kind == EntryKind::Note {
            self.edit(entry, "", true, window, cx);
            cx.notify();
            return;
        }
        if self.launching { return; }
        if entry.kind == EntryKind::Application {
            self.launch_entry(entry, false, window, cx);
        } else if matches!(entry.kind, EntryKind::Quicklink | EntryKind::Snippet) {
            self.status.clear();
            let prepared = if entry.kind == EntryKind::Quicklink {
                check_quicklink_application(&self.store, &entry).and_then(|_| {
                    snippet::prepare_quicklink(&self.store, &entry.target)
                })
            } else { snippet::prepare(&self.store, &entry.target) };
            match prepared {
                Ok((prepared_snippet, arguments)) if arguments.is_empty() && !(entry.kind == EntryKind::Quicklink && prepared_snippet.uses_selection().unwrap_or(false)) => {
                    if entry.kind == EntryKind::Quicklink {
                        match snippet::render_quicklink(&prepared_snippet, &[], None) {
                            Ok(target) => { let mut rendered = entry; rendered.target = target; self.launch_entry(rendered, false, window, cx); }
                            Err(error) => self.status = error.to_string(),
                        }
                    } else {
                        match snippet::render(&prepared_snippet, &[]) {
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
            if let Err(error) = self.store.record_launcher_use(&entry.id) {
                self.status = error.to_string();
            }
        }
        self.refresh(cx);
    }

    fn launch_entry(&mut self, entry: Entry, from_form: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.launching { return; }
        if let Err(error) = check_quicklink_application(&self.store, &entry) {
            self.status = error.to_string(); cx.notify(); return;
        }
        self.launching = true;
        let task_entry = entry.clone();
        let task = cx.background_executor().spawn(async move {
            if task_entry.kind == EntryKind::Application { xcast_launcher::launch_application(&task_entry) }
            else { xcast_launcher::open_quicklink(&task_entry) }
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.launching = false;
                match result {
                    Ok(()) => {
                        if from_form { this.snippet_arguments = None; window.focus(&this.input.focus_handle(cx)); }
                        if let Err(error) = this.store.record_launcher_use(&entry.id) { this.status = error.to_string(); }
                        window.minimize_window();
                    }
                    Err(error) => this.status = error.to_string(),
                }
                this.refresh(cx);
            });
        }).detach();
    }

    fn choose_snippet_import(&mut self, kind: TransferKind, window: &mut Window, cx: &mut Context<Self>) {
        self.snippet_transfer_generation += 1;
        let generation = self.snippet_transfer_generation;
        self.snippet_transfer = Some(SnippetTransfer::ChoosingImport(generation));
        self.status.clear();
        let receiver = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some(match kind { TransferKind::Snippets => "Choose Snippets JSON", TransferKind::Quicklinks => "Choose Quicklinks JSON" }.into()) });
        cx.spawn_in(window, async move |this, cx| {
            let path = match receiver.await {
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
            let task = cx.background_executor().spawn(async move { match kind { TransferKind::Snippets => xcast_core::snippet_json::read(&path).map(TransferItems::Snippets), TransferKind::Quicklinks => xcast_core::quicklink_json::read(&path).map(TransferItems::Quicklinks) } });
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
        let receiver = cx.prompt_for_new_path(&directory, Some(match kind { TransferKind::Snippets => "snippets.json", TransferKind::Quicklinks => "quicklinks.json" }));
        cx.spawn_in(window, async move |this, cx| {
            let result = receiver.await;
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
                    TransferKind::Snippets => { let items = store.export_snippets()?; xcast_core::snippet_json::write(&path, &items)?; Ok::<_, anyhow::Error>(items.len()) }
                    TransferKind::Quicklinks => { let items = store.export_quicklinks()?; xcast_core::quicklink_json::write(&path, &items)?; Ok(items.len()) }
                }
            });
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if !matches!(this.snippet_transfer, Some(SnippetTransfer::Exporting(g)) if g == generation) { return; }
                match result {
                    Ok(count) => { this.snippet_transfer = None; this.status = format!("Exported {count} {}", match kind { TransferKind::Snippets => "snippets", TransferKind::Quicklinks => "quicklinks" }); window.focus(&this.input.focus_handle(cx)); }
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
                TransferItems::Snippets(items) => store.import_snippets(items).map(|r| format!("Imported {} snippets · {} keywords inactive because they are already in use", r.imported, r.inactive_keywords)),
                TransferItems::Quicklinks(items) => store.import_quicklinks(items).map(|r| format!("Imported {} quicklinks · {} duplicates skipped", r.imported, r.skipped_duplicates)),
            });
            (items, result)
        });
        cx.spawn_in(window, async move |this, cx| {
            let (items, result) = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if !matches!(this.snippet_transfer, Some(SnippetTransfer::Importing(g)) if g == generation) { return; }
                match result {
                    Ok(result) => { this.snippet_transfer = None; this.status = result; this.refresh(cx); window.focus(&this.input.focus_handle(cx)); }
                    Err(error) => { this.snippet_transfer = Some(SnippetTransfer::Review(items)); this.status = format!("Import failed: {error:#}"); }
                }
                cx.notify();
            });
        }).detach();
        cx.notify();
    }

    fn copy_snippet(&mut self, entry: &Entry, value: String, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(value));
        self.status = i18n::text("Copied");
        if let Err(error) = self.store.record_launcher_use(&entry.id) { self.status = error.to_string(); }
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
        self.refresh(cx);
        self.selected = selection_after_refresh(&self.results, self.root_selected_id.take().as_deref(), 0);
        self.scroll.scroll_to_item(self.selected, ScrollStrategy::Top);
        window.focus(&self.input.focus_handle(cx));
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
                        window.minimize_window();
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
                            entry.target = snippet::render_quicklink(form.prepared_snippet.as_ref().context("Missing Quicklink snapshot")?, &values, selection.as_deref())?;
                            self.launch_entry(entry, true, window, cx);
                        } else {
                            let value = snippet::render(form.prepared_snippet.as_ref().context("Missing snippet snapshot")?, &values)?;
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
                            document.entry = entry;
                            document.metadata.snippet_keyword = keyword.read(cx).text().into();
                            self.store.upsert_content_document(&document)?;
                        }
                        else { self.store.upsert(&entry)?; }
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
                    window.focus(&self.input.focus_handle(cx));
                }
                Action::Delete => {
                    self.pending_delete = self
                        .results
                        .get(self.selected)
                        .filter(|e| {
                            matches!(
                                e.kind,
                                EntryKind::Quicklink | EntryKind::Snippet | EntryKind::Note
                            )
                        })
                        .cloned()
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
                Action::Refresh => self.scan(cx),
                Action::Language => {
                    let languages = ["system", "en", "zh-CN", "zh-TW", "ja"];
                    let position = languages
                        .iter()
                        .position(|v| *v == i18n::preference())
                        .unwrap_or(0);
                    i18n::save(languages[(position + 1) % languages.len()])?;
                    self.input.update(cx, |input, cx| {
                        input.set_placeholder(&i18n::text(if self.emoji_picker { "Search Emoji & Symbols" } else { "Search apps and commands" }), cx)
                    });
                    self.refresh_inline_emoji(cx);
                    self.refresh(cx);
                    self.scan(cx);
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
            }
            Ok(())
        })();
        if let Err(error) = result {
            self.status = error.to_string();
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
            cx.quit();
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
            } else if self.emoji_keyword_editor.is_some() || self.alias_editor.is_some() || self.emoji_picker || self.pending_delete.is_some() {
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
                    "t" => Some(Action::Theme),
                    _ => None,
                };
                if let Some(action) = action {
                    self.action(action, window, cx);
                    cx.stop_propagation();
                    return;
                }
            }
            ai::key(self, event, cx);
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
        let composing = self.alias_editor.as_ref().map_or_else(
            || {
                self.editor.as_ref().map_or_else(
                    || self.input.read(cx).is_composing(),
                    |e| e.is_composing(cx),
                )
            },
            |e| e.input.read(cx).is_composing(),
        );
        if composing {
            return;
        }
        if key.modifiers.control || key.modifiers.platform {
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
            let action = match key.key.as_str() {
                "q" => {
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
                "e" if self.editor.is_none() && self.alias_editor.is_none() => Some(Action::Edit),
                "d" if self.editor.is_none() && self.alias_editor.is_none() => Some(Action::Delete),
                "f" if self.editor.is_none() && self.alias_editor.is_none() => {
                    Some(Action::Favorite)
                }
                "a" if key.modifiers.shift && self.editor.is_none() && self.alias_editor.is_none() => {
                    Some(Action::Alias)
                }
                "h" if key.modifiers.shift && self.editor.is_none() && self.alias_editor.is_none() => Some(Action::Shortcut),
                "r" if self.editor.is_none() && self.alias_editor.is_none() => {
                    Some(Action::Refresh)
                }
                _ => None,
            };
            if let Some(action) = action {
                self.action(action, window, cx);
                cx.stop_propagation();
            }
            return;
        }
        if key.key == "escape" {
            if self.emoji_picker && self.emoji_variant_source.is_some() {
                self.leave_emoji_variants(cx);
            } else if self.emoji_picker {
                self.status.clear();
                self.leave_emoji_picker(window, cx);
            } else if self.editor.is_some() || self.alias_editor.is_some() || self.pending_delete.is_some()
            {
                self.action(Action::Cancel, window, cx);
            } else if !self.input.read(cx).text().is_empty() {
                self.input.update(cx, |input, cx| input.set_text("", cx));
            } else {
                window.minimize_window();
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
        if self.pending_delete.is_some() {
            if key.key == "enter" {
                self.action(Action::ConfirmDelete, window, cx);
            }
            cx.stop_propagation();
            return;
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
        match key.key.as_str() {
            "enter" => self.run_selected(window, cx),
            "up" | "down" | "left" | "right" if self.emoji_picker => {
                self.selected = emoji_grid_move(self.selected, self.emoji_navigation_len(), self.emoji_local_count, self.emoji_ai_showing, self.emoji_preferences.grid_columns as usize, &key.key);
            }
            "up" => self.selected = self.selected.saturating_sub(1),
            "down" => self.selected = (self.selected + 1).min(self.results.len().saturating_sub(1)),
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
        let colors = theme::palette(cx);
        div()
            .id(label)
            .px_3()
            .py_2()
            .rounded_md()
            .cursor_pointer()
            .bg(colors.surface)
            .hover(move |style| style.bg(colors.selected))
            .child(i18n::text(label))
            .on_click(cx.listener(move |this, _, window, cx| this.action(action, window, cx)))
    }
}

impl Render for Launcher {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        cx.global_mut::<theme::Theme>().system = window.appearance();
        let colors = theme::palette(cx);
        if self.ai.is_some() {
            return div()
                .size_full()
                .on_key_down(cx.listener(Self::key))
                .child(ai::render(self, cx));
        }
        let mut content = div()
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
        if let Some(transfer) = &self.snippet_transfer {
            let mut view = div().id("snippet-json-transfer").track_focus(&self.snippet_transfer_focus).flex_1().min_h_0().overflow_y_scroll().p_4().flex().flex_col().gap_3();
            match transfer {
                SnippetTransfer::Review(items) => {
                    match items {
                        TransferItems::Snippets(items) => {
                            view = view.child(format!("Review {} snippets", items.len()));
                            for item in items { view = view.child(div().flex().flex_col().gap_2().child(format!("Name: {}", item.name)).child(format!("Content: {}", item.text)).child(format!("Keyword: {}", item.keyword.as_deref().unwrap_or("")))); }
                        }
                        TransferItems::Quicklinks(items) => {
                            view = view.child(format!("Review {} quicklinks", items.len())).child("Only HTTP(S) URLs can be opened here. Clipboard placeholders and Open With are not supported by this launcher. Icon and application metadata are retained.");
                            for item in items { view = view.child(div().flex().flex_col().gap_2().child(format!("Name: {}", item.name)).child(format!("Link: {}", item.link)).child(format!("Icon: {}", item.icon_name.as_deref().unwrap_or(""))).child(format!("Open With: {}", item.open_with.as_deref().unwrap_or("")))); }
                        }
                    }
                    view = view.child(div().flex().gap_2().child(self.button("Confirm Import", Action::ConfirmSnippetImport, cx)).child(self.button("Cancel", Action::Cancel, cx)));
                }
                SnippetTransfer::ExportDisclosure(kind) => {
                    view = view.child(match kind { TransferKind::Snippets => "Exports plaintext JSON containing snippet names, content and keywords. This is not a full backup; local expansion settings are excluded. Tagged snippets cannot be exported in this format.", TransferKind::Quicklinks => "Exports unencrypted plaintext JSON containing quicklink names, links, icons and Open With settings. This is not a full backup. Quicklinks with tags or custom subtitles cannot be exported in this format." })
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
                    .child(editor.body.clone())
                    .when_some(editor.keyword.as_ref(), |view, keyword| view.child(i18n::text("Keyword")).child(keyword.clone()))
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
                        .px_4()
                        .py_3()
                        .border_b_1()
                        .border_color(colors.divider)
                        .child(self.input.clone()),
                )
                .when(!self.emoji_picker, |content| content.child(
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
                ));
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
            content = content.child(
                uniform_list(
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
                                let symbol = if this.emoji_picker {
                                    entry.target.clone()
                                } else if favorite {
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
                                            .child(div().truncate().child(i18n::entry_title(entry)))
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .text_color(colors.muted)
                                                    .truncate()
                                                    .child(
                                                        if this.emoji_picker {
                                                            entry.subtitle.clone()
                                                        } else if matches!(
                                                            entry.kind,
                                                            EntryKind::Note | EntryKind::Snippet
                                                        ) {
                                                            i18n::text(
                                                                if entry.kind == EntryKind::Note {
                                                                    "Note"
                                                                } else {
                                                                    "Snippet"
                                                                },
                                                            )
                                                        } else {
                                                            i18n::entry_subtitle(entry)
                                                        },
                                                    ),
                                            ),
                                    )
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.selected = index;
                                        this.run_selected(window, cx);
                                    }))
                            })
                            .collect::<Vec<_>>()
                    }),
                )
                .w_full()
                .flex_1()
                .min_h_0()
                .track_scroll(self.scroll.clone()),
            );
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
                content = content.child(div().flex().gap_2().px_4().py_2().text_sm()
                    .child(self.button(if pinned { "Unpin" } else { "Pin" }, Action::EmojiPin, cx))
                    .when(supports_tone, |row| row.child(self.button("Copy with Skin Tone", Action::EmojiVariants, cx)))
                    .child(self.button("Default Skin Tone", Action::EmojiDefaultTone, cx))
                    .child(div().py_2().child(i18n::text(emoji_tone_name(self.emoji_preferences.default_skin_tone)))));
            }
            if !self.emoji_picker {
            content = content.child(
                div()
                    .flex()
                    .gap_2()
                    .px_4()
                    .py_2()
                    .text_sm()
                    .border_t_1()
                    .border_color(colors.divider)
                    .child(self.button("Edit", Action::Edit, cx))
                    .child(self.button("Delete", Action::Delete, cx))
                    .child(self.button("Favorite", Action::Favorite, cx))
                    .child(self.button("Alias", Action::Alias, cx))
                    .child(div().py_2().text_color(colors.muted).child("Ctrl+Shift+A"))
                    .child(self.button("Global Shortcut", Action::Shortcut, cx))
                    .child(div().py_2().text_color(colors.muted).child("Ctrl+Shift+H")),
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
                } else { format!(
                    "Ctrl+L/S/N · {} / {} / {}   ↑↓ · {}   Enter · {}",
                    i18n::text("Quicklink"),
                    i18n::text("Snippet"),
                    i18n::text("Note"),
                    i18n::text("Select"),
                    i18n::text("Open")
                ) }),
        ); }
        content.child(
            div()
                .px_4()
                .py_2()
                .text_sm()
                .text_color(colors.muted)
                .border_t_1()
                .border_color(colors.divider)
                .child(format!(
                    "{} · {} · {}",
                    self.results.len(),
                    i18n::text(if self.scanning {
                        "Scanning applications"
                    } else {
                        "Local · No account required"
                    }),
                    self.hotkey_status
                )),
        )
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

fn selection_after_refresh(results: &[Entry], selected_id: Option<&str>, fallback: usize) -> usize {
    selected_id.and_then(|id| results.iter().position(|entry| entry.id == id))
        .unwrap_or_else(|| fallback.min(results.len().saturating_sub(1)))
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

fn activate_launcher(this: &mut Launcher, window: &mut Window, cx: &mut Context<Launcher>) {
    window.activate_window();
    // An open editor keeps its current title/body focus; only the root search
    // field is refocused explicitly. Applies to the hotkey and single-instance
    // activation alike.
    if this.ai.is_none() && this.editor.is_none() && this.alias_editor.is_none() && this.snippet_arguments.is_none() {
        window.focus(&this.input.focus_handle(cx));
    }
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

fn check_quicklink_application(store: &Store, entry: &Entry) -> Result<()> {
    if entry.kind == EntryKind::Quicklink {
        if let Some((_, Some(app))) = store.quicklink_metadata(&entry.id).context("Could not check Quicklink settings")? {
            anyhow::ensure!(app.is_empty(), "Open With is not supported in this launcher: {app}");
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
            let items = xcast_core::snippet_json::read(path)?;
            let result = store.import_snippets(&items)?;
            println!("Imported {} snippets", result.imported);
            if result.inactive_keywords > 0 { eprintln!("{} keywords inactive because they are already in use", result.inactive_keywords); }
        } else {
            let items = store.export_snippets()?;
            xcast_core::snippet_json::write(path, &items)?;
            println!("Exported {} snippets", items.len());
        }
        return Ok(());
    }
    anyhow::ensure!(args.is_empty(), "Usage: xcast-launcher [--list-apps]");
    let data_dir = default_db_path()
        .parent()
        .map(Path::to_path_buf)
        .context("XCast data directory is missing")?;
    let primary = match xcast_launcher::instance::claim(&data_dir) {
        Ok(Claim::Primary(primary)) => primary,
        Ok(Claim::Forwarded) => return Ok(()),
        Err(error) => {
            #[cfg(target_os = "windows")]
            show_activation_error(&error);
            return Err(error);
        }
    };
    let store = Store::open(&default_db_path())?;
    Application::new().run(move |cx: &mut App| {
        input::bind_keys(cx);
        cx.set_global(theme::Theme {
            appearance: theme::Appearance::load(
                &default_db_path().with_file_name("appearance.json"),
            ),
            system: gpui::WindowAppearance::Dark,
        });
        cx.on_window_closed(|cx| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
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
            |window, cx| cx.new(|cx| Launcher::new(store, window, cx)),
        ) {
            Ok(handle) => handle,
            Err(error) => {
                eprintln!("Cannot open XCast: {error:#}");
                cx.quit();
                return;
            }
        };
        let shortcut_view = handle.entity(cx).expect("read launcher entity");
        cx.intercept_keystrokes(move |event, window, cx| {
            let key = &event.keystroke;
            if window.window_handle() != handle.into() || !window.is_window_active()
                || !matches!(key.key.as_str(), "left" | "right")
                || key.modifiers.control || key.modifiers.platform || key.modifiers.alt || key.modifiers.shift
            { return; }
            let handled = shortcut_view.update(cx, |this, cx| {
                if !this.emoji_picker || this.input.read(cx).is_composing()
                    || !this.input.read(cx).focus_handle(cx).is_focused(window) { return false; }
                this.selected = emoji_grid_move(this.selected, this.emoji_navigation_len(), this.emoji_local_count, this.emoji_ai_showing, this.emoji_preferences.grid_columns as usize, &key.key);
                this.scroll.scroll_to_item(this.selected_scroll_index(), ScrollStrategy::Top);
                cx.notify();
                true
            });
            if handled { cx.stop_propagation(); }
        }).detach();
        cx.spawn(async move |cx| {
            let mut last_scan = Instant::now();
            loop {
                Timer::after(Duration::from_millis(100)).await;
                if handle
                    .update(cx, |this, window, cx| {
                        let mut activate = primary.activation_pending();
                        while let Ok(event) = GlobalHotKeyEvent::receiver().try_recv() {
                            if event.state == HotKeyState::Pressed {
                                if let Some(registry) = &this.hotkeys {
                                    if registry.is_launcher(event.id) { activate = true; }
                                    else if let Some(id) = registry.command(event.id) {
                                        if this.editor.is_some() || this.alias_editor.is_some() || this.snippet_arguments.is_some() || this.ai.is_some() || this.emoji_picker {
                                            this.status = "Finish editing before running a shortcut".into();
                                            activate = true;
                                            cx.notify();
                                        } else if let Some(entry) = this.index.entries().iter().find(|entry| entry.id == id).cloned() {
                                            window.activate_window();
                                            this.run_entry(entry, window, cx);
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
                        if ai::drain(this) {
                            cx.notify();
                        }
                        if this.emoji_ai.poll() && this.emoji_picker {
                            this.refresh(cx);
                            if this.emoji_ai_showing && this.editor.is_none() && this.emoji_keyword_editor.is_none() && this.emoji_variant_source.is_none() && this.results.len() > this.emoji_local_count {
                                this.selected = this.emoji_local_count;
                                this.scroll.scroll_to_item(this.selected_scroll_index(), ScrollStrategy::Top);
                                cx.notify();
                            }
                        }
                        if last_scan.elapsed() >= Duration::from_secs(60) {
                            this.scan(cx);
                            last_scan = Instant::now();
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

#[cfg(test)]
mod ai_cli_tests {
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
    fn quicklink_open_with_is_never_silently_ignored() {
        let store = xcast_core::Store::open(std::path::Path::new(":memory:")).unwrap();
        let entry = xcast_core::Entry { id: "link:test".into(), kind: xcast_core::EntryKind::Quicklink, title: "Test".into(), subtitle: String::new(), target: "https://example.com".into() };
        store.upsert(&entry).unwrap();
        assert!(super::check_quicklink_application(&store, &entry).is_ok());
        store.set_quicklink_metadata(&entry.id, Some("star"), Some("Safari")).unwrap();
        assert!(super::check_quicklink_application(&store, &entry).unwrap_err().to_string().contains("Safari"));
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
            alias: String::new(), hotkey: "alt+KeyC".into(),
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
}
