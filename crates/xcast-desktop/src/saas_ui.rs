use serde_json::{json, Value};

pub fn offline(title: &str, error: &str) -> Value {
    json!({"kind":"detail", "markdown": crate::i18n::text(&format!("## {title}\n\n{error}\n\nLocal XCast features remain available without an account."))})
}

pub fn account(value: Value) -> Value {
    json!({"kind":"detail", "xcastSaas":"account",
        "markdown":crate::i18n::text("## Account\n\nManage your sign-in and connected devices.\n\nLocal features work without an account."),
        "metadata":[{"title":crate::i18n::text("Email"),"text":value["email"].as_str().unwrap_or("—")},
            {"title":crate::i18n::text("Status"),"text":crate::i18n::text("Signed in")}],
        "actions":[{"id":"sessions","title":crate::i18n::text("Device Sessions")},{"id":"account-2fa","title":crate::i18n::text("Two-Factor Auth (2FA)")},{"id":"logout","title":crate::i18n::text("Log out")}]})
}

pub fn account_login() -> Value {
    json!({"kind":"form","xcastSaas":"account","fields":[
      {"id":"email","kind":"textfield","title":crate::i18n::text("Email"),"value":""},
      {"id":"password","kind":"password","title":crate::i18n::text("Password"),"value":""},
      {"id":"totp","kind":"textfield","title":crate::i18n::text("2FA Code (optional)"),"value":""}],
      "actions":[{"id":"login","title":crate::i18n::text("Log in")},{"id":"register","title":crate::i18n::text("Register")},{"id":"forgot","title":crate::i18n::text("Forgot password")},{"id":"verify","title":crate::i18n::text("Verify email")},{"id":"reset","title":crate::i18n::text("Reset password")},{"id":"sso-login","title":crate::i18n::text("Sign in with SSO (OIDC)")},{"id":"saml-login","title":crate::i18n::text("Sign in with SSO (SAML)")}]})
}

pub fn account_sso_login() -> Value {
    json!({"kind":"form","xcastSaas":"account-sso","fields":[
      {"id":"team_id","kind":"textfield","title":crate::i18n::text("Team ID (UUID)"),"value":"","placeholder":"00000000-0000-0000-0000-000000000000"},
      {"kind":"description","title":crate::i18n::text("Browser PKCE SSO"),"text":crate::i18n::text("Opens your organization's OIDC identity provider in the browser using PKCE (S256) and completes sign-in automatically on callback.")}],
      "actions":[{"id":"sso-login-submit","title":crate::i18n::text("Continue in Browser")},{"id":"back-login","title":crate::i18n::text("Back to Login")}]})
}

pub fn account_saml_login() -> Value {
    json!({"kind":"form","xcastSaas":"account-saml","fields":[
      {"id":"team_id","kind":"textfield","title":crate::i18n::text("Team ID (UUID)"),"value":"","placeholder":"00000000-0000-0000-0000-000000000000"},
      {"kind":"description","title":crate::i18n::text("Browser SAML 2.0 SSO"),"text":crate::i18n::text("Opens your organization's SAML 2.0 identity provider in the browser with a signed-response SP AuthnRequest and completes sign-in automatically.")}],
      "actions":[{"id":"saml-login-submit","title":crate::i18n::text("Continue in Browser")},{"id":"back-login","title":crate::i18n::text("Back to Login")}]})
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
            "actions":[
                {"id":format!("billing:{id}"),"title":crate::i18n::text("Billing & entitlements")},
                {"id":format!("members:{id}"),"title":crate::i18n::text("Members")},
                {"id":format!("shared:{id}"),"title":crate::i18n::text("Shared Items")},
                {"id":format!("team-assets:{id}"),"title":crate::i18n::text("Shared AI & Extensions")},
                {"id":format!("invitations:{id}"),"title":crate::i18n::text("Invitations")},
                {"id":format!("enterprise-policy:{id}"),"title":crate::i18n::text("Enterprise Policy & Audit")},
                {"id":format!("audit-logs:{id}"),"title":crate::i18n::text("Audit Log")},
                {"id":"accept-invite-form","title":crate::i18n::text("Accept Team Invitation…")},
                {"id":"create-team","title":crate::i18n::text("Create team")}
            ]})
        })
        .collect::<Vec<_>>();
    json!({"kind":"list", "xcastSaas":"teams", "items":items, "empty":crate::i18n::text("No teams found"),
      "actions":[{"id":"create-team","title":crate::i18n::text("Create team")},{"id":"accept-invite-form","title":crate::i18n::text("Accept Team Invitation…")}]})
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

