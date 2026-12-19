use serde_json::{json, Value};
use std::collections::{hash_map::DefaultHasher, VecDeque};
use std::hash::{Hash, Hasher};
use std::sync::{Mutex, OnceLock};

const SAAS_FILTER_CACHE_CAPACITY: usize = 8;

struct SaasFilterCacheEntry {
    source_fp: u64,
    haystacks: Vec<String>,
    last_query: String,
    last_matched: Vec<usize>,
    last_visible_fp: u64,
}

fn saas_filter_cache() -> &'static Mutex<VecDeque<SaasFilterCacheEntry>> {
    static CACHE: OnceLock<Mutex<VecDeque<SaasFilterCacheEntry>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(VecDeque::with_capacity(SAAS_FILTER_CACHE_CAPACITY)))
}

#[cfg(test)]
thread_local! {
    static SAAS_FILTER_REBUILDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn hash_json_value<H: Hasher>(value: &Value, hasher: &mut H) {
    match value {
        Value::Null => 0u8.hash(hasher),
        Value::Bool(b) => {
            1u8.hash(hasher);
            b.hash(hasher);
        }
        Value::Number(n) => {
            2u8.hash(hasher);
            if let Some(i) = n.as_i64() {
                0u8.hash(hasher);
                i.hash(hasher);
            } else if let Some(u) = n.as_u64() {
                1u8.hash(hasher);
                u.hash(hasher);
            } else if let Some(f) = n.as_f64() {
                2u8.hash(hasher);
                f.to_bits().hash(hasher);
            }
        }
        Value::String(s) => {
            3u8.hash(hasher);
            s.hash(hasher);
        }
        Value::Array(items) => {
            4u8.hash(hasher);
            items.len().hash(hasher);
            for item in items {
                hash_json_value(item, hasher);
            }
        }
        Value::Object(map) => {
            5u8.hash(hasher);
            map.len().hash(hasher);
            for (k, v) in map {
                k.hash(hasher);
                hash_json_value(v, hasher);
            }
        }
    }
}

fn hash_saas_items(items: &[Value]) -> u64 {
    let mut hasher = DefaultHasher::new();
    items.len().hash(&mut hasher);
    for item in items {
        hash_json_value(item, &mut hasher);
    }
    hasher.finish()
}

fn build_saas_haystacks(items: &[Value]) -> Vec<String> {
    items
        .iter()
        .map(|item| {
            let title = item["title"].as_str().unwrap_or_default();
            let subtitle = item["subtitle"].as_str().unwrap_or_default();
            let mut combined = String::with_capacity(title.len() + subtitle.len() + 16);
            combined.push_str(title);
            combined.push(' ');
            combined.push_str(subtitle);
            if let Some(keywords) = item["keywords"].as_array() {
                for kw in keywords.iter().filter_map(Value::as_str) {
                    combined.push(' ');
                    combined.push_str(kw);
                }
            }
            combined.to_lowercase()
        })
        .collect()
}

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
    let normalized_query = query.trim().to_lowercase();
    let initialized_now = if !view["allItems"].is_array() {
        view["allItems"] = view["items"].clone();
        true
    } else {
        false
    };
    let Some(all_items) = view["allItems"].as_array() else {
        view["items"] = Value::Array(Vec::new());
        return;
    };
    let source_fp = hash_saas_items(all_items);
    let visible_fp = view["items"]
        .as_array()
        .map(|items| hash_saas_items(items))
        .unwrap_or(0);

    if initialized_now && normalized_query.is_empty() {
        let haystacks = build_saas_haystacks(all_items);
        let matched: Vec<usize> = (0..all_items.len()).collect();
        let mut cache = saas_filter_cache().lock().unwrap();
        if let Some(pos) = cache.iter().position(|e| e.source_fp == source_fp) {
            cache.remove(pos);
        }
        if cache.len() >= SAAS_FILTER_CACHE_CAPACITY {
            cache.pop_back();
        }
        cache.push_front(SaasFilterCacheEntry {
            source_fp,
            haystacks,
            last_query: normalized_query,
            last_matched: matched,
            last_visible_fp: visible_fp,
        });
        return;
    }

    let words: Vec<&str> = normalized_query.split_whitespace().collect();
    let matched_indices = {
        let mut cache = saas_filter_cache().lock().unwrap();
        if let Some(pos) = cache.iter().position(|e| e.source_fp == source_fp) {
            if pos > 0 {
                if let Some(entry) = cache.remove(pos) {
                    cache.push_front(entry);
                }
            }
            let entry = &mut cache[0];
            if entry.last_query == normalized_query && entry.last_visible_fp == visible_fp {
                return;
            }
            let matched: Vec<usize> = if words.is_empty() {
                (0..entry.haystacks.len()).collect()
            } else {
                entry
                    .haystacks
                    .iter()
                    .enumerate()
                    .filter(|(_, hay)| words.iter().all(|word| hay.contains(word)))
                    .map(|(index, _)| index)
                    .collect()
            };
            if matched == entry.last_matched && entry.last_visible_fp == visible_fp {
                entry.last_query = normalized_query;
                return;
            }
            entry.last_query = normalized_query;
            entry.last_matched = matched.clone();
            matched
        } else {
            let haystacks = build_saas_haystacks(all_items);
            let matched: Vec<usize> = if words.is_empty() {
                (0..haystacks.len()).collect()
            } else {
                haystacks
                    .iter()
                    .enumerate()
                    .filter(|(_, hay)| words.iter().all(|word| hay.contains(word)))
                    .map(|(index, _)| index)
                    .collect()
            };
            if cache.len() >= SAAS_FILTER_CACHE_CAPACITY {
                cache.pop_back();
            }
            cache.push_front(SaasFilterCacheEntry {
                source_fp,
                haystacks,
                last_query: normalized_query,
                last_matched: matched.clone(),
                last_visible_fp: 0,
            });
            matched
        }
    };

    #[cfg(test)]
    SAAS_FILTER_REBUILDS.with(|count| count.set(count.get() + 1));

    let filtered: Vec<Value> = matched_indices
        .into_iter()
        .filter_map(|index| all_items.get(index).cloned())
        .collect();
    let new_visible_fp = hash_saas_items(&filtered);
    view["items"] = Value::Array(filtered);
    let mut cache = saas_filter_cache().lock().unwrap();
    if let Some(entry) = cache.iter_mut().find(|e| e.source_fp == source_fp) {
        entry.last_visible_fp = new_visible_fp;
    }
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
        "## {}\n\nPolicy v{version} · Retention: {}d · Max Stale: {}h\nIP Allowlist CIDRs: {} · Allowed Extensions: {} · Allowed AI Models: {}\n\nUse the actions below to edit Policy rules, configure OIDC/SAML SSO, verify domains, issue SCIM 2.0 tokens, or prune audit logs.",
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
            {"id": format!("enterprise-policy-form:{team}"), "title": crate::i18n::text("Edit Policy")},
            {"id": format!("enterprise-sso:{team}"), "title": crate::i18n::text("SSO Settings")},
            {"id": format!("enterprise-domains:{team}"), "title": crate::i18n::text("Verified Domains")},
            {"id": format!("enterprise-scim:{team}"), "title": crate::i18n::text("SCIM Tokens")},
            {"id": format!("audit-logs:{team}"), "title": crate::i18n::text("Audit Log")},
            {"id": format!("audit-prune:{team}"), "title": crate::i18n::text("Prune Expired Audit Logs")},
            {"id": "back-teams", "title": crate::i18n::text("Back to Teams")}
        ]
    })
}

