use anyhow::{bail, Context, Result};

pub fn prepare(store: &xcast_core::Store, template: &str) -> Result<(xcast_core::PreparedSnippet, Vec<xcast_core::Argument>)> {
    let resolved = store.prepare_snippet(template)?;
    let arguments = resolved.arguments()?;
    Ok((resolved, arguments))
}

pub fn render_with_clock(
    template: &xcast_core::PreparedSnippet,
    values: &[String],
    clock: impl FnOnce() -> Result<(String, String)>,
) -> Result<String> {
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

#[cfg(unix)]
pub fn local_clock() -> Result<(String, String)> {
    let timestamp = unsafe { libc::time(std::ptr::null_mut()) };
    if timestamp == -1 { bail!("Could not obtain local time"); }
    let mut local = std::mem::MaybeUninit::<libc::tm>::uninit();
    if unsafe { libc::localtime_r(&timestamp, local.as_mut_ptr()) }.is_null() {
        bail!("Could not convert local time");
    }
    let local = unsafe { local.assume_init() };
    Ok((format!("{:04}-{:02}-{:02}", local.tm_year + 1900, local.tm_mon + 1, local.tm_mday),
        format!("{:02}:{:02}:{:02}", local.tm_hour, local.tm_min, local.tm_sec)))
}

#[cfg(windows)]
pub fn local_clock() -> Result<(String, String)> {
    use windows_sys::Win32::{Foundation::SYSTEMTIME, System::SystemInformation::GetLocalTime};
    let mut local = std::mem::MaybeUninit::<SYSTEMTIME>::uninit();
    unsafe { GetLocalTime(local.as_mut_ptr()); }
    let local = unsafe { local.assume_init() };
    Ok((format!("{:04}-{:02}-{:02}", local.wYear, local.wMonth, local.wDay),
        format!("{:02}:{:02}:{:02}", local.wHour, local.wMinute, local.wSecond)))
}

pub fn render(template: &xcast_core::PreparedSnippet, values: &[String]) -> Result<String> {
    render_with_clock(template, values, || local_clock().context("Could not render snippet date/time"))
}

#[cfg(test)]
mod tests {
    use super::*;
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
    fn native_clock_has_valid_calendar_and_time_fields() {
        let (date, time) = local_clock().unwrap();
        let date: Vec<_> = date.split('-').map(|part| part.parse::<u32>().unwrap()).collect();
        let time: Vec<_> = time.split(':').map(|part| part.parse::<u32>().unwrap()).collect();
        assert_eq!(date.len(), 3);
        assert!((1..=12).contains(&date[1]) && (1..=31).contains(&date[2]));
        assert_eq!(time.len(), 3);
        assert!(time[0] < 24 && time[1] < 60 && time[2] <= 60);
    }
}
