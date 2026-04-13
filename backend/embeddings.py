import os
import requests

EMBEDDINGS_ENDPOINT = os.getenv("H2_ASSIST_EMBEDDINGS_ENDPOINT", "")
EMBEDDINGS_MODEL = os.getenv("H2_ASSIST_EMBEDDINGS_MODEL", "text-embedding-3-small")
EMBEDDINGS_API_KEY = os.getenv("H2_ASSIST_EMBEDDINGS_API_KEY", "")


def embed(texts: list[str]) -> list[list[float]]:
    if not EMBEDDINGS_ENDPOINT:
        raise RuntimeError("H2_ASSIST_EMBEDDINGS_ENDPOINT not set")
    payload = {"model": EMBEDDINGS_MODEL, "input": texts}
    headers = {"Content-Type": "application/json"}
    if EMBEDDINGS_API_KEY:
        headers["Authorization"] = f"Bearer {EMBEDDINGS_API_KEY}"
    resp = requests.post(f"{EMBEDDINGS_ENDPOINT}/v1/embeddings", json=payload, headers=headers, timeout=30)
    if not resp.ok:
        raise RuntimeError(f"Embeddings error {resp.status_code}: {resp.text}")
    resp.raise_for_status()
    data = resp.json()
    return [item["embedding"] for item in data["data"]]