pub fn enterprise_policy_form(team: &str, value: &Value) -> Value {
    let p: xcast_core::enterprise_policy::EnterprisePolicy =
        serde_json::from_value(value["policy"].clone()).unwrap_or_default();
    let bool_field = |id: &str, title: &str, on: bool| {
        json!({
            "id": id,
            "kind": "dropdown",
            "title": crate::i18n::text(title),
            "value": if on { "true" } else { "false" },
            "options": [
                {"value": "true", "title": crate::i18n::text("Enabled")},
                {"value": "false", "title": crate::i18n::text("Disabled")}
            ]
        })
    };
    json!({
        "kind": "form",
        "xcastSaas": "enterprise-policy-form",
        "xcastTeam": team,
        "fields": [
            bool_field("require_sso", "Require SSO", p.require_sso),
            bool_field("require_2fa", "Require 2FA", p.require_2fa),
            bool_field("sync_allowed", "Cloud Sync", p.sync_allowed),
            bool_field("sync_require_e2ee", "Require E2EE", p.sync_require_e2ee),
            bool_field("ai_allowed", "AI Allowed", p.ai_allowed),
            bool_field("block_unlisted_extensions", "Block Unlisted Extensions", p.block_unlisted_extensions),
            {"id": "audit_retention_days", "kind": "textfield", "title": crate::i18n::text("Audit Retention Days"), "value": p.audit_retention_days.to_string()},
            {"id": "policy_max_stale_hours", "kind": "textfield", "title": crate::i18n::text("Max Policy Stale Hours"), "value": p.policy_max_stale_hours.to_string()},
            {"id": "ip_allowlist", "kind": "textfield", "title": crate::i18n::text("IP Allowlist CIDRs (comma-separated)"), "value": p.ip_allowlist.join(", ")},
            {"id": "allowed_extensions", "kind": "textfield", "title": crate::i18n::text("Allowed Extensions (comma-separated)"), "value": p.allowed_extensions.join(", ")},
            {"id": "allowed_ai_models", "kind": "textfield", "title": crate::i18n::text("Allowed AI Models (comma-separated)"), "value": p.allowed_ai_models.join(", ")}
        ],
        "actions": [
            {"id": format!("save-policy:{team}"), "title": crate::i18n::text("Save Policy")},
            {"id": format!("enterprise-policy:{team}"), "title": crate::i18n::text("Back to Policy")}
        ]
    })
}

