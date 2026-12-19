//! Host Translator and Reply UI controllers, header tabs, and streaming orchestration.
use super::*;

pub(crate) fn sync_translator_form_ui(
    view: &mut serde_json::Value,
    result_text: &str,
    pending_choice: Option<xcast_core::translator::ZhEnDetection>,
) {
    let source = view["fields"][0]["value"].as_str().unwrap_or("auto").to_owned();
    let target = view["fields"][1]["value"]
        .as_str()
        .unwrap_or(xcast_core::translator::BIDIRECTIONAL_ZH_EN_ID)
        .to_owned();
    let text = view["fields"][2]["value"].as_str().unwrap_or("").to_owned();
    let (desc_title, desc_text) = p1_views::translator_result_description(
        &source,
        &target,
        &text,
        result_text,
        pending_choice,
    );
    view["fields"][3]["title"] = serde_json::Value::String(desc_title);
    view["fields"][3]["text"] = serde_json::Value::String(desc_text);
    view["actions"] = serde_json::Value::Array(p1_views::translator_actions(
        &source,
        &target,
        &text,
        pending_choice,
    ));
}

pub(crate) fn is_host_translator_tab_view(
    view: &serde_json::Value,
    has_extension_control: bool,
) -> bool {
    !has_extension_control
        && (view["xcastTranslationResult"] == true
            || view["xcastTranslationReply"] == true
            || view["xcastTranslationManual"] == true)
}

pub(crate) fn translator_tab_shortcut(keystroke: &gpui::Keystroke) -> Option<bool> {
    if keystroke.modifiers.platform
        && !keystroke.modifiers.shift
        && !keystroke.modifiers.alt
        && !keystroke.modifiers.control
    {
        match keystroke.key.as_str() {
            "1" => Some(false),
            "2" => Some(true),
            _ => None,
        }
    } else {
        None
    }
}

pub(crate) struct TranslatorReplyState {
    pub(crate) input: String,
    pub(crate) result: String,
    pub(crate) resolved_source: String,
    pub(crate) resolved_target: String,
    pub(crate) provider_label: String,
    pub(crate) pending_choice: Option<xcast_core::translator::ZhEnDetection>,
    pub(crate) translating: bool,
    pub(crate) error: Option<String>,
    pub(crate) tone: xcast_core::translator::ReplyTone,
    pub(crate) use_context: bool,
    pub(crate) segment_progress: Option<(usize, usize)>,
    pub(crate) generation: Arc<std::sync::atomic::AtomicU64>,
}

impl Default for TranslatorReplyState {
    fn default() -> Self {
        Self {
            input: String::new(),
            result: String::new(),
            resolved_source: String::new(),
            resolved_target: String::new(),
            provider_label: String::new(),
            pending_choice: None,
            translating: false,
            error: None,
            tone: xcast_core::translator::ReplyTone::Natural,
            use_context: true,
            segment_progress: None,
            generation: Arc::new(std::sync::atomic::AtomicU64::new(0)),
        }
    }
}

impl TranslatorReplyState {
    pub(crate) fn reset(&mut self) {
        self.generation.fetch_add(1, Ordering::Relaxed);
        self.input.clear();
        self.result.clear();
        self.resolved_source.clear();
        self.resolved_target.clear();
        self.provider_label.clear();
        self.pending_choice = None;
        self.translating = false;
        self.error = None;
        self.segment_progress = None;
    }
}

pub(crate) fn resolve_translator_pair_with_state(
    source_lang: &str,
    target_lang: &str,
    text: &str,
    chinese_target: &str,
    previous_source_lang: &mut Option<String>,
) -> Result<xcast_core::translator::BidirectionalResolution> {
    if source_lang != "auto" {
        *previous_source_lang = Some(source_lang.to_owned());
    }
    let resolved = xcast_core::translator::resolve_translation_pair_with_fallback(
        source_lang,
        target_lang,
        text,
        chinese_target,
        previous_source_lang.as_deref(),
    )?;
    if let xcast_core::translator::BidirectionalResolution::Resolved {
        source_lang: ref eff_source,
        target_lang: ref eff_target,
        ..
    } = resolved
    {
        let flipped = !target_lang
            .trim()
            .eq_ignore_ascii_case(xcast_core::translator::BIDIRECTIONAL_ZH_EN_ID)
            && eff_source.eq_ignore_ascii_case(target_lang.trim())
            && !eff_target.eq_ignore_ascii_case(target_lang.trim());
        if !flipped {
            if eff_source != "auto" {
                *previous_source_lang = Some(eff_source.clone());
            } else if let Some(detected) = xcast_core::translator::detect_language(text.trim()) {
                if !detected.eq_ignore_ascii_case(eff_target) {
                    *previous_source_lang = Some(detected.to_owned());
                }
            }
        }
    }
    Ok(resolved)
}

impl Launcher {
    pub(crate) fn record_translator_source_selection(&mut self, source_lang: &str) {
        if source_lang != "auto" && !source_lang.trim().is_empty() {
            self.translator_previous_source_lang = Some(source_lang.trim().to_owned());
        }
    }

    pub(crate) fn resolve_manual_translation_pair(
        &mut self,
        source_lang: &str,
        target_lang: &str,
        text: &str,
    ) -> Result<xcast_core::translator::BidirectionalResolution> {
        resolve_translator_pair_with_state(
            source_lang,
            target_lang,
            text,
            Self::preferred_chinese_target(),
            &mut self.translator_previous_source_lang,
        )
    }

