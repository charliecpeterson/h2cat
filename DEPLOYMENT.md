# Deployment Guide

This guide covers a minimal deployment for the h2-assist backend and client.

## 1. Backend (FastAPI)

### Requirements
- Python 3.10+
- Network access from login nodes to the backend host

### Install
```bash
cd backend
pip install -r requirements.txt
```

### Configure (LLM + Embeddings)
```bash
export H2_ASSIST_LLM_ENDPOINT="https://your-llm-endpoint"
export H2_ASSIST_LLM_API_KEY="your-key"
export H2_ASSIST_LLM_MODEL="gpt-4o-mini"

export H2_ASSIST_EMBEDDINGS_ENDPOINT="https://your-embeddings-endpoint"
export H2_ASSIST_EMBEDDINGS_API_KEY="your-key"
export H2_ASSIST_EMBEDDINGS_MODEL="text-embedding-3-small"
```

### Prepare the KB
```bash
python ingest.py
python index_embeddings.py
```

### Run
```bash
uvicorn main:app --host 0.0.0.0 --port 8080
```

### Optional: systemd unit
Create `/etc/systemd/system/h2-assist.service`:
```ini
[Unit]
Description=h2-assist backend
After=network.target

[Service]
WorkingDirectory=/path/to/h2chat/backend
ExecStart=/usr/bin/uvicorn main:app --host 0.0.0.0 --port 8080
Restart=always
User=backenduser
Environment=H2_ASSIST_LLM_ENDPOINT=...
Environment=H2_ASSIST_LLM_API_KEY=...
Environment=H2_ASSIST_LLM_MODEL=gpt-4o-mini

[Install]
WantedBy=multi-user.target
```

## 2. Client (CLI/TUI)

### Build
```bash
cd h2-assist
cargo build --release
```

### Install
```bash
install -m 0755 target/release/h2-assist /usr/local/bin/h2-assist
```

### Configure
Create `~/.config/h2-assist/config.toml`:
```toml
server_url = "https://backend-host:8080"
request_timeout_secs = 60
auto_approve_default = false
context_allow_prefix = ["/u/home", "/scratch"]
auto_approve_allowlist = ["squeue", "sacct", "scontrol show job"]
```

## 3. Network + Security Notes
- Prefer TLS between client and backend.
- Use `rbac.toml` for API key enforcement.
- Keep the backend on a VM/service node, not on login nodes.

## 4. Smoke Test
```bash
curl http://backend-host:8080/health
h2-assist health
h2-assist query "How do I request GPUs?"
```