pub fn enterprise_sso(team: &str, value: &Value) -> Value {
    let configured = value["configured"].as_bool().unwrap_or(false);
    let protocol = value["protocol"].as_str().unwrap_or("none");
    let entity_id = value["entity_id"].as_str().unwrap_or("—");
    let sso_url = value["sso_url"].as_str().unwrap_or("—");
    let sp_entity = value["saml_sp_entity_id"].as_str().unwrap_or("Auto (server origin)");
    let acs_url = value["saml_acs_url"].as_str().unwrap_or("Auto (/v1/sso/{team}/acs)");
    let markdown = if !configured {
        format!("## {}\n\nSSO is not configured for this team.", crate::i18n::text("Organization SSO"))
    } else {
        format!(
            "## {}\n\nProtocol: `{}` · Enforced: {}\nEntity ID / Issuer: `{}`\nSSO URL: `{}`\nSAML XML: {} · SP Entity ID: `{}` · ACS URL: `{}`",
            crate::i18n::text("Organization SSO"),
            protocol,
            policy_flag(value["enforced"].as_bool().unwrap_or(false)),
            entity_id,
            sso_url,
            policy_flag(value["saml_xml_configured"].as_bool().unwrap_or(false)),
            sp_entity,
            acs_url,
        )
    };
    json!({
        "kind": "detail",
        "xcastSaas": "enterprise-sso",
        "xcastTeam": team,
        "markdown": markdown,
        "actions": [
            {"id": format!("enterprise-sso-form:{team}"), "title": crate::i18n::text("Configure SSO")},
            {"id": format!("enterprise-saml-metadata:{team}"), "title": crate::i18n::text("View SAML SP Metadata")},
            {"id": format!("enterprise-sso-import-form:{team}"), "title": crate::i18n::text("Import SAML IdP Metadata XML…")},
            {"id": format!("enterprise-policy:{team}"), "title": crate::i18n::text("Back to Policy")}
        ]
    })
}

