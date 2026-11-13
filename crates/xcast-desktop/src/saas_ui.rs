use serde_json::{json, Value};

pub fn offline(title: &str, error: &str) -> Value {
    json!({"kind":"detail", "markdown": crate::i18n::text(&format!("## {title}\n\n{error}\n\nLocal XCast features remain available without an account."))})
}

pub fn account(value: Value) -> Value {
    json!({"kind":"detail", "xcastSaas":"account",
        "markdown":crate::i18n::text("## Account\n\nManage your sign-in and connected devices.\n\nLocal features work without an account."),
        "metadata":[{"title":crate::i18n::text("Email"),"text":value["email"].as_str().unwrap_or("—")},
            {"title":crate::i18n::text("Status"),"text":crate::i18n::text("Signed in")}],
        "actions":[{"id":"sessions","title":crate::i18n::text("Device Sessions")},{"id":"logout","title":crate::i18n::text("Log out")}]})
}

pub fn account_login() -> Value {
    json!({"kind":"form","xcastSaas":"account","fields":[
      {"id":"email","kind":"textfield","title":crate::i18n::text("Email"),"value":""},
      {"id":"password","kind":"password","title":crate::i18n::text("Password"),"value":""}],
      "actions":[{"id":"login","title":crate::i18n::text("Log in")},{"id":"register","title":crate::i18n::text("Register")},{"id":"forgot","title":crate::i18n::text("Forgot password")},{"id":"verify","title":crate::i18n::text("Verify email")},{"id":"reset","title":crate::i18n::text("Reset password")}]})
}

pub fn teams(value: &Value) -> Value {
    let items = value
        .as_array()
        .into_iter()
        .flatten()
        .map(|team| {
            let id = team["id"].as_str().unwrap_or_default();
            json!({"title": team["name"].as_str().unwrap_or("Unnamed team"),
            "subtitle": crate::i18n::text(team["role"].as_str().unwrap_or("member")),
            "actions":[{"id":format!("billing:{id}"),"title":crate::i18n::text("Billing & entitlements")},{"id":format!("members:{id}"),"title":crate::i18n::text("Members")},{"id":format!("shared:{id}"),"title":crate::i18n::text("Shared Items")},{"id":"create-team","title":crate::i18n::text("Create team")}]})
        })
        .collect::<Vec<_>>();
    json!({"kind":"list", "xcastSaas":"teams", "items":items, "empty":crate::i18n::text("No teams found"),
      "actions":[{"id":"create-team","title":crate::i18n::text("Create team")}]})
}

pub fn sharing_teams(value: &Value) -> Value {
    let mut view = teams(value);
    let sync = json!({"id":"sync-shared","title":crate::i18n::text("Sync tracked imports")});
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
          "actions":[{"id":format!("import-shared:{}",item["id"].as_str().unwrap_or_default()),"title":crate::i18n::text("Import tracked copy")},{"id":"share-new","title":crate::i18n::text("Share local item…")},{"id":format!("shared:{team}"),"title":crate::i18n::text("Refresh shared items")},{"id":format!("remove-shared:{}",item["id"].as_str().unwrap_or_default()),"title":crate::i18n::text("Remove shared copy")},{"id":"sync-shared","title":crate::i18n::text("Sync tracked imports")}]})
    }).collect::<Vec<_>>();
    json!({"kind":"list","xcastSaas":"shared","xcastTeam":team,"items":items,
      "empty":crate::i18n::text("No shared items. Share a Quicklink or Snippet with this team."),
      "actions":[{"id":"share-new","title":crate::i18n::text("Share local item…")},{"id":format!("shared:{team}"),"title":crate::i18n::text("Refresh shared items")},{"id":"sync-shared","title":crate::i18n::text("Sync tracked imports")}]})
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
            let searchable = format!(
                "{} {} {}",
                item["title"].as_str().unwrap_or_default(),
                item["subtitle"].as_str().unwrap_or_default(),
                item["keywords"].as_array().into_iter().flatten().filter_map(Value::as_str).collect::<Vec<_>>().join(" ")
            )
            .to_lowercase();
            query.split_whitespace().all(|word| searchable.contains(word))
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
        .map(|entry| json!({"title":format!("{} · {}",entry.title,crate::i18n::text(&format!("{:?}",entry.kind))),"value":entry.id}))
        .collect::<Vec<_>>();
    let first = options
        .first()
        .and_then(|v| v["value"].as_str())
        .unwrap_or("");
    json!({"kind":"form","xcastSaas":"share-form","xcastTeam":team,
      "fields":[{"id":"entry","kind":"dropdown","title":crate::i18n::text("Item to share with every team member"),"value":first,"options":options},
        {"kind":"description","title":crate::i18n::text("Revocation"),"text":crate::i18n::text("Removing a share blocks future imports. Sync tracked imports removes unchanged tracked copies; edited and older independent copies remain.")}],
      "actions":[{"id":"publish-shared","title":crate::i18n::text("Share copy with team")},{"id":format!("shared:{team}"),"title":crate::i18n::text("Back to shared items")}]})
}

