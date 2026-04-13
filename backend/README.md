# h2-assist backend

## Run

```bash
pip install -r requirements.txt
uvicorn main:app --host 0.0.0.0 --port 8080
```

### LLM Config (optional)

Set these environment variables to enable real model calls:

```bash
export H2_ASSIST_LLM_ENDPOINT="https://your-llm-endpoint"
export H2_ASSIST_LLM_API_KEY="your-key"
export H2_ASSIST_LLM_MODEL="gpt-4o-mini"
```

## Ingest KB (local)

```bash
python ingest.py
```

This reads `../kb/` markdown files and writes `index.json`.
Metadata overrides can be placed in `../kb/_meta/<filename>.yml`.

## Retrieval

The backend uses BM25 (via `rank-bm25`) over `index.json` if available, and falls back to a simple keyword match.

## Embeddings (optional)

Use Chroma for semantic retrieval:

```bash
export H2_ASSIST_EMBEDDINGS_ENDPOINT="https://your-embeddings-endpoint"
export H2_ASSIST_EMBEDDINGS_API_KEY="your-key"
export H2_ASSIST_EMBEDDINGS_MODEL="text-embedding-3-small"

python index_embeddings.py
```

If `./chroma/` exists, the backend will query it first.

## Crawl Docs (optional)

```bash
python crawl.py https://support.idre.ucla.edu 20
python crawl.py https://support.idre.ucla.edu 20 /helpdesk /helpdesk/Tickets
```

This will save pages into `../kb/docs/` as markdown. Use allow/deny prefixes to limit scope.

## Endpoints
- `GET /health`
- `POST /api/v1/chat`
- `POST /api/v1/exec/validate`
- `POST /api/v1/exec/run`

`/api/v1/chat` accepts an optional `context` object:

```json
{
  "session_id": "optional",
  "user_input": "string",
  "mode": "chat|agent",
  "context": {
    "files": [
      { "path": "string", "snippet": "string" }
    ]
  }
}
```

## Policy

Command allow/deny rules live in `policy.toml`.

## Auth + RBAC

If `rbac.toml` exists, requests must include `X-API-Key`.
Example roles:

```toml
[api_keys]
"dev-key" = "admin"
"user-key" = "user"

[roles.admin]
allow = ["chat", "agent", "exec"]

[roles.user]
allow = ["chat"]
```