pub fn format_cents(cents: i64) -> String {
    let abs = cents.unsigned_abs();
    let prefix = if cents < 0 { "-" } else { "" };
    format!("{prefix}${}.{:02}", abs / 100, abs % 100)
}

pub fn parse_usd_to_cents_opt(raw: &str) -> Result<Option<i64>, &'static str> {
    let trimmed = raw.trim().trim_start_matches('$').trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let (dollars_str, cents_str) = match trimmed.split_once('.') {
        Some((d, c)) => (d, c),
        None => (trimmed, "00"),
    };
    if dollars_str.is_empty()
        || !dollars_str.bytes().all(|b| b.is_ascii_digit())
        || cents_str.is_empty()
        || cents_str.len() > 2
        || !cents_str.bytes().all(|b| b.is_ascii_digit())
    {
        return Err("Enter a non-negative USD amount like 25 or 12.50, or leave blank to clear");
    }
    let dollars: i64 = dollars_str.parse().map_err(|_| "Amount too large")?;
    let cents_part: i64 = if cents_str.len() == 1 {
        cents_str.parse::<i64>().unwrap_or(0) * 10
    } else {
        cents_str.parse().map_err(|_| "Invalid cents")?
    };
    let total = dollars
        .checked_mul(100)
        .and_then(|v| v.checked_add(cents_part))
        .ok_or("Amount too large")?;
    if total > 10_000_000 {
        return Err("Spending limit cannot exceed $100000.00");
    }
    Ok(Some(total))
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
    if let Some(credits) = value["credits"]["balanceCents"].as_i64() {
        metadata.push(json!({"title":crate::i18n::text("AI credits"),"text":format_cents(credits)}));
    }
    if let Some(spend) = value["usage"]["aiSpendCents"].as_i64() {
        metadata.push(json!({"title":crate::i18n::text("Monthly AI spend"),"text":format_cents(spend)}));
    }
    if value["limits"].as_object().is_some_and(|m| m.contains_key("aiSpendingLimitCents")) {
        let cap_text = value["limits"]["aiSpendingLimitCents"]
            .as_i64()
            .map(format_cents)
            .unwrap_or_else(|| crate::i18n::text("None (quota & prepaid credits only)"));
        metadata.push(json!({"title":crate::i18n::text("AI spending limit"),"text":cap_text}));
    }
    json!({"kind":"detail", "xcastSaas":"billing", "xcastTeam":team,
        "markdown":crate::i18n::text("## Team billing\n\nReview your plan, AI credits, spending limit and monthly usage.\n\nUse Actions to upgrade, adjust the AI spending cap, or view the credit ledger."),
        "metadata":metadata,
        "actions":[
            {"id":"checkout","title":crate::i18n::text("Upgrade / checkout")},
            {"id":"portal","title":crate::i18n::text("Open billing portal")},
            {"id":"set-spending-limit","title":crate::i18n::text("Set AI spending limit…")},
            {"id":"ai-ledger","title":crate::i18n::text("View AI credit ledger")}
        ]})
}

pub fn spending_limit_form(team: &str, current_cents: Option<i64>) -> Value {
    let initial = current_cents
        .map(|c| format!("{}.{:02}", c / 100, c % 100))
        .unwrap_or_default();
    json!({
        "kind": "form",
        "xcastSaas": "spending-limit",
        "xcastTeam": team,
        "fields": [
            {"id": "limit_usd", "kind": "textfield", "title": crate::i18n::text("Monthly AI spending limit (USD)"), "value": initial, "placeholder": "25.00"},
            {"kind": "description", "title": crate::i18n::text("Cap policy"), "text": crate::i18n::text("Leave blank to block overage beyond included requests and prepaid credits. Requires team owner or admin role.")}
        ],
        "actions": [
            {"id": "save-spending-limit", "title": crate::i18n::text("Save spending limit")},
            {"id": format!("billing:{team}"), "title": crate::i18n::text("Back to billing")}
        ]
    })
}

pub fn ai_ledger(team: &str, value: &Value) -> Value {
    let items: Vec<Value> = value["entries"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|entry| {
            let delta = entry["deltaCents"].as_i64().unwrap_or(0);
            let kind = entry["kind"].as_str().unwrap_or("entry");
            let note = entry["note"].as_str().unwrap_or("");
            let created = entry["createdAt"].as_str().unwrap_or("");
            json!({
                "title": format!("{} · {}", format_cents(delta), crate::i18n::text(kind)),
                "subtitle": if note.is_empty() { created.to_owned() } else { format!("{note} · {created}") },
                "actions": [{"id": format!("billing:{team}"), "title": crate::i18n::text("Back to billing")}]
            })
        })
        .collect();
    json!({
        "kind": "list",
        "xcastSaas": "ai-ledger",
        "xcastTeam": team,
        "items": items,
        "empty": crate::i18n::text("No AI credit ledger entries yet"),
        "actions": [{"id": format!("billing:{team}"), "title": crate::i18n::text("Back to billing")}]
    })
}