pub fn billing(team: &str, value: &Value) -> Value {
    let plan = match value["plan"].as_str() {
        Some("free") => "Free",
        Some("pro") => "Pro",
        _ => "Unknown",
    };
    let status = match value["status"].as_str() {
        Some("active") => "Active",
        Some("trialing") => "Trial",
        Some("inactive") => "No subscription",
        Some("canceled") => "Canceled",
        Some("past_due" | "unpaid") => "Payment required",
        Some("incomplete" | "incomplete_expired") => "Checkout incomplete",
        Some("paused") => "Paused",
        _ => "Unknown",
    };
    let mut metadata = vec![
        json!({"title":crate::i18n::text("Plan"),"text":crate::i18n::text(plan)}),
        json!({"title":crate::i18n::text("Status"),"text":crate::i18n::text(status)}),
    ];
    if let (Some(used), Some(limit)) = (value["usage"]["aiRequests"].as_u64(), value["limits"]["aiRequestsPerMonth"].as_u64()) {
        metadata.push(json!({"title":crate::i18n::text("Monthly AI requests"),"text":format!("{used} / {limit}")}));
    }
    json!({"kind":"detail", "xcastSaas":"billing", "xcastTeam":team,
        "markdown":crate::i18n::text("## Team billing\n\nReview your plan and monthly usage.\n\nUse Actions to upgrade or manage your subscription."),
        "metadata":metadata,
        "actions":[{"id":"checkout","title":crate::i18n::text("Upgrade / checkout")},{"id":"portal","title":crate::i18n::text("Open billing portal")}]})
}

pub fn members(team: &str, value: &Value) -> Value {
    let items = value.as_array().into_iter().flatten().map(|m| {
        let id=m["account_id"].as_str().unwrap_or_default();
        json!({"title":m["email"].as_str().unwrap_or("member"),"subtitle":crate::i18n::text(m["role"].as_str().unwrap_or("member")),"actions":[{"id":format!("remove:{id}"),"title":crate::i18n::text("Remove")},{"id":format!("role-admin:{id}"),"title":crate::i18n::text("Make admin")},{"id":format!("role-member:{id}"),"title":crate::i18n::text("Make member")},{"id":"add-member","title":crate::i18n::text("Add member")}]})
    }).collect::<Vec<_>>();
    json!({"kind":"list","xcastSaas":"members","xcastTeam":team,"items":items,"actions":[{"id":"add-member","title":crate::i18n::text("Add member")}]})
}

pub fn ai_form(teams: &Value) -> Value {
    ai_form_models(teams, &json!([]), "")
}

pub fn ai_form_models(teams: &Value, models: &Value, selected: &str) -> Value {
    let mut model_options = vec![json!({"title":crate::i18n::text("Server Default"),"value":""})];
    for model in models.as_array().into_iter().flatten().filter_map(Value::as_str) {
        if !model.is_empty() && model.len() <= 256 { model_options.push(json!({"title":model,"value":model})); }
    }
    if !selected.is_empty() && !model_options.iter().any(|m|m["value"] == selected) { model_options.push(json!({"title":selected,"value":selected})); }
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
        {"id":"team","kind":"dropdown","title":crate::i18n::text("Team"),"value":first,"options":options},
        {"id":"prompt","kind":"textarea","title":crate::i18n::text("Prompt"),"value":"","placeholder":crate::i18n::text("Ask your team AI")},
        {"id":"model","kind":"dropdown","title":crate::i18n::text("AI Model"),"value":selected,"options":model_options}
    ], "actions":[{"id":"send","title":crate::i18n::text("Send prompt")}]})
}

