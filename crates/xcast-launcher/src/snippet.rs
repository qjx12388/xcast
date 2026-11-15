use anyhow::{bail, Context, Result};

pub fn prepare(store: &xcast_core::Store, template: &str) -> Result<(xcast_core::PreparedSnippet, Vec<xcast_core::Argument>)> {
    let resolved = store.prepare_snippet(template)?;
    let arguments = resolved.arguments()?;
    Ok((resolved, arguments))
}

pub fn prepare_quicklink(store: &xcast_core::Store, template: &str) -> Result<(xcast_core::PreparedSnippet, Vec<xcast_core::Argument>)> {
    let resolved = store.prepare_snippet(template)?;
    let arguments = resolved.quicklink_arguments()?;
    Ok((resolved, arguments))
}

fn render_quicklink_with_context(
    template: &xcast_core::PreparedSnippet,
    values: &[String],
    selection: Option<&str>,
    clock: impl FnOnce() -> Result<xcast_core::SnippetClock>,
) -> Result<String> {
    template.preflight_quicklink(values)?;
    if template.uses_selection()? {
        anyhow::ensure!(selection.is_some_and(|value| !value.is_empty()), "Enter selection text");
    }
    anyhow::ensure!(!selection.is_some_and(|value| value.len() > 1024 * 1024), "selected text exceeds 1 MiB");
    if template.uses_clipboard()? {
        bail!("Clipboard placeholders are not supported in this launcher");
    }
    if template.uses_clock()? {
        template.render_quicklink_with_clock_and_selection(values, &clock()?, None, selection)
    } else {
        template.render_quicklink_with_selection(values, "", "", None, selection)
    }
}

pub fn render_quicklink(template: &xcast_core::PreparedSnippet, values: &[String], selection: Option<&str>) -> Result<String> {
    render_quicklink_with_context(template, values, selection, || xcast_core::SnippetClock::capture().context("Could not render Quicklink date/time"))
}

#[cfg(test)]
pub fn render_with_clock(
    template: &xcast_core::PreparedSnippet,
    values: &[String],
    clock: impl FnOnce() -> Result<(String, String)>,
) -> Result<String> {
    template.preflight_snippet(values)?;
    // shortcut: Support clipboard placeholders only after privacy markers and change checks are available.
    if template.uses_clipboard()? {
        bail!("Clipboard placeholders are not supported in this launcher");
    }
    let (date, time) = if template.uses_clock()? {
        clock()?
    } else {
        (String::new(), String::new())
    };
    template.render_copy(values, &date, &time, None)
}

pub fn render_with_context(
    template: &xcast_core::PreparedSnippet,
    values: &[String],
    clock: impl FnOnce() -> Result<xcast_core::SnippetClock>,
) -> Result<String> {
    template.preflight_snippet(values)?;
    if template.uses_clipboard()? {
        bail!("Clipboard placeholders are not supported in this launcher");
    }
    if template.uses_clock()? {
        template.render_copy_with_clock(values, &clock()?, None)
    } else {
        template.render_copy(values, "", "", None)
    }
}