pub fn members(team: &str, value: &Value) -> Value {
    let items = value.as_array().into_iter().flatten().map(|m| {
        let id = m["account_id"].as_str().unwrap_or_default();
        let role = m["role"].as_str().unwrap_or("member");
        let mut actions = vec![
            json!({"id":format!("remove:{id}"),"title":crate::i18n::text("Remove")}),
            json!({"id":format!("role-admin:{id}"),"title":crate::i18n::text("Make admin")}),
            json!({"id":format!("role-member:{id}"),"title":crate::i18n::text("Make member")}),
        ];
        if role != "owner" {
            actions.push(json!({"id":format!("transfer-owner:{id}"),"title":crate::i18n::text("Transfer ownership")}));
        }
        actions.push(json!({"id":"add-member","title":crate::i18n::text("Add member")}));
        actions.push(json!({"id":format!("invitations:{team}"),"title":crate::i18n::text("Invitations")}));
        json!({"title":m["email"].as_str().unwrap_or("member"),"subtitle":crate::i18n::text(role),"actions":actions})
    }).collect::<Vec<_>>();
    json!({"kind":"list","xcastSaas":"members","xcastTeam":team,"items":items,"actions":[{"id":"add-member","title":crate::i18n::text("Add member")},{"id":format!("invitations:{team}"),"title":crate::i18n::text("Invitations")}]})
}

pub fn team_assets(team: &str, value: &Value) -> Value {
    let items = value
        .as_array()
        .into_iter()
        .flatten()
        .map(|asset| {
            let id = asset["id"].as_str().unwrap_or_default();
            let kind = asset["kind"].as_str().unwrap_or_default();
            let title = asset["title"].as_str().unwrap_or("Untitled asset");
            let updated = asset["updated_at"].as_str().unwrap_or_default();
            let kind_label = match kind {
                "ai_command" => "AI Command",
                "ai_agent" => "AI Agent",
                "dictation_style" => "Dictation Style",
                "private_extension" => "Private Extension",
                _ => "Shared Asset",
            };
            json!({
                "title": title,
                "subtitle": format!("{} · {}", crate::i18n::text(kind_label), updated),
                "actions": [
                    {"id": format!("import-asset:{id}"), "title": crate::i18n::text("Import / Apply Locally")},
                    {"id": "publish-asset-form", "title": crate::i18n::text("Publish Team AI / Extension…")},
                    {"id": format!("remove-asset:{id}"), "title": crate::i18n::text("Remove shared asset")},
                    {"id": format!("team-assets:{team}"), "title": crate::i18n::text("Refresh team assets")}
                ]
            })
        })
        .collect::<Vec<_>>();
    json!({
        "kind": "list",
        "xcastSaas": "team-assets",
        "xcastTeam": team,
        "items": items,
        "empty": crate::i18n::text("No shared AI commands, agents, dictation styles, or private extensions yet."),
        "actions": [
            {"id": "publish-asset-form", "title": crate::i18n::text("Publish Team AI / Extension…")},
            {"id": format!("team-assets:{team}"), "title": crate::i18n::text("Refresh team assets")}
        ]
    })
}

pub fn publish_asset_form(
    team: &str,
    ai_commands: &[xcast_core::ai_commands::AiCommand],
    ai_agents: &[xcast_core::ai_workspace::AiAgent],
) -> Value {
    let mut source_options = Vec::new();
    for cmd in ai_commands.iter().filter(|c| !c.builtin) {
        source_options.push(json!({
            "title": format!("{} · {}", cmd.title, crate::i18n::text("AI Command")),
            "value": format!("ai_command:{}", cmd.id)
        }));
    }
    for agent in ai_agents.iter().filter(|a| !a.builtin) {
        source_options.push(json!({
            "title": format!("{} · {}", agent.name, crate::i18n::text("AI Agent")),
            "value": format!("ai_agent:{}", agent.id)
        }));
    }
    for style in xcast_core::dictation::DictationStyle::ALL {
        source_options.push(json!({
            "title": format!("{} · {}", style.label(), crate::i18n::text("Dictation Style")),
            "value": format!("dictation_style:{}", style.id())
        }));
    }
    let first = source_options
        .first()
        .and_then(|v| v["value"].as_str())
        .unwrap_or("")
        .to_owned();
    json!({
        "kind": "form",
        "xcastSaas": "publish-asset",
        "xcastTeam": team,
        "fields": [
            {"id": "source", "kind": "dropdown", "title": crate::i18n::text("Asset to publish with team"), "value": first, "options": source_options},
            {"kind": "description", "title": crate::i18n::text("Secret boundary"), "text": crate::i18n::text("Only command prompts, agent instructions without credentials, and dictation style definitions are shared. API keys and MCP OAuth tokens are never uploaded.")}
        ],
        "actions": [
            {"id": "publish-asset", "title": crate::i18n::text("Publish to team")},
            {"id": format!("team-assets:{team}"), "title": crate::i18n::text("Back to shared AI & extensions")}
        ]
    })
}

