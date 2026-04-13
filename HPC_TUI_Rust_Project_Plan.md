
# HPC TUI Assistant — Rust-first Project Plan

## 1. Project Goal
Build a secure, fast, single-binary Rust CLI/TUI assistant for HPC environments that provides chat-based help and bounded agent capabilities (job inspection, generation, and submission) while delegating RAG, LLM interaction, and policy enforcement to a backend service.

This is designed to be **production-grade**, not a toy.

---

## 2. Core Principles
- **Suggest-first, execute-second**: the LLM never runs shell commands directly.
- **Least privilege**: all execution occurs via a policy-enforced executor.
- **Auditable**: every action is logged with provenance.
- **On-prem friendly**: supports Ollama / local LLM APIs.
- **SSH-first UX**: optimized for terminal and TUI workflows.

---

## 3. High-Level Architecture

### Client (this project)
- Rust CLI + TUI (single static binary)
- Manages:
  - User interaction (CLI / TUI)
  - Sessions
  - Auth tokens
  - Confirmation flows
- Communicates with backend via HTTPS or gRPC
- Runs with the same OS permissions as the invoking user (no privilege escalation)

### Backend (separate service)
- RAG ingestion and retrieval
- Embeddings + vector store
- LLM access (Ollama/OpenAI-compatible API)
- Executor service with policy enforcement
- Auth, RBAC, audit logging

### Deployment Options (High-Level)
```text
Local-only (small scale)
  [User on login node]
    └─ h2-assist (TUI/CLI)
         ├─ Reads shared docs/FAQ/examples from FS
         └─ Calls LLM endpoint directly

Client + Backend (recommended at scale)
  [User on login node]
    └─ h2-assist (TUI/CLI)
         └─ HTTPS/gRPC
              └─ [Backend on VM/service node]
                   ├─ RAG/indexing + policy
                   ├─ LLM proxy / model access
                   └─ Metrics/audit logs
```

Decision: proceed with the Client + Backend model.

### Executor (backend subservice)
- Runs validated commands as the invoking user
- Enforces whitelists and path restrictions
- Supports dry-run and preview modes

---

## 4. Technology Choices

### Rust Client
- Async runtime: `tokio`
- CLI parsing: `clap`
- TUI: `ratatui` + `crossterm`
- HTTP: `reqwest`
- Serialization: `serde`, `serde_json`
- Logging: `tracing`
- Config: `config`, `dirs`
- Optional gRPC: `tonic`
- Static builds: `musl` target
- Configurable LLM endpoint (default to in-house OpenAI-compatible API)

### Backend (recommended)
- Python + FastAPI
- Vector DB: Chroma / FAISS
- Executor isolation via subprocess or container
- LLM via Ollama or cloud API

---

## 5. CLI Surface

```bash
h2-assist query "How do I request 4 GPUs for 48 hours?"
h2-assist chat
h2-assist generate slurm --gpus 4 --time 48:00:00
h2-assist run --cmd "squeue -u $USER"
h2-assist session resume <id>
```

Flags:
- `--session <id>`
- `--format text|json|md`
- `--dry-run`
- `--verbose`

---

## 6. TUI Design

### Layout
- Left: Chat conversation
- Right-top: Sources / provenance
- Right-bottom: Code or script preview
- Bottom: Input bar
- Status bar: user, session, risk level
- Optional left-bottom: Context drawer (selected files, pasted snippets, retrieved docs)
- Optional modal: Support ticket form
- Optional right: Terminal pane (PTY) for user shell context and agent command execution

### Key Bindings
- `Enter`: send message
- `Ctrl-E`: open script in `$EDITOR`
- `F5`: execute (requires confirmation)
- `:save`, `:load`, `:history` commands
- `Tab`: cycle focus (chat, context, sources, preview, input)
- `Ctrl-F`: open file picker for context selection
- `Ctrl-T`: open support ticket modal
- `Ctrl-R`: run last suggested command in terminal
- `Ctrl-A`: toggle auto-approve for suggested commands (session only)
- `Ctrl-H`: toggle help overlay
- `Up/Down`: input history (chat or terminal)
- `Ctrl-P`: command palette
- `Ctrl-C`: copy last assistant response
- `Ctrl-M`: toggle agent mode
- `Ctrl-L`: list recent sessions

