# KB Setup Guide

This document captures the current workflow for building the knowledge base (KB) from the Hoffman2 website and local docs.

## 1. Folder Layout

```
kb/
  docs/        website and official documentation
  faq/         common questions and fixes
  examples/    Slurm scripts and job templates (e.g., `examples/slurm/`)
  docs/slurm/  Slurm reference guides (optional subfolder)
  tutorials/   longer how-to guides
  rules/       assistant behavior rules
  agent/       command policy docs
  _meta/       metadata overrides (YAML)
```

## 2. Crawl Hoffman2 Website

```bash
cd backend
python crawl.py https://www.hoffman2.idre.ucla.edu/ 100
```

Notes:
- This writes markdown files into `../kb/docs/`.
- If you need to limit scope, use allow/deny prefixes:
  ```bash
  python crawl.py https://www.hoffman2.idre.ucla.edu/ 100 /About /News
  ```
- The crawler warns if `robots.txt` exists; review site policy before crawling.

## 3. Ingest the KB

```bash
python ingest.py
```

This reads markdown files under `../kb/` and produces `backend/index.json`.
Ingestion now adds richer metadata (topic, scope, priority, section_path, code/text kind) and
splits markdown by headings and code blocks.

## 4. Optional: Build Embeddings (Chroma)

```bash
export H2_ASSIST_EMBEDDINGS_ENDPOINT="https://api.openai.com"
export H2_ASSIST_EMBEDDINGS_API_KEY="YOUR_OPENAI_KEY"
export H2_ASSIST_EMBEDDINGS_MODEL="text-embedding-3-small"

python index_embeddings.py
```

This writes a persistent Chroma index under `backend/chroma/`.
If you see a `CXXABI` error, run inside the conda env and prepend `LD_LIBRARY_PATH`:

```bash
module load miniforge
source "$(conda info --base)/etc/profile.d/conda.sh"
conda activate h2chat
export LD_LIBRARY_PATH="$CONDA_PREFIX/lib:$LD_LIBRARY_PATH"
python index_embeddings.py
```

## 5. Metadata Overrides

Place YAML files in `kb/_meta/` to override metadata. Example:

```yaml
path: kb/examples/gpu-job.md
type: example
topic: gpu
scope: cluster
priority: high
cluster: hoffman2
recency: 2025-01-01
source: local
tags: [slurm, gpu, cuda]
```

File name should match the markdown file (e.g., `gpu-job.md.yml`).

## 6. Quick Validation

```bash
ls ../kb/docs | head
python ingest.py
```

`ingest.py` should report a non-zero chunk count.

## 7. Backend Retrieval

The backend will:
- Prefer Chroma if `backend/chroma/` exists
- Fall back to BM25 on `index.json`

Set `H2_ASSIST_EMBEDDINGS_*` env vars when running the backend if Chroma is used.

## 8. Retrieval Routing

The backend applies a simple routing pass before retrieval:
- If a prompt references a specific file path, KB retrieval is skipped.
- If a prompt mentions known topics (slurm/gpu/storage/login/modules/transfer/policy), retrieval
  prioritizes those topics using metadata.
