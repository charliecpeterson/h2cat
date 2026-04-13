use anyhow::Result;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    #[serde(alias = "llm_endpoint")]
    pub server_url: String,
    pub request_timeout_secs: u64,
    pub auto_approve_allowlist: Vec<String>,
    pub auto_approve_default: bool,
    pub context_allow_prefix: Vec<String>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            server_url: "http://localhost:8080".to_string(),
            request_timeout_secs: 60,
            auto_approve_allowlist: vec![
                "squeue".to_string(),
                "sacct".to_string(),
                "scontrol show job".to_string(),
                "module avail".to_string(),
                "module list".to_string(),
                "pwd".to_string(),
                "ls".to_string(),
                "whoami".to_string(),
                "hostname".to_string(),
                "df -h".to_string(),
            ],
            auto_approve_default: false,
            context_allow_prefix: vec![
                "/u/home".to_string(),
                "/scratch".to_string(),
            ],
        }
    }
}

impl AppConfig {
    pub fn load() -> Result<Self> {
        let mut builder = config::Config::builder().add_source(config::Config::try_from(&Self::default())?);

        if let Some(cfg_dir) = dirs::config_dir() {
            let cfg_path = cfg_dir.join("hpc-assist").join("config.toml");
            builder = builder.add_source(config::File::from(cfg_path).required(false));
        }

        builder = builder.add_source(config::Environment::with_prefix("HPC_ASSIST").separator("__"));
        let cfg = builder.build()?;
        let mut parsed: Self = cfg.try_deserialize()?;
        if let Ok(url) = std::env::var("H2_ASSIST_SERVER_URL") {
            if !url.trim().is_empty() {
                parsed.server_url = url;
            }
        }
        Ok(parsed)
    }
}