    pub(crate) fn preferred_chinese_target() -> &'static str {
        if i18n::emoji_locale() == xcast_core::emoji_symbols::EmojiLocale::TraditionalChinese {
            "zh-TW"
        } else {
            "zh-CN"
        }
    }

    pub(crate) fn open_translator_view(&mut self, cx: &mut Context<Self>) {
        let view = p1_views::translator_form(
            &self.translator_source,
            &self.translator_target,
            &self.translator_input,
            &self.translator_result,
            self.translator_pending_choice,
        );
        let initial = self.translator_input.clone();
        self.set_host_form(
            HostForm::Translator,
            Mode::ExtensionView {
                title: i18n::text("Translator"),
                view,
            },
            &initial,
            "Enter text to translate",
            cx,
        );
        self.selected = 2;
        self.show_selected_form_field(cx);
    }

    pub(crate) fn return_from_translation_history(&mut self, cx: &mut Context<Self>) {
        if let Some(detected) = self.translator_pending_choice {
            self.open_translator_result_page(p1_views::TranslatorPageState::NeedsChoice(detected), cx);
        } else if let Some(err) = self.translator_result_error.clone() {
            self.open_translator_result_page(p1_views::TranslatorPageState::Error(err), cx);
        } else if !self.translator_input.trim().is_empty() && !self.translator_result.trim().is_empty() {
            self.open_translator_result_page(p1_views::TranslatorPageState::Done, cx);
        } else {
            self.open_translator_view(cx);
        }
    }

    pub(crate) fn open_translator_result_page(
        &mut self,
        state: p1_views::TranslatorPageState,
        cx: &mut Context<Self>,
    ) {
        self.translator_page_state = state.clone();
        let src = if self.translator_resolved_source.is_empty() {
            &self.translator_source
        } else {
            &self.translator_resolved_source
        };
        let tgt = if self.translator_resolved_target.is_empty() {
            &self.translator_target
        } else {
            &self.translator_resolved_target
        };
        let view = p1_views::translator_result_view(
            src,
            tgt,
            &self.translator_input,
            &self.translator_result,
            &self.translator_provider_label,
            &state,
            self.translator_segment_progress,
        );
        self.set_mode(
            Mode::ExtensionView {
                title: i18n::text("Translator"),
                view,
            },
            "",
            "Escape to return",
            cx,
        );
    }

    pub(crate) fn paste_text_to_active_app(&mut self, text: String, cx: &mut Context<Self>) -> Result<()> {
        if text.trim().is_empty() {
            bail!("Translate text before pasting");
        }
        clipboard::request(&serde_json::json!({"method":"write","text":text}))?;
        self.status = Some(i18n::text("Copied translation"));
        cx.hide();
        cx.spawn(async move |this, cx| {
            Timer::after(Duration::from_millis(50)).await;
            let result = cx
                .background_executor()
                .spawn(async { clipboard::paste() })
                .await;
            let _ = this.update(cx, |launcher, cx| {
                match result {
                    Ok(()) => {
                        launcher.status = None;
                    }
                    Err(error) => {
                        if !launcher.handle_permission_error(&error, cx) {
                            launcher.status = Some(error.to_string());
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
        Ok(())
    }

    pub(crate) fn sync_translator_reply_view_actions(&mut self) {
        if !matches!(self.host_form, Some(HostForm::TranslatorReply))
            || self.extension_control.is_some()
        {
            return;
        }
        let actions = p1_views::translator_reply_actions(
            &self.translator_reply.input,
            &self.translator_reply.result,
            &self.translator_reply.resolved_target,
            self.translator_reply.translating,
            self.translator_reply.pending_choice,
        );
        if let Mode::ExtensionView { view, .. } = &mut self.mode {
            view["isLoading"] = serde_json::Value::Bool(self.translator_reply.translating);
            view["actions"] = serde_json::Value::Array(actions);
        }
    }

    pub(crate) fn switch_translator_tab(&mut self, to_reply: bool, cx: &mut Context<Self>) {
        if to_reply {
            if !matches!(self.host_form, Some(HostForm::TranslatorReply)) {
                self.open_translator_reply_view(cx);
            }
        } else if matches!(self.host_form, Some(HostForm::TranslatorReply)) {
            let state = self.translator_page_state.clone();
            self.open_translator_result_page(state, cx);
        }
    }

    pub(crate) fn open_translator_reply_view(&mut self, cx: &mut Context<Self>) {
        if matches!(
            self.translator_page_state,
            p1_views::TranslatorPageState::Translating | p1_views::TranslatorPageState::Capturing
        ) {
            self.translator_capturing_selection = false;
            self.translator_page_state = if !self.translator_result.trim().is_empty() {
                p1_views::TranslatorPageState::Done
            } else {
                p1_views::TranslatorPageState::NoSelection
            };
        }
        let view = p1_views::translator_reply_view(
            &self.translator_reply.input,
            &self.translator_reply.result,
            &self.translator_reply.resolved_target,
            self.translator_reply.translating,
            self.translator_reply.pending_choice,
        );
        let initial = self.translator_reply.input.clone();
        self.set_host_form(
            HostForm::TranslatorReply,
            Mode::ExtensionView {
                title: i18n::text("Translator"),
                view,
            },
            &initial,
            "Type Chinese → English or English → Chinese…",
            cx,
        );
        self.selected = 0;
        self.show_selected_form_field(cx);
        self.pending_main_input_focus = true;
        self.action_selection = 0;
    }

    fn translation_progress_status(current: usize, total: usize) -> String {
        if total > 1 && current > 0 {
            format!("{} {current}/{total}…", i18n::text("Translating segment"))
        } else {
            i18n::text("Translating…")
        }
    }

    pub(crate) fn start_reply_translation(
        &mut self,
        source_lang: String,
        target_lang: String,
        text: String,
        cx: &mut Context<Self>,
    ) {
        self.translator_reply.input = text.clone();
        self.translator_reply.result.clear();
        self.translator_reply.pending_choice = None;
        self.translator_reply.error = None;
        if let Err(err) =
            xcast_core::translator::validate_translation_request(&source_lang, &target_lang, &text)
        {
            let msg = err.to_string();
            self.translator_reply.translating = false;
            self.translator_reply.error = Some(msg.clone());
            self.status = Some(msg);
            self.sync_translator_reply_view_actions();
            return;
        }
        let (settings, active_profile) = match core_ai::resolve_active_settings() {
            Ok(resolved) => resolved,
            Err(err) => {
                let msg = err.to_string();
                self.translator_reply.translating = false;
                self.translator_reply.error = Some(msg.clone());
                self.status = Some(msg);
                self.sync_translator_reply_view_actions();
                return;
            }
        };
        let provider_label = active_profile
            .as_ref()
            .map(|p| p.name.clone())
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| settings.model.clone());
        let generation = self
            .translator_reply
            .generation
            .fetch_add(1, Ordering::Relaxed)
            + 1;
        let segment_progress = Arc::new((
            std::sync::atomic::AtomicUsize::new(0),
            std::sync::atomic::AtomicUsize::new(0),
        ));
        let planned_total = xcast_core::translator::plan_translation_segments(&text).len();
        self.translator_reply.resolved_source = source_lang.clone();
        self.translator_reply.resolved_target = target_lang.clone();
        self.translator_reply.provider_label = provider_label.clone();
        self.translator_reply.segment_progress = (planned_total > 1).then_some((1, planned_total));
        self.translator_reply.translating = true;
        self.status = Some(Self::translation_progress_status(1, planned_total));
        self.sync_translator_reply_view_actions();

        let guard = self.translator_reply.generation.clone();
        let guard_poll = self.translator_reply.generation.clone();
        let progress_tx = segment_progress.clone();
        let (tx, rx) = std::sync::mpsc::sync_channel::<Result<Option<String>>>(32);
        let submitted_source = source_lang.clone();
        let submitted_target = target_lang.clone();
        let submitted_text = text.clone();
        let tone = self.translator_reply.tone;
        let reference_context = (self.translator_reply.use_context
            && !self.translator_input.trim().is_empty())
        .then(|| self.translator_input.clone());
        std::thread::spawn(move || {
            let active = || guard.load(Ordering::Relaxed) == generation;
            let translation_options = xcast_core::translator::TranslationOptions {
                tone,
                reference_context: reference_context.as_deref(),
            };
            let result =
                xcast_core::translator::translate_with_options_streaming_with_progress(
                    &settings,
                    &source_lang,
                    &target_lang,
                    &text,
                    translation_options,
                    active,
                    |current, total| {
                        progress_tx.0.store(current, Ordering::Relaxed);
                        progress_tx.1.store(total, Ordering::Relaxed);
                    },
                    |chunk| {
                        let _ = tx.send(Ok(Some(chunk.to_owned())));
                    },
                );
            let _ = tx.send(result.map(|_| None));
        });

        let mut last_seen_segment = usize::from(planned_total > 1);
        cx.spawn(async move |this, cx| loop {
            if guard_poll.load(Ordering::Relaxed) != generation {
                break;
            }
            let mut chunks = String::new();
            let mut completed: Option<Result<()>> = None;
            loop {
                match rx.try_recv() {
                    Ok(Ok(Some(chunk))) => chunks.push_str(&chunk),
                    Ok(Ok(None)) => {
                        completed = Some(Ok(()));
                        break;
                    }
                    Ok(Err(err)) => {
                        completed = Some(Err(err));
                        break;
                    }
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        completed = Some(Err(anyhow::anyhow!("AI connection closed")));
                        break;
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                }
                if chunks.len() > xcast_core::translator::MAX_TRANSLATE_OUTPUT_BYTES {
                    completed = Some(Err(anyhow::anyhow!(
                        "Translation response exceeds 256 KiB limit"
                    )));
                    break;
                }
            }
            let cur_seg = segment_progress.0.load(Ordering::Relaxed);
            let total_seg = segment_progress.1.load(Ordering::Relaxed);
            let segment_changed = cur_seg != last_seen_segment && total_seg > 1;
            if segment_changed {
                last_seen_segment = cur_seg;
            }
            let finished = completed.is_some();
            if chunks.is_empty() && !finished && !segment_changed {
                Timer::after(Duration::from_millis(50)).await;
                continue;
            }
            let active = this
                .update(cx, |launcher, cx| {
                    if launcher.translator_reply.generation.load(Ordering::Relaxed) != generation {
                        return false;
                    }
                    if chunks.is_empty() && !finished && !segment_changed {
                        return true;
                    }
                    if segment_changed && !finished {
                        launcher.translator_reply.segment_progress =
                            (total_seg > 1).then_some((cur_seg.max(1), total_seg));
                        launcher.status = Some(Self::translation_progress_status(cur_seg, total_seg));
                    }
                    if !chunks.is_empty() {
                        if launcher.translator_reply.result.len() + chunks.len()
                            > xcast_core::translator::MAX_TRANSLATE_OUTPUT_BYTES
                        {
                            completed = Some(Err(anyhow::anyhow!(
                                "Translation response exceeds 256 KiB limit"
                            )));
                        } else {
                            launcher.translator_reply.result.push_str(&chunks);
                        }
                    }
                    let mut still_running = true;
                    match completed.take() {
                        None => {}
                        Some(Ok(())) => {
                            still_running = false;
                            launcher.translator_reply.translating = false;
                            if total_seg > 1 {
                                launcher.translator_reply.segment_progress =
                                    Some((total_seg, total_seg));
                            } else if let Some((_, total)) =
                                launcher.translator_reply.segment_progress
                            {
                                launcher.translator_reply.segment_progress = Some((total, total));
                            }
                            let translated = launcher.translator_reply.result.trim().to_owned();
                            launcher.translator_reply.result = translated.clone();
                            let hist_path = xcast_core::translator::TranslationHistory::default_path();
                            let mut history = xcast_core::translator::TranslationHistory::load_from(&hist_path)
                                .unwrap_or_default();
                            history.add(
                                &submitted_source,
                                &submitted_target,
                                &submitted_text,
                                &translated,
                                &provider_label,
                            );
                            let _ = history.save_to(&hist_path);
                            launcher.action_selection = 0;
                            launcher.status = Some(i18n::text("Translation complete"));
                            launcher.sync_translator_reply_view_actions();
                        }
                        Some(Err(err)) => {
                            still_running = false;
                            launcher.translator_reply.translating = false;
                            let msg = format!("{}: {err}", i18n::text("Translation failed"));
                            launcher.translator_reply.error = Some(msg.clone());
                            launcher.status = Some(msg);
                            launcher.sync_translator_reply_view_actions();
                        }
                    }
                    cx.notify();
                    still_running
                })
                .unwrap_or(false);
            if !active || finished {
                break;
            }
            Timer::after(Duration::from_millis(50)).await;
        })
        .detach();
    }

    pub(crate) fn submit_reply_translation(
        &mut self,
        forced_target: Option<&str>,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let text = if matches!(self.host_form, Some(HostForm::TranslatorReply)) && self.selected == 0 {
            self.input.read(cx).text().to_owned()
        } else {
            self.translator_reply.input.clone()
        };
        self.translator_reply.input = text.clone();
        if matches!(self.host_form, Some(HostForm::TranslatorReply)) {
            if let Mode::ExtensionView { view, .. } = &mut self.mode {
                update_host_form_field(view, 0, serde_json::Value::String(text.clone()));
            }
        }
        let (eff_source, eff_target) = if let Some(tgt) = forced_target {
            xcast_core::translator::validate_translation_request("auto", tgt, &text)?;
            ("auto".to_owned(), tgt.to_owned())
        } else {
            match resolve_translator_pair_with_state(
                "auto",
                xcast_core::translator::BIDIRECTIONAL_ZH_EN_ID,
                &text,
                Self::preferred_chinese_target(),
                &mut self.translator_previous_source_lang,
            )? {
                xcast_core::translator::BidirectionalResolution::NeedsChoice { detected } => {
                    self.translator_reply.pending_choice = Some(detected);
                    self.translator_reply.result.clear();
                    self.translator_reply.error = None;
                    self.action_selection = 0;
                    self.sync_translator_reply_view_actions();
                    self.status = Some(i18n::text(
                        if detected == xcast_core::translator::ZhEnDetection::Mixed {
                            "Both Chinese and English detected — choose target language"
                        } else {
                            "Could not detect Chinese or English — choose target language"
                        },
                    ));
                    return Ok(());
                }
                xcast_core::translator::BidirectionalResolution::Resolved {
                    source_lang,
                    target_lang,
                    ..
                } => (source_lang, target_lang),
            }
        };
        self.start_reply_translation(eff_source, eff_target, text, cx);
        Ok(())
    }

    pub(crate) fn render_translator_header_tabs(
        &self,
        colors: theme::Palette,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let on_reply = matches!(self.host_form, Some(HostForm::TranslatorReply));
        div()
            .id("translator-tabs")
            .flex()
            .items_center()
            .gap_1p5()
            .ml_2()
            .child(
                div()
                    .id("translator-tab-translation")
                    .h(px(28.))
                    .px_3()
                    .rounded(px(6.))
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .cursor_pointer()
                    .text_size(px(12.))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .when(!on_reply, |tab| {
                        tab.bg(colors.badge)
                            .border_1()
                            .border_color(colors.border)
                            .text_color(colors.text)
                    })
                    .when(on_reply, |tab| {
                        tab.text_color(colors.muted)
                            .hover(|btn| btn.bg(colors.surface).text_color(colors.text))
                    })
                    .child(i18n::text("Translation"))
                    .child(
                        div()
                            .text_size(px(10.))
                            .text_color(colors.muted)
                            .child("⌘1"),
                    )
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            cx.stop_propagation();
                            this.switch_translator_tab(false, cx);
                            cx.notify();
                        }),
                    ),
            )
            .child(
                div()
                    .id("translator-tab-reply")
                    .h(px(28.))
                    .px_3()
                    .rounded(px(6.))
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .cursor_pointer()
                    .text_size(px(12.))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .when(on_reply, |tab| {
                        tab.bg(colors.badge)
                            .border_1()
                            .border_color(colors.border)
                            .text_color(colors.text)
                    })
                    .when(!on_reply, |tab| {
                        tab.text_color(colors.muted)
                            .hover(|btn| btn.bg(colors.surface).text_color(colors.text))
                    })
                    .child(i18n::text("Reply"))
                    .child(
                        div()
                            .text_size(px(10.))
                            .text_color(colors.muted)
                            .child("⌘2"),
                    )
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            cx.stop_propagation();
                            this.switch_translator_tab(true, cx);
                            cx.notify();
                        }),
                    ),
            )
    }

    pub(crate) fn render_translator_reply_card(&self, cx: &mut Context<Self>) -> gpui::Div {
        let colors = theme::palette(cx);
        let input_text = self.translator_reply.input.as_str();
        let result_text = self.translator_reply.result.as_str();
        let resolved_source = self.translator_reply.resolved_source.as_str();
        let resolved_target = self.translator_reply.resolved_target.as_str();
        let provider_label = self.translator_reply.provider_label.as_str();
        let error = self.translator_reply.error.as_deref();
        let pending_choice = self.translator_reply.pending_choice;
        let translating = self.translator_reply.translating;

        let detected = (!input_text.trim().is_empty())
            .then(|| xcast_core::translator::detect_zh_en(input_text));
        let zh_target = Self::preferred_chinese_target();
        let direction = if (translating || !result_text.trim().is_empty() || error.is_some())
            && !resolved_source.is_empty()
            && !resolved_target.is_empty()
        {
            format!(
                "{} → {}",
                p1_views::short_language_name(resolved_source),
                p1_views::short_language_name(resolved_target)
            )
        } else {
            match detected {
                Some(xcast_core::translator::ZhEnDetection::Chinese) => format!(
                    "{} → {}",
                    p1_views::short_language_name(zh_target),
                    p1_views::short_language_name("en")
                ),
                Some(xcast_core::translator::ZhEnDetection::English) => format!(
                    "{} → {}",
                    p1_views::short_language_name("en"),
                    p1_views::short_language_name(zh_target)
                ),
                _ => p1_views::short_language_name(xcast_core::translator::BIDIRECTIONAL_ZH_EN_ID),
            }
        };

        let needs_choice = pending_choice
            .or(detected.filter(|d| {
                !translating
                    && result_text.trim().is_empty()
                    && matches!(
                        d,
                        xcast_core::translator::ZhEnDetection::Mixed
                            | xcast_core::translator::ZhEnDetection::Unknown
                    )
            }));

        let active_segments = self
            .translator_reply
            .segment_progress
            .filter(|(_, total)| *total > 1);
        let (card_title, status_label, status_hex) = if error.is_some() {
            (
                i18n::text("Translation Failed"),
                i18n::text("Failed"),
                Some("#EF4444"),
            )
        } else if translating {
            let status = match active_segments {
                Some((cur, total)) => format!("{} {cur}/{total}…", i18n::text("Segment")),
                None => i18n::text("Translating…"),
            };
            (i18n::text("Translated Reply"), status, Some("#3B82F6"))
        } else if !result_text.trim().is_empty() {
            (
                i18n::text("Translated Reply"),
                i18n::text("Completed"),
                Some("#22C55E"),
            )
        } else if needs_choice.is_some() {
            (
                i18n::text("Choose Translation Direction"),
                i18n::text("Choose Direction"),
                Some("#F59E0B"),
            )
        } else {
            (i18n::text("Translated Reply"), i18n::text("Auto · ⌘↵"), None)
        };

        let status_color = status_hex.and_then(grid_color_rgba);
        let subtitle = match (
            active_segments.map(|(_, total)| format!("{total} {}", i18n::text("segments"))),
            (!provider_label.trim().is_empty()).then_some(provider_label),
        ) {
            (Some(seg), Some(prov)) => format!("{direction} · {seg} · {prov}"),
            (Some(seg), None) => format!("{direction} · {seg}"),
            (None, Some(prov)) => format!("{direction} · {prov}"),
            (None, None) => direction,
        };

        let markdown_rows = if !result_text.trim().is_empty() {
            let formatted = xcast_core::translator::format_markdown_preserving_linebreaks(result_text);
            extension_detail_rows(
                &serde_json::json!({"kind": "detail", "markdown": formatted}),
                "reply-result",
                None,
                &self.results_scroll,
                None,
                cx,
            )
        } else {
            Vec::new()
        };

        let action_btn = |id: &'static str,
                          label: String,
                          primary: bool,
                          cx: &mut Context<Self>,
                          on_click: fn(&mut Launcher, &mut Context<Launcher>)| {
            div()
                .id(id)
                .h(px(28.))
                .px_2p5()
                .rounded(px(6.))
                .border_1()
                .cursor_pointer()
                .flex()
                .items_center()
                .text_size(px(12.))
                .font_weight(if primary {
                    gpui::FontWeight::SEMIBOLD
                } else {
                    gpui::FontWeight::MEDIUM
                })
                .when(primary, |b| {
                    b.bg(colors.badge)
                        .border_color(colors.focus)
                        .text_color(colors.text)
                })
                .when(!primary, |b| {
                    b.bg(colors.input)
                        .border_color(colors.border)
                        .text_color(colors.secondary)
                })
                .hover(|b| b.bg(colors.badge))
                .child(label)
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        on_click(this, cx);
                        cx.notify();
                    }),
                )
        };

        let mut card = div()
            .flex_shrink_0()
            .mx_4()
            .mt_1()
            .mb_3()
            .py_3()
            .rounded_md()
            .border_1()
            .border_color(colors.border)
            .bg(colors.surface)
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .px_4()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .min_w_0()
                            .child(
                                div()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_size(px(13.))
                                    .text_color(colors.text)
                                    .child(card_title),
                            )
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(colors.muted)
                                    .min_w_0()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .child(subtitle),
                            ),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .px_2()
                            .h(px(20.))
                            .rounded(px(5.))
                            .flex()
                            .items_center()
                            .text_size(px(11.))
                            .text_color(status_color.map(extension_rgba).unwrap_or(colors.secondary))
                            .bg(status_color
                                .map(|c| extension_rgba([c[0], c[1], c[2], 0x33]))
                                .unwrap_or(colors.badge))
                            .child(status_label),
                    ),
            )
            .child({
                let active_tone = self.translator_reply.tone;
                let has_context = !self.translator_input.trim().is_empty();
                let use_context = self.translator_reply.use_context;
                let mut bar = div()
                    .px_4()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_1p5()
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(colors.muted)
                            .mr_1()
                            .child(i18n::text("Tone")),
                    );
                for tone in xcast_core::translator::ReplyTone::ALL {
                    let is_active = tone == active_tone;
                    let pill_id = match tone {
                        xcast_core::translator::ReplyTone::Natural => "reply-tone-natural",
                        xcast_core::translator::ReplyTone::Formal => "reply-tone-formal",
                        xcast_core::translator::ReplyTone::Concise => "reply-tone-concise",
                    };
                    bar = bar.child(
                        div()
                            .id(pill_id)
                            .h(px(22.))
                            .px_2()
                            .rounded(px(5.))
                            .border_1()
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .text_size(px(11.))
                            .font_weight(if is_active {
                                gpui::FontWeight::SEMIBOLD
                            } else {
                                gpui::FontWeight::MEDIUM
                            })
                            .when(is_active, |b| {
                                b.bg(colors.badge)
                                    .border_color(colors.focus)
                                    .text_color(colors.text)
                            })
                            .when(!is_active, |b| {
                                b.bg(colors.input)
                                    .border_color(colors.border)
                                    .text_color(colors.muted)
                            })
                            .hover(|b| b.bg(colors.badge).text_color(colors.text))
                            .child(i18n::text(tone.label()))
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.translator_reply.tone = tone;
                                    this.status = Some(format!(
                                        "{}: {}",
                                        i18n::text("Tone"),
                                        i18n::text(tone.label())
                                    ));
                                    if !this.translator_reply.input.trim().is_empty()
                                        && !this.translator_reply.result.trim().is_empty()
                                        && !this.translator_reply.translating
                                    {
                                        let target = (!this
                                            .translator_reply
                                            .resolved_target
                                            .is_empty())
                                        .then(|| this.translator_reply.resolved_target.clone());
                                        if let Err(err) =
                                            this.submit_reply_translation(target.as_deref(), cx)
                                        {
                                            this.status = Some(err.to_string());
                                        }
                                    }
                                    cx.notify();
                                }),
                            ),
                    );
                }
                if has_context {
                    bar = bar.child(
                        div()
                            .id("reply-context-toggle")
                            .h(px(22.))
                            .px_2()
                            .ml_1()
                            .rounded(px(5.))
                            .border_1()
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .text_size(px(11.))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .when(use_context, |b| {
                                b.bg(colors.badge)
                                    .border_color(colors.focus)
                                    .text_color(colors.text)
                            })
                            .when(!use_context, |b| {
                                b.bg(colors.input)
                                    .border_color(colors.border)
                                    .text_color(colors.muted)
                            })
                            .hover(|b| b.bg(colors.badge).text_color(colors.text))
                            .child(i18n::text(if use_context {
                                "With Context"
                            } else {
                                "No Context"
                            }))
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.translator_reply.use_context =
                                        !this.translator_reply.use_context;
                                    this.status = Some(i18n::text(
                                        if this.translator_reply.use_context {
                                            "With Context"
                                        } else {
                                            "No Context"
                                        },
                                    ));
                                    if !this.translator_reply.input.trim().is_empty()
                                        && !this.translator_reply.result.trim().is_empty()
                                        && !this.translator_reply.translating
                                    {
                                        let target = (!this
                                            .translator_reply
                                            .resolved_target
                                            .is_empty())
                                        .then(|| this.translator_reply.resolved_target.clone());
                                        if let Err(err) =
                                            this.submit_reply_translation(target.as_deref(), cx)
                                        {
                                            this.status = Some(err.to_string());
                                        }
                                    }
                                    cx.notify();
                                }),
                            ),
                    );
                }
                bar
            });

        if let Some(err) = error {
            let has_partial = !result_text.trim().is_empty();
            card = card.child(
                div()
                    .px_4()
                    .text_size(px(13.))
                    .text_color(colors.text)
                    .child(err.to_owned()),
            );
            if !markdown_rows.is_empty() {
                card = card.children(markdown_rows);
            }
            let mut err_buttons = div()
                .px_4()
                .pt_1()
                .flex()
                .flex_wrap()
                .gap_2();
            if has_partial {
                err_buttons = err_buttons.child(action_btn(
                    "reply-copy",
                    i18n::text("Copy Translation"),
                    true,
                    cx,
                    |this, cx| {
                        if this.translator_reply.result.trim().is_empty() {
                            this.status = Some(i18n::text("Translate text before copying"));
                        } else {
                            this.copy_text_to_clipboard(
                                this.translator_reply.result.clone(),
                                "Copied translation",
                                cx,
                            );
                        }
                    },
                ));
            }
            card = card.child(
                err_buttons
                    .child(action_btn(
                        "reply-retry",
                        i18n::text("Retry Translation"),
                        !has_partial,
                        cx,
                        |this, cx| {
                            if let Err(err) = this.submit_reply_translation(None, cx) {
                                this.status = Some(err.to_string());
                            }
                        },
                    ))
                    .child(action_btn(
                        "reply-err-to-en",
                        i18n::text("Translate to English"),
                        false,
                        cx,
                        |this, cx| {
                            if let Err(err) = this.submit_reply_translation(Some("en"), cx) {
                                this.status = Some(err.to_string());
                            }
                        },
                    ))
                    .child(action_btn(
                        "reply-err-to-zh",
                        i18n::text("Translate to Chinese"),
                        false,
                        cx,
                        |this, cx| {
                            let zh = Self::preferred_chinese_target();
                            if let Err(err) = this.submit_reply_translation(Some(zh), cx) {
                                this.status = Some(err.to_string());
                            }
                        },
                    )),
            );
        } else if let Some(choice) = needs_choice {
            let prompt = if choice == xcast_core::translator::ZhEnDetection::Mixed {
                i18n::text(
                    "Both Chinese and English were detected. Choose Translate to English or Translate to Chinese.",
                )
            } else {
                i18n::text(
                    "Could not detect Chinese or English. Choose Translate to English or Translate to Chinese.",
                )
            };
            card = card
                .child(
                    div()
                        .px_4()
                        .text_size(px(13.))
                        .text_color(colors.muted)
                        .child(prompt),
                )
                .child(
                    div()
                        .px_4()
                        .pt_1()
                        .flex()
                        .flex_wrap()
                        .gap_2()
                        .child(action_btn(
                            "reply-choice-en",
                            i18n::text("Translate to English"),
                            true,
                            cx,
                            |this, cx| {
                                if let Err(err) = this.submit_reply_translation(Some("en"), cx) {
                                    this.status = Some(err.to_string());
                                }
                            },
                        ))
                        .child(action_btn(
                            "reply-choice-zh",
                            i18n::text("Translate to Chinese"),
                            false,
                            cx,
                            |this, cx| {
                                let zh = Self::preferred_chinese_target();
                                if let Err(err) = this.submit_reply_translation(Some(zh), cx) {
                                    this.status = Some(err.to_string());
                                }
                            },
                        )),
                );
        } else if !markdown_rows.is_empty() {
            card = card.children(markdown_rows);
            if !translating {
                let is_en = resolved_target == "en";
                card = card.child(
                    div()
                        .px_4()
                        .pt_1()
                        .flex()
                        .flex_wrap()
                        .gap_2()
                        .child(action_btn(
                            "reply-copy",
                            i18n::text("Copy Translation"),
                            true,
                            cx,
                            |this, cx| {
                                if this.translator_reply.result.trim().is_empty() {
                                    this.status = Some(i18n::text("Translate text before copying"));
                                } else {
                                    this.copy_text_to_clipboard(
                                        this.translator_reply.result.clone(),
                                        "Copied translation",
                                        cx,
                                    );
                                }
                            },
                        ))
                        .child(action_btn(
                            "reply-paste",
                            i18n::text("Paste to Active App"),
                            false,
                            cx,
                            |this, cx| {
                                if let Err(err) = this.paste_text_to_active_app(
                                    this.translator_reply.result.clone(),
                                    cx,
                                ) {
                                    this.status = Some(err.to_string());
                                }
                            },
                        ))
                        .child(action_btn(
                            if is_en { "reply-alt-zh" } else { "reply-alt-en" },
                            i18n::text(if is_en {
                                "Translate to Chinese"
                            } else {
                                "Translate to English"
                            }),
                            false,
                            cx,
                            if is_en {
                                |this, cx| {
                                    let zh = Self::preferred_chinese_target();
                                    if let Err(err) = this.submit_reply_translation(Some(zh), cx) {
                                        this.status = Some(err.to_string());
                                    }
                                }
                            } else {
                                |this, cx| {
                                    if let Err(err) = this.submit_reply_translation(Some("en"), cx) {
                                        this.status = Some(err.to_string());
                                    }
                                }
                            },
                        )),
                );
            }
        } else if translating {
            card = card.child(
                div()
                    .px_4()
                    .text_size(px(13.))
                    .text_color(colors.muted)
                    .child(i18n::text("Translating…")),
            );
        } else {
            let hint = match detected {
                Some(xcast_core::translator::ZhEnDetection::Chinese) => {
                    i18n::text("Detected Chinese → English. Press ⌘↵ or click Translate Reply.")
                }
                Some(xcast_core::translator::ZhEnDetection::English) => {
                    i18n::text("Detected English → Chinese. Press ⌘↵ or click Translate Reply.")
                }
                _ => i18n::text(
                    "Enter Chinese to translate into English, or English to translate into Chinese.",
                ),
            };
            card = card.child(
                div()
                    .px_4()
                    .text_size(px(13.))
                    .text_color(colors.muted)
                    .child(hint),
            );
            if !input_text.trim().is_empty() {
                card = card.child(
                    div()
                        .px_4()
                        .pt_1()
                        .flex()
                        .flex_wrap()
                        .gap_2()
                        .child(action_btn(
                            "reply-run",
                            i18n::text("Translate Reply"),
                            true,
                            cx,
                            |this, cx| {
                                if let Err(err) = this.submit_reply_translation(None, cx) {
                                    this.status = Some(err.to_string());
                                }
                            },
                        )),
                );
            }
        }

        card
    }

    pub(crate) fn start_translation_on_result_page(
        &mut self,
        source_lang: String,
        target_lang: String,
        text: String,
        cx: &mut Context<Self>,
    ) {
        self.translator_input = text.clone();
        self.translator_resolved_source = source_lang.clone();
        self.translator_resolved_target = target_lang.clone();
        self.translator_result.clear();
        self.translator_pending_choice = None;
        self.translator_result_error = None;
        if let Err(err) =
            xcast_core::translator::validate_translation_request(&source_lang, &target_lang, &text)
        {
            let msg = err.to_string();
            self.translator_provider_label.clear();
            self.translator_segment_progress = None;
            self.translator_result_error = Some(msg.clone());
            self.status = Some(msg.clone());
            self.open_translator_result_page(p1_views::TranslatorPageState::Error(msg), cx);
            return;
        }
        let (settings, active_profile) = match core_ai::resolve_active_settings() {
            Ok(resolved) => resolved,
            Err(err) => {
                let msg = err.to_string();
                self.translator_provider_label.clear();
                self.translator_segment_progress = None;
                self.translator_result_error = Some(msg.clone());
                self.status = Some(msg.clone());
                self.open_translator_result_page(p1_views::TranslatorPageState::Error(msg), cx);
                return;
            }
        };
        let provider_label = active_profile
            .as_ref()
            .map(|p| p.name.clone())
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| settings.model.clone());
        self.translator_provider_label = provider_label.clone();
        let planned_total = xcast_core::translator::plan_translation_segments(&text).len();
        self.translator_segment_progress = (planned_total > 1).then_some((1, planned_total));
        self.status = Some(Self::translation_progress_status(1, planned_total));
        self.open_translator_result_page(p1_views::TranslatorPageState::Translating, cx);

        let generation = self.ai_generation.load(Ordering::Relaxed);
        let guard = self.ai_generation.clone();
        let guard_poll = self.ai_generation.clone();
        let segment_progress = Arc::new((
            std::sync::atomic::AtomicUsize::new(0),
            std::sync::atomic::AtomicUsize::new(0),
        ));
        let progress_tx = segment_progress.clone();
        let (tx, rx) = std::sync::mpsc::sync_channel::<Result<Option<String>>>(32);
        let submitted_source = source_lang.clone();
        let submitted_target = target_lang.clone();
        let submitted_text = text.clone();
        std::thread::spawn(move || {
            let active = || guard.load(Ordering::Relaxed) == generation;
            let result = xcast_core::translator::translate_with_settings_streaming_with_progress(
                &settings,
                &source_lang,
                &target_lang,
                &text,
                active,
                |current, total| {
                    progress_tx.0.store(current, Ordering::Relaxed);
                    progress_tx.1.store(total, Ordering::Relaxed);
                },
                |chunk| {
                    let _ = tx.send(Ok(Some(chunk.to_owned())));
                },
            );
            let _ = tx.send(result.map(|_| None));
        });

        let mut last_seen_segment = usize::from(planned_total > 1);
        cx.spawn(async move |this, cx| loop {
            if guard_poll.load(Ordering::Relaxed) != generation {
                break;
            }
            let mut chunks = String::new();
            let mut completed: Option<Result<()>> = None;
            loop {
                match rx.try_recv() {
                    Ok(Ok(Some(chunk))) => chunks.push_str(&chunk),
                    Ok(Ok(None)) => {
                        completed = Some(Ok(()));
                        break;
                    }
                    Ok(Err(err)) => {
                        completed = Some(Err(err));
                        break;
                    }
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        completed = Some(Err(anyhow::anyhow!("AI connection closed")));
                        break;
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                }
                if chunks.len() > xcast_core::translator::MAX_TRANSLATE_OUTPUT_BYTES {
                    completed = Some(Err(anyhow::anyhow!(
                        "Translation response exceeds 256 KiB limit"
                    )));
                    break;
                }
            }
            let cur_seg = segment_progress.0.load(Ordering::Relaxed);
            let total_seg = segment_progress.1.load(Ordering::Relaxed);
            let segment_changed = cur_seg != last_seen_segment && total_seg > 1;
            if segment_changed {
                last_seen_segment = cur_seg;
            }
            let finished = completed.is_some();
            if chunks.is_empty() && !finished && !segment_changed {
                Timer::after(Duration::from_millis(50)).await;
                continue;
            }
            let active = this
                .update(cx, |launcher, cx| {
                    if launcher.ai_generation.load(Ordering::Relaxed) != generation {
                        return false;
                    }
                    if chunks.is_empty() && !finished && !segment_changed {
                        return true;
                    }
                    if segment_changed && !finished {
                        launcher.translator_segment_progress =
                            (total_seg > 1).then_some((cur_seg.max(1), total_seg));
                        launcher.status = Some(Self::translation_progress_status(cur_seg, total_seg));
                    }
                    if !chunks.is_empty() {
                        if launcher.translator_result.len() + chunks.len()
                            > xcast_core::translator::MAX_TRANSLATE_OUTPUT_BYTES
                        {
                            completed = Some(Err(anyhow::anyhow!(
                                "Translation response exceeds 256 KiB limit"
                            )));
                        } else {
                            launcher.translator_result.push_str(&chunks);
                        }
                    }
                    let next_state = match completed.take() {
                        None => p1_views::TranslatorPageState::Translating,
                        Some(Ok(())) => {
                            launcher.ai_generation.fetch_add(1, Ordering::Relaxed);
                            if total_seg > 1 {
                                launcher.translator_segment_progress =
                                    Some((total_seg, total_seg));
                            } else if let Some((_, total)) = launcher.translator_segment_progress {
                                launcher.translator_segment_progress = Some((total, total));
                            }
                            let translated = launcher.translator_result.trim().to_owned();
                            launcher.translator_result = translated.clone();
                            let hist_path = xcast_core::translator::TranslationHistory::default_path();
                            let mut history = xcast_core::translator::TranslationHistory::load_from(&hist_path)
                                .unwrap_or_default();
                            history.add(
                                &submitted_source,
                                &submitted_target,
                                &submitted_text,
                                &translated,
                                &provider_label,
                            );
                            let _ = history.save_to(&hist_path);
                            launcher.status = Some(i18n::text("Translation complete"));
                            p1_views::TranslatorPageState::Done
                        }
                        Some(Err(err)) => {
                            launcher.ai_generation.fetch_add(1, Ordering::Relaxed);
                            let msg = format!("{}: {err}", i18n::text("Translation failed"));
                            launcher.translator_result_error = Some(msg.clone());
                            launcher.status = Some(msg.clone());
                            p1_views::TranslatorPageState::Error(msg)
                        }
                    };
                    if let Mode::ExtensionView { view, .. } = &mut launcher.mode {
                        if view["xcastTranslationResult"] == true {
                            launcher.translator_page_state = next_state.clone();
                            *view = p1_views::translator_result_view(
                                &submitted_source,
                                &submitted_target,
                                &submitted_text,
                                &launcher.translator_result,
                                &provider_label,
                                &next_state,
                                launcher.translator_segment_progress,
                            );
                        }
                    }
                    cx.notify();
                    matches!(next_state, p1_views::TranslatorPageState::Translating)
                })
                .unwrap_or(false);
            if !active || finished {
                break;
            }
            Timer::after(Duration::from_millis(50)).await;
        })
        .detach();
    }

    pub(crate) fn translate_captured_selection(&mut self, selected: String, cx: &mut Context<Self>) {
        self.translator_source = "auto".into();
        self.translator_target = xcast_core::translator::BIDIRECTIONAL_ZH_EN_ID.into();
        self.translator_input = selected.clone();
        self.translator_result.clear();
        self.translator_pending_choice = None;
        self.translator_result_error = None;
        self.translator_resolved_source = "auto".into();
        self.translator_resolved_target = xcast_core::translator::BIDIRECTIONAL_ZH_EN_ID.into();
        self.translator_provider_label.clear();
        self.translator_segment_progress = None;
        match resolve_translator_pair_with_state(
            "auto",
            xcast_core::translator::BIDIRECTIONAL_ZH_EN_ID,
            &selected,
            Self::preferred_chinese_target(),
            &mut self.translator_previous_source_lang,
        ) {
            Ok(xcast_core::translator::BidirectionalResolution::Resolved {
                source_lang,
                target_lang,
                ..
            }) => {
                self.start_translation_on_result_page(source_lang, target_lang, selected, cx);
            }
            Ok(xcast_core::translator::BidirectionalResolution::NeedsChoice { detected }) => {
                self.translator_pending_choice = Some(detected);
                self.open_translator_result_page(
                    p1_views::TranslatorPageState::NeedsChoice(detected),
                    cx,
                );
                self.action_selection = 0;
                if !self.action_panel_open {
                    self.toggle_action_panel(cx);
                }
                self.status = Some(i18n::text(
                    if detected == xcast_core::translator::ZhEnDetection::Mixed {
                        "Both Chinese and English detected — choose target language"
                    } else {
                        "Could not detect Chinese or English — choose target language"
                    },
                ));
            }
            Err(err) => {
                let msg = err.to_string();
                self.translator_result_error = Some(msg.clone());
                self.status = Some(msg.clone());
                self.open_translator_result_page(p1_views::TranslatorPageState::Error(msg), cx);
            }
        }
    }

    pub(crate) fn open_translator_with_selection(&mut self, cx: &mut Context<Self>) {
        self.translator_reply.reset();
        if let Some(selected) = self
            .selected_text
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
        {
            self.translate_captured_selection(selected, cx);
            return;
        }
        self.translator_source = "auto".into();
        self.translator_target = xcast_core::translator::BIDIRECTIONAL_ZH_EN_ID.into();
        self.translator_input.clear();
        self.translator_result.clear();
        self.translator_pending_choice = None;
        self.translator_result_error = None;
        self.translator_resolved_source = "auto".into();
        self.translator_resolved_target = xcast_core::translator::BIDIRECTIONAL_ZH_EN_ID.into();
        self.translator_provider_label.clear();
        self.translator_segment_progress = None;
        self.translator_capturing_selection = true;
        self.status = Some(i18n::text("Reading Selected Text…"));
        self.open_translator_result_page(p1_views::TranslatorPageState::Capturing, cx);
        let generation = self.ai_generation.load(Ordering::Relaxed);
        let target_pid = self.translator_target_pid.or_else(clipboard::last_target_pid);
        let xcast_pid = std::process::id();
        cx.spawn(async move |this, cx| {
            let captured = cx
                .background_executor()
                .spawn(async move {
                    native_apple::capture_selected_text_with_options(
                        target_pid,
                        true,
                        Some(xcast_pid),
                        true,
                    )
                })
                .await;
            let _ = this.update(cx, |launcher, cx| {
                launcher.translator_capturing_selection = false;
                if launcher.ai_generation.load(Ordering::Relaxed) != generation {
                    return;
                }
                launcher.inactive_since = None;
                match captured {
                    Ok(cap) => {
                        if cap.pid > 0 {
                            clipboard::set_paste_target_pid(Some(cap.pid));
                            launcher.translator_target_pid = Some(cap.pid);
                        }
                        if !cap.trusted {
                            launcher.open_translator_result_page(
                                p1_views::TranslatorPageState::AccessibilityRequired,
                                cx,
                            );
                            launcher.prompt_or_open_privacy_settings(
                                crate::system_settings::PrivacyPermission::Accessibility,
                                cx,
                            );
                        } else if cap.method != "blocked-secure" && !cap.text.trim().is_empty() {
                            cx.activate(true);
                            let text = cap.text.trim().to_owned();
                            launcher.selected_text = Some(text.clone());
                            launcher.translate_captured_selection(text, cx);
                        } else {
                            cx.activate(true);
                            launcher.status = Some(i18n::text("No selected text found in active window"));
                            launcher.open_translator_result_page(
                                p1_views::TranslatorPageState::NoSelection,
                                cx,
                            );
                        }
                    }
                    Err(err) => {
                        cx.activate(true);
                        let msg = err.to_string();
                        launcher.translator_result_error = Some(msg.clone());
                        launcher.status = Some(msg.clone());
                        launcher.open_translator_result_page(
                            p1_views::TranslatorPageState::Error(msg),
                            cx,
                        );
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_translator_tab_view_gates_untrusted_extensions() {
        let result = serde_json::json!({"kind": "detail", "xcastTranslationResult": true});
        let reply = serde_json::json!({"kind": "form", "xcastTranslationReply": true});
        let manual = serde_json::json!({"kind": "form", "xcastTranslationManual": true});
        let other = serde_json::json!({"kind": "form", "xcastLocalSettings": true});
        assert!(is_host_translator_tab_view(&result, false));
        assert!(is_host_translator_tab_view(&reply, false));
        assert!(is_host_translator_tab_view(&manual, false));
        assert!(!is_host_translator_tab_view(&other, false));
        assert!(!is_host_translator_tab_view(&result, true));
        assert!(!is_host_translator_tab_view(&reply, true));
        assert!(!is_host_translator_tab_view(&manual, true));
    }

    #[test]
    fn translator_tab_shortcut_matches_cmd_1_and_cmd_2() {
        let mut ks = gpui::Keystroke {
            key: "1".into(),
            ..Default::default()
        };
        assert_eq!(translator_tab_shortcut(&ks), None);

        ks.modifiers.platform = true;
        assert_eq!(translator_tab_shortcut(&ks), Some(false));

        ks.key = "2".into();
        assert_eq!(translator_tab_shortcut(&ks), Some(true));

        ks.key = "3".into();
        assert_eq!(translator_tab_shortcut(&ks), None);

        ks.key = "1".into();
        ks.modifiers.shift = true;
        assert_eq!(translator_tab_shortcut(&ks), None);
    }

    #[test]
    fn reply_state_reset_preserves_tone_and_context_preference() {
        let mut state = TranslatorReplyState {
            input: "好的，收到".into(),
            result: "Sounds good, got it.".into(),
            resolved_source: "zh-CN".into(),
            resolved_target: "en".into(),
            provider_label: "OpenAI".into(),
            pending_choice: Some(xcast_core::translator::ZhEnDetection::Mixed),
            translating: true,
            error: Some("temporary".into()),
            tone: xcast_core::translator::ReplyTone::Formal,
            use_context: false,
            ..Default::default()
        };
        state.reset();
        assert_eq!(state.generation.load(Ordering::Relaxed), 1);
        assert!(state.input.is_empty());
        assert!(state.result.is_empty());
        assert!(state.resolved_source.is_empty());
        assert!(state.resolved_target.is_empty());
        assert!(state.provider_label.is_empty());
        assert_eq!(state.pending_choice, None);
        assert!(!state.translating);
        assert_eq!(state.error, None);
        assert_eq!(state.tone, xcast_core::translator::ReplyTone::Formal);
        assert!(!state.use_context);
    }

    #[test]
    fn generalized_auto_flip_honors_previous_source_and_preserves_zh_en_needs_choice() {
        use xcast_core::translator::{
            BidirectionalResolution, ZhEnDetection, BIDIRECTIONAL_ZH_EN_ID,
        };

        let mut prev_source: Option<String> = None;

        // 1. Fixed target with no prior source: Japanese input with target="ja" flips to "en".
        assert_eq!(
            resolve_translator_pair_with_state(
                "auto",
                "ja",
                "こんにちは、元気ですか？",
                "zh-CN",
                &mut prev_source,
            )
            .unwrap(),
            BidirectionalResolution::Resolved {
                source_lang: "ja".into(),
                target_lang: "en".into(),
                detected: ZhEnDetection::Unknown,
            }
        );
        assert_eq!(prev_source, None);

        // 2. Non-flipped German -> Japanese records detected "de" as previous_source_lang.
        assert_eq!(
            resolve_translator_pair_with_state(
                "auto",
                "ja",
                "Guten Morgen, wie geht es dir heute?",
                "zh-CN",
                &mut prev_source,
            )
            .unwrap(),
            BidirectionalResolution::Resolved {
                source_lang: "auto".into(),
                target_lang: "ja".into(),
                detected: ZhEnDetection::English,
            }
        );
        assert_eq!(prev_source.as_deref(), Some("de"));

        // 3. Subsequent Japanese input with target="ja" auto-flips to previous_source_lang ("de")
        //    and preserves "de" for repeated Japanese replies.
        assert_eq!(
            resolve_translator_pair_with_state(
                "auto",
                "ja",
                "こんにちは、元気ですか？",
                "zh-CN",
                &mut prev_source,
            )
            .unwrap(),
            BidirectionalResolution::Resolved {
                source_lang: "ja".into(),
                target_lang: "de".into(),
                detected: ZhEnDetection::Unknown,
            }
        );
        assert_eq!(prev_source.as_deref(), Some("de"));

        // 4. Explicit source + target flips to source when input is already in target.
        assert_eq!(
            resolve_translator_pair_with_state(
                "fr",
                "en",
                "Hello, how are you doing today?",
                "zh-CN",
                &mut prev_source,
            )
            .unwrap(),
            BidirectionalResolution::Resolved {
                source_lang: "en".into(),
                target_lang: "fr".into(),
                detected: ZhEnDetection::English,
            }
        );
        assert_eq!(prev_source.as_deref(), Some("fr"));

        // 5. zh-en bidirectional mode preserves auto-detect and mixed-text NeedsChoice.
        assert_eq!(
            resolve_translator_pair_with_state(
                "auto",
                BIDIRECTIONAL_ZH_EN_ID,
                "今天天气不错",
                "zh-CN",
                &mut prev_source,
            )
            .unwrap(),
            BidirectionalResolution::Resolved {
                source_lang: "zh-CN".into(),
                target_lang: "en".into(),
                detected: ZhEnDetection::Chinese,
            }
        );
        assert_eq!(
            resolve_translator_pair_with_state(
                "auto",
                BIDIRECTIONAL_ZH_EN_ID,
                "使用 Rust 构建 launcher",
                "zh-CN",
                &mut prev_source,
            )
            .unwrap(),
            BidirectionalResolution::NeedsChoice {
                detected: ZhEnDetection::Mixed,
            }
        );
    }
}
