use anyhow::{bail, Context, Result};

pub fn prepare(store: &xcast_core::Store, template: &str) -> Result<(String, Vec<xcast_core::Argument>)> {
    let resolved = store.resolve_snippet_references(template)?;
    let arguments = xcast_core::parse_arguments(&resolved)?;
    Ok((resolved, arguments))
}

pub fn render_with_clock(
    template: &str,
    values: &[String],
    clock: impl FnOnce() -> Result<(String, String)>,
) -> Result<String> {
    // shortcut: Support clipboard placeholders only after privacy markers and change checks are available.
    if xcast_core::snippet_template_uses_clipboard(template)? {
        bail!("Clipboard placeholders are not supported in this launcher");
    }
    let (date, time) = if xcast_core::snippet_template_uses_clock(template)? {
        clock()?
    } else {
        (String::new(), String::new())
    };
    xcast_core::render_snippet_copy(template, values, &date, &time, None)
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

pub fn render(template: &str, values: &[String]) -> Result<String> {
    render_with_clock(template, values, || local_clock().context("Could not render snippet date/time"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn inserted_values_and_defaults_are_literal_and_clock_is_lazy() {
        let text = r#"{argument name="a" default="{clipboard}"} {argument name="a" default="{clipboard}"}"#;
        assert_eq!(render_with_clock(text, &[String::new()], || panic!("unneeded clock")).unwrap(), "{clipboard} {clipboard}");
        assert_eq!(render_with_clock("{argument}", &["{date} {clipboard}".into()], || panic!("unneeded clock")).unwrap(), "{date} {clipboard}");
        assert_eq!(render_with_clock("", &[], || panic!("unneeded clock")).unwrap(), "");
        let large = "a".repeat(100_000);
        assert_eq!(render_with_clock(&large, &[], || panic!("unneeded clock")).unwrap(), large);
    }
    #[test]
    fn context_errors_and_malformed_input_do_not_render() {
        assert!(render_with_clock("{clipboard}", &[], || panic!("clipboard first")).unwrap_err().to_string().contains("not supported"));
        assert!(render_with_clock("{date}", &[], || bail!("clock failed")).unwrap_err().to_string().contains("clock failed"));
        assert!(render_with_clock("{argument", &[], || panic!("invalid template")).is_err());
        assert!(render_with_clock("{argument}", &[String::new()], || panic!("unneeded clock")).is_err());
        assert_eq!(render_with_clock("{date} {time}", &[], || Ok(("D".into(), "T".into()))).unwrap(), "D T");
        let id = render_with_clock("{uuid}", &[], || panic!("unneeded clock")).unwrap();
        assert_eq!(uuid::Uuid::parse_str(&id).unwrap().get_version_num(), 4);
    }
    #[test]
    fn modifiers_preserve_lazy_context_and_clipboard_boundary() {
        assert_eq!(
            render_with_clock("{date | uppercase} {time | lowercase}", &[], || Ok(("date".into(), "TIME".into()))).unwrap(),
            "DATE time"
        );
        assert!(render_with_clock("{date | uppercase} {clipboard | trim}", &[], || panic!("clipboard must be rejected before clock acquisition"))
            .unwrap_err().to_string().contains("not supported"));
        let template = r#"{argument name="a" default="{clipboard | trim}" | uppercase}"#;
        assert_eq!(render_with_clock(template, &[String::new()], || panic!("literal default needs no clock")).unwrap(), "{CLIPBOARD | TRIM}");
        assert_eq!(render_with_clock("{argument | trim | uppercase}", &[" {clipboard} ".into()], || panic!("literal value needs no clock")).unwrap(), "{CLIPBOARD}");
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