pub fn private_sync(enabled: bool, running: bool, status: &str) -> Value {
    let mut actions = vec![];
    if !running {
        actions.push(json!({"id":"sync-now","title":crate::i18n::text("Sync Now")}));
    }
    actions.push(if enabled {
        json!({"id":"disable-sync","title":crate::i18n::text("Disable Background Sync")})
    } else {
        json!({"id":"enable-sync","title":crate::i18n::text("Enable Background Sync")})
    });
    actions.push(json!({"id":"encryption-settings","title":crate::i18n::text("Encryption Settings")}));
    json!({"kind":"detail", "xcastSaas":"sync", "markdown":crate::i18n::text(&format!(
        "## Private Sync\n\nBackground sync: **{}**\n\n{}\n\nEnabling uploads your Quicklinks, Snippets, Notes, favorites and aliases to the configured server and checks every minute while XCast is open. Failures retry on the next interval. Shortcuts and usage counts stay on this Mac. Concurrent changes to different settings fields merge; changes to the same field keep the local pending value. Alias collisions stop sync until you resolve them.\n\nUses your signed-in Keychain session. Configure the server in Cloud Services in Settings. Local features work without an account. Disabling stops future runs; a running sync may finish.",
        crate::i18n::text(if enabled { "Enabled" } else { "Disabled" }), crate::i18n::text(status))), "actions":actions})
}

pub fn encryption(key_id: Option<&str>) -> Value {
    json!({"kind":"detail","xcastSaas":"encryption","markdown":crate::i18n::text(&format!(
        "## Private Sync Encryption\n\n{}\n\nE2EE encrypts Quicklinks, Snippets, Notes, favorites, aliases and their item IDs before upload. Enabling atomically replaces existing server records and rejects older plaintext clients. There is no disable or key rotation control.\n\nKeys stay in Keychain. Use Export Recovery Key… to save a private backup file; import it on each new device. Existing files are never overwritten. Losing every copy makes synced data unrecoverable, including after a password reset.\n\nLocal SQLite, team sharing and AI are outside E2EE. The server still sees account, collection, ciphertext size, timing and deletion status. Old backups may contain pre-upgrade plaintext.",
        key_id.map(|id| crate::i18n::text(&format!("Locally verified key ID: `{id}`. Sync Now checks current server configuration."))).unwrap_or_else(|| crate::i18n::text("No key verified in this local database. Sync Now discovers encryption enabled on another device.")))),
        "actions":if key_id.is_some() {json!([{ "id":"export-key-file","title":crate::i18n::text("Export Recovery Key…")},{ "id":"import-key-form","title":crate::i18n::text("Import Recovery Key…")},{"id":"back-sync","title":crate::i18n::text("Back to Private Sync")}])}
        else {json!([{ "id":"enable-encryption-form","title":crate::i18n::text("Enable E2EE…")},{"id":"import-key-form","title":crate::i18n::text("Import Recovery Key…")},{"id":"back-sync","title":crate::i18n::text("Back to Private Sync")}])}})
}