pub fn enterprise_sso_form(team: &str, value: &Value) -> Value {
    let s = |k: &str| value[k].as_str().unwrap_or("").to_owned();
    let enforced = if value["enforced"].as_bool().unwrap_or(false) { "true" } else { "false" };
    let proto = value["protocol"].as_str().unwrap_or("oidc");
    let role = value["default_role"].as_str().unwrap_or("member");
    json!({
        "kind": "form",
        "xcastSaas": "enterprise-sso-form",
        "xcastTeam": team,
        "fields": [
            {"id": "protocol", "kind": "dropdown", "title": crate::i18n::text("SSO Protocol"), "value": proto, "options": [{"value":"oidc","title":"OIDC"},{"value":"saml","title":"SAML 2.0"}]},
            {"id": "entity_id", "kind": "textfield", "title": crate::i18n::text("IdP Entity ID"), "value": s("entity_id")},
            {"id": "sso_url", "kind": "textfield", "title": crate::i18n::text("IdP SSO URL"), "value": s("sso_url")},
            {"id": "default_role", "kind": "dropdown", "title": crate::i18n::text("Default Role"), "value": role, "options": [{"value":"member","title":"member"},{"value":"admin","title":"admin"},{"value":"security_admin","title":"security_admin"},{"value":"auditor","title":"auditor"}]},
            {"id": "enforced", "kind": "dropdown", "title": crate::i18n::text("Enforce SSO"), "value": enforced, "options": [{"value":"false","title":crate::i18n::text("Disabled")},{"value":"true","title":crate::i18n::text("Enabled")}]},
            {"id": "oidc_issuer", "kind": "textfield", "title": crate::i18n::text("OIDC Issuer"), "value": s("oidc_issuer")},
            {"id": "oidc_client_id", "kind": "textfield", "title": crate::i18n::text("OIDC Client ID"), "value": s("oidc_client_id")},
            {"id": "oidc_client_secret", "kind": "password", "title": crate::i18n::text("OIDC Client Secret (optional)"), "value": ""},
            {"id": "oidc_authorization_endpoint", "kind": "textfield", "title": crate::i18n::text("OIDC Authorization Endpoint"), "value": s("oidc_authorization_endpoint")},
            {"id": "oidc_token_endpoint", "kind": "textfield", "title": crate::i18n::text("OIDC Token Endpoint"), "value": s("oidc_token_endpoint")},
            {"id": "oidc_jwks_uri", "kind": "textfield", "title": crate::i18n::text("OIDC JWKS URI"), "value": s("oidc_jwks_uri")},
            {"id": "oidc_redirect_uri", "kind": "textfield", "title": crate::i18n::text("OIDC Redirect URI"), "value": s("oidc_redirect_uri")},
            {"id": "saml_sp_entity_id", "kind": "textfield", "title": crate::i18n::text("SAML SP Entity ID"), "value": s("saml_sp_entity_id")},
            {"id": "saml_acs_url", "kind": "textfield", "title": crate::i18n::text("SAML ACS URL"), "value": s("saml_acs_url")},
            {"id": "saml_certificate_pem", "kind": "textarea", "title": crate::i18n::text("SAML Signing Certificate PEM"), "value": ""}
        ],
        "actions": [
            {"id": format!("save-sso:{team}"), "title": crate::i18n::text("Save SSO Configuration")},
            {"id": format!("enterprise-sso:{team}"), "title": crate::i18n::text("Cancel")}
        ]
    })
}

pub fn enterprise_saml_metadata(team: &str, xml: &str) -> Value {
    json!({
        "kind": "detail",
        "xcastSaas": "enterprise-saml-metadata",
        "xcastTeam": team,
        "markdown": format!("## {}\n\n```xml\n{xml}\n```", crate::i18n::text("SAML SP Metadata XML")),
        "actions": [
            {"id": format!("enterprise-sso:{team}"), "title": crate::i18n::text("Back to SSO")}
        ]
    })
}

