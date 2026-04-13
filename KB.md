# Knowledge Base (KB) Guide

This document describes how the h2-assist knowledge base is organized and how to add or update content.

## 1. Directory Layout

```
kb/
  docs/        official policies, user guides, scheduler docs
  faq/         common questions, errors, quick fixes
  examples/    Slurm scripts and job templates
  tutorials/   cloned or mirrored tutorials (cleaned to markdown)
  rules/       assistant behavior and refusal rules
  agent/       command policies and safe usage guidance
  _meta/       optional metadata overrides (YAML/JSON)
```

## 2. What to Put Where

- `docs/`: authoritative, stable references (official docs, policies)
- `faq/`: short answers and troubleshooting
- `examples/`: runnable scripts with short descriptions
- `tutorials/`: longer how-to guides and walkthroughs
- `rules/`: "how the assistant should behave"
- `agent/`: allowed commands, safety notes, and tool descriptions

## 3. Metadata Rules

Every file or chunk should include the following metadata (either inferred from path
or specified in `_meta/`):

- `type`: doc | faq | example | rule | agent | tutorial
- `cluster`: hoffman2 (or specific partition if relevant)
- `recency`: date or version (YYYY-MM-DD)
- `source`: URL or file path
- `tags`: slurm, gpu, mpi, job-array, modules, etc.

Example (YAML in `_meta/`):

```
path: kb/examples/gpu-job.md
type: example
cluster: hoffman2
recency: 2025-01-01
source: local
tags: [slurm, gpu, cuda]
```

## 4. Authoring Guidelines

- Use markdown headings to keep sections clear.
- Keep chunks concise: 300–800 tokens is ideal.
- For examples, include a short description before the script.
- Avoid secrets or sensitive data.
- Prefer cluster-specific details (partitions, time limits, modules).

## 5. Adding New Content

1) Add the file in the correct folder under `kb/`.
2) Add or update metadata in `_meta/` if needed.
3) Re-run the ingestion/indexing job (see backend docs).

## 6. Updating Content

- Edit the markdown file in place.
- Update `recency` in metadata when changes are significant.
- Re-run ingestion/indexing.

## 7. Ingestion and Indexing (Summary)

Backend ingestion should:
- Load files from `kb/` with metadata.
- Chunk by headings.
- Create embeddings + BM25 index.
- Store provenance (file path + heading + source).

## 8. Quality Checklist

- Is the content accurate for Hoffman2?
- Is there at least one example when explaining a workflow?
- Are error explanations concise and actionable?
- Are commands safe and allowed by policy?