pub fn sessions(value: &Value) -> Value {
    let items = value.as_array().into_iter().flatten().map(|s| {
        let id=s["id"].as_str().unwrap_or_default();
        let current=s["current"].as_bool().unwrap_or(false);
        let revoked=!s["revoked_at"].is_null();
        let mut actions=vec![json!({"id":"sessions","title":crate::i18n::text("Refresh Sessions")}),json!({"id":"rename-session","title":crate::i18n::text("Rename This Device…")}),json!({"id":"revoke-others","title":crate::i18n::text("Revoke All Other Sessions")})];
        if !revoked { actions.insert(0, if current {json!({"id":"logout","title":crate::i18n::text("Log out This Device")})} else {json!({"id":format!("revoke-session:{id}"),"title":crate::i18n::text("Revoke Session")})}); }
        json!({"title":s["device_name"],"subtitle":crate::i18n::text(&format!("{}{} · Expires {}",crate::i18n::text(if current {"This device · "} else {""}),crate::i18n::text(if revoked {"Revoked"} else {"Login session"}),s["expires_at"].as_str().unwrap_or_default())),
            "detail":crate::i18n::text(&format!("Created: {} · Last used: {}",s["created_at"].as_str().unwrap_or("unknown"),s["last_used_at"].as_str().unwrap_or("never"))),"actions":actions})
    }).collect::<Vec<_>>();
    json!({"kind":"list","xcastSaas":"sessions","items":items,"empty":crate::i18n::text("No login sessions."),"actions":[{"id":"sessions","title":crate::i18n::text("Refresh Sessions")},{"id":"rename-session","title":crate::i18n::text("Rename This Device…")},{"id":"revoke-others","title":crate::i18n::text("Revoke All Other Sessions")}]})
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
            .contains("Enabling uploads your Quicklinks, Snippets, Notes, favorites and aliases"));
        let running = super::private_sync(true, true, "Synchronizing…");
        assert_eq!(running["actions"].as_array().unwrap().len(), 2);
        assert_eq!(running["actions"][0]["id"], "disable-sync");
        assert!(running["markdown"]
            .as_str()
            .unwrap()
            .contains("Synchronizing…"));
    }

    #[test]
    fn ui_never_contains_session_fields() {
        let view = account(
            json!({"email":"a@example.com","id":"internal-id","token":"secret-session-token","password":"secret-password","nested":{"token":"secret-nested"}}),
        );
        assert!(!view.to_string().contains("secret"));
        assert!(!view.to_string().contains("internal-id"));
        assert_eq!(view["metadata"][0]["text"], "a@example.com");
        assert!(!view["markdown"].as_str().unwrap().contains("```"));
    }

    #[test]
    fn billing_summarizes_plan_status_and_server_usage() {
        let view = billing("t1", &json!({"plan":"pro","status":"past_due","provider":"stripe",
            "usage":{"aiRequests":37},"limits":{"aiRequestsPerMonth":1000},"private":"hidden"}));
        assert_eq!(view["xcastTeam"], "t1");
        assert_eq!(view["metadata"][0]["text"], "Pro");
        assert_eq!(view["metadata"][1]["text"], "Payment required");
        assert_eq!(view["metadata"][2]["text"], "37 / 1000");
        assert!(!view.to_string().contains("hidden"));
        let missing = billing("t1", &json!({}));
        assert_eq!(missing["metadata"][0]["text"], "Unknown");
        assert_eq!(missing["metadata"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn list_search_matches_all_words_across_fields_and_restores_items() {
        let mut view = json!({"items":[
            {"title":"Clipboard History","subtitle":"Capture","keywords":["copy paste 剪贴板"]},
            {"title":"General","subtitle":"Appearance","keywords":["dark theme 深色"]}
        ]});
        for query in [" PASTE copy ", "CAPTURE paste", "剪贴板"] {
            filter(&mut view, query);
            assert_eq!(view["items"].as_array().unwrap().len(), 1);
            assert_eq!(view["items"][0]["title"], "Clipboard History");
        }
        filter(&mut view, "paste theme");
        assert!(view["items"].as_array().unwrap().is_empty());
        filter(&mut view, "  ");
        assert_eq!(view["items"].as_array().unwrap().len(), 2);
    }
    #[test]
    fn teams_have_billing_actions() {
        let view = teams(&json!([{"id":"t1","name":"Acme","role":"owner"}]));
        assert_eq!(view["items"][0]["actions"][0]["id"], "billing:t1");
    }
    #[test]
    fn security_models_distinguish_current_other_and_revoked_sessions() {
        let view = sessions(&json!([
            {"id":"current","device_name":"Mac","current":true,"revoked_at":null},
            {"id":"other","device_name":"Laptop","current":false,"revoked_at":null},
            {"id":"revoked","device_name":"Old","current":false,"revoked_at":"now"}
        ]));
        assert_eq!(view["items"][0]["actions"][0]["id"], "logout");
        assert_eq!(view["items"][1]["actions"][0]["id"], "revoke-session:other");
        assert_eq!(view["items"][2]["actions"][0]["id"], "sessions");
        assert!(view["items"][0]["subtitle"]
            .as_str()
            .unwrap()
            .contains("This device"));
        assert!(view["items"][2]["subtitle"]
            .as_str()
            .unwrap()
            .contains("Revoked"));
        assert_eq!(
            encryption(None)["actions"][0]["id"],
            "enable-encryption-form"
        );
        assert_eq!(
            encryption(Some("key"))["actions"][0]["id"],
            "export-key-file"
        );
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
