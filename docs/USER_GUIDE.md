# h2-assist User Guide

## Overview
h2-assist is a TUI + CLI client for an HPC-focused chat assistant. It uses a backend service for chat, retrieval, and agent tools. The TUI includes a terminal pane so you can run commands as your own user while chatting.

## Components
- TUI/CLI client: `h2-assist/` (Rust)
- Backend API: `backend/` (FastAPI)
- Knowledge base: `kb/` (docs, examples, metadata)

## Quick Start
### 1) Start the backend
From `backend/`:

```
uvicorn main:app --host 0.0.0.0 --port 8080
```

### 2) Build and run the client
From `h2-assist/`:

```
cargo build --release
./target/release/h2-assist chat
```

## TUI Basics
- Chat panel (left): talk to the assistant.
- Terminal panel (top-right): your live shell in a PTY.
- Context panel (bottom-right): selected files for context.

### Key bindings
- `Tab`: switch focus (chat/terminal)
- `Ctrl-T`: toggle agent mode (chat/agent)
- `Ctrl-A`: toggle auto-approve (session)
- `Ctrl-G`: action mode to run suggested commands (Up/Down select, Enter run, Esc exit)
- `Ctrl-E`: toggle selected context file
- `Ctrl-X`: remove selected context file
- `Ctrl-F`: add context file
- `Ctrl-V`: preview selected context file
- `Ctrl-P`: command palette
- `Ctrl-H`: help
- `Ctrl-L`: list recent sessions
- `Alt-Up/Down`: select context file
- `PageUp/PageDown`: scroll active pane
- `Home/End`: jump to top/bottom
- `Ctrl-C`: quit

## Sessions
Sessions are saved as JSON in your config directory under `h2-assist/sessions/`.

In the session list (`Ctrl-L`):
- `Enter` switches to the selected session
- `N` creates a new session
- `R` renames the selected session
- `D` deletes the selected session
- `Esc` closes the panel

Session titles are auto-populated from the first user message and can be edited later.

## Context files
Context selections are saved to `h2-assist/context.json` so they persist across runs.
Use `Ctrl-E` to toggle a file on/off and `Ctrl-X` to remove it from the list.

## Agent Mode (Early)
Agent mode currently supports safe tools executed via the client terminal:
- `pwd`: show current working directory
- `list_dir`: list directory contents
- `read_file`: read a file

How it works:
1) The client sends `mode=agent` to the backend.
2) The backend may request a tool run, the client executes it in the terminal pane, then sends results back.
3) Responses are prefixed with a marker such as:
   `[tool:list_dir path=/path]`

### Working directory behavior
The TUI queries the terminal with `pwd` (in agent mode) and uses that as the working directory for tools and the file picker. If you want a fixed base directory, set:

```
export H2_ASSIST_AGENT_HOME="/u/home/<user>"
```

## Conversation history
The backend keeps a rolling history summary to manage token usage:
- Full history is kept until it exceeds a token budget.
- Older turns are summarized and the most recent turns are kept verbatim.

You can tune budgets with:
```
export H2_ASSIST_HISTORY_TOKENS=3000
export H2_ASSIST_SUMMARY_TOKENS=400
export H2_ASSIST_RECENT_TURNS=6
```

## Knowledge Base (KB) pipeline
The KB lives in `kb/`.

### Crawl docs (example)
From `backend/`:

```
python crawl.py https://www.hoffman2.idre.ucla.edu/ 100
```

### Ingest to index
From `backend/`:

```
python ingest.py
```

### Optional: Embeddings + Chroma
Set env vars:

```
export H2_ASSIST_EMBEDDINGS_ENDPOINT="https://api.openai.com"
export H2_ASSIST_EMBEDDINGS_MODEL="text-embedding-3-small"
export H2_ASSIST_EMBEDDINGS_API_KEY="<key>"
```

Then index:

```
python index_embeddings.py
```

## Config
Configuration examples live in `h2-assist/config.toml.example`.
Key settings include server URL, timeouts, and auto-approve defaults.

### Client server URL
You can point the client at the backend with:
```
export H2_ASSIST_SERVER_URL="http://localhost:8080"
```

Legacy config key `llm_endpoint` is still accepted in config files for backward compatibility.

## Deployment notes
- The backend runs as a service (VM or login node). The client is a precompiled binary on the cluster.
- Agent tools and exec endpoints should be protected via RBAC and policy files.

## Troubleshooting
- If agent mode looks like normal chat, restart the backend and confirm `[chat] mode=agent` in logs.
- Chroma telemetry warnings are harmless and can be ignored.
- If listing/reading fails, check `backend/policy.toml` path allow/deny.

## References
- `DEPLOYMENT.md`
- `KB.md`
- `KB_SETUP.md`
- `HPC_TUI_Rust_Project_Plan.md`
