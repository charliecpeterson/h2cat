import re
import sys
from pathlib import Path
from urllib.parse import urljoin, urlparse

import requests
from bs4 import BeautifulSoup

OUTPUT_DIR = Path("../kb/docs")
USER_AGENT = "h2-assist-kb-crawler/0.1"


def clean_text(html: str) -> str:
    soup = BeautifulSoup(html, "html.parser")
    for tag in soup(["script", "style", "nav", "header", "footer"]):
        tag.decompose()
    text = soup.get_text("\n")
    lines = [line.strip() for line in text.splitlines()]
    return "\n".join([line for line in lines if line])


def slugify(url: str) -> str:
    parsed = urlparse(url)
    slug = re.sub(r"[^a-zA-Z0-9]+", "-", parsed.path.strip("/"))
    return slug or "index"


def allowed_url(url: str, base: str, allow_subpaths: list[str], deny_subpaths: list[str]) -> bool:
    if not url.startswith(base):
        return False
    parsed = urlparse(url)
    path = parsed.path or "/"
    if any(path.startswith(p) for p in deny_subpaths):
        return False
    if allow_subpaths:
        return any(path.startswith(p) for p in allow_subpaths)
    return True


def fetch_robots(base: str) -> str:
    try:
        resp = requests.get(f"{base}/robots.txt", timeout=10, headers={"User-Agent": USER_AGENT})
        if resp.status_code == 200:
            return resp.text
    except requests.RequestException:
        return ""
    return ""


def crawl(
    seed: str,
    limit: int = 20,
    allow_subpaths: list[str] | None = None,
    deny_subpaths: list[str] | None = None,
) -> None:
    OUTPUT_DIR.mkdir(parents=True, exist_ok=True)
    seen = set()
    queue = [seed]
    base = f"{urlparse(seed).scheme}://{urlparse(seed).netloc}"
    allow_subpaths = allow_subpaths or []
    deny_subpaths = deny_subpaths or []
    robots = fetch_robots(base)
    if robots:
        print("robots.txt found; manual review recommended before crawling.")

    while queue and len(seen) < limit:
        url = queue.pop(0)
        if url in seen:
            continue
        seen.add(url)

        if not allowed_url(url, base, allow_subpaths, deny_subpaths):
            continue
        resp = requests.get(url, timeout=10, headers={"User-Agent": USER_AGENT})
        resp.raise_for_status()
        text = clean_text(resp.text)

        out_path = OUTPUT_DIR / f"{slugify(url)}.md"
        out_path.write_text(f"# {url}\n\n{text}\n", encoding="utf-8")
        print(f"Wrote {out_path}")

        soup = BeautifulSoup(resp.text, "html.parser")
        for link in soup.find_all("a", href=True):
            href = link["href"]
            try:
                next_url = urljoin(url, href)
            except ValueError:
                continue
            if allowed_url(next_url, base, allow_subpaths, deny_subpaths):
                queue.append(next_url)


def main() -> None:
    if len(sys.argv) < 2:
        print("Usage: python crawl.py <seed_url> [limit] [allow_prefix] [deny_prefix]")
        sys.exit(1)
    seed = sys.argv[1]
    limit = int(sys.argv[2]) if len(sys.argv) > 2 else 20
    allow_prefix = sys.argv[3] if len(sys.argv) > 3 else ""
    deny_prefix = sys.argv[4] if len(sys.argv) > 4 else ""
    allow = [allow_prefix] if allow_prefix else []
    deny = [deny_prefix] if deny_prefix else []
    crawl(seed, limit=limit, allow_subpaths=allow, deny_subpaths=deny)


if __name__ == "__main__":
    main()