pub fn invitations(team: &str, value: &Value) -> Value {
    let items = value
        .as_array()
        .into_iter()
        .flatten()
        .map(|inv| {
            let id = inv["id"].as_str().unwrap_or_default();
            let email = inv["email"].as_str().unwrap_or("unknown");
            let role = inv["role"].as_str().unwrap_or("member");
            let expires = inv["expires_at"].as_str().unwrap_or("");
            json!({
                "title": email,
                "subtitle": format!("{} · Expires {}", crate::i18n::text(role), expires),
                "actions": [
                    {"id": format!("revoke-invite:{id}"), "title": crate::i18n::text("Revoke invitation")},
                    {"id": "invite-member-form", "title": crate::i18n::text("Invite team member…")},
                    {"id": format!("invitations:{team}"), "title": crate::i18n::text("Refresh invitations")}
                ]
            })
        })
        .collect::<Vec<_>>();
    json!({
        "kind": "list",
        "xcastSaas": "invitations",
        "xcastTeam": team,
        "items": items,
        "empty": crate::i18n::text("No pending invitations."),
        "actions": [
            {"id": "invite-member-form", "title": crate::i18n::text("Invite team member…")},
            {"id": format!("invitations:{team}"), "title": crate::i18n::text("Refresh invitations")}
        ]
    })
}

pub fn invite_member_form(team: &str) -> Value {
    json!({
        "kind": "form",
        "xcastSaas": "invite-member",
        "xcastTeam": team,
        "fields": [
            {"id": "email", "kind": "textfield", "title": crate::i18n::text("Email"), "value": ""},
            {"id": "role", "kind": "dropdown", "title": crate::i18n::text("Role"), "value": "member", "options": [
                {"title": crate::i18n::text("member"), "value": "member"},
                {"title": crate::i18n::text("admin"), "value": "admin"}
            ]}
        ],
        "actions": [
            {"id": "send-invite", "title": crate::i18n::text("Create invitation")},
            {"id": format!("invitations:{team}"), "title": crate::i18n::text("Back to invitations")}
        ]
    })
}

pub fn accept_invitation_form() -> Value {
    json!({
        "kind": "form",
        "xcastSaas": "accept-invite",
        "fields": [
            {"id": "token", "kind": "password", "title": crate::i18n::text("Invitation token"), "value": ""}
        ],
        "actions": [
            {"id": "accept-invite", "title": crate::i18n::text("Accept invitation")},
            {"id": "back-teams", "title": crate::i18n::text("Cancel")}
        ]
    })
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
    actions.push(json!({"id":"sync-categories","title":crate::i18n::text("Sync Categories…")}));
    actions.push(json!({"id":"encryption-settings","title":crate::i18n::text("Encryption Settings")}));
    actions.push(json!({"id":"reset-sync-binding","title":crate::i18n::text("Reset Local Sync Binding")}));
    json!({"kind":"detail", "xcastSaas":"sync", "markdown":crate::i18n::text(&format!(
        "## Private Sync\n\nBackground sync: **{}**\n\n{}\n\nEnabling uploads your Quicklinks, Snippets, Notes, favorites and aliases to the configured server and checks every minute while XCast is open. Optional opt-in categories in **Sync Categories…** add AI commands, agents, projects, chats, sanitized MCP configs (without secrets), custom themes, window layouts, dictation styles, and note attachments (up to 5 MiB).\n\nShortcuts, usage counts, API keys, MCP OAuth tokens, clipboard history, and local scripts stay on this Mac. Uses your signed-in Keychain session. Local features work without an account.",
        crate::i18n::text(if enabled { "Enabled" } else { "Disabled" }), crate::i18n::text(status))), "actions":actions})
}

