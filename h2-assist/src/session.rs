use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Role {
    User,
    Assistant,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Message {
    pub role: Role,
    pub content: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SessionState {
    pub session_id: Option<String>,
    pub title: Option<String>,
    pub updated_ts: Option<u64>,
    pub messages: Vec<Message>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionSummary {
    pub session_id: String,
    pub title: String,
    pub updated_ts: u64,
}

pub fn load_last() -> Option<SessionState> {
    let path = last_session_path().ok()?;
    let data = fs::read_to_string(path).ok()?;
    serde_json::from_str(&data).ok()
}

pub fn save_last(state: &SessionState) -> Result<()> {
    let path = last_session_path()?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut state = state.clone();
    state.updated_ts = Some(now_ts());
    let data = serde_json::to_string_pretty(&state)?;
    fs::write(path, data)?;
    if let Some(id) = state.session_id.as_deref() {
        let _ = save_session(id, &state);
    }
    Ok(())
}

pub fn save_to(path: &Path, state: &SessionState) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut state = state.clone();
    state.updated_ts = Some(now_ts());
    let data = serde_json::to_string_pretty(&state)?;
    fs::write(path, data)?;
    Ok(())
}

pub fn export_path() -> Result<PathBuf> {
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let base = dirs::config_dir()
        .ok_or_else(|| anyhow::anyhow!("config dir not found"))?
        .join("h2-assist")
        .join("sessions");
    Ok(base.join(format!("export-{ts}.json")))
}

pub fn list_sessions(limit: usize) -> Result<Vec<PathBuf>> {
    let base = dirs::config_dir()
        .ok_or_else(|| anyhow::anyhow!("config dir not found"))?
        .join("h2-assist")
        .join("sessions");
    let mut entries: Vec<PathBuf> = fs::read_dir(&base)
        .map(|iter| {
            iter.filter_map(|entry| entry.ok().map(|e| e.path()))
                .filter(|path| path.extension().map(|ext| ext == "json").unwrap_or(false))
                .collect()
        })
        .unwrap_or_default();
    entries.sort();
    entries.reverse();
    if entries.len() > limit {
        entries.truncate(limit);
    }
    Ok(entries)
}

pub fn load_session(session_id: &str) -> Option<SessionState> {
    let path = session_path(session_id).ok()?;
    let data = fs::read_to_string(path).ok()?;
    serde_json::from_str(&data).ok()
}

pub fn save_session(session_id: &str, state: &SessionState) -> Result<()> {
    let path = session_path(session_id)?;
    save_to(&path, state)
}

pub fn delete_session(session_id: &str) -> Result<()> {
    let path = session_path(session_id)?;
    if path.exists() {
        fs::remove_file(path)?;
    }
    Ok(())
}

pub fn list_session_summaries(limit: usize) -> Result<Vec<SessionSummary>> {
    let base = sessions_dir()?;
    let mut summaries = Vec::new();
    let entries = fs::read_dir(&base).map(|iter| {
        iter.filter_map(|entry| entry.ok().map(|e| e.path()))
            .filter(|path| {
                path.extension().map(|ext| ext == "json").unwrap_or(false)
                    && path.file_name().map(|name| name != "last_session.json").unwrap_or(true)
            })
            .collect::<Vec<_>>()
    }).unwrap_or_default();

    for path in entries {
        let data = match fs::read_to_string(&path) {
            Ok(data) => data,
            Err(_) => continue,
        };
        let state: SessionState = match serde_json::from_str(&data) {
            Ok(state) => state,
            Err(_) => continue,
        };
        let id = match state.session_id.clone() {
            Some(id) => id,
            None => continue,
        };
        let updated = state.updated_ts.unwrap_or(0);
        let title = state
            .title
            .clone()
            .unwrap_or_else(|| default_title(&state));
        summaries.push(SessionSummary {
            session_id: id,
            title,
            updated_ts: updated,
        });
    }
    summaries.sort_by(|a, b| b.updated_ts.cmp(&a.updated_ts));
    if summaries.len() > limit {
        summaries.truncate(limit);
    }
    Ok(summaries)
}

fn last_session_path() -> Result<PathBuf> {
    Ok(sessions_dir()?.join("last_session.json"))
}

fn session_path(session_id: &str) -> Result<PathBuf> {
    Ok(sessions_dir()?.join(format!("{session_id}.json")))
}

fn sessions_dir() -> Result<PathBuf> {
    Ok(dirs::config_dir()
        .ok_or_else(|| anyhow::anyhow!("config dir not found"))?
        .join("h2-assist")
        .join("sessions"))
}

fn now_ts() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn default_title(state: &SessionState) -> String {
    for msg in &state.messages {
        if matches!(msg.role, Role::User) {
            let trimmed = msg.content.trim();
            if !trimmed.is_empty() {
                return trimmed.chars().take(60).collect();
            }
        }
    }
    "Untitled session".to_string()
}
