from fastapi import FastAPI, HTTPException, Request
from pydantic import BaseModel
import uuid
import json
from pathlib import Path
import os
import re
import requests
from typing import List
import tomli
import getpass

try:
    from rank_bm25 import BM25Okapi
except Exception:  # pragma: no cover - optional dependency
    BM25Okapi = None

try:
    import chromadb
    from chromadb.config import Settings
except Exception:  # pragma: no cover - optional dependency
    chromadb = None

try:
    from embeddings import embed
except Exception:  # pragma: no cover - optional dependency
    embed = None

app = FastAPI(title="h2-assist-backend")


class ChatRequest(BaseModel):
    session_id: str | None = None
    user_input: str
    mode: str
    context: dict | None = None
    terminal_cwd: str | None = None
    tool_call: dict | None = None
    tool_result: str | None = None


class Message(BaseModel):
    role: str
    content: str


class ChatResponse(BaseModel):
    reply: str
    session_id: str | None = None
    sources: list[str] | None = None
    tool_request: dict | None = None


class SessionResponse(BaseModel):
    session_id: str


class SessionDetail(BaseModel):
    session_id: str
    messages: list[Message]


class ExecRequest(BaseModel):
    command: str


class ExecValidateResponse(BaseModel):
    allowed: bool
    reason: str | None = None


class ExecRunResponse(BaseModel):
    status: str
    output: str | None = None


SESSIONS: dict[str, list[Message]] = {}
SESSION_SUMMARIES: dict[str, str] = {}
INDEX_PATH = Path("./index.json")
INDEX: list[dict] = []
BM25 = None
BM25_DOCS: List[dict] = []
CHROMA_PATH = Path("./chroma")
CHROMA_COLLECTION = "h2-assist"
POLICY_PATH = Path("./policy.toml")
POLICY: dict = {}
RBAC_PATH = Path("./rbac.toml")
RBAC: dict = {}
LLM_ENDPOINT = os.getenv("H2_ASSIST_LLM_ENDPOINT", "")
LLM_API_KEY = os.getenv("H2_ASSIST_LLM_API_KEY", "")
LLM_MODEL = os.getenv("H2_ASSIST_LLM_MODEL", "gpt-4o-mini")
MAX_TOOL_BYTES = 200_000
MAX_DIR_ENTRIES = 200
DEFAULT_HOME = os.getenv("H2_ASSIST_AGENT_HOME", str(Path.home()))
MAX_HISTORY_TOKENS = int(os.getenv("H2_ASSIST_HISTORY_TOKENS", "3000"))
SUMMARY_TARGET_TOKENS = int(os.getenv("H2_ASSIST_SUMMARY_TOKENS", "400"))
RECENT_TURNS = int(os.getenv("H2_ASSIST_RECENT_TURNS", "6"))


def load_index() -> None:
    global INDEX
    global BM25
    global BM25_DOCS
    if INDEX_PATH.exists():
        try:
            INDEX = json.loads(INDEX_PATH.read_text(encoding="utf-8"))
        except json.JSONDecodeError:
            INDEX = []
    if BM25Okapi and INDEX:
        tokenized = [tokenize(item.get("content", "")) for item in INDEX]
        BM25 = BM25Okapi(tokenized)
        BM25_DOCS = INDEX


def load_policy() -> None:
    global POLICY
    if POLICY_PATH.exists():
        POLICY = tomli.loads(POLICY_PATH.read_text(encoding="utf-8"))
    else:
        POLICY = {}


def load_rbac() -> None:
    global RBAC
    if RBAC_PATH.exists():
        RBAC = tomli.loads(RBAC_PATH.read_text(encoding="utf-8"))
    else:
        RBAC = {}


