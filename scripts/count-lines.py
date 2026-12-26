#!/usr/bin/env python3
"""Counts MBL's own code, for "How big is MBL?" in the handbook's architecture page.

Lines that are not empty, comments included, in files that are in Git. Other people's
code (vendor/) and test snapshots are left out. Run it from anywhere in the repository.
"""

import collections
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SCRIPTS = {"py", "sh", "ps1", "mjs", "js"}


def filled(lines):
    return sum(1 for line in lines if line.strip())


def split_rust(lines):
    """Code and tests of a Rust file whose tests are in a module at the end."""
    for i, line in enumerate(lines[:-1]):
        if line.startswith("#[cfg(test)]") and lines[i + 1].startswith("mod ") and lines[i + 1].rstrip().endswith("{"):
            return filled(lines[:i]), filled(lines[i:])
    return filled(lines), 0


def main():
    names = subprocess.run(["git", "ls-files"], cwd=ROOT, check=True, capture_output=True, text=True).stdout.splitlines()
    total = collections.Counter()
    crates = collections.Counter()
    service = collections.Counter()
    web = collections.Counter()
    for name in names:
        # A test fixture that ends in .ts is a video, not TypeScript.
        if name.startswith("vendor/") or "/fixtures/" in name:
            continue
        ending = name.rsplit(".", 1)[-1]
        if ending not in SCRIPTS | {"rs", "ts", "tsx", "css", "sql", "md"}:
            continue
        lines = (ROOT / name).read_text(errors="replace").splitlines()
        parts = name.split("/")
        if ending == "rs":
            if "tests" in parts[:-1] or parts[0] == "fuzz":
                total["Tests, Rust"] += filled(lines)
                continue
            code, tests = split_rust(lines)
            total["Rust"] += code
            total["Tests, Rust"] += tests
            crates[parts[1] if parts[0] == "crates" else parts[0]] += code
            if name.startswith("crates/mbl-service/src/"):
                service[parts[3] if len(parts) > 4 else "(top)"] += code
        elif ending in ("ts", "tsx"):
            if name.endswith("schema.d.ts"):
                total["Generated API types"] += filled(lines)
            elif ".test." in name:
                total["Tests, web"] += filled(lines)
            elif "/i18n/" in name:
                total["Translations"] += filled(lines)
            else:
                total["Web app"] += filled(lines)
                web["/".join(parts[1:3]) if len(parts) > 3 else "(top)"] += filled(lines)
        elif ending in SCRIPTS:
            total["Scripts"] += filled(lines)
        else:
            total[{"css": "CSS", "sql": "SQL", "md": "Documentation"}[ending]] += filled(lines)
    for title, counts in (("Everything", total), ("Rust per crate", crates), ("mbl-service", service), ("Web app", web)):
        print(f"\n{title}")
        for key, count in counts.most_common():
            print(f"{count:>9,}  {key}")


if __name__ == "__main__":
    main()