### Command Palette Actions
- `save session`: export chat history to file
- `clear session`: clear chat history and session id

### Chat Slash Commands
- `/term <cmd>`: send a command to the terminal pane

### Context Controls
- Context drawer shows:
  - Selected files (path + size + last modified)
  - Retrieved docs with provenance
  - Manual notes/snippets
- Actions:
  - Add file (picker), remove file, open file preview
  - Toggle include/exclude per item
  - Set per-item budget (max tokens/lines)
- Default file policy:
  - Store only paths + metadata until user explicitly includes content
  - Include first N lines or a targeted snippet; never whole files by default
  - Hard limits: max total bytes and max files per message

### Support Ticket UX (Jitbit)
- Primary action: open browser to `https://support.idre.ucla.edu/helpdesk/Tickets/New`
- Optional action: submit ticket via backend connector if available
- Ticket modal fields: subject, description, severity, attach context (optional)
- Require explicit user approval before submit

---

## 7. Backend API (Minimal)

### Chat
POST `/api/v1/chat`
```json
{
  "session_id": "optional",
  "user_input": "...",
  "mode": "chat|agent",
  "env_meta": {}
}
```

### Executor
POST `/api/v1/exec/validate`
POST `/api/v1/exec/run`

### Generate
POST `/api/v1/generate/slurm`

### Sessions
POST `/api/v1/session`
GET `/api/v1/session/{id}`

### Support Tickets (Optional)
POST `/api/v1/ticket`
```json
{
  "subject": "string",
  "body": "string",
  "severity": "low|medium|high",
  "submit_mode": "jitbit_api|sendmail|open_url",
  "context": {
    "session_id": "optional",
    "selected_files": ["path1", "path2"],
    "last_messages": ["..."],
    "snippets": [
      {
        "path": "string",
        "start_line": 1,
        "end_line": 40,
        "sha256": "optional"
      }
    ]
  }
}
```

### Ticket Submission (Backend)
- Jitbit API: server-side credentialed submit (preferred if API access is available)
- Sendmail: server-side mailer to helpdesk address (fallback)
- Always require user approval and show the exact payload before sending

---

## 8. Context & Retrieval Strategy

- Hybrid retrieval (BM25 + embeddings)
- Chunked documents with metadata:
  - type (doc, example, FAQ)
  - module, cluster, recency
- Intent detection before retrieval
- Token-budget-aware context selection
- Optional lightweight graph linking examples ↔ modules

### Knowledge Base Layout (Backend)
- `docs/` HPC policies, user guides, scheduler docs
- `examples/` Slurm scripts, workflows, job templates
- `faq/` common questions, error explanations, quick fixes
- `agent/` tool descriptions, command policies, safety rules
- `rules/` system policies, prompt constraints, refusal rules

### Context Mounting Strategy
- Build a per-request "context pack" that includes only:
  - Top N retrieved chunks (with provenance)
  - Relevant examples or templates
  - Active cluster policy rules
  - User-selected snippets/files
- Require a minimum source count for factual answers; otherwise ask a clarifying question
- Prefer examples from the same cluster or partition when available

### Context Quality Controls
- De-duplicate overlapping chunks
- Enforce recency bias for rapidly changing docs
- Apply a hard cap on total tokens and per-source tokens
- Maintain a "do-not-use" list for deprecated or unsafe guidance

### Context Ranking Heuristics (Example)
- Score = 0.35 * semantic_similarity
  + 0.20 * BM25
  + 0.15 * cluster_match
  + 0.10 * doc_recency
  + 0.10 * example_match
  + 0.10 * user_role_relevance
- Hard boosts:
  - Exact error code or job state match
  - Same partition / module / software version
- Hard penalties:
  - Deprecated docs
  - Cross-cluster mismatch without explicit user override

---

## 9. Agent Capabilities (Whitelisted)

### Read-only (MVP)
- `squeue -u $USER`
- `sacct`
- `scontrol show job`
- `module avail`
- `df -h` (scoped)

