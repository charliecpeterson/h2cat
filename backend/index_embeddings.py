import json
from pathlib import Path
import chromadb
from chromadb.config import Settings

from embeddings import embed

INDEX_PATH = Path("./index.json")
CHROMA_PATH = Path("./chroma")


def main() -> None:
    items = json.loads(INDEX_PATH.read_text(encoding="utf-8"))
    client = chromadb.PersistentClient(path=str(CHROMA_PATH), settings=Settings(anonymized_telemetry=False))
    collection = client.get_or_create_collection("h2-assist")

    texts = []
    for item in items:
        content = item.get("content", "") or ""
        if len(content) > 4000:
            content = content[:4000]
        texts.append(content)
    embeddings = embed(texts)

    ids = [str(i) for i in range(len(items))]
    metadatas = [
        {
            "path": item.get("path", ""),
            "heading": item.get("heading", ""),
            "type": item.get("type", ""),
            "cluster": item.get("cluster", ""),
            "recency": item.get("recency", ""),
            "source": item.get("source", ""),
            "tags": ",".join(item.get("tags", [])),
        }
        for item in items
    ]

    collection.upsert(ids=ids, embeddings=embeddings, documents=texts, metadatas=metadatas)
    print(f"Indexed {len(items)} chunks into Chroma at {CHROMA_PATH}")


if __name__ == "__main__":
    main()
