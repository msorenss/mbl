#!/usr/bin/env python3
"""Stops when the handbook links to a page, a heading or a file that is not in the book.

A link out of docs/book/src works on GitHub but not on the published site, so it counts as
broken: use the full address on github.com instead. Web addresses are not fetched.
"""

import re
import sys
from pathlib import Path

SRC = Path(__file__).resolve().parent / "src"
LINK = re.compile(r"\]\(([^)\s]+)\)")


def without_code(text: str) -> str:
    text = re.sub(r"^```.*?^```", "", text, flags=re.S | re.M)
    return re.sub(r"`[^`\n]*`", lambda m: m[0].replace("](", "] ("), text)


def anchor(heading: str) -> str:
    """The id mdBook gives a heading."""
    heading = re.sub(r"\[([^\]]*)\]\([^)]*\)", r"\1", heading)
    heading = re.sub(r"[`*]", "", heading).strip().lower()
    kept = (c if c.isalnum() or c in "_-" else "-" if c.isspace() else "" for c in heading)
    return "".join(kept)


def problems(src: Path) -> list[str]:
    pages = {p.resolve(): without_code(p.read_text(encoding="utf-8")) for p in src.rglob("*.md")}
    anchors = {
        page: {anchor(h) for h in re.findall(r"^#+ (.+)$", text, flags=re.M)}
        for page, text in pages.items()
    }
    summary = (src / "SUMMARY.md").resolve()
    listed = {(src / link).resolve() for link in LINK.findall(pages[summary])}
    found = [f"{p.relative_to(src)}: not in SUMMARY.md" for p in pages if p != summary and p not in listed]
    for page, text in pages.items():
        for link in LINK.findall(text):
            if re.match(r"[a-z]+:", link):
                continue
            path, _, heading = link.partition("#")
            target = (page.parent / path).resolve() if path else page
            if not target.is_relative_to(src) or not target.exists():
                found.append(f"{page.relative_to(src)}: {link} is not in the book")
            elif heading and target in anchors and heading not in anchors[target]:
                found.append(f"{page.relative_to(src)}: {link} has no such heading")
    return found


if __name__ == "__main__":
    found = problems(SRC.resolve())
    print("\n".join(found) or "The handbook's links are fine.")
    sys.exit(bool(found))