def retrieve_context(query: str, top_k: int = 4, topics: list[str] | None = None) -> list[dict]:
    if not INDEX:
        return []
    topics = topics or []
    if chromadb and CHROMA_PATH.exists():
        client = chromadb.PersistentClient(path=str(CHROMA_PATH), settings=Settings(anonymized_telemetry=False))
        collection = client.get_or_create_collection(CHROMA_COLLECTION)
        if embed:
            query_embedding = embed([query])[0]
            result = collection.query(query_embeddings=[query_embedding], n_results=top_k * 3)
        else:
            result = collection.query(query_texts=[query], n_results=top_k * 3)
        docs = []
        for i in range(len(result.get("documents", [[]])[0])):
            meta = result["metadatas"][0][i]
            content = result["documents"][0][i]
            doc = {
                "path": meta.get("path", ""),
                "heading": meta.get("heading", ""),
                "section_path": meta.get("section_path", ""),
                "content": content,
                "type": meta.get("type", ""),
                "topic": meta.get("topic", ""),
                "scope": meta.get("scope", ""),
                "priority": meta.get("priority", ""),
                "kind": meta.get("kind", ""),
                "cluster": meta.get("cluster", ""),
                "recency": meta.get("recency", ""),
                "source": meta.get("source", ""),
                "tags": meta.get("tags", "").split(",") if meta.get("tags") else [],
            }
            docs.append(doc)
        if docs:
            if topics:
                filtered = [d for d in docs if d.get("topic") in topics or any(t in topics for t in d.get("tags", []))]
                docs = filtered or docs
            return docs[:top_k]
    if BM25:
        scores = BM25.get_scores(tokenize(query))
        ranked = sorted(
            zip(scores, BM25_DOCS),
            key=lambda x: x[0],
            reverse=True,
        )
        results = [item for score, item in ranked[:top_k] if score > 0]
        if topics:
            filtered = [d for d in results if d.get("topic") in topics or any(t in topics for t in d.get("tags", []))]
            return filtered or results
        return results
    terms = {t.lower() for t in query.split() if t.strip()}
    scored = []
    for item in INDEX:
        content = (item.get("content") or "").lower()
        score = sum(1 for t in terms if t in content)
        if score > 0:
            scored.append((score, item))
    scored.sort(key=lambda x: x[0], reverse=True)
    results = [item for _, item in scored[:top_k]]
    if topics:
        filtered = [d for d in results if d.get("topic") in topics or any(t in topics for t in d.get("tags", []))]
        return filtered or results
    return results


def classify_query(user_input: str) -> dict:
    lower = user_input.lower()
    if re.search(r"(/[^\\s]+|[\\w./-]+\\.[A-Za-z0-9]+)", user_input) or "my file" in lower:
        return {"use_kb": False, "topics": []}
    topics = []
    if any(k in lower for k in ["slurm", "sbatch", "squeue", "sacct", "salloc"]):
        topics.append("slurm")
    if any(k in lower for k in ["gpu", "cuda", "a100", "v100"]):
        topics.append("gpu")
    if any(k in lower for k in ["storage", "quota", "scratch"]):
        topics.append("storage")
    if any(k in lower for k in ["login", "ssh", "connect"]):
        topics.append("login")
    if "module" in lower:
        topics.append("modules")
    if any(k in lower for k in ["transfer", "scp", "rsync"]):
        topics.append("transfer")
    if "policy" in lower or "acceptable use" in lower:
        topics.append("policy")
    return {"use_kb": True, "topics": topics}


def tokenize(text: str) -> list[str]:
    return [t for t in re.split(r"[^a-zA-Z0-9]+", text.lower()) if t]


