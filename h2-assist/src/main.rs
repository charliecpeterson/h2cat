use anyhow::Result;
use clap::Parser;
use tracing::{info, warn};

#[tokio::main]
async fn main() -> Result<()> {
    let panic_path = dirs::config_dir()
        .unwrap_or_else(|| std::path::PathBuf::from("."))
        .join("h2-assist")
        .join("panic.log");
    std::panic::set_hook(Box::new(move |info| {
        if let Some(parent) = panic_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let msg = format!("{info}\n");
        let _ = std::fs::write(&panic_path, msg);
    }));

    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();

    let args = h2_assist::cli::Cli::parse();
    let cfg = h2_assist::config::AppConfig::load().unwrap_or_else(|err| {
        warn!(error = %err, "using default config");
        h2_assist::config::AppConfig::default()
    });

    match args.command {
        h2_assist::cli::Command::Query { text } => {
            info!("query: {text}");
            let client = h2_assist::http::ApiClient::new(&cfg)?;
            let req = h2_assist::http::ChatRequest {
                session_id: None,
                user_input: text,
                mode: "chat".to_string(),
                context: None,
                terminal_cwd: std::env::var("PWD")
                    .ok()
                    .or_else(|| std::env::var("HOME").ok()),
                tool_call: None,
                tool_result: None,
            };
            let start = std::time::Instant::now();
            let resp = client.chat(&req).await?;
            let latency = start.elapsed().as_millis();
            println!("{}", resp.reply);

            let _ = h2_assist::metrics::log_event(&h2_assist::metrics::MetricEvent {
                ts: h2_assist::metrics::now_ts(),
                user: h2_assist::metrics::current_user(),
                session_id: resp.session_id.clone(),
                mode: "chat".to_string(),
                action: "query".to_string(),
                latency_ms: Some(latency),
                status: "ok".to_string(),
            });
        }
        h2_assist::cli::Command::Health => {
            let client = h2_assist::http::ApiClient::new(&cfg)?;
            let start = std::time::Instant::now();
            let res = client.health_check().await;
            let latency = start.elapsed().as_millis();
            let status = if res.is_ok() { "ok" } else { "error" };
            let _ = h2_assist::metrics::log_event(&h2_assist::metrics::MetricEvent {
                ts: h2_assist::metrics::now_ts(),
                user: h2_assist::metrics::current_user(),
                session_id: None,
                mode: "system".to_string(),
                action: "health".to_string(),
                latency_ms: Some(latency),
                status: status.to_string(),
            });
            res?;
            let elapsed = start.elapsed();
            println!("ok ({:?})", elapsed);
        }
        h2_assist::cli::Command::Chat => {
            info!("starting TUI chat");
            h2_assist::tui::run(&cfg).await?;
        }
        h2_assist::cli::Command::Generate { gpus, time } => {
            info!("generate slurm: gpus={gpus}, time={time}");
            // TODO: call generate endpoint.
        }
        h2_assist::cli::Command::Run { cmd } => {
            info!("run command: {cmd}");
            let client = h2_assist::http::ApiClient::new(&cfg)?;
            let validate =
                client.exec_validate(&h2_assist::http::ExecRequest { command: &cmd }).await?;
            if !validate.allowed {
                eprintln!(
                    "command rejected: {}",
                    validate.reason.unwrap_or_else(|| "policy denied".to_string())
                );
                return Ok(());
            }

            println!("About to run: {cmd}");
            println!("Proceed? [y/N]");
            let mut input = String::new();
            std::io::stdin().read_line(&mut input)?;
            let approved = matches!(input.trim().to_lowercase().as_str(), "y" | "yes");
            if !approved {
                println!("Canceled.");
                return Ok(());
            }

            let res = client.exec_run(&h2_assist::http::ExecRequest { command: &cmd }).await?;
            if let Some(output) = res.output {
                println!("{output}");
            } else {
                println!("status: {}", res.status);
            }
        }
        h2_assist::cli::Command::Session { id } => {
            info!("resume session: {id}");
            let client = h2_assist::http::ApiClient::new(&cfg)?;
            let session = client.get_session(&id).await?;
            println!("session: {}", session.session_id);
            for msg in session.messages {
                println!("{}: {}", msg.role, msg.content);
        }
    }
}

    info!("using server URL: {}", cfg.server_url);
    Ok(())
}
