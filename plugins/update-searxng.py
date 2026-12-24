#!/usr/bin/env python3
"""Writes searxng/programs.json: what MBL downloads to run SearXNG without a container. That is
the newest SearXNG, the packages its requirements.txt asks for (wheels from PyPI, resolved by pip
for each platform) and the Python the YouTube list has, all with checksums:
    plugins/update-searxng.py
Try the result (Administration → Plugins → SearXNG) before it is merged: the Pages job then
publishes the list, signed, and servers offer the update. Needs Python 3.11 with pip."""
import hashlib
import json
import pathlib
import subprocess
import sys
import tempfile
import urllib.request

ROOT = pathlib.Path(__file__).resolve().parent
LIST = ROOT / "searxng" / "programs.json"
PYTHON_LIST = ROOT / "ytdlp-extractor" / "programs.json"
# glibc 2.28 and later: Debian 10, Ubuntu 20.04, Raspberry Pi OS.
MANYLINUX = ["manylinux2014", "manylinux_2_17", "manylinux_2_28"]
PLATFORMS = {
    "aarch64-unknown-linux-gnu": [f"{m}_aarch64" for m in MANYLINUX],
    "x86_64-unknown-linux-gnu": [f"{m}_x86_64" for m in MANYLINUX],
    "x86_64-pc-windows-msvc": ["win_amd64"],
}
# Needed on Windows only. pip decides that by the computer it runs on, so they are asked for.
WINDOWS = ["colorama", "tzdata"]


def fetch(url: str) -> bytes:
    request = urllib.request.Request(url, headers={"User-Agent": "MBL-update-searxng"})
    with urllib.request.urlopen(request, timeout=120) as answer:
        return answer.read()


def newest_commit() -> tuple[str, str]:
    """The newest SearXNG: `(version, commit)`, the version as SearXNG itself writes it."""
    commit = json.loads(fetch("https://api.github.com/repos/searxng/searxng/commits/master"))
    year, month, day = commit["commit"]["committer"]["date"][:10].split("-")
    return f"{year}.{int(month)}.{int(day)}+{commit['sha'][:9]}", commit["sha"]


def resolve(requirements: str, tags: list[str], python: str) -> list[dict]:
    """pip's choice of wheels: `{name, version, url, sha256}`."""
    with tempfile.TemporaryDirectory() as folder:
        asked = pathlib.Path(folder) / "requirements.txt"
        asked.write_text(requirements + "\n" + "\n".join(WINDOWS) + "\n", encoding="utf-8")
        report = pathlib.Path(folder) / "report.json"
        command = [sys.executable, "-m", "pip", "install", "--quiet", "--dry-run"]
        command += ["--ignore-installed", "--disable-pip-version-check"]
        command += ["--only-binary", ":all:", "--python-version", python]
        command += ["--implementation", "cp", "--target", str(pathlib.Path(folder) / "none")]
        for tag in tags:
            command += ["--platform", tag]
        subprocess.run([*command, "--report", str(report), "-r", str(asked)], check=True)
        found = json.loads(report.read_text(encoding="utf-8"))["install"]
    return [
        {
            "name": item["metadata"]["name"].lower().replace("_", "-"),
            "version": item["metadata"]["version"],
            "url": item["download_info"]["url"],
            "sha256": item["download_info"]["archive_info"]["hashes"]["sha256"],
        }
        for item in found
    ]


def packages(chosen: dict[str, list[dict]], size) -> dict[str, dict]:
    """The list's packages from pip's choice for each platform. A wheel that is the same
    everywhere is listed once, as `any`."""
    out: dict[str, dict] = {}
    for platform, wheels in chosen.items():
        for wheel in wheels:
            entry = out.setdefault(wheel["name"], {"version": wheel["version"], "files": {}})
            if entry["version"] != wheel["version"]:
                raise SystemExit(f"{wheel['name']} has different versions on the platforms")
            entry["files"][platform] = {
                "url": wheel["url"],
                "size": size(wheel),
                "sha256": wheel["sha256"],
            }
    for name, entry in out.items():
        files = list(entry["files"].values())
        if len(files) != len(chosen):
            raise SystemExit(f"{name} is missing on a platform")
        if all(file == files[0] for file in files):
            entry["files"] = {"any": files[0]}
    return dict(sorted(out.items()))


def pypi_size(wheel: dict) -> int:
    listed = json.loads(fetch(f"https://pypi.org/pypi/{wheel['name']}/{wheel['version']}/json"))
    return next(f["size"] for f in listed["urls"] if f["digests"]["sha256"] == wheel["sha256"])


def main() -> None:
    version, commit = newest_commit()
    url = f"https://github.com/searxng/searxng/archive/{commit}.tar.gz"
    archive = fetch(url)
    raw = f"https://raw.githubusercontent.com/searxng/searxng/{commit}/requirements.txt"
    requirements = fetch(raw).decode()
    python = json.loads(PYTHON_LIST.read_text(encoding="utf-8"))["python"]
    short = ".".join(python["version"].split(".")[:2])
    chosen = {p: resolve(requirements, tags, short) for p, tags in PLATFORMS.items()}
    old = json.loads(LIST.read_text(encoding="utf-8")) if LIST.exists() else {"revision": 0}
    source = {"url": url, "size": len(archive), "sha256": hashlib.sha256(archive).hexdigest()}
    new = {
        "format": 1,
        "revision": old["revision"],
        "searxng": {"version": version, "files": {"any": source}},
        "python": python,
        "packages": packages(chosen, pypi_size),
    }
    if new == old:
        print("Already the newest.")
        return
    new["revision"] += 1
    LIST.write_text(json.dumps(new, indent=2) + "\n", encoding="utf-8", newline="\n")
    print(f"SearXNG {version}, {len(new['packages'])} packages")


if __name__ == "__main__":
    main()