pub fn render(template: &xcast_core::PreparedSnippet, values: &[String]) -> Result<String> {
    render_with_context(template, values, || xcast_core::SnippetClock::capture().context("Could not render snippet date/time"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn quicklink_selection_is_explicit_literal_and_validated_before_clock() {
        let store = xcast_core::Store::open(std::path::Path::new(":memory:")).unwrap();
        let mut child = xcast_core::Entry { id: "child-selection".into(), kind: xcast_core::EntryKind::Snippet, title: "Child selection".into(), subtitle: String::new(), target: "{selection}".into() };
        store.upsert(&child).unwrap();
        let (snapshot, fields) = prepare_quicklink(&store, r#"https://example.test/{snippet name="Child selection"}?q={argument}"#).unwrap();
        assert_eq!(fields.len(), 1);
        child.target = "changed".into(); store.upsert(&child).unwrap();
        assert_eq!(render_quicklink_with_context(&snapshot, &["a&b".into()], Some("{date}\n雪"), || panic!("literal selection needs no clock")).unwrap(), "https://example.test/%7Bdate%7D%0A%E9%9B%AA?q=a%26b");
        let (dated, _) = prepare_quicklink(&store, "https://example.test/{date}/{selection}").unwrap();
        for selection in [None, Some(""), Some("x".repeat(1024 * 1024 + 1).as_str())] {
            assert!(render_quicklink_with_context(&dated, &[], selection, || panic!("invalid selection must fail before clock")).is_err());
        }
    }
    #[test]
    fn cursor_copy_uses_snapshot_and_keeps_inserted_markers_literal() {
        let store = xcast_core::Store::open(std::path::Path::new(":memory:")).unwrap();
        let mut child = xcast_core::Entry { id: "cursor-child".into(), kind: xcast_core::EntryKind::Snippet,
            title: "Cursor child".into(), subtitle: String::new(), target: "😀{cursor}e\u{301}{argument}".into() };
        store.upsert(&child).unwrap();
        let (snapshot, _) = prepare(&store, r#"a{snippet name="Cursor child"}z"#).unwrap();
        child.target = "changed".into();
        store.upsert(&child).unwrap();
        assert_eq!(render_with_context(&snapshot, &["{cursor}".into()], || panic!("no clock needed")).unwrap(), "a😀e\u{301}{cursor}z");
        for template in ["{date}{cursor}{cursor}", "{date}{argument}"] {
            let (snapshot, _) = prepare(&store, template).unwrap();
            assert!(render_with_context(&snapshot, &[], || panic!("invalid input before clock capture")).is_err());
        }
    }

    #[test]
    fn quicklink_references_capture_snapshot_and_encode_child_once() {
        let store = xcast_core::Store::open(std::path::Path::new(":memory:")).unwrap();
        let mut child = xcast_core::Entry { id: "quick-child".into(), kind: xcast_core::EntryKind::Snippet, title: "Quick child".into(), subtitle: String::new(), target: r#"hello {argument name="Query"} & {date format="yyyy"}"#.into() };
        store.upsert(&child).unwrap();
        let (snapshot, fields) = prepare_quicklink(&store, r#"https://example.test/?q={snippet name="Quick child" | uppercase}&other={argument name="Query"}"#).unwrap();
        assert_eq!(fields.len(), 1);
        child.target = "changed".into();
        store.upsert(&child).unwrap();
        let mut calls = 0;
        let result = render_quicklink_with_context(&snapshot, &["tea & 🍵".into()], None, || {
            calls += 1;
            xcast_core::SnippetClock::from_rfc3339("2022-06-14T13:44:00Z", "UTC", "en-US")
        }).unwrap();
        assert_eq!(result, "https://example.test/?q=HELLO%20TEA%20%26%20%F0%9F%8D%B5%20%26%202022&other=tea%20%26%20%F0%9F%8D%B5");
        assert_eq!(calls, 1);
        let (plain, _) = prepare_quicklink(&store, r#"https://example.test/{snippet name="Quick child"}"#).unwrap();
        assert_eq!(render_quicklink_with_context(&plain, &[], None, || panic!("clock is lazy")).unwrap(), "https://example.test/changed");
    }

    #[test]
    fn quicklink_rejects_clipboard_and_invalid_context_before_clock() {
        let store = xcast_core::Store::open(std::path::Path::new(":memory:")).unwrap();
        let child = xcast_core::Entry { id: "quick-child".into(), kind: xcast_core::EntryKind::Snippet, title: "Quick child".into(), subtitle: String::new(), target: "{date} {clipboard}".into() };
        store.upsert(&child).unwrap();
        let (snapshot, _) = prepare_quicklink(&store, r#"https://example.test/{snippet name="Quick child"}"#).unwrap();
        assert!(render_quicklink_with_context(&snapshot, &[], None, || panic!("clipboard must fail first")).unwrap_err().to_string().contains("not supported"));
        assert!(prepare_quicklink(&store, r#"https://example.test/{date} {day locale="bad_locale"}"#).is_err());
        assert!(prepare_quicklink(&store, r#"https://example.test/{snippet name="Missing"}"#).is_err());
        assert!(prepare_quicklink(&store, r#"https://example.test/{argument name="a"}/{argument name="b"}/{argument name="c"}/{argument name="d"}"#).is_err());
    }

    #[test]
    fn quicklink_invalid_arguments_fail_before_clock_capture() {
        let store = xcast_core::Store::open(std::path::Path::new(":memory:")).unwrap();
        let (snapshot, _) = prepare_quicklink(&store, r#"https://example.test/{date}/{argument name="query"}"#).unwrap();
        for values in [vec![], vec![String::new()], vec!["x".repeat(1024 * 1024 + 1)]] {
            assert!(render_quicklink_with_context(&snapshot, &values, None, || panic!("invalid arguments must fail before clock capture")).is_err());
        }
        let (options, _) = prepare_quicklink(&store, r#"https://example.test/{date}/{argument options="tea, coffee"}"#).unwrap();
        assert!(render_quicklink_with_context(&options, &["invalid".into()], None, || panic!("invalid option must fail before clock capture")).is_err());
    }
    fn render_template(template: &str, values: &[String], clock: impl FnOnce() -> Result<(String, String)>) -> Result<String> {
        let store = xcast_core::Store::open(std::path::Path::new(":memory:"))?;
        let prepared = store.prepare_snippet(template)?;
        super::render_with_clock(&prepared, values, clock)
    }
    #[test]
    fn inserted_values_and_defaults_are_literal_and_clock_is_lazy() {
        let text = r#"{argument name="a" default="{clipboard}"} {argument name="a" default="{clipboard}"}"#;
        assert_eq!(render_template(text, &[String::new()], || panic!("unneeded clock")).unwrap(), "{clipboard} {clipboard}");
        assert_eq!(render_template("{argument}", &["{date} {clipboard}".into()], || panic!("unneeded clock")).unwrap(), "{date} {clipboard}");
        assert_eq!(render_template("", &[], || panic!("unneeded clock")).unwrap(), "");
        let large = "a".repeat(100_000);
        assert_eq!(render_template(&large, &[], || panic!("unneeded clock")).unwrap(), large);
    }
    #[test]
    fn context_errors_and_malformed_input_do_not_render() {
        assert!(render_template("{clipboard}", &[], || panic!("clipboard first")).unwrap_err().to_string().contains("not supported"));
        assert!(render_template("{date}", &[], || bail!("clock failed")).unwrap_err().to_string().contains("clock failed"));
        assert!(render_template("{argument", &[], || panic!("invalid template")).is_err());
        assert!(render_template("{argument}", &[String::new()], || panic!("unneeded clock")).is_err());
        assert_eq!(render_template("{date} {time}", &[], || Ok(("D".into(), "T".into()))).unwrap(), "D T");
        let id = render_template("{uuid}", &[], || panic!("unneeded clock")).unwrap();
        assert_eq!(uuid::Uuid::parse_str(&id).unwrap().get_version_num(), 4);
    }
    #[test]
    fn modifiers_preserve_lazy_context_and_clipboard_boundary() {
        assert_eq!(
            render_template("{date | uppercase} {time | lowercase}", &[], || Ok(("date".into(), "TIME".into()))).unwrap(),
            "DATE time"
        );
        assert!(render_template("{date | uppercase} {clipboard | trim}", &[], || panic!("clipboard must be rejected before clock acquisition"))
            .unwrap_err().to_string().contains("not supported"));
        let template = r#"{argument name="a" default="{clipboard | trim}" | uppercase}"#;
        assert_eq!(render_template(template, &[String::new()], || panic!("literal default needs no clock")).unwrap(), "{CLIPBOARD | TRIM}");
        assert_eq!(render_template("{argument | trim | uppercase}", &[" {clipboard} ".into()], || panic!("literal value needs no clock")).unwrap(), "{CLIPBOARD}");
    }
    #[test]
    fn referenced_snippets_use_a_resolved_snapshot_and_literal_arguments() {
        let store = xcast_core::Store::open(std::path::Path::new(":memory:")).unwrap();
        let mut child = xcast_core::Entry { id: "child".into(), kind: xcast_core::EntryKind::Snippet, title: "Child".into(), subtitle: String::new(), target: r#"{date} {argument name="x" default="{clipboard}"}"#.into() };
        store.upsert(&child).unwrap();
        let (resolved, arguments) = prepare(&store, r#"Before {snippet name="Child"}"#).unwrap();
        assert_eq!(arguments.len(), 1);
        child.target = "Changed".into();
        store.upsert(&child).unwrap();
        assert_eq!(render_with_clock(&resolved, &[String::new()], || Ok(("D".into(), "T".into()))).unwrap(), "Before D {clipboard}");
        assert_eq!(render_with_clock(&resolved, &["{date}".into()], || Ok(("D".into(), "T".into()))).unwrap(), "Before D {date}");
        child.target = "{clipboard}".into();
        store.upsert(&child).unwrap();
        let (resolved, _) = prepare(&store, r#"{snippet name="Child"}"#).unwrap();
        assert!(render_with_clock(&resolved, &[], || panic!("clipboard must fail first")).unwrap_err().to_string().contains("not supported"));
        child.target = "plain".into();
        store.upsert(&child).unwrap();
        let (resolved, _) = prepare(&store, r#"{snippet name="Child"}"#).unwrap();
        assert_eq!(render_with_clock(&resolved, &[], || panic!("clock must be lazy")).unwrap(), "plain");
        assert!(prepare(&store, r#"{snippet name="Missing"}"#).is_err());
    }
    #[test]
    fn reference_modifiers_render_children_before_transform_and_keep_snapshot() {
        let store = xcast_core::Store::open(std::path::Path::new(":memory:")).unwrap();
        let mut child = xcast_core::Entry { id: "child".into(), kind: xcast_core::EntryKind::Snippet, title: "Child".into(), subtitle: String::new(), target: r#"{date} {argument name="x"}"#.into() };
        store.upsert(&child).unwrap();
        let (snapshot, fields) = prepare(&store, r#"{snippet name="Child" | uppercase}"#).unwrap();
        assert_eq!(fields.len(), 1);
        child.target = "changed".into();
        store.upsert(&child).unwrap();
        assert_eq!(render_with_clock(&snapshot, &["{clipboard}".into()], || Ok(("today".into(), "".into()))).unwrap(), "TODAY {CLIPBOARD}");
        child.target = "{clipboard} {date}".into();
        store.upsert(&child).unwrap();
        let (snapshot, _) = prepare(&store, r#"{snippet name="Child" | uppercase}"#).unwrap();
        assert!(render_with_clock(&snapshot, &[], || panic!("clipboard must be rejected before clock acquisition"))
            .unwrap_err().to_string().contains("not supported"));
    }
    #[test]
    fn offsets_share_one_clock_and_apply_sequential_calendar_math() {
        let mut calls = 0;
        let result = render_template(
            r#"{date offset="+2y +5M"} {time offset="+3h +30m"} {date offset=-3d}"#,
            &[],
            || { calls += 1; Ok(("2026-01-31".into(), "23:45:00".into())) },
        ).unwrap();
        assert_eq!(result, "2028-06-30 03:15:00 2026-01-28");
        assert_eq!(calls, 1);
    }
    #[test]
    fn referenced_offsets_use_the_prepared_snapshot_and_outer_modifier() {
        let store = xcast_core::Store::open(std::path::Path::new(":memory:")).unwrap();
        let mut child = xcast_core::Entry { id: "offset-child".into(), kind: xcast_core::EntryKind::Snippet, title: "Offset child".into(), subtitle: String::new(), target: r#"day {date offset=-3d}"#.into() };
        store.upsert(&child).unwrap();
        let (snapshot, _) = prepare(&store, r#"{snippet name="Offset child" | uppercase}"#).unwrap();
        child.target = "changed".into();
        store.upsert(&child).unwrap();
        assert_eq!(render_with_clock(&snapshot, &[], || Ok(("2026-01-31".into(), "00:00:00".into()))).unwrap(), "DAY 2026-01-28");
    }
    #[test]
    fn offset_tokens_in_arguments_are_literal_and_errors_produce_no_output() {
        let literal = r#"{date offset="+2y"}"#;
        let template = r#"{argument name="x" default="{date offset=+2y}"}"#;
        assert_eq!(render_template(template, &[String::new()], || panic!("default is literal")).unwrap(), "{date offset=+2y}");
        assert_eq!(render_template("{argument}", &[literal.into()], || panic!("argument is literal")).unwrap(), literal);
        assert!(render_template(r#"before {date offset="+2q"} after"#, &[], || panic!("invalid offset must fail before clock")).is_err());
        assert!(render_template(r#"{date offset="+2y"} {clipboard}"#, &[], || panic!("clipboard must fail before clock")).unwrap_err().to_string().contains("not supported"));
    }
    #[test]
    fn formatted_tokens_share_one_context_and_reference_snapshot() {
        let store = xcast_core::Store::open(std::path::Path::new(":memory:")).unwrap();
        let mut child = xcast_core::Entry { id: "format-child".into(), kind: xcast_core::EntryKind::Snippet, title: "Format child".into(), subtitle: String::new(), target: r#"{date format="yyyy-MM-dd '日'"} {time format="HH:mm:ss.SSS XXX"} {date offset="+3M" format="QQQQ" | uppercase}"#.into() };
        store.upsert(&child).unwrap();
        let (snapshot, _) = prepare(&store, r#"{snippet name="Format child"}"#).unwrap();
        child.target = "changed".into();
        store.upsert(&child).unwrap();
        let mut calls = 0;
        let result = render_with_context(&snapshot, &[], || {
            calls += 1;
            xcast_core::SnippetClock::from_rfc3339("2026-01-31T23:45:12.123Z", "America/Los_Angeles", "en-US")
        }).unwrap();
        assert_eq!(result, "2026-01-31 日 15:45:12.123 -08:00 2ND QUARTER");
        assert_eq!(calls, 1);
    }
    #[test]
    fn formatted_context_is_lazy_and_rejects_invalid_and_clipboard_first() {
        let store = xcast_core::Store::open(std::path::Path::new(":memory:")).unwrap();
        let literal = r#"{date format="yyyy"}"#;
        let (snapshot, _) = prepare(&store, "{argument}").unwrap();
        assert_eq!(render_with_context(&snapshot, &[literal.into()], || panic!("argument is literal")).unwrap(), literal);
        let (snapshot, _) = prepare(&store, r#"{argument name="x" default="{date format=yyyy}"}"#).unwrap();
        assert_eq!(render_with_context(&snapshot, &[String::new()], || panic!("default is literal")).unwrap(), "{date format=yyyy}");
        let invalid = prepare(&store, r#"{date format="QQQQQ"}"#).and_then(|(snapshot, _)| {
            render_with_context(&snapshot, &[], || panic!("invalid format must fail before capture"))
        });
        assert!(invalid.is_err());
        let (snapshot, _) = prepare(&store, r#"{date format="yyyy"} {clipboard}"#).unwrap();
        assert!(render_with_context(&snapshot, &[], || panic!("clipboard must fail before capture")).unwrap_err().to_string().contains("not supported"));
    }
    #[test]
    fn localized_dates_use_one_clock_and_preserve_reference_snapshot() {
        let store = xcast_core::Store::open(std::path::Path::new(":memory:")).unwrap();
        let mut child = xcast_core::Entry { id: "localized-child".into(), kind: xcast_core::EntryKind::Snippet, title: "Localized child".into(), subtitle: String::new(), target: r#"{date locale="fr-FR" offset="+1d"}|{time locale="en-US-u-hc-h23"}|{day locale="en-US" offset="+1d"}|{datetime format="yyyy-MM-dd HH:mm" offset="+1d"}|{argument default="{clipboard}"}"#.into() };
        store.upsert(&child).unwrap();
        let (snapshot, _) =
            prepare(&store, r#"{snippet name="Localized child" | uppercase}"#).unwrap();
        child.target = "changed".into();
        store.upsert(&child).unwrap();
        let mut calls = 0;
        let actual = render_with_context(&snapshot, &[String::new()], || {
            calls += 1;
            xcast_core::SnippetClock::from_rfc3339("2022-06-14T13:44:00Z", "UTC", "en-US")
        })
        .unwrap();
        assert_eq!(
            actual,
            "15 JUIN 2022|13:44|WEDNESDAY|2022-06-15 13:44|{CLIPBOARD}"
        );
        assert_eq!(calls, 1);
    }

    #[test]
    fn localized_dates_validate_before_context_and_leave_arguments_literal() {
        let store = xcast_core::Store::open(std::path::Path::new(":memory:")).unwrap();
        for name in ["date", "time", "day", "datetime"] {
            let template = format!("{{{name}}}");
            let (snapshot, _) = prepare(&store, &template).unwrap();
            assert!(snapshot.uses_clock().unwrap(), "{template}");
            let result = render_with_context(&snapshot, &[], || bail!("clock requested"));
            assert!(
                result.unwrap_err().to_string().contains("clock requested"),
                "{template}"
            );
        }
        for template in [
            r#"{date locale="en_US"}"#,
            r#"{day locale="not_a_locale"}"#,
            r#"{datetime locale="fr-FR" format="yyyy"}"#,
            r#"{date} {day locale="not_a_locale"}"#,
        ] {
            let result = prepare(&store, template).and_then(|(snapshot, _)| {
                render_with_context(&snapshot, &[], || {
                    panic!("invalid locale must fail before clock")
                })
            });
            assert!(result.is_err(), "{template}");
        }
        let literal = r#"{datetime locale="fr-FR"}"#;
        let (snapshot, _) = prepare(
            &store,
            r#"{argument default="{datetime locale=\"fr-FR\"}"}"#,
        )
        .unwrap();
        assert_eq!(
            render_with_context(&snapshot, &[String::new()], || panic!("literal clock")).unwrap(),
            literal
        );
        let (snapshot, _) = prepare(&store, "{argument}").unwrap();
        assert_eq!(
            render_with_context(&snapshot, &[literal.into()], || panic!("literal clock")).unwrap(),
            literal
        );
        let (snapshot, _) = prepare(&store, r#"{datetime locale="fr-FR"} {clipboard}"#).unwrap();
        assert!(render_with_context(&snapshot, &[], || panic!(
            "clipboard must fail before clock"
        ))
        .unwrap_err()
        .to_string()
        .contains("not supported"));
    }
}