pub fn sync_categories(settings: &xcast_core::SyncCategorySettings) -> Value {
    let mut items: Vec<Value> = xcast_core::SyncCategory::ALL
        .into_iter()
        .map(|cat| {
            let on = settings.is_enabled(cat);
            let badge = crate::i18n::text(if on { "Enabled" } else { "Disabled" });
            json!({
                "title": format!("{} · {}", crate::i18n::text(cat.label()), badge),
                "subtitle": crate::i18n::text(cat.description()),
                "actions": [
                    {"id": format!("toggle-sync-cat:{}", cat.collection_name()), "title": crate::i18n::text(if on { "Disable Category" } else { "Enable Category" })},
                    {"id": "sync-now", "title": crate::i18n::text("Sync Now")},
                    {"id": "reset-sync-cats", "title": crate::i18n::text("Reset to Default Categories")},
                    {"id": "back-sync", "title": crate::i18n::text("Back to Private Sync")}
                ]
            })
        })
        .collect();
    for (title, detail) in xcast_core::sync_config::DEVICE_LOCAL_EXCLUSIONS {
        items.push(json!({
            "title": format!("{} · {}", crate::i18n::text(title), crate::i18n::text("Always Device-Local")),
            "subtitle": crate::i18n::text(detail),
            "actions": [
                {"id": "back-sync", "title": crate::i18n::text("Back to Private Sync")}
            ]
        }));
    }
    json!({
        "kind": "list",
        "xcastSaas": "sync-categories",
        "items": items,
        "actions": [
            {"id": "reset-sync-cats", "title": crate::i18n::text("Reset to Default Categories")},
            {"id": "back-sync", "title": crate::i18n::text("Back to Private Sync")}
        ]
    })
}

