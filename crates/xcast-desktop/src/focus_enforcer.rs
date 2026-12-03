use anyhow::Result;
use serde_json::{json, Value};
use xcast_core::focus::{evaluate_app, evaluate_url, normalize_domain, FocusRuleSet};

use crate::{app_actions, browser_bridge};

pub fn select_blocked_apps(
    apps: &[app_actions::RunningApp],
    rules: &FocusRuleSet,
    self_pid: i32,
) -> Vec<(app_actions::Instance, String)> {
    apps.iter()
        .filter(|app| {
            !app.hidden
                && app.regular
                && app.instance.pid() != self_pid
                && evaluate_app(rules, &app.bundle_id, &app.name)
        })
        .map(|app| {
            let label = if app.name.is_empty() {
                app.bundle_id.clone()
            } else {
                app.name.clone()
            };
            (app.instance.clone(), label)
        })
        .collect()
}

pub fn enforce_apps(rules: &FocusRuleSet, self_pid: i32) -> Vec<String> {
    let running = app_actions::running_apps();
    let targets = select_blocked_apps(&running, rules, self_pid);
    if targets.is_empty() {
        return Vec::new();
    }
    let mut hidden_names = Vec::new();
    for (instance, label) in targets {
        if app_actions::perform(vec![instance], app_actions::Action::Hide).is_ok()
            && !hidden_names.contains(&label)
        {
            hidden_names.push(label);
        }
    }
    hidden_names
}

pub fn select_blocked_tabs(tabs_value: &Value, rules: &FocusRuleSet) -> Vec<(u64, String)> {
    let Some(tabs) = tabs_value.as_array() else {
        return Vec::new();
    };
    let mut blocked = Vec::new();
    for tab in tabs {
        let Some(id) = tab["id"].as_u64() else {
            continue;
        };
        let Some(url) = tab["url"].as_str() else {
            continue;
        };
        if evaluate_url(rules, url) {
            let label = normalize_domain(url).unwrap_or_else(|| url.to_owned());
            blocked.push((id, label));
        }
    }
    blocked
}

pub fn enforce_browser_tabs(rules: &FocusRuleSet) -> Result<Vec<String>> {
    if !browser_bridge::available() {
        return Ok(Vec::new());
    }
    let tabs = browser_bridge::request("get_tabs", &json!({}))?;
    let blocked = select_blocked_tabs(&tabs, rules);
    let mut closed_labels = Vec::new();
    for (tab_id, label) in blocked {
        if browser_bridge::request("close_tab", &json!({ "tabId": tab_id })).is_ok()
            && !closed_labels.contains(&label)
        {
            closed_labels.push(label);
        }
    }
    Ok(closed_labels)
}

#[cfg(test)]
mod tests {
    use super::*;
    use xcast_core::focus::FocusMode;

    #[test]
    fn select_blocked_apps_skips_hidden_nonregular_self_and_system_allow_apps() {
        let apps = vec![
            app_actions::RunningApp::for_test(10, "com.xcast.desktop", "XCast", false, true),
            app_actions::RunningApp::for_test(20, "com.apple.Music", "Music", false, true),
            app_actions::RunningApp::for_test(21, "com.apple.Music", "Music", true, true),
            app_actions::RunningApp::for_test(22, "com.apple.agent", "Agent", false, false),
            app_actions::RunningApp::for_test(30, "com.apple.finder", "Finder", false, true),
            app_actions::RunningApp::for_test(40, "com.apple.Safari", "Safari", false, true),
        ];
        let block = FocusRuleSet {
            mode: FocusMode::Block,
            categories: vec![],
            apps: vec!["com.apple.Music".into()],
            domains: vec![],
        };
        let selected = select_blocked_apps(&apps, &block, 10);
        assert_eq!(selected.len(), 1);
        assert_eq!(selected[0].1, "Music");

        let allow = FocusRuleSet {
            mode: FocusMode::Allow,
            categories: vec![],
            apps: vec!["com.apple.Safari".into()],
            domains: vec![],
        };
        let allow_selected = select_blocked_apps(&apps, &allow, 10);
        // Music (20) is blocked; Finder (system), Safari (allowed), XCast (self), hidden & agent skipped.
        assert_eq!(allow_selected.len(), 1);
        assert_eq!(allow_selected[0].1, "Music");
    }

    #[test]
    fn select_blocked_tabs_filters_only_violating_http_tabs() {
        let tabs = json!([
            { "id": 1, "url": "https://www.reddit.com/r/rust" },
            { "id": 2, "url": "https://docs.rs/anyhow" },
            { "id": 3, "url": "chrome://settings" },
            { "id": 4, "url": "http://localhost:3000" },
        ]);
        let rules = FocusRuleSet {
            mode: FocusMode::Block,
            categories: vec!["social".into()],
            apps: vec![],
            domains: vec![],
        };
        let blocked = select_blocked_tabs(&tabs, &rules);
        assert_eq!(blocked, vec![(1, "reddit.com".to_owned())]);
    }
}
