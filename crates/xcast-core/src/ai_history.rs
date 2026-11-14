//! Bounded, local conversation history; only the selected conversation goes to team AI.
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{fs, io::Write, path::Path};
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;

const MAX_FILE: usize = 4 * 1024 * 1024;
#[derive(Clone, Serialize, Deserialize)]
pub struct Message { pub role: String, pub content: String }
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Conversation { pub id: String, pub team: String, #[serde(default)] pub team_name: String, #[serde(default)] pub model: String, pub server: String, pub messages: Vec<Message>,
    #[serde(default)] pub protocol: String, #[serde(default)] pub tools: bool, #[serde(default)] pub documents: Vec<crate::ai::Document> }
#[derive(Default, Serialize, Deserialize)]
pub struct History {
    pub conversations: Vec<Conversation>,
    #[serde(skip)]
    load_error: Option<String>,
    #[serde(skip)]
    key: Option<crate::ai_key::Key>,
    #[serde(skip)]
    private: bool,
}
impl History {
    pub fn load_preserving_errors(path: &Path) -> Self {
        Self::load(path).unwrap_or_else(|error| Self { conversations: vec![], load_error: Some(error.to_string()), ..Self::default() })
    }
    pub fn set_key(&mut self, key: crate::ai_key::Key) {
        self.key = Some(key);
    }
    pub fn set_key_error(&mut self, error: String) {
        self.load_error = Some(error);
    }
    pub fn is_private(&self) -> bool {
        self.private
    }
    pub fn load_error(&self) -> Option<&str> {
        self.load_error.as_deref()
    }
    pub fn load(path: &Path) -> Result<Self> {
        if path.with_extension("disabled").exists() { return Ok(Self { private: true, ..Self::default() }); }
        if !path.exists() { return Ok(Self::default()); }
        Self::load_with(path, None)
    }
    pub fn load_with(path: &Path, key: Option<crate::ai_key::Key>) -> Result<Self> {
        if path.with_extension("disabled").exists() { return Ok(Self { private: true, ..Self::default() }); }
        use std::io::Read;
        let mut bytes = Vec::new();
        fs::File::open(path)?.take((MAX_FILE * 2) as u64 + 1).read_to_end(&mut bytes)?;
        anyhow::ensure!(bytes.len() <= MAX_FILE * 2, "AI history exceeds size limit");
        let value: Value = serde_json::from_slice(&bytes).context("Invalid AI history format")?;
        let plaintext = value.get("conversations").is_some();
        let key = match key {
            Some(key) => key,
            None => {
                #[cfg(any(target_os = "linux", target_os = "windows"))]
                { crate::ai_key::platform_history_key(&path.to_string_lossy(), plaintext)? }
                #[cfg(not(any(target_os = "linux", target_os = "windows")))]
                { bail!("AI history key adapter is required") }
            }
        };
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
            crate::ai::validate_documents(&chat.documents)?;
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
        if self.key.is_none() {
            #[cfg(any(target_os = "linux", target_os = "windows"))]
            { self.key = Some(crate::ai_key::platform_history_key(&path.to_string_lossy(), true)?); }
            #[cfg(not(any(target_os = "linux", target_os = "windows")))]
            { bail!("AI history key adapter is required"); }
        }
        let encrypted = self.key.as_ref().unwrap().seal("local-ai", "history", "conversations", false, &serde_json::from_slice(&bytes)?)?;
        let bytes = serde_json::to_vec(&encrypted)?;
        fs::create_dir_all(path.parent().context("AI history directory missing")?)?;
        let temporary = path.with_extension(format!("{}.tmp", uuid::Uuid::new_v4()));
        let result = (|| -> Result<()> {
            let mut options = fs::OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            options.mode(0o600);
            let mut file = options.open(&temporary)?;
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
            *self = Self::load_with(path, self.key.clone()).unwrap_or_else(|error| Self {
                conversations: vec![], load_error: Some(error.to_string()), ..Self::default()
            });
        } else {
            fs::create_dir_all(path.parent().context("AI history directory missing")?)?;
            let mut options = fs::OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            options.mode(0o600);
            options.open(marker)?.sync_all()?;
            self.private = true; self.conversations.clear(); self.load_error = None;
        }
        Ok(())
    }
    pub fn start(&mut self, team: &str, team_name: &str, server: String) -> Result<String> {
        self.check_loaded()?;
        uuid::Uuid::parse_str(team).context("Select a team")?;
        anyhow::ensure!(team_name.len() <= 512, "Invalid AI team name");
        let id = uuid::Uuid::new_v4().to_string();
        if self.conversations.len() == 20 { self.conversations.remove(0); }
        self.conversations.push(Conversation {id:id.clone(), team:team.into(), team_name:team_name.into(), model:String::new(), server, messages:vec![], ..Conversation::default()});
        Ok(id)
    }
    pub fn start_provider(&mut self, settings: &crate::ai::Settings, tools: bool, documents: Vec<crate::ai::Document>) -> Result<String> {
        self.check_loaded()?;
        crate::ai::validate_documents(&documents)?;
        let id = uuid::Uuid::new_v4().to_string();
        if self.conversations.len() == 20 {self.conversations.remove(0);}
        self.conversations.push(Conversation {id:id.clone(), team:uuid::Uuid::nil().to_string(), team_name:"AI Commands".into(), model:settings.model.clone(), server:settings.base_url.clone(), protocol:settings.protocol.clone(), tools, documents, messages:vec![]});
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
    use serde_json::json;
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
        let encoded = crate::ai_key::Key::generate().unwrap().export();
        history.key = Some(crate::ai_key::Key::parse(&encoded).unwrap());
        history.save(&path).unwrap();
        assert!(!fs::read_to_string(&path).unwrap().contains("follow up"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777,0o600);
        }
        assert_eq!(History::load_with(&path,Some(crate::ai_key::Key::parse(&encoded).unwrap())).unwrap().get(&id).unwrap().messages.len(),4);
        fs::remove_file(path).unwrap();
    }
    #[test]
    fn encrypted_migration_tamper_and_private_mode_preserve_data() {
        let dir = tempfile::tempdir().unwrap(); let path = dir.path().join("ai.json");
        fs::write(&path, br#"{"conversations":[]}"#).unwrap();
        let key = crate::ai_key::Key::generate().unwrap().export();
        let mut history = History::load_with(&path,Some(crate::ai_key::Key::parse(&key).unwrap())).unwrap();
        let encrypted = fs::read(&path).unwrap();
        assert!(!String::from_utf8_lossy(&encrypted).contains("conversations"));
        assert!(History::load_with(&path,Some(crate::ai_key::Key::generate().unwrap())).is_err());
        assert_eq!(fs::read(&path).unwrap(),encrypted);
        history.toggle_private(&path).unwrap();
        assert!(History::load(&path).unwrap().private);
        history.save(&path).unwrap();
        assert_eq!(fs::read(&path).unwrap(),encrypted);
        history.clear(&path).unwrap();
        assert!(!path.exists());
        history.save(&path).unwrap();
        assert!(!path.exists());
        history.toggle_private(&path).unwrap();
        assert!(!history.is_private());
        let mut envelope: Value = serde_json::from_slice(&encrypted).unwrap(); envelope["ciphertext"] = json!("AAAA");
        fs::write(&path,serde_json::to_vec(&envelope).unwrap()).unwrap();
        assert!(History::load_with(&path,Some(crate::ai_key::Key::parse(&key).unwrap())).is_err());
    }
    #[test]
    fn provider_history_keeps_attachments_but_never_credentials() {
        let dir = tempfile::tempdir().unwrap(); let path = dir.path().join("ai.json");
        let settings = crate::ai::Settings {protocol:"anthropic".into(),base_url:"http://127.0.0.1:1234/v1".into(),model:"fixture".into(),api_key:"never-persist-this-key".into()};
        let mut history = History::default();
        let id = history.start_provider(&settings,true,vec![crate::ai::Document{name:"reference.txt".into(),text:"private attachment".into()}]).unwrap();
        assert!(crate::ai::check_conversation(&settings,history.get(&id).unwrap()).is_ok());
        let mut changed = settings.clone(); changed.protocol = "openai".into();
        assert!(crate::ai::check_conversation(&changed,history.get(&id).unwrap()).is_err());
        history.send(&id,"question").unwrap(); history.append(&id,"answer").unwrap();
        let serialized = serde_json::to_string(&history).unwrap();
        assert!(!serialized.contains(&settings.api_key));
        let key = crate::ai_key::Key::generate().unwrap().export();
        history.key = Some(crate::ai_key::Key::parse(&key).unwrap()); history.save(&path).unwrap();
        assert!(!fs::read_to_string(&path).unwrap().contains("private attachment"));
        let loaded = History::load_with(&path,Some(crate::ai_key::Key::parse(&key).unwrap())).unwrap();
        let chat = loaded.get(&id).unwrap();
        assert_eq!(chat.protocol,"anthropic"); assert!(chat.tools);
        assert_eq!(chat.documents[0].text,"private attachment");
        let legacy: Conversation = serde_json::from_value(json!({"id":id,"team":uuid::Uuid::nil(),"server":"http://127.0.0.1:5002","messages":[]})).unwrap();
        assert!(legacy.protocol.is_empty() && !legacy.tools && legacy.documents.is_empty());
    }
    #[test]
    fn private_marker_is_honored_with_an_injected_key() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history.json");
        let key = crate::ai_key::Key::generate().unwrap();
        let mut history = History::default();
        history.set_key(key.clone());
        history.start_provider(&crate::ai::Settings {
            protocol: "openai".into(),
            base_url: "http://127.0.0.1:9/v1".into(),
            model: "fixture".into(),
            api_key: String::new(),
        }, false, vec![]).unwrap();
        history.save(&path).unwrap();
        history.toggle_private(&path).unwrap();
        let mut loaded = History::load_with(&path, Some(key.clone())).unwrap();
        assert!(loaded.is_private());
        assert!(loaded.conversations.is_empty());
        loaded.set_key(key);
        loaded.toggle_private(&path).unwrap();
        assert!(!loaded.is_private());
        assert!(loaded.load_error().is_none());
        assert_eq!(loaded.conversations.len(), 1);
    }
    #[test]
    fn key_failure_blocks_history_without_replacing_the_loaded_file() {
        let file = tempfile::NamedTempFile::new().unwrap();
        fs::write(file.path(), b"encrypted history").unwrap();
        let mut history = History::default();
        history.set_key_error("key unavailable".into());
        assert_eq!(history.load_error(), Some("key unavailable"));
        assert!(history.save(file.path()).is_err());
        assert!(history.start_provider(&crate::ai::Settings::default(), false, vec![]).is_err());
        assert_eq!(fs::read(file.path()).unwrap(), b"encrypted history");
    }
    #[test]
    fn corrupt_history_is_preserved_instead_of_overwritten() {
        let file = tempfile::NamedTempFile::new().unwrap();
        fs::write(file.path(), b"broken history").unwrap();
        let mut history=History::load_preserving_errors(file.path());
        assert!(history.save(file.path()).is_err());
        assert!(history.start(&uuid::Uuid::new_v4().to_string(), "Fixture", "https://example.test".into()).is_err());
        assert_eq!(fs::read(file.path()).unwrap(),b"broken history");
    }
}
