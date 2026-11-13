//! Bounded, local conversation history; only the selected conversation goes to team AI.
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{fs, io::Write, os::unix::fs::OpenOptionsExt, path::Path};

const MAX_FILE: usize = 4 * 1024 * 1024;
#[derive(Clone, Serialize, Deserialize)]
pub struct Message { pub role: String, pub content: String }
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Conversation { pub id: String, pub team: String, #[serde(default)] pub team_name: String, #[serde(default)] pub model: String, pub server: String, pub messages: Vec<Message>,
    #[serde(default)] pub protocol: String, #[serde(default)] pub tools: bool, #[serde(default)] pub documents: Vec<crate::local_ai::Document> }
#[derive(Default, Serialize, Deserialize)]
pub struct History {
    pub conversations: Vec<Conversation>,
    #[serde(skip)]
    load_error: Option<String>,
    #[serde(skip)]
    key: Option<crate::crypto::Key>,
    #[serde(skip)]
    private: bool,
}
impl History {
    pub fn load_preserving_errors(path: &Path) -> Self {
        Self::load(path).unwrap_or_else(|error| Self { conversations: vec![], load_error: Some(error.to_string()), ..Self::default() })
    }
    pub fn load(path: &Path) -> Result<Self> {
        if path.with_extension("disabled").exists() { return Ok(Self { private: true, ..Self::default() }); }
        if !path.exists() { return Ok(Self::default()); }
        Self::load_with(path, None)
    }
    fn load_with(path: &Path, key: Option<crate::crypto::Key>) -> Result<Self> {
        use std::io::Read;
        let mut bytes = Vec::new();
        fs::File::open(path)?.take((MAX_FILE * 2) as u64 + 1).read_to_end(&mut bytes)?;
        anyhow::ensure!(bytes.len() <= MAX_FILE * 2, "AI history exceeds size limit");
        let value: Value = serde_json::from_slice(&bytes).context("Invalid AI history format")?;
        let plaintext = value.get("conversations").is_some();
        let key = match key { Some(key) => key, None => crate::crypto::Key::local_history(&path.to_string_lossy(), plaintext)? };
        let value = if plaintext { value } else { key.open("local-ai", "history", "conversations", false, &value)? };
        let mut history: Self = serde_json::from_value(value).context("Invalid AI history format")?;
        history.key = Some(key);
        anyhow::ensure!(history.conversations.len() <= 20, "Too many AI conversations");
        let mut ids = std::collections::HashSet::new();
        for chat in &history.conversations {
            anyhow::ensure!(uuid::Uuid::parse_str(&chat.id).is_ok() && ids.insert(&chat.id), "Invalid AI conversation ID");
            uuid::Uuid::parse_str(&chat.team).context("Invalid AI conversation team")?;
            anyhow::ensure!(chat.team_name.len() <= 512, "Invalid AI team name");
            anyhow::ensure!(chat.model.len() <= 256 && !chat.model.chars().any(char::is_control), "Invalid AI model");
            validate_messages(&chat.messages)?;
            crate::local_ai::validate_documents(&chat.documents)?;
            anyhow::ensure!(chat.protocol.is_empty() || matches!(chat.protocol.as_str(),"openai"|"anthropic"), "Invalid AI protocol");
        }
        if plaintext { history.save(path)?; }
        Ok(history)
    }
    pub fn save(&mut self, path: &Path) -> Result<()> {
        self.check_loaded()?;
        if self.private { return Ok(()); }
        let mut bytes = serde_json::to_vec(self)?;
        while bytes.len() > MAX_FILE && self.conversations.len() > 1 {
            self.conversations.remove(0);
            bytes = serde_json::to_vec(self)?;
        }
        anyhow::ensure!(bytes.len() <= MAX_FILE, "AI history exceeds size limit");
        if self.key.is_none() { self.key = Some(crate::crypto::Key::local_history(&path.to_string_lossy(), true)?); }
        let encrypted = self.key.as_ref().unwrap().seal("local-ai", "history", "conversations", false, &serde_json::from_slice(&bytes)?)?;
        let bytes = serde_json::to_vec(&encrypted)?;
        fs::create_dir_all(path.parent().context("AI history directory missing")?)?;
        let temporary = path.with_extension(format!("{}.tmp", uuid::Uuid::new_v4()));
        let result = (|| -> Result<()> {
            let mut file = fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&temporary)?;
            file.write_all(&bytes)?; file.sync_all()?; fs::rename(&temporary, path)?; Ok(())
        })();
        let _ = fs::remove_file(temporary);
        result
    }
    pub fn clear(&mut self, path: &Path) -> Result<()> {
        match fs::remove_file(path) { Ok(()) => {}, Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}, Err(e) => return Err(e.into()) }
        self.conversations.clear(); self.load_error = None;
        Ok(())
    }
    pub fn toggle_private(&mut self, path: &Path) -> Result<()> {
        let marker = path.with_extension("disabled");
        if self.private {
            fs::remove_file(&marker)?;
            *self = Self::load_preserving_errors(path);
        } else {
            fs::create_dir_all(path.parent().context("AI history directory missing")?)?;
            fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(marker)?.sync_all()?;
            self.private = true; self.conversations.clear(); self.load_error = None;
        }
        Ok(())
    }
    fn actions(&self) -> Value {
        json!([{"id":"new-ai","title":crate::i18n::text("New Conversation…")},
            {"id":"private-ai","title":crate::i18n::text(if self.private { "Enable Conversation History" } else { "Use AI Without Saving History" })},
            {"id":"clear-ai","title":crate::i18n::text("Clear All AI History")}])
    }
    pub fn start(&mut self, team: &str, team_name: &str) -> Result<String> {
        self.check_loaded()?;
        uuid::Uuid::parse_str(team).context("Select a team")?;
        anyhow::ensure!(team_name.len() <= 512, "Invalid AI team name");
        let server = crate::saas::base_url()?.to_string();
        let id = uuid::Uuid::new_v4().to_string();
        if self.conversations.len() == 20 { self.conversations.remove(0); }
        self.conversations.push(Conversation {id:id.clone(), team:team.into(), team_name:team_name.into(), model:String::new(), server, messages:vec![], ..Conversation::default()});
        Ok(id)
    }
    pub fn start_provider(&mut self, settings: &crate::local_ai::Settings, tools: bool, documents: Vec<crate::local_ai::Document>) -> Result<String> {
        self.check_loaded()?;
        crate::local_ai::validate_documents(&documents)?;
        let id = uuid::Uuid::new_v4().to_string();
        if self.conversations.len() == 20 {self.conversations.remove(0);}
        self.conversations.push(Conversation {id:id.clone(), team:uuid::Uuid::nil().to_string(), team_name:crate::i18n::text("AI Commands"), model:settings.model.clone(), server:settings.base_url.clone(), protocol:settings.protocol.clone(), tools, documents, messages:vec![]});
        Ok(id)
    }
    pub fn get(&self, id: &str) -> Result<&Conversation> {
        self.conversations.iter().find(|chat| chat.id == id).context("Conversation no longer available")
    }
    pub fn get_mut(&mut self, id: &str) -> Result<&mut Conversation> {
        self.conversations.iter_mut().find(|chat| chat.id == id).context("Conversation no longer available")
    }
    pub fn send(&mut self, id: &str, prompt: &str) -> Result<Vec<Message>> {
        anyhow::ensure!(!prompt.trim().is_empty() && prompt.len() <= 50_000, "AI prompt must contain 1–50000 bytes");
        let chat = self.get_mut(id)?;
        anyhow::ensure!(chat.messages.len() < 40, "Conversation reached 20 turns; start a new conversation");
        // A failed or stopped empty reply is not sent back as an assistant turn.
        chat.messages.retain(|m| !m.content.is_empty());
        chat.messages.push(Message {role:"user".into(),content:prompt.into()});
        let request = chat.messages.clone();
        chat.messages.push(Message {role:"assistant".into(),content:String::new()});
        Ok(request)
    }
    pub fn append(&mut self, id: &str, chunk: &str) -> Result<()> {
        let message = self.get_mut(id)?.messages.last_mut().context("No AI response in progress")?;
        anyhow::ensure!(message.role == "assistant" && message.content.len() + chunk.len() <= 50_000, "AI response exceeds 50000 bytes");
        message.content.push_str(chunk); Ok(())
    }
    pub fn retry(&mut self, id: &str) -> Result<String> {
        let chat = self.get_mut(id)?;
        let end = chat.messages.len();
        anyhow::ensure!(end >= 2 && chat.messages[end-1].role == "assistant" && chat.messages[end-2].role == "user", "No AI reply to retry");
        let prompt = chat.messages[end-2].content.clone();
        chat.messages.truncate(end-2);
        Ok(prompt)
    }
    pub fn view(&self, id: &str, running: bool) -> Result<Value> {
        let chat = self.get(id)?;
        let transcript = chat.messages.iter().map(|m| format!("### {}\n\n{}", crate::i18n::text(if m.role == "user" {"You"} else {"Assistant"}), m.content)).collect::<Vec<_>>().join("\n\n");
        let markdown = format!("{}\n\n{}", crate::i18n::text(if !chat.protocol.is_empty() {"Continuing sends this conversation and selected attachment excerpts to the configured provider. Saved history is encrypted locally; private mode keeps new conversations in memory."} else if self.private {"This conversation is kept in memory only. Continuing sends it to the selected team AI. Existing saved history is retained until you clear it."} else {"Conversations are encrypted locally with a separate Keychain key. Continuing sends this conversation to the selected team AI. You can disable saving or clear all history."}), transcript);
        Ok(json!({"kind":"detail","xcastAi":id,"markdown":format!("{} · {}\n\n{}", crate::i18n::text("AI Model"), if chat.model.is_empty() {crate::i18n::text("Server Default")} else {chat.model.clone()}, markdown),
            "actions": if running {json!([{"id":"stop-ai","title":crate::i18n::text("Stop Generating")}])}
                else {json!([{"id":"continue-ai","title":crate::i18n::text("Continue Conversation…")},{"id":"retry-ai","title":crate::i18n::text("Retry Last Reply")},{"id":"copy-ai","title":crate::i18n::text("Copy Answer")},{"id":"paste-ai","title":crate::i18n::text("Insert Answer")},{"id":"ai-history","title":crate::i18n::text("Conversations")},{"id":"delete-ai","title":crate::i18n::text("Delete Conversation")}])}}))
    }
    pub fn list(&self) -> Value {
        if let Some(error) = &self.load_error {
            return json!({"kind":"detail", "markdown":format!("{}\n\n{error}", crate::i18n::text("AI history could not be read. The original file has been preserved; repair or move it and restart XCast.")), "xcastAiHistory":true, "actions":self.actions()});
        }
        let items = self.conversations.iter().rev().map(|chat| json!({"id":chat.id,
            "title":chat.messages.first().map(|m|m.content.chars().take(80).collect::<String>()).unwrap_or_default(),
            "subtitle":format!("{} · {}", if chat.team_name.is_empty() { crate::i18n::text("Team AI") } else { chat.team_name.clone() }, crate::i18n::text(&format!("{} messages", chat.messages.len()))),
            "actions":[{"id":"open-ai","title":crate::i18n::text("Open Conversation")},{"id":"new-ai","title":crate::i18n::text("New Conversation…")},{"id":"delete-ai","title":crate::i18n::text("Delete Conversation")},
                {"id":"private-ai","title":crate::i18n::text(if self.private {"Enable Conversation History"} else {"Use AI Without Saving History"})},
                {"id":"clear-ai","title":crate::i18n::text("Clear All AI History")}]})).collect::<Vec<_>>();
        json!({"kind":"list","xcastAiHistory":true,"items":items,"empty":crate::i18n::text("No conversations yet"),
            "actions":self.actions()})
    }
    fn check_loaded(&self) -> Result<()> {
        anyhow::ensure!(self.load_error.is_none(), "AI history could not be read; original file preserved");
        Ok(())
    }
}
pub fn path() -> std::path::PathBuf { crate::default_db_path().with_file_name("ai-conversations.json") }
pub fn validate_messages(messages: &[Message]) -> Result<()> {
    if messages.len() > 40 || messages.iter().any(|m| !matches!(m.role.as_str(),"user"|"assistant") || m.content.len() > 50_000) { bail!("Invalid AI conversation messages"); }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn conversation_keeps_context_and_bounds_private_history() {
        let mut history = History::default();
        let team = uuid::Uuid::new_v4().to_string();
        let id = uuid::Uuid::new_v4().to_string();
        history.conversations.push(Conversation { id:id.clone(), team, team_name:"Fixture".into(), model:String::new(), server:"https://example.com/".into(), messages:vec![], ..Conversation::default() });
        assert!(history.send(&id, " ").is_err());
        assert_eq!(history.send(&id,"first").unwrap().len(),1);
        history.append(&id,"one").unwrap();
        history.append(&id," two").unwrap();
        let request = history.send(&id,"follow up").unwrap();
        assert_eq!(request.len(),3); assert_eq!(request[1].content,"one two");
        assert!(history.append(&id,&"x".repeat(50_001)).is_err());
        history.append(&id,"partial reply").unwrap();
        let prompt = history.retry(&id).unwrap();
        assert_eq!(prompt,"follow up");
        assert_eq!(history.get(&id).unwrap().messages.len(),2);
        let request = history.send(&id,&prompt).unwrap();
        assert_eq!(request.len(),3);
        assert_eq!(request[2].content,"follow up");
        assert!(!request.iter().any(|message| message.content == "partial reply"));
        let path = std::env::temp_dir().join(format!("xcast-ai-{}",uuid::Uuid::new_v4()));
        let encoded = crate::crypto::Key::generate().unwrap().export();
        history.key = Some(crate::crypto::Key::parse(&encoded).unwrap());
        history.save(&path).unwrap();
        assert!(!fs::read_to_string(&path).unwrap().contains("follow up"));
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777,0o600);
        assert_eq!(History::load_with(&path,Some(crate::crypto::Key::parse(&encoded).unwrap())).unwrap().get(&id).unwrap().messages.len(),4);
        fs::remove_file(path).unwrap();
    }
    #[test]
    fn encrypted_migration_tamper_and_private_mode_preserve_data() {
        let dir = tempfile::tempdir().unwrap(); let path = dir.path().join("ai.json");
        fs::write(&path, br#"{"conversations":[]}"#).unwrap();
        let key = crate::crypto::Key::generate().unwrap().export();
        let mut history = History::load_with(&path,Some(crate::crypto::Key::parse(&key).unwrap())).unwrap();
        let encrypted = fs::read(&path).unwrap();
        assert!(!String::from_utf8_lossy(&encrypted).contains("conversations"));
        assert!(History::load_with(&path,Some(crate::crypto::Key::generate().unwrap())).is_err());
        assert_eq!(fs::read(&path).unwrap(),encrypted);
        history.toggle_private(&path).unwrap();
        assert!(History::load(&path).unwrap().private);
        history.save(&path).unwrap();
        assert_eq!(fs::read(&path).unwrap(),encrypted);
        history.clear(&path).unwrap();
        assert!(!path.exists());
        history.save(&path).unwrap();
        assert!(!path.exists());
        let mut envelope: Value = serde_json::from_slice(&encrypted).unwrap(); envelope["ciphertext"] = json!("AAAA");
        fs::write(&path,serde_json::to_vec(&envelope).unwrap()).unwrap();
        assert!(History::load_with(&path,Some(crate::crypto::Key::parse(&key).unwrap())).is_err());
    }
    #[test]
    fn provider_history_keeps_attachments_but_never_credentials() {
        let dir = tempfile::tempdir().unwrap(); let path = dir.path().join("ai.json");
        let settings = crate::local_ai::Settings {protocol:"anthropic".into(),base_url:"http://127.0.0.1:1234/v1".into(),model:"fixture".into(),api_key:"never-persist-this-key".into()};
        let mut history = History::default();
        let id = history.start_provider(&settings,true,vec![crate::local_ai::Document{name:"reference.txt".into(),text:"private attachment".into()}]).unwrap();
        assert!(crate::local_ai::check_conversation(&settings,history.get(&id).unwrap()).is_ok());
        let mut changed = settings.clone(); changed.protocol = "openai".into();
        assert!(crate::local_ai::check_conversation(&changed,history.get(&id).unwrap()).is_err());
        history.send(&id,"question").unwrap(); history.append(&id,"answer").unwrap();
        let serialized = serde_json::to_string(&history).unwrap();
        assert!(!serialized.contains(&settings.api_key));
        let key = crate::crypto::Key::generate().unwrap().export();
        history.key = Some(crate::crypto::Key::parse(&key).unwrap()); history.save(&path).unwrap();
        assert!(!fs::read_to_string(&path).unwrap().contains("private attachment"));
        let loaded = History::load_with(&path,Some(crate::crypto::Key::parse(&key).unwrap())).unwrap();
        let chat = loaded.get(&id).unwrap();
        assert_eq!(chat.protocol,"anthropic"); assert!(chat.tools);
        assert_eq!(chat.documents[0].text,"private attachment");
        let legacy: Conversation = serde_json::from_value(json!({"id":id,"team":uuid::Uuid::nil(),"server":"http://127.0.0.1:5002","messages":[]})).unwrap();
        assert!(legacy.protocol.is_empty() && !legacy.tools && legacy.documents.is_empty());
    }
    #[test]
    fn corrupt_history_is_preserved_instead_of_overwritten() {
        let file = tempfile::NamedTempFile::new().unwrap();
        fs::write(file.path(), b"broken history").unwrap();
        let mut history=History::load_preserving_errors(file.path());
        assert!(history.save(file.path()).is_err());
        assert!(history.start(&uuid::Uuid::new_v4().to_string(), "Fixture").is_err());
        assert_eq!(fs::read(file.path()).unwrap(),b"broken history");
    }
}