pub fn enterprise_sso_import_form(team: &str, value: &Value) -> Value {
    let s = |k: &str| value[k].as_str().unwrap_or("").to_owned();
    let enforced = if value["enforced"].as_bool().unwrap_or(false) {
        "true"
    } else {
        "false"
    };
    let role = value["default_role"].as_str().unwrap_or("member");
    json!({
        "kind": "form",
        "xcastSaas": "enterprise-sso-import-form",
        "xcastTeam": team,
        "fields": [
            {
                "kind": "description",
                "title": crate::i18n::text("Import SAML IdP Metadata XML"),
                "text": crate::i18n::text("Paste Okta, Entra ID, or generic SAML 2.0 EntityDescriptor XML. Entity ID, SSO URL, and signing certificate are extracted automatically; omitted optional fields keep existing settings.")
            },
            {
                "id": "metadata_xml",
                "kind": "textarea",
                "title": crate::i18n::text("SAML IdP Metadata XML"),
                "value": "",
                "placeholder": "<md:EntityDescriptor xmlns:md=\"urn:oasis:names:tc:SAML:2.0:metadata\" ...>"
            },
            {
                "id": "default_role",
                "kind": "dropdown",
                "title": crate::i18n::text("Default Role"),
                "value": role,
                "options": [
                    {"value": "member", "title": "member"},
                    {"value": "admin", "title": "admin"},
                    {"value": "security_admin", "title": "security_admin"},
                    {"value": "auditor", "title": "auditor"}
                ]
            },
            {
                "id": "enforced",
                "kind": "dropdown",
                "title": crate::i18n::text("Enforce SSO"),
                "value": enforced,
                "options": [
                    {"value": "false", "title": crate::i18n::text("Disabled")},
                    {"value": "true", "title": crate::i18n::text("Enabled")}
                ]
            },
            {
                "id": "sp_entity_id",
                "kind": "textfield",
                "title": crate::i18n::text("SAML SP Entity ID"),
                "value": s("saml_sp_entity_id")
            },
            {
                "id": "acs_url",
                "kind": "textfield",
                "title": crate::i18n::text("SAML ACS URL"),
                "value": s("saml_acs_url")
            }
        ],
        "actions": [
            {"id": format!("import-saml-metadata:{team}"), "title": crate::i18n::text("Import IdP Metadata")},
            {"id": format!("enterprise-sso:{team}"), "title": crate::i18n::text("Cancel")}
        ]
    })
}

pub fn enterprise_domains(team: &str, value: &Value) -> Value {
    let items = value
        .as_array()
        .into_iter()
        .flatten()
        .map(|d| {
            let id = d["id"].as_str().unwrap_or("");
            let domain = d["domain"].as_str().unwrap_or("");
            let vtok = d["verification_token"].as_str().unwrap_or("");
            let verified = d["verified"].as_bool().unwrap_or(false);
            let mode = d["capture_mode"].as_str().unwrap_or("none");
            let mut actions = Vec::new();
            if !verified {
                actions.push(json!({"id": format!("verify-domain:{team}:{id}:{vtok}"), "title": crate::i18n::text("Verify Domain")}));
            }
            actions.push(json!({"id": format!("remove-domain:{team}:{id}"), "title": crate::i18n::text("Remove Domain")}));
            actions.push(json!({"id": format!("domain-add-form:{team}"), "title": crate::i18n::text("Claim Domain")}));
            json!({
                "title": format!("{domain} · {}", if verified { crate::i18n::text("Verified") } else { crate::i18n::text("Pending Verification") }),
                "subtitle": format!("capture={mode}"),
                "detail": vtok,
                "actions": actions
            })
        })
        .collect::<Vec<_>>();
    json!({
        "kind": "list",
        "xcastSaas": "enterprise-domains",
        "xcastTeam": team,
        "items": items,
        "empty": crate::i18n::text("No domains claimed"),
        "actions": [
            {"id": format!("domain-add-form:{team}"), "title": crate::i18n::text("Claim Domain")},
            {"id": format!("enterprise-domains:{team}"), "title": crate::i18n::text("Refresh Domains")},
            {"id": format!("enterprise-policy:{team}"), "title": crate::i18n::text("Back to Policy")}
        ]
    })
}

pub fn enterprise_domain_add_form(team: &str) -> Value {
    json!({
        "kind": "form",
        "xcastSaas": "enterprise-domain-add",
        "xcastTeam": team,
        "fields": [
            {"id": "domain", "kind": "textfield", "title": crate::i18n::text("Organization Domain"), "value": "", "placeholder": "corp.example"},
            {"id": "capture_mode", "kind": "dropdown", "title": crate::i18n::text("Domain Capture Mode"), "value": "enforce_sso", "options": [{"value":"none","title":"none"},{"value":"invite","title":"invite"},{"value":"enforce_sso","title":"enforce_sso"}]}
        ],
        "actions": [
            {"id": format!("domain-add:{team}"), "title": crate::i18n::text("Claim Domain")},
            {"id": format!("enterprise-domains:{team}"), "title": crate::i18n::text("Cancel")}
        ]
    })
}