pub fn encryption(key_id: Option<&str>) -> Value {
    json!({"kind":"detail","xcastSaas":"encryption","markdown":crate::i18n::text(&format!(
        "## Private Sync Encryption\n\n{}\n\nE2EE encrypts synced categories and their item IDs before upload. Enabling atomically upgrades all enabled server records and rejects older plaintext clients. Rotating your recovery key atomically re-encrypts all server records under a new Keychain key.\n\nKeys stay in Keychain. Use Export Recovery Key… to save a private backup file; import it on each new device. Losing every copy makes synced data unrecoverable until you wipe remote sync data and start fresh.\n\nLocal SQLite, team sharing and AI are outside E2EE. The server still sees account, collection, ciphertext size, timing and deletion status.",
        key_id.map(|id| crate::i18n::text(&format!("Locally verified key ID: `{id}`. Sync Now checks current server configuration."))).unwrap_or_else(|| crate::i18n::text("No key verified in this local database. Sync Now discovers encryption enabled on another device.")))),
        "actions":if key_id.is_some() {json!([
            {"id":"export-key-file","title":crate::i18n::text("Export Recovery Key…")},
            {"id":"import-key-form","title":crate::i18n::text("Import Recovery Key…")},
            {"id":"rotate-key-form","title":crate::i18n::text("Rotate Recovery Key…")},
            {"id":"wipe-sync-form","title":crate::i18n::text("Wipe Cloud Sync Data…")},
            {"id":"back-sync","title":crate::i18n::text("Back to Private Sync")}
        ])}
        else {json!([
            {"id":"enable-encryption-form","title":crate::i18n::text("Enable E2EE…")},
            {"id":"import-key-form","title":crate::i18n::text("Import Recovery Key…")},
            {"id":"wipe-sync-form","title":crate::i18n::text("Wipe Cloud Sync Data…")},
            {"id":"back-sync","title":crate::i18n::text("Back to Private Sync")}
        ])}})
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

pub fn totp_setup_view(setup: Option<&Value>) -> Value {
    if let Some(setup) = setup {
        let secret = setup["secret"].as_str().unwrap_or("");
        let uri = setup["otpauth_url"].as_str().unwrap_or("");
        let recovery = setup["recovery_codes"]
            .as_array()
            .map(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .unwrap_or_default();
        return json!({
            "kind": "form",
            "xcastSaas": "account-2fa",
            "fields": [
                {
                    "id": "info",
                    "kind": "description",
                    "title": crate::i18n::text("Authenticator Setup"),
                    "text": format!("Secret: {secret}\nURI: {uri}\nRecovery codes (save offline): {recovery}")
                },
                {
                    "id": "code",
                    "kind": "textfield",
                    "title": crate::i18n::text("Authenticator 6-digit code"),
                    "value": ""
                }
            ],
            "actions": [
                {"id": "totp-confirm", "title": crate::i18n::text("Confirm 2FA")},
                {"id": "totp-disable", "title": crate::i18n::text("Disable 2FA")},
                {"id": "back-account", "title": crate::i18n::text("Back to Account")}
            ]
        });
    }
    json!({
        "kind": "form",
        "xcastSaas": "account-2fa",
        "fields": [
            {
                "id": "info",
                "kind": "description",
                "title": crate::i18n::text("Two-Factor Authentication"),
                "text": crate::i18n::text("Protect your account with RFC 6238 TOTP 2FA and single-use recovery codes. Organizations with require_2fa enforce 2FA on login.")
            },
            {
                "id": "code",
                "kind": "textfield",
                "title": crate::i18n::text("Current 2FA or recovery code (to disable)"),
                "value": ""
            }
        ],
        "actions": [
            {"id": "totp-start", "title": crate::i18n::text("Generate 2FA Secret")},
            {"id": "totp-disable", "title": crate::i18n::text("Disable 2FA")},
            {"id": "back-account", "title": crate::i18n::text("Back to Account")}
        ]
    })
}

fn policy_flag(enabled: bool) -> String {
    if enabled {
        crate::i18n::text("Enabled")
    } else {
        crate::i18n::text("Disabled")
    }
}

fn policy_metadata(p: &xcast_core::enterprise_policy::EnterprisePolicy) -> Vec<Value> {
    vec![
        json!({"title": crate::i18n::text("Require 2FA"), "text": policy_flag(p.require_2fa)}),
        json!({"title": crate::i18n::text("Require SSO"), "text": policy_flag(p.require_sso)}),
        json!({"title": crate::i18n::text("Cloud Sync"), "text": policy_flag(p.sync_allowed)}),
        json!({"title": crate::i18n::text("Require E2EE"), "text": policy_flag(p.sync_require_e2ee)}),
        json!({"title": crate::i18n::text("AI Allowed"), "text": policy_flag(p.ai_allowed)}),
        json!({"title": crate::i18n::text("Block Unlisted Extensions"), "text": policy_flag(p.block_unlisted_extensions)}),
    ]
}

pub fn enterprise_policy(team: &str, value: &Value) -> Value {
    let p: xcast_core::enterprise_policy::EnterprisePolicy =
        serde_json::from_value(value["policy"].clone()).unwrap_or_default();
    let version = value["version"].as_i64().unwrap_or(0);
    let markdown = format!(
        "## {}\n\nPolicy v{version} · Retention: {}d · Max Stale: {}h\nIP Allowlist CIDRs: {} · Allowed Extensions: {} · Allowed AI Models: {}\n\nConfigure SSO, Verified Domains, SCIM 2.0 Tokens, and JSON Policy via the server API (`/v1/teams/{team}/sso`, `/domains`, `/scim-tokens`, `/policy`).",
        crate::i18n::text("Enterprise Policy & Audit"),
        p.audit_retention_days,
        p.policy_max_stale_hours,
        p.ip_allowlist.len(),
        p.allowed_extensions.len(),
        p.allowed_ai_models.len(),
    );
    json!({
        "kind": "detail",
        "xcastSaas": "enterprise-policy",
        "xcastTeam": team,
        "markdown": markdown,
        "metadata": policy_metadata(&p),
        "actions": [
            {"id": format!("enterprise-policy:{team}"), "title": crate::i18n::text("Refresh Policy")},
            {"id": format!("audit-logs:{team}"), "title": crate::i18n::text("Audit Log")},
            {"id": "back-teams", "title": crate::i18n::text("Back to Teams")}
        ]
    })
}

pub fn audit_logs(team: &str, value: &Value) -> Value {
    let items = value["entries"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|entry| {
            let action = entry["action"].as_str().unwrap_or("event");
            let outcome = entry["outcome"].as_str().unwrap_or("unknown");
            let actor_kind = entry["actor_kind"].as_str().unwrap_or("system");
            let target = entry["target"].as_str().unwrap_or("—");
            let created = entry["created_at"].as_str().unwrap_or("");
            let hash = entry["entry_hash"].as_str().unwrap_or("");
            let short_hash: String = hash.chars().take(12).collect();
            json!({
                "title": format!("{action} · {outcome}"),
                "subtitle": format!("{actor_kind} → {target}"),
                "detail": format!("{created} · sha256:{short_hash}"),
                "actions": [
                    {"id": format!("audit-logs:{team}"), "title": crate::i18n::text("Refresh Audit Log")},
                    {"id": format!("enterprise-policy:{team}"), "title": crate::i18n::text("Enterprise Policy & Audit")},
                    {"id": "back-teams", "title": crate::i18n::text("Back to Teams")}
                ]
            })
        })
        .collect::<Vec<_>>();
    json!({
        "kind": "list",
        "xcastSaas": "audit-logs",
        "xcastTeam": team,
        "items": items,
        "empty": crate::i18n::text("No audit events recorded"),
        "actions": [
            {"id": format!("audit-logs:{team}"), "title": crate::i18n::text("Refresh Audit Log")},
            {"id": format!("enterprise-policy:{team}"), "title": crate::i18n::text("Enterprise Policy & Audit")},
            {"id": "back-teams", "title": crate::i18n::text("Back to Teams")}
        ]
    })
}

pub fn local_managed_policy(
    envelope: Option<&xcast_core::enterprise_policy::ManagedPolicyEnvelope>,
) -> Value {
    let Some(env) = envelope else {
        return json!({
            "kind": "detail",
            "xcastSaas": "local-managed-policy",
            "markdown": crate::i18n::text("## Enterprise Policy\n\nNo local MDM profile or organization policy cache is active on this device.\n\nAll local XCast utilities and BYOK AI features operate unrestricted without an account."),
            "metadata": [
                {"title": crate::i18n::text("Status"), "text": crate::i18n::text("Unmanaged (Personal)")}
            ],
            "actions": [
                {"id": "sync-effective-policy", "title": crate::i18n::text("Refresh Organization Policy")}
            ]
        });
    };
    let stale = env.is_stale(xcast_core::enterprise_policy::unix_now());
    let source = match env.source {
        xcast_core::enterprise_policy::PolicySource::Mdm => crate::i18n::text("MDM Profile"),
        xcast_core::enterprise_policy::PolicySource::ServerCache => {
            crate::i18n::text("Organization Server Cache")
        }
    };
    let p = &env.policy;
    let mut metadata = vec![json!({"title": crate::i18n::text("Source"), "text": source})];
    metadata.extend(policy_metadata(p));
    json!({
        "kind": "detail",
        "xcastSaas": "local-managed-policy",
        "markdown": format!(
            "## {}\n\nOrg: `{}` · IP CIDRs: {} · Cache Stale: {}",
            crate::i18n::text("Enterprise Policy"),
            p.org_id,
            p.ip_allowlist.len(),
            stale
        ),
        "metadata": metadata,
        "actions": [
            {"id": "sync-effective-policy", "title": crate::i18n::text("Refresh Organization Policy")}
        ]
    })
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
        assert_eq!(running["actions"].as_array().unwrap().len(), 4);
        assert_eq!(running["actions"][0]["id"], "disable-sync");
        assert_eq!(running["actions"][1]["id"], "sync-categories");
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
        assert!(teams["items"][0]["actions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|action| action["id"] == "sync-shared"));
        assert!(sharing_teams(&json!([]))["actions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|action| action["id"] == "sync-shared"));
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

    #[test]
    fn billing_credits_spend_limit_form_and_ledger_work() {
        assert_eq!(parse_usd_to_cents_opt("").unwrap(), None);
        assert_eq!(parse_usd_to_cents_opt(" 25 ").unwrap(), Some(2500));
        assert_eq!(parse_usd_to_cents_opt("$12.50").unwrap(), Some(1250));
        assert!(parse_usd_to_cents_opt("-5").is_err());
        assert!(parse_usd_to_cents_opt("12.345").is_err());

        let view = billing(
            "t1",
            &json!({
                "plan": "pro",
                "status": "active",
                "usage": {"aiRequests": 1001, "aiSpendCents": 150},
                "limits": {"aiRequestsPerMonth": 1000, "aiSpendingLimitCents": 2500},
                "credits": {"balanceCents": 500}
            }),
        );
        let meta = view["metadata"].as_array().unwrap();
        assert_eq!(meta.len(), 6);
        assert_eq!(meta[3]["text"], "$5.00");
        assert_eq!(meta[4]["text"], "$1.50");
        assert_eq!(meta[5]["text"], "$25.00");

        let form = spending_limit_form("t1", Some(2500));
        assert_eq!(form["fields"][0]["value"], "25.00");

        let ledger = ai_ledger(
            "t1",
            &json!({"entries": [{"deltaCents": -5, "kind": "usage", "note": "chat", "createdAt": "now"}]}),
        );
        assert_eq!(ledger["items"][0]["title"], "-$0.05 · usage");
    }

    #[test]
    fn sync_categories_and_rotation_and_team_assets_views_are_well_formed() {
        let settings = xcast_core::SyncCategorySettings::default();
        let cat_view = sync_categories(&settings);
        assert_eq!(
            cat_view["items"].as_array().unwrap().len(),
            xcast_core::SyncCategory::ALL.len()
                + xcast_core::sync_config::DEVICE_LOCAL_EXCLUSIONS.len()
        );
        let enc = encryption(Some("abc"));
        assert!(enc["actions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a["id"] == "rotate-key-form"));
        assert!(enc["actions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a["id"] == "wipe-sync-form"));
        let assets = team_assets(
            "t1",
            &json!([{"id":"a1","kind":"ai_agent","title":"Reviewer","updated_at":"now"}]),
        );
        assert_eq!(assets["items"][0]["actions"][0]["id"], "import-asset:a1");
        let invites = invitations(
            "t1",
            &json!([{"id":"i1","email":"bob@example.com","role":"member","expires_at":"later"}]),
        );
        assert_eq!(invites["items"][0]["actions"][0]["id"], "revoke-invite:i1");
    }

    #[test]
    fn r12_enterprise_views_preserve_sharing_index_and_render_safely() {
        let acc = account(json!({"email":"sec@corp.example"}));
        assert!(acc["actions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a["id"] == "account-2fa"));
        let login = account_login();
        assert_eq!(login["fields"][2]["id"], "totp");
        assert_eq!(login["actions"][0]["id"], "login");
        assert_eq!(login["actions"][1]["id"], "register");
        assert_eq!(login["actions"][5]["id"], "sso-login");
        assert_eq!(login["actions"][6]["id"], "saml-login");
        let sso = account_sso_login();
        assert_eq!(sso["xcastSaas"], "account-sso");
        assert_eq!(sso["fields"][0]["id"], "team_id");
        assert_eq!(sso["actions"][0]["id"], "sso-login-submit");
        assert_eq!(sso["actions"][1]["id"], "back-login");
        let saml = account_saml_login();
        assert_eq!(saml["xcastSaas"], "account-saml");
        assert_eq!(saml["fields"][0]["id"], "team_id");
        assert_eq!(saml["actions"][0]["id"], "saml-login-submit");
        assert_eq!(saml["actions"][1]["id"], "back-login");

        let team_val = json!([{"id":"t1","name":"Corp","role":"security_admin"}]);
        let tview = teams(&team_val);
        assert_eq!(tview["items"][0]["actions"][2]["id"], "shared:t1");
        let sharing = sharing_teams(&team_val);
        assert_eq!(sharing["items"][0]["actions"][0]["id"], "shared:t1");

        let totp_init = totp_setup_view(None);
        assert_eq!(totp_init["actions"][0]["id"], "totp-start");
        let totp_qr = totp_setup_view(Some(&json!({
            "secret": "JBSWY3DPEHPK3PXP",
            "otpauth_url": "otpauth://totp/XCast:a@b.c?secret=JBSWY3DPEHPK3PXP",
            "recovery_codes": ["1111", "2222"]
        })));
        assert_eq!(totp_qr["actions"][0]["id"], "totp-confirm");
        assert!(totp_qr["fields"][0]["text"]
            .as_str()
            .unwrap()
            .contains("JBSWY3DPEHPK3PXP"));

        let pol = enterprise_policy(
            "t1",
            &json!({"version": 3, "policy": {"require_2fa": true, "ai_allowed": false}}),
        );
        assert_eq!(pol["xcastSaas"], "enterprise-policy");
        assert_eq!(pol["metadata"][0]["text"], "Enabled");
        assert_eq!(pol["metadata"][4]["text"], "Disabled");

        let audit = audit_logs(
            "t1",
            &json!({"entries": [{"action":"policy.update","outcome":"success","actor_kind":"user","target":"t1","created_at":"2026-12-02T00:00:00Z","entry_hash":"0123456789abcdef"}]}),
        );
        assert_eq!(audit["items"][0]["title"], "policy.update · success");

        let unmanaged = local_managed_policy(None);
        assert_eq!(unmanaged["metadata"][0]["text"], "Unmanaged (Personal)");
        let env = xcast_core::enterprise_policy::ManagedPolicyEnvelope {
            source: xcast_core::enterprise_policy::PolicySource::Mdm,
            policy: xcast_core::enterprise_policy::EnterprisePolicy {
                org_id: "acme".into(),
                sync_require_e2ee: true,
                ..Default::default()
            },
            fetched_at_unix: 0,
        };
        let managed = local_managed_policy(Some(&env));
        assert_eq!(managed["metadata"][0]["text"], "MDM Profile");
        assert_eq!(managed["metadata"][4]["text"], "Enabled");
    }
}
