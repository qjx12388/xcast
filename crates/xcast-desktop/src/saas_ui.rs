use serde_json::{json, Value};

pub fn offline(title: &str, error: &str) -> Value {
    json!({"kind":"detail", "markdown": format!("## {title}\n\n{error}\n\nLocal XCast features remain available without an account.")})
}

pub fn account(value: Value) -> Value {
    let mut safe = value;
    if let Some(object) = safe.as_object_mut() {
        for key in [
            "token",
            "password",
            "access_token",
            "refresh_token",
            "authorization",
        ] {
            object.remove(key);
        }
    }
    json!({"kind":"detail", "xcastSaas":"account", "markdown": format!("## Account\n\n```json\n{}\n```", pretty(&safe)),
        "actions":[{"id":"logout","title":"Log out"}]})
}

pub fn account_login() -> Value {
    json!({"kind":"form","xcastSaas":"account","fields":[
      {"id":"email","kind":"textfield","title":"Email","value":""},
      {"id":"password","kind":"password","title":"Password","value":""}],
      "actions":[{"id":"login","title":"Log in"},{"id":"register","title":"Register"},{"id":"forgot","title":"Forgot password"},{"id":"verify","title":"Verify email"},{"id":"reset","title":"Reset password"}]})
}

pub fn teams(value: &Value) -> Value {
    let items = value
        .as_array()
        .into_iter()
        .flatten()
        .map(|team| {
            let id = team["id"].as_str().unwrap_or_default();
            json!({"title": team["name"].as_str().unwrap_or("Unnamed team"),
            "subtitle": format!("{} · {id}", team["role"].as_str().unwrap_or("member")),
            "actions":[{"id":format!("billing:{id}"),"title":"Billing & entitlements"},{"id":format!("members:{id}"),"title":"Members"},{"id":format!("shared:{id}"),"title":"Shared Items"},{"id":"create-team","title":"Create team"}]})
        })
        .collect::<Vec<_>>();
    json!({"kind":"list", "xcastSaas":"teams", "items":items, "empty":"No teams found",
      "actions":[{"id":"create-team","title":"Create team"}]})
}

pub fn sharing_teams(value: &Value) -> Value {
    let mut view = teams(value);
    let sync = json!({"id":"sync-shared","title":"Sync tracked imports"});
    for item in view["items"].as_array_mut().into_iter().flatten() {
        let action = item["actions"].as_array_mut().unwrap().remove(2);
        item["actions"].as_array_mut().unwrap().insert(0, action);
        item["actions"].as_array_mut().unwrap().push(sync.clone());
    }
    view["actions"].as_array_mut().unwrap().push(sync);
    view
}

pub fn shared(team: &str, value: &Value) -> Value {
    let items = value.as_array().into_iter().flatten().map(|item| {
        json!({"title":item["entry"]["title"],"subtitle":item["entry"]["target"],
          "actions":[{"id":format!("import-shared:{}",item["id"].as_str().unwrap_or_default()),"title":"Import tracked copy"},{"id":"share-new","title":"Share local item…"},{"id":format!("shared:{team}"),"title":"Refresh shared items"},{"id":format!("remove-shared:{}",item["id"].as_str().unwrap_or_default()),"title":"Remove shared copy"},{"id":"sync-shared","title":"Sync tracked imports"}]})
    }).collect::<Vec<_>>();
    json!({"kind":"list","xcastSaas":"shared","xcastTeam":team,"items":items,
      "empty":"No shared items. Share a Quicklink or Snippet with this team.",
      "actions":[{"id":"share-new","title":"Share local item…"},{"id":format!("shared:{team}"),"title":"Refresh shared items"},{"id":"sync-shared","title":"Sync tracked imports"}]})
}

pub fn filter(view: &mut Value, query: &str) {
    if !view["allItems"].is_array() {
        view["allItems"] = view["items"].clone();
    }
    let query = query.trim().to_lowercase();
    view["items"] = json!(view["allItems"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|item| {
            format!(
                "{} {}",
                item["title"].as_str().unwrap_or_default(),
                item["subtitle"].as_str().unwrap_or_default()
            )
            .to_lowercase()
            .contains(&query)
        })
        .collect::<Vec<_>>());
}

pub fn share_form(team: &str, entries: &[xcast_core::Entry]) -> Value {
    let options = entries
        .iter()
        .filter(|entry| {
            matches!(
                entry.kind,
                xcast_core::EntryKind::Quicklink | xcast_core::EntryKind::Snippet
            )
        })
        .map(|entry| json!({"title":format!("{} · {:?}",entry.title,entry.kind),"value":entry.id}))
        .collect::<Vec<_>>();
    let first = options
        .first()
        .and_then(|v| v["value"].as_str())
        .unwrap_or("");
    json!({"kind":"form","xcastSaas":"share-form","xcastTeam":team,
      "fields":[{"id":"entry","kind":"dropdown","title":"Item to share with every team member","value":first,"options":options},
        {"kind":"description","title":"Revocation","text":"Removing a share blocks future imports. Sync tracked imports removes unchanged tracked copies; edited and older independent copies remain."}],
      "actions":[{"id":"publish-shared","title":"Share copy with team"},{"id":format!("shared:{team}"),"title":"Back to shared items"}]})
}

pub fn billing(team: &str, value: &Value) -> Value {
    json!({"kind":"detail", "xcastSaas":"billing", "xcastTeam":team,
        "markdown":format!("## Team billing\n\nTeam: `{team}`\n\n```json\n{}\n```", pretty(value)),
        "actions":[{"id":"checkout","title":"Upgrade / checkout"},{"id":"portal","title":"Open billing portal"}]})
}