pub fn enterprise_scim_tokens(team: &str, value: &Value) -> Value {
    let items = value
        .as_array()
        .into_iter()
        .flatten()
        .map(|tok| {
            let id = tok["id"].as_str().unwrap_or("");
            let label = tok["label"].as_str().unwrap_or("");
            let revoked = tok["revoked"].as_bool().unwrap_or(false);
            let created = tok["created_at"].as_str().unwrap_or("");
            let mut actions = Vec::new();
            if !revoked {
                actions.push(json!({"id": format!("revoke-scim:{team}:{id}"), "title": crate::i18n::text("Revoke SCIM Token")}));
            }
            actions.push(json!({"id": format!("scim-create-form:{team}"), "title": crate::i18n::text("Create SCIM Token")}));
            json!({
                "title": format!("{label} · {}", if revoked { crate::i18n::text("Revoked") } else { crate::i18n::text("Active") }),
                "subtitle": id,
                "detail": created,
                "actions": actions
            })
        })
        .collect::<Vec<_>>();
    json!({
        "kind": "list",
        "xcastSaas": "enterprise-scim",
        "xcastTeam": team,
        "items": items,
        "empty": crate::i18n::text("No SCIM tokens created"),
        "actions": [
            {"id": format!("scim-create-form:{team}"), "title": crate::i18n::text("Create SCIM Token")},
            {"id": format!("enterprise-scim:{team}"), "title": crate::i18n::text("Refresh SCIM Tokens")},
            {"id": format!("enterprise-policy:{team}"), "title": crate::i18n::text("Back to Policy")}
        ]
    })
}

pub fn enterprise_scim_create_form(team: &str) -> Value {
    json!({
        "kind": "form",
        "xcastSaas": "enterprise-scim-create",
        "xcastTeam": team,
        "fields": [
            {"id": "label", "kind": "textfield", "title": crate::i18n::text("SCIM Token Label"), "value": "", "placeholder": "okta-prod"}
        ],
        "actions": [
            {"id": format!("scim-create:{team}"), "title": crate::i18n::text("Create SCIM Token")},
            {"id": format!("enterprise-scim:{team}"), "title": crate::i18n::text("Cancel")}
        ]
    })
}

