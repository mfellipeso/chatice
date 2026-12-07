//! Minimal Ollama `/api/chat` client (works for local Ollama and Ollama Cloud).

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Message {
    pub role: String,
    #[serde(default)]
    pub content: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tool_calls: Vec<ToolCall>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_name: Option<String>,
    /// Base64 images for vision models (a user message only).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ToolCall {
    pub function: FunctionCall,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct FunctionCall {
    pub name: String,
    #[serde(default)]
    pub arguments: Value,
}

impl Message {
    pub fn new(role: &str, content: impl Into<String>) -> Self {
        Self {
            role: role.into(),
            content: content.into(),
            ..Default::default()
        }
    }
}

#[derive(Clone)]
pub struct Llm {
    pub base_url: String,
    pub api_key: String,
    pub model: String,
    pub http: reqwest::Client,
}

impl Llm {
    /// One non-streaming chat round. Empty `tools` means a plain text answer is expected.
    pub async fn chat(&self, messages: &[Message], tools: &[Value]) -> Result<Message, String> {
        let mut body = json!({"model": self.model, "messages": messages, "stream": false});
        if !tools.is_empty() {
            body["tools"] = json!(tools);
        }
        let url = format!("{}/api/chat", self.base_url.trim_end_matches('/'));
        let mut req = self.http.post(url).json(&body);
        if !self.api_key.is_empty() {
            req = req.bearer_auth(&self.api_key);
        }
        let res = req
            .send()
            .await
            .map_err(|e| format!("llm request failed: {e}"))?;
        let status = res.status();
        if !status.is_success() {
            let text = res.text().await.unwrap_or_default();
            return Err(format!("llm returned {status}: {text}"));
        }
        #[derive(Deserialize)]
        struct Reply {
            message: Message,
        }
        let reply: Reply = res
            .json()
            .await
            .map_err(|e| format!("llm bad reply: {e}"))?;
        Ok(reply.message)
    }
}
