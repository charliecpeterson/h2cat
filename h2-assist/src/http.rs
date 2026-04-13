use anyhow::Result;
use reqwest::Client;
use std::time::Duration;

use crate::config::AppConfig;

#[derive(Clone)]
pub struct ApiClient {
    client: Client,
    base_url: String,
}

#[derive(Debug, serde::Serialize)]
pub struct ChatRequest {
    pub session_id: Option<String>,
    pub user_input: String,
    pub mode: String,
    pub context: Option<ChatContext>,
    pub terminal_cwd: Option<String>,
    pub tool_call: Option<ToolRequest>,
    pub tool_result: Option<String>,
}

#[derive(Debug, serde::Deserialize)]
pub struct ChatResponse {
    pub reply: String,
    pub session_id: Option<String>,
    pub sources: Option<Vec<String>>,
    pub tool_request: Option<ToolRequest>,
}

#[derive(Debug, serde::Serialize, serde::Deserialize, Clone)]
pub struct ToolRequest {
    pub tool: String,
    pub path: Option<String>,
}

#[derive(Debug, serde::Serialize)]
pub struct ChatContext {
    pub files: Vec<ContextFile>,
}

#[derive(Debug, serde::Serialize)]
pub struct ContextFile {
    pub path: String,
    pub snippet: String,
}

#[derive(Debug, serde::Serialize)]
pub struct ExecRequest<'a> {
    pub command: &'a str,
}

#[derive(Debug, serde::Deserialize)]
pub struct ExecValidateResponse {
    pub allowed: bool,
    pub reason: Option<String>,
}

#[derive(Debug, serde::Deserialize)]
pub struct ExecRunResponse {
    pub status: String,
    pub output: Option<String>,
}

#[derive(Debug, serde::Deserialize)]
pub struct SessionMessage {
    pub role: String,
    pub content: String,
}

#[derive(Debug, serde::Deserialize)]
pub struct SessionDetail {
    pub session_id: String,
    pub messages: Vec<SessionMessage>,
}

impl ApiClient {
    pub fn new(cfg: &AppConfig) -> Result<Self> {
        let client = Client::builder()
            .timeout(Duration::from_secs(cfg.request_timeout_secs))
            .build()?;
        Ok(Self {
            client,
            base_url: cfg.server_url.clone(),
        })
    }

    pub async fn health_check(&self) -> Result<()> {
        let url = format!("{}/health", self.base_url.trim_end_matches('/'));
        let resp = self.client.get(url).send().await?;
        resp.error_for_status()?;
        Ok(())
    }

    pub async fn chat(&self, req: &ChatRequest) -> Result<ChatResponse> {
        let url = format!("{}/api/v1/chat", self.base_url.trim_end_matches('/'));
        let resp = self.client.post(url).json(req).send().await?;
        let resp = resp.error_for_status()?;
        Ok(resp.json::<ChatResponse>().await?)
    }

    pub async fn exec_validate(&self, req: &ExecRequest<'_>) -> Result<ExecValidateResponse> {
        let url = format!("{}/api/v1/exec/validate", self.base_url.trim_end_matches('/'));
        let resp = self.client.post(url).json(req).send().await?;
        let resp = resp.error_for_status()?;
        Ok(resp.json::<ExecValidateResponse>().await?)
    }

    pub async fn exec_run(&self, req: &ExecRequest<'_>) -> Result<ExecRunResponse> {
        let url = format!("{}/api/v1/exec/run", self.base_url.trim_end_matches('/'));
        let resp = self.client.post(url).json(req).send().await?;
        let resp = resp.error_for_status()?;
        Ok(resp.json::<ExecRunResponse>().await?)
    }

    pub async fn get_session(&self, session_id: &str) -> Result<SessionDetail> {
        let url = format!(
            "{}/api/v1/session/{}",
            self.base_url.trim_end_matches('/'),
            session_id
        );
        let resp = self.client.get(url).send().await?;
        let resp = resp.error_for_status()?;
        Ok(resp.json::<SessionDetail>().await?)
    }
}