pub fn enterprise_scim_created(team: &str, value: &Value) -> Value {
    let label = value["label"].as_str().unwrap_or("");
    let tok = value["token"].as_str().unwrap_or("");
    json!({
        "kind": "detail",
        "xcastSaas": "enterprise-scim-created",
        "xcastTeam": team,
        "markdown": format!(
            "## {}\n\nLabel: `{label}`\n\nCopy this one-time SCIM bearer token now; it will not be displayed again:\n\n`{tok}`",
            crate::i18n::text("SCIM Token Created")
        ),
        "actions": [
            {"id": format!("enterprise-scim:{team}"), "title": crate::i18n::text("Back to SCIM Tokens")}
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
                    {"id": format!("audit-prune:{team}"), "title": crate::i18n::text("Prune Expired Audit Logs")},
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
            {"id": format!("audit-prune:{team}"), "title": crate::i18n::text("Prune Expired Audit Logs")},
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

        let pform = enterprise_policy_form("t1", &json!({"policy":{"require_sso":true,"ip_allowlist":["10.0.0.0/8"]}}));
        assert_eq!(pform["xcastSaas"], "enterprise-policy-form");
        assert_eq!(pform["actions"][0]["id"], "save-policy:t1");

        let sso_view = enterprise_sso("t1", &json!({"configured":true,"protocol":"saml","entity_id":"idp","sso_url":"https://idp/sso","enforced":true,"saml_xml_configured":true}));
        assert_eq!(sso_view["actions"][1]["id"], "enterprise-saml-metadata:t1");
        assert_eq!(sso_view["actions"][2]["id"], "enterprise-sso-import-form:t1");
        let sso_form = enterprise_sso_form("t1", &json!({"protocol":"oidc","entity_id":"e"}));
        assert_eq!(sso_form["actions"][0]["id"], "save-sso:t1");
        let sso_import_form = enterprise_sso_import_form("t1", &json!({"enforced":true,"default_role":"admin","saml_sp_entity_id":"https://sp.example"}));
        assert_eq!(sso_import_form["xcastSaas"], "enterprise-sso-import-form");
        assert_eq!(sso_import_form["actions"][0]["id"], "import-saml-metadata:t1");
        assert_eq!(sso_import_form["fields"][1]["id"], "metadata_xml");
        let meta = enterprise_saml_metadata("t1", "<md:EntityDescriptor/>");
        assert!(meta["markdown"].as_str().unwrap().contains("EntityDescriptor"));

        let doms = enterprise_domains("t1", &json!([{"id":"d1","domain":"corp.example","verification_token":"tok1","verified":false,"capture_mode":"enforce_sso"}]));
        assert_eq!(doms["items"][0]["actions"][0]["id"], "verify-domain:t1:d1:tok1");
        let scim = enterprise_scim_tokens("t1", &json!([{"id":"s1","label":"okta","revoked":false,"created_at":"now"}]));
        assert_eq!(scim["items"][0]["actions"][0]["id"], "revoke-scim:t1:s1");
        let created_scim = enterprise_scim_created("t1", &json!({"label":"okta","token":"raw-once"}));
        assert!(created_scim["markdown"].as_str().unwrap().contains("raw-once"));
    }

    #[test]
    fn filter_skips_redundant_clones_and_invalidates_when_all_items_change() {
        let tag = uuid::Uuid::new_v4().to_string();
        let mut view = json!({
            "kind": "list",
            "items": [
                {"id": format!("{tag}-1"), "title": "Alpha Item", "subtitle": "First", "keywords": ["one"]},
                {"id": format!("{tag}-2"), "title": "Beta Item", "subtitle": "Second", "keywords": ["two"]}
            ]
        });
        filter(&mut view, "");
        assert_eq!(view["items"].as_array().unwrap().len(), 2);
        let rebuilds_after_init = SAAS_FILTER_REBUILDS.with(|c| c.get());

        filter(&mut view, "   ");
        assert_eq!(SAAS_FILTER_REBUILDS.with(|c| c.get()), rebuilds_after_init);

        filter(&mut view, "alpha");
        assert_eq!(view["items"].as_array().unwrap().len(), 1);
        let rebuilds_after_alpha = SAAS_FILTER_REBUILDS.with(|c| c.get());
        assert!(rebuilds_after_alpha > rebuilds_after_init);

        // Same query or narrowed query matching identical item skips cloning.
        filter(&mut view, "ALPHA");
        filter(&mut view, "alpha item");
        assert_eq!(SAAS_FILTER_REBUILDS.with(|c| c.get()), rebuilds_after_alpha);

        // Mutating allItems in place invalidates the cache.
        view["allItems"] = json!([
            {
                "id": format!("{tag}-3"),
                "title": "Alpha Replacement",
                "subtitle": "New",
                "accessories": [{"text": "Idle"}],
                "actions": [{"id": "activate", "title": "Activate"}]
            }
        ]);
        filter(&mut view, "alpha");
        assert_eq!(view["items"][0]["title"], "Alpha Replacement");
        assert_eq!(view["items"][0]["accessories"][0]["text"], "Idle");
        assert_eq!(view["items"][0]["actions"][0]["id"], "activate");

        // Mutating rendered metadata (accessories/actions) with unchanged id/title/subtitle
        // must also invalidate the cache and refresh view["items"].
        view["allItems"][0]["accessories"] = json!([{"text": "Active"}]);
        view["allItems"][0]["actions"] = json!([{"id": "deactivate", "title": "Deactivate"}]);
        filter(&mut view, "alpha");
        assert_eq!(view["items"][0]["accessories"][0]["text"], "Active");
        assert_eq!(view["items"][0]["actions"][0]["id"], "deactivate");
    }

    #[test]
    fn filter_handles_non_ascii_unicode_case_folding() {
        let mut view = json!({
            "items": [
                {"title": "ÜBER Expense", "subtitle": "Receipt"},
                {"title": "ÉLÈVE Roster", "subtitle": "School"},
                {"title": "МОСКВА Office", "subtitle": "Branch"}
            ]
        });
        filter(&mut view, "über");
        assert_eq!(view["items"].as_array().unwrap().len(), 1);
        assert_eq!(view["items"][0]["title"], "ÜBER Expense");

        filter(&mut view, "élève");
        assert_eq!(view["items"].as_array().unwrap().len(), 1);
        assert_eq!(view["items"][0]["title"], "ÉLÈVE Roster");

        filter(&mut view, "москва");
        assert_eq!(view["items"].as_array().unwrap().len(), 1);
        assert_eq!(view["items"][0]["title"], "МОСКВА Office");
    }
}
