use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};

#[derive(Clone, Serialize, Deserialize)]
pub struct Message {
    pub role: String,
    pub content: String,
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Conversation {
    pub id: String,
    pub team: String,
    #[serde(default)]
    pub team_name: String,
    #[serde(default)]
    pub model: String,
    pub server: String,
    pub messages: Vec<Message>,
    #[serde(default)]
    pub protocol: String,
    #[serde(default)]
    pub tools: bool,
    #[serde(default)]
    pub documents: Vec<crate::ai::Document>,
}

pub fn validate_messages(messages: &[Message]) -> Result<()> {
    if messages.len() > 40
        || messages.iter().any(|message| {
            !matches!(message.role.as_str(), "user" | "assistant")
                || message.content.len() > 50_000
        })
    {
        bail!("Invalid AI conversation messages");
    }
    Ok(())
}