pub fn members(team: &str, value: &Value) -> Value {
    let items = value.as_array().into_iter().flatten().map(|m| {
        let id=m["account_id"].as_str().unwrap_or_default();
        json!({"title":m["email"].as_str().unwrap_or("member"),"subtitle":m["role"].as_str().unwrap_or("member"),"actions":[{"id":format!("remove:{id}"),"title":"Remove"},{"id":format!("role-admin:{id}"),"title":"Make admin"},{"id":format!("role-member:{id}"),"title":"Make member"},{"id":"add-member","title":"Add member"}]})
    }).collect::<Vec<_>>();
    json!({"kind":"list","xcastSaas":"members","xcastTeam":team,"items":items,"actions":[{"id":"add-member","title":"Add member"}]})
}

pub fn ai_form(teams: &Value) -> Value {
    let options = teams
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|team| {
            Some(json!({"title":team["name"].as_str()?, "value":team["id"].as_str()?}))
        })
        .collect::<Vec<_>>();
    let first = options
        .first()
        .and_then(|v| v["value"].as_str())
        .unwrap_or("");
    json!({"kind":"form", "xcastSaas":"ai", "fields":[
        {"id":"team","kind":"dropdown","title":"Team","value":first,"options":options},
        {"id":"prompt","kind":"textarea","title":"Prompt","value":"","placeholder":"Ask your team AI"}
    ], "actions":[{"id":"send","title":"Send prompt"}]})
}

fn pretty(value: &Value) -> String {
    serde_json::to_string_pretty(value).unwrap_or_else(|_| value.to_string())
}

pub fn private_sync(enabled: bool, running: bool, status: &str) -> Value {
    let mut actions = vec![];
    if !running {
        actions.push(json!({"id":"sync-now","title":"Sync Now"}));
    }
    actions.push(if enabled {
        json!({"id":"disable-sync","title":"Disable Background Sync"})
    } else {
        json!({"id":"enable-sync","title":"Enable Background Sync"})
    });
    json!({"kind":"detail", "xcastSaas":"sync", "markdown":format!(
        "## Private Sync\n\nBackground sync: **{}**\n\n{}\n\nEnabling uploads your Quicklinks, Snippets and Notes to the configured server and checks every minute while XCast is open. Failures retry on the next interval.\n\nUses your signed-in Keychain session. Configure XCAST_SYNC_URL before launching XCast. Local features work without an account. Disabling stops future runs; a running sync may finish.",
        if enabled { "Enabled" } else { "Disabled" }, status), "actions":actions})
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn private_sync_actions_describe_consent_and_avoid_duplicate_runs() {
        let disabled = super::private_sync(false, false, "Not attempted");
        assert_eq!(disabled["actions"][0]["id"], "sync-now");
        assert_eq!(disabled["actions"][1]["id"], "enable-sync");
        assert!(disabled["markdown"]
            .as_str()
            .unwrap()
            .contains("Enabling uploads your Quicklinks, Snippets and Notes"));
        let running = super::private_sync(true, true, "Synchronizing…");
        assert_eq!(running["actions"].as_array().unwrap().len(), 1);
        assert_eq!(running["actions"][0]["id"], "disable-sync");
        assert!(running["markdown"]
            .as_str()
            .unwrap()
            .contains("Synchronizing…"));
    }

    #[test]
    fn ui_never_contains_session_fields() {
        let view = account(
            json!({"email":"a@example.com","token":"secret-session-token","password":"secret-password"}),
        );
        assert!(!view.to_string().contains("secret"));
    }
    #[test]
    fn teams_have_billing_actions() {
        let view = teams(&json!([{"id":"t1","name":"Acme","role":"owner"}]));
        assert_eq!(view["items"][0]["actions"][0]["id"], "billing:t1");
    }
    #[test]
    fn sharing_actions_choose_team_and_require_explicit_import_or_publish() {
        let teams = sharing_teams(&json!([{"id":"t1","name":"Home","role":"owner"}]));
        assert_eq!(teams["items"][0]["actions"][0]["id"], "shared:t1");
        assert_eq!(teams["items"][0]["actions"][4]["id"], "sync-shared");
        assert_eq!(sharing_teams(&json!([]))["actions"][1]["id"], "sync-shared");
        assert!(teams["actions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|action| action["id"] == "sync-shared"));
        let list = shared(
            "t1",
            &json!([{"id":"s1","entry":{"title":"Docs","target":"https://example.com"}}]),
        );
        assert_eq!(list["xcastTeam"], "t1");
        assert_eq!(list["items"][0]["actions"][0]["id"], "import-shared:s1");
        assert_eq!(share_form("t1", &[])["fields"][0]["value"], "");
    }

    #[test]
    fn shared_search_preserves_matching_actions_and_restores_all_rows() {
        let mut view = shared(
            "t1",
            &json!([
                {"id":"s1","entry":{"title":"Docs","target":"https://one.invalid"}},
                {"id":"s2","entry":{"title":"Docs","target":"https://two.invalid"}}
            ]),
        );
        filter(&mut view, " TWO.INVALID ");
        assert_eq!(view["items"].as_array().unwrap().len(), 1);
        assert_eq!(view["items"][0]["actions"][0]["id"], "import-shared:s2");
        filter(&mut view, "missing");
        assert!(view["items"].as_array().unwrap().is_empty());
        filter(&mut view, "");
        assert_eq!(view["items"].as_array().unwrap().len(), 2);
    }
}