def estimate_tokens(text: str) -> int:
    return max(1, len(text) // 4)


def estimate_message_tokens(messages: list[Message]) -> int:
    total = 0
    for msg in messages:
        total += estimate_tokens(msg.content)
    return total


def summarize_messages(messages: list[Message]) -> str:
    if not messages:
        return ""
    transcript = "\n".join(f"{m.role}: {m.content}" for m in messages)
    if not LLM_ENDPOINT:
        return transcript[:1600]
    system = (
        "Summarize the conversation for future context. "
        "Capture key facts, decisions, and user intents. "
        f"Keep it under {SUMMARY_TARGET_TOKENS} tokens."
    )
    payload = {
        "model": LLM_MODEL,
        "messages": [
            {"role": "system", "content": system},
            {"role": "user", "content": transcript},
        ],
        "temperature": 0.2,
    }
    headers = {"Content-Type": "application/json"}
    if LLM_API_KEY:
        headers["Authorization"] = f"Bearer {LLM_API_KEY}"
    resp = requests.post(
        f"{LLM_ENDPOINT}/v1/chat/completions",
        json=payload,
        headers=headers,
        timeout=30,
    )
    resp.raise_for_status()
    data = resp.json()
    return data["choices"][0]["message"]["content"]


def get_history_context(session_id: str) -> tuple[str | None, list[Message]]:
    messages = SESSIONS.get(session_id, [])
    if not messages:
        return None, []
    summary = SESSION_SUMMARIES.get(session_id)
    recent = messages[-RECENT_TURNS:] if RECENT_TURNS > 0 else []
    total_tokens = estimate_message_tokens(messages)
    if total_tokens <= MAX_HISTORY_TOKENS:
        return summary, recent
    older = messages[:-RECENT_TURNS] if RECENT_TURNS > 0 else messages
    new_summary = summarize_messages(older)
    SESSION_SUMMARIES[session_id] = new_summary
    return new_summary, recent


def call_llm(
    user_input: str,
    context: list[dict],
    mode: str,
    tool_call: str | None = None,
    tool_result: str | None = None,
    cwd_hint: str | None = None,
    history_summary: str | None = None,
    recent_history: list[Message] | None = None,
) -> str:
    if not LLM_ENDPOINT:
        return f"stubbed response to: {user_input}"
    context_text = "\n\n".join(
        f"[{i+1}] {c.get('heading','')}\n{c.get('content','')}"
        for i, c in enumerate(context)
    )
    system = (
        "You are h2-assist, an HPC helper for Hoffman2. "
        "Answer with citations when possible. If context is missing, ask a clarifying question."
    )
    if mode == "agent":
        system += (
            " In agent mode, you may request tools by replying with JSON only, "
            "e.g. {\"tool\":\"read_file\",\"path\":\"/path\"} or "
            "{\"tool\":\"list_dir\",\"path\":\"/path\"}. "
            "If you use a tool, wait for results before answering."
        )
        if cwd_hint:
            system += f" The current terminal directory is {cwd_hint}."
        else:
            system += f" The default home directory is {DEFAULT_HOME}."
    history_block = ""
    if history_summary:
        history_block += f"\n\nConversation summary:\n{history_summary}"
    if recent_history:
        transcript = "\n".join(
            f"{m.role}: {m.content}" for m in recent_history
        )
        history_block += f"\n\nRecent conversation:\n{transcript}"

    payload = {
        "model": LLM_MODEL,
        "messages": [
            {"role": "system", "content": system},
            {
                "role": "user",
                "content": f"Context:\\n{context_text}{history_block}\\n\\nQuestion: {user_input}",
            },
        ],
        "temperature": 0.2,
    }
    if tool_call and tool_result is not None:
        payload["messages"].append({"role": "assistant", "content": tool_call})
        payload["messages"].append(
            {"role": "user", "content": f"Tool result:\\n{tool_result}\\n\\nAnswer the question."}
        )
    headers = {"Content-Type": "application/json"}
    if LLM_API_KEY:
        headers["Authorization"] = f"Bearer {LLM_API_KEY}"
    resp = requests.post(f"{LLM_ENDPOINT}/v1/chat/completions", json=payload, headers=headers, timeout=30)
    resp.raise_for_status()
    data = resp.json()
    return data["choices"][0]["message"]["content"]


def extract_tool_call(text: str) -> dict | None:
    cleaned = text.strip()
    if cleaned.startswith("```"):
        match = re.search(r"```(?:json)?\\n(.*?)```", cleaned, re.S)
        if match:
            cleaned = match.group(1).strip()
    if not cleaned.startswith("{"):
        return None
    try:
        data = json.loads(cleaned)
    except json.JSONDecodeError:
        return None
    if isinstance(data, dict) and isinstance(data.get("tool"), str):
        return data
    return None


def infer_tool_call(text: str, cwd_hint: str | None) -> dict | None:
    lower = text.lower()
    if "current directory" in lower or "pwd" in lower or "where am i" in lower:
        return {"tool": "pwd"}
    if any(word in lower for word in ["list", "directory", "folder", "files"]):
        if "home" in lower:
            return {"tool": "list_dir", "path": DEFAULT_HOME}
        match = re.search(r"(~?/[^\\s]+|\\./[^\\s]+|\\../[^\\s]+)", text)
        if match:
            return {"tool": "list_dir", "path": match.group(1)}
        return {"tool": "list_dir", "path": cwd_hint or DEFAULT_HOME}
    if not any(word in lower for word in ["read", "open", "show", "summarize", "summary", "content", "contents", "cat", "view", "inspect"]):
        return None
    match = re.search(r"`?([\\w./-]+\\.[A-Za-z0-9]+)`?", text)
    if match:
        return {"tool": "read_file", "path": match.group(1)}
    for token in text.replace("`", " ").split():
        cleaned = token.strip(".,:;!?()[]{}<>\"'")
        if "." in cleaned and cleaned.split(".")[-1].isalnum():
            return {"tool": "read_file", "path": cleaned}
    return None


def is_path_allowed(path: Path) -> bool:
    policy_paths = POLICY.get("paths", {})
    allow = policy_paths.get("allow_prefix", [])
    deny = policy_paths.get("deny_prefix", [])
    normalized = str(path)
    if any(normalized.startswith(d) for d in deny):
        return False
    if allow and not any(normalized.startswith(a) for a in allow):
        return False
    return True


def resolve_path(path_str: str, base_dir: str | None) -> Path:
    path = Path(path_str).expanduser()
    if not path.is_absolute():
        base = Path(base_dir) if base_dir else Path(DEFAULT_HOME)
        path = base / path
    return path.resolve()


def read_file_tool(path_str: str, base_dir: str | None) -> str:
    try:
        path = resolve_path(path_str, base_dir)
    except Exception:
        return "error: invalid path"
    if not is_path_allowed(path):
        return "error: path not allowed"
    if not path.exists() or not path.is_file():
        return "error: file not found"
    try:
        content = path.read_text(encoding="utf-8", errors="replace")
    except Exception as exc:
        return f"error: {exc}"
    if len(content) > MAX_TOOL_BYTES:
        return content[:MAX_TOOL_BYTES] + "\n...[truncated]"
    return content


def list_dir_tool(path_str: str, base_dir: str | None) -> str:
    try:
        path = resolve_path(path_str, base_dir) if path_str else Path(base_dir or DEFAULT_HOME).resolve()
    except Exception:
        return "error: invalid path"
    if not is_path_allowed(path):
        return "error: path not allowed"
    if not path.exists() or not path.is_dir():
        return "error: directory not found"
    try:
        entries = sorted(path.iterdir(), key=lambda p: p.name)
    except Exception as exc:
        return f"error: {exc}"
    rendered = []
    for entry in entries[:MAX_DIR_ENTRIES]:
        suffix = "/" if entry.is_dir() else ""
        rendered.append(f"{entry.name}{suffix}")
    if len(entries) > MAX_DIR_ENTRIES:
        rendered.append("...[truncated]")
    return "\n".join(rendered)


load_index()
load_policy()
load_rbac()


def require_role(request: Request) -> str:
    if not RBAC:
        return "anonymous"
    api_key = request.headers.get("X-API-Key", "")
    keys = RBAC.get("api_keys", {})
    role = keys.get(api_key)
    if not role:
        raise HTTPException(status_code=401, detail="invalid api key")
    return role


def role_allows(role: str, action: str) -> bool:
    if not RBAC:
        return True
    roles = RBAC.get("roles", {})
    allow = roles.get(role, {}).get("allow", [])
    return action in allow


@app.get("/health")
def health() -> dict:
    return {"status": "ok"}


@app.post("/api/v1/session", response_model=SessionResponse)
def create_session() -> SessionResponse:
    session_id = str(uuid.uuid4())
    SESSIONS[session_id] = []
    return SessionResponse(session_id=session_id)


@app.get("/api/v1/session/{session_id}", response_model=SessionDetail)
def get_session(session_id: str) -> SessionDetail:
    messages = SESSIONS.get(session_id)
    if messages is None:
        raise HTTPException(status_code=404, detail="session not found")
    return SessionDetail(session_id=session_id, messages=messages)


@app.post("/api/v1/chat", response_model=ChatResponse)
def chat(req: ChatRequest, request: Request) -> ChatResponse:
    role = require_role(request)
    mode = req.mode.strip().lower()
    if mode == "agent" and not role_allows(role, "agent"):
        raise HTTPException(status_code=403, detail="agent mode not allowed")
    # TODO: plug in RAG + LLM pipeline
    if req.session_id is None:
        session_id = str(uuid.uuid4())
        SESSIONS[session_id] = []
    else:
        session_id = req.session_id
        if session_id not in SESSIONS:
            SESSIONS[session_id] = []

    routing = classify_query(req.user_input)
    ctx = retrieve_context(req.user_input, top_k=4, topics=routing.get("topics", [])) if routing.get("use_kb") else []
    manual_ctx = []
    if req.context and isinstance(req.context, dict):
        manual_ctx = req.context.get("files", [])
        for item in manual_ctx:
            item["heading"] = item.get("path", "")
            item["content"] = item.get("snippet", "")
    ctx = manual_ctx + ctx
    sources = [
        f"{c.get('path', '')}#{c.get('heading', '')}".strip("#") for c in ctx
    ]
    print(f"[chat] mode={mode} user_input={req.user_input!r}")
    cwd_hint = req.terminal_cwd or DEFAULT_HOME
    history_summary = None
    recent_history: list[Message] = []
    if session_id:
        history_summary, recent_history = get_history_context(session_id)

    if req.tool_call and req.tool_result is not None:
        tool_name = req.tool_call.get("tool")
        if tool_name == "pwd":
            preview = req.tool_result.replace("\n", "\\n")
            print(f"[agent] pwd tool_result='{preview[:300]}'")
            lines = [line.strip() for line in req.tool_result.splitlines() if line.strip()]
            pwd = next((line for line in reversed(lines) if line.startswith("/")), None)
            if not pwd and lines:
                pwd = lines[-1]
            reply = f"Your current directory is `{pwd or '(unknown)'}`."
        else:
            reply = call_llm(
                req.user_input,
                ctx,
                mode,
                tool_call=json.dumps(req.tool_call),
                tool_result=req.tool_result,
                cwd_hint=cwd_hint,
                history_summary=history_summary,
                recent_history=recent_history,
            )
        SESSIONS[session_id].append(Message(role="assistant", content=reply))
        return ChatResponse(reply=reply, session_id=session_id, sources=sources)

    if mode == "agent":
        tool_call = infer_tool_call(req.user_input, cwd_hint)
        if tool_call:
            print(f"[agent] inferred tool={tool_call}")
            SESSIONS[session_id].append(Message(role="user", content=req.user_input))
            return ChatResponse(
                reply=f"[tool_request:{tool_call.get('tool')} path={tool_call.get('path', '')}]",
                session_id=session_id,
                sources=sources,
                tool_request=tool_call,
            )
        print("[agent] no tool inferred")

    reply = call_llm(
        req.user_input,
        ctx,
        mode,
        cwd_hint=cwd_hint,
        history_summary=history_summary,
        recent_history=recent_history,
    )
    SESSIONS[session_id].append(Message(role="user", content=req.user_input))
    SESSIONS[session_id].append(Message(role="assistant", content=reply))
    return ChatResponse(reply=reply, session_id=session_id, sources=sources)


@app.post("/api/v1/exec/validate", response_model=ExecValidateResponse)
def exec_validate(req: ExecRequest, request: Request) -> ExecValidateResponse:
    role = require_role(request)
    if not role_allows(role, "exec"):
        return ExecValidateResponse(allowed=False, reason="exec not allowed for role")
    # TODO: enforce policy rules.
    if not req.command.strip():
        return ExecValidateResponse(allowed=False, reason="empty command")
    cmd = req.command.strip()
    policy_cmds = POLICY.get("commands", {})
    allow = policy_cmds.get("allow", [])
    deny = policy_cmds.get("deny", [])
    if any(cmd.startswith(d) for d in deny):
        return ExecValidateResponse(allowed=False, reason="command denied by policy")
    if allow and not any(cmd.startswith(a) for a in allow):
        return ExecValidateResponse(allowed=False, reason="command not in allowlist")
    return ExecValidateResponse(allowed=True)


@app.post("/api/v1/exec/run", response_model=ExecRunResponse)
def exec_run(req: ExecRequest, request: Request) -> ExecRunResponse:
    role = require_role(request)
    if not role_allows(role, "exec"):
        return ExecRunResponse(status="denied", output="exec not allowed for role")
    # TODO: execute in controlled environment or proxy to executor.
    return ExecRunResponse(status="stubbed", output=f"would run: {req.command}")
