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
            "actions":[{"id":format!("billing:{id}"),"title":"Billing & entitlements"},{"id":format!("members:{id}"),"title":"Members"},{"id":"create-team","title":"Create team"}]})
        })
        .collect::<Vec<_>>();
    json!({"kind":"list", "xcastSaas":"teams", "items":items, "empty":"No teams found",
      "actions":[{"id":"create-team","title":"Create team"}]})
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

#[cfg(test)]
mod tests {
    use super::*;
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
}
