import json
from dataclasses import dataclass
from pathlib import Path
from typing import Iterable, List

import yaml

KB_ROOT = Path("../kb")
OUT_PATH = Path("./index.json")
META_ROOT = KB_ROOT / "_meta"


@dataclass
class Chunk:
    path: str
    heading: str
    section_path: str
    content: str
    type: str
    topic: str
    scope: str
    priority: str
    kind: str
    cluster: str
    recency: str
    source: str
    tags: List[str]


def infer_type(path: Path) -> str:
    parts = path.parts
    for name in ["docs", "faq", "examples", "tutorials", "rules", "agent"]:
        if name in parts:
            return name.rstrip("s") if name.endswith("s") else name
    return "doc"


def infer_topic(path: Path) -> str:
    parts = "/".join(path.parts).lower()
    for topic in ["slurm", "gpu", "storage", "login", "modules", "transfer", "policy", "faq"]:
        if topic in parts:
            return topic
    return "general"


def load_meta(path: Path) -> dict:
    meta_path = META_ROOT / (path.name + ".yml")
    if not meta_path.exists():
        meta_path = META_ROOT / (path.name + ".yaml")
    if meta_path.exists():
        try:
            return yaml.safe_load(meta_path.read_text(encoding="utf-8")) or {}
        except Exception:
            return {}
    return {}


def estimate_tokens(text: str) -> int:
    # Rough heuristic: 1 token ~= 4 characters.
    return max(1, len(text) // 4)


def chunk_markdown(text: str) -> Iterable[tuple[str, str, str, str]]:
    stack: List[str] = []
    heading = ""
    buf: List[str] = []
    in_code = False
    code_buf: List[str] = []
    for line in text.splitlines():
        if line.startswith("```"):
            if in_code:
                if code_buf:
                    section_path = " / ".join(stack) if stack else heading
                    yield heading, section_path, "\n".join(code_buf).strip(), "code"
                code_buf = []
                in_code = False
            else:
                if buf:
                    section_path = " / ".join(stack) if stack else heading
                    yield heading, section_path, "\n".join(buf).strip(), "text"
                    buf = []
                in_code = True
            continue
        if in_code:
            code_buf.append(line)
            continue
        if line.startswith("#"):
            if buf:
                section_path = " / ".join(stack) if stack else heading
                yield heading, section_path, "\n".join(buf).strip(), "text"
                buf = []
            level = len(line) - len(line.lstrip("#"))
            title = line.lstrip("#").strip()
            if level <= 0:
                stack = [title]
            else:
                stack = stack[: level - 1]
                stack.append(title)
            heading = title
        else:
            buf.append(line)
    if buf:
        section_path = " / ".join(stack) if stack else heading
        yield heading, section_path, "\n".join(buf).strip(), "text"
    if code_buf:
        section_path = " / ".join(stack) if stack else heading
        yield heading, section_path, "\n".join(code_buf).strip(), "code"


def ingest() -> List[Chunk]:
    chunks: List[Chunk] = []
    for path in KB_ROOT.rglob("*.md"):
        if path.name.lower() == "readme.md":
            continue
        meta = load_meta(path)
        file_type = meta.get("type") or infer_type(path)
        topic = meta.get("topic") or infer_topic(path)
        scope = meta.get("scope") or "cluster"
        priority = meta.get("priority") or "medium"
        cluster = meta.get("cluster") or "hoffman2"
        recency = meta.get("recency") or "unknown"
        if not isinstance(recency, str):
            recency = str(recency)
        source = meta.get("source") or str(path)
        tags = meta.get("tags") or []

        text = path.read_text(encoding="utf-8")
        for heading, section_path, content, kind in chunk_markdown(text):
            if not content:
                continue
            tokens = estimate_tokens(content)
            chunk = Chunk(
                path=str(path),
                heading=heading,
                section_path=section_path,
                content=content,
                type=file_type,
                topic=topic,
                scope=scope,
                priority=priority,
                kind=kind,
                cluster=cluster,
                recency=recency,
                source=source,
                tags=tags,
            )
            chunk_dict = chunk.__dict__
            chunk_dict["tokens"] = tokens
            if meta.get("title"):
                chunk_dict["title"] = meta.get("title")
            if meta.get("owner"):
                chunk_dict["owner"] = meta.get("owner")
            chunks.append(chunk)
        # Allow per-file metadata without headings.
        if not any(path.as_posix() == c.path for c in chunks):
            tokens = estimate_tokens(text)
            chunk = Chunk(
                path=str(path),
                heading="",
                section_path="",
                content=text.strip(),
                type=file_type,
                topic=topic,
                scope=scope,
                priority=priority,
                kind="text",
                cluster=cluster,
                recency=recency,
                source=source,
                tags=tags,
            )
            chunk_dict = chunk.__dict__
            chunk_dict["tokens"] = tokens
            if meta.get("title"):
                chunk_dict["title"] = meta.get("title")
            if meta.get("owner"):
                chunk_dict["owner"] = meta.get("owner")
            chunks.append(chunk)
    return chunks


def main() -> None:
    chunks = ingest()
    data = [c.__dict__ for c in chunks]
    OUT_PATH.write_text(json.dumps(data, indent=2), encoding="utf-8")
    print(f"Wrote {len(data)} chunks to {OUT_PATH}")


if __name__ == "__main__":
    main()