### Write / submit (post-MVP)
- `sbatch` (always preview first)
- File writes only in approved paths

### Explicitly forbidden
- `sudo`
- arbitrary `rm`
- network exfiltration tools

### Agent Mode UX
- Mode toggle in status bar (Chat | Agent)
- Agent mode requires an explicit confirmation banner
- Preview any file reads/command suggestions before execution
- Approval policies:
  - Approve per-command by default
  - Allow "approve all for session" with visible indicator
  - Optional auto-approve for a safe allowlist
  - Show approval mode in status bar

---

## 10. Security Model
- TLS everywhere (internal CA supported)
- Short-lived auth tokens
- No secrets in prompts
- Immutable audit logs
- RBAC + rate limits
- Prompt-injection hardened retrieval
- Redact/ignore common secret patterns when attaching context
- Explicit user consent before sending file contents to backend
- No elevation: client and executor actions are constrained to user permissions
- Allow users to override LLM endpoint only if policy allows (config allowlist)
- Command policy list is maintained in the knowledge base and enforced by executor

---

## 11. Repository Layout

```text
h2-assist/
├─ Cargo.toml
├─ src/
│  ├─ main.rs
│  ├─ cli.rs
│  ├─ config.rs
│  ├─ http.rs
│  ├─ tui/
│  ├─ session.rs
│  └─ executor.rs
├─ README.md
├─ PLAN.md
```

---

## 12. Dev Environment (Cluster)
- Load Miniforge module:
  - `module load miniforge`
- Activate environment:
  - `conda activate h2chat`
  - Or run commands without activating:
    - `conda run -n h2chat <command>`
- Rust toolchain is provided inside the `h2chat` conda env

---

## 13. Sprint Plan

### Sprint 1
- Repo scaffold
- CLI skeleton
- Config + auth token handling
- LLM endpoint config (default + override)

### Sprint 2
- Backend API client
- Query + chat commands
- LLM health check + latency indicator

### Sprint 3
- TUI layout + input loop
- Context drawer + file picker UX
- Jitbit ticket modal (open URL)

### Sprint 4
- Executor validation & confirm flow
- Optional backend ticket submit connector

### Sprint 5
- Session persistence + provenance display

### Sprint 6
- Packaging, static build, docs

---

## 14. Success Criteria
- Reduces HPC support tickets
- Produces usable Slurm scripts
- Prevents unsafe commands
- Users adopt it in SSH workflows

## 15. Operations & Governance
- Policy ownership: maintain allowed/denied command list in docs (versioned, auditable)
- Usage logging: capture aggregate usage metrics (counts, latency) without storing chat text
- Chat logs: optional local storage in user home directory (opt-in)
- Rate limits or usage caps per user if needed

### Policy File Format (Example)
```toml
version = "1.0"

[commands]
allow = [
  "squeue",
  "sacct",
  "scontrol show job",
  "module avail",
  "df -h"
]
deny = [
  "sudo",
  "rm -rf",
  "nc",
  "curl | sh"
]

[paths]
allow_prefix = ["/u/home", "/scratch"]
deny_prefix = ["/etc", "/root", "/var/log"]

[auto_approve]
enabled = false
allow = ["squeue", "sacct"]
```

### Usage Metrics (Example)
```json
{
  "ts": "2025-01-15T12:00:00Z",
  "user_hash": "sha256",
  "session_id": "uuid",
  "mode": "chat|agent",
  "action": "query|exec_validate|exec_run|ticket",
  "latency_ms": 1234,
  "status": "ok|error|timeout"
}
```

## 16. Reliability & UX Signals
- Health check endpoint for LLM/backend
- Surface latency and degraded mode indicators in status bar
- Fallback messaging when LLM is unavailable or slow

---

## 17. Non-Goals
- Fully autonomous agents
- Arbitrary shell access
- Replacing schedulers or admins

---

## 18. Long-Term Extensions
- VSCode / Jupyter integration
- Web UI for support staff
- Rust executor for higher isolation
- Multi-cluster federation

---

## 19. Status
This plan is intentionally conservative, secure, and production-oriented.  
It prioritizes **trust, safety, and real user value** over novelty.
