#!/usr/bin/env python3
"""Writes ytdlp-extractor/programs.json: the programs MBL downloads to play YouTube without a
container, at their newest releases, with the checksums GitHub gives for them. Run it when
YouTube has changed and yt-dlp has a new release:
    plugins/update-programs.py            the newest yt-dlp; Python and Deno stay
    plugins/update-programs.py --all      Python and Deno too
Try the result (Administration → Plugins → YouTube) before it is merged: the Pages job then
publishes the list, signed, and servers offer the update. Needs gh, signed in."""
import json
import pathlib
import re
import subprocess
import sys

LIST = pathlib.Path(__file__).resolve().parent / "ytdlp-extractor" / "programs.json"
PYTHON = "3.13"


def newest(repository: str) -> dict:
    out = subprocess.run(
        ["gh", "api", f"repos/{repository}/releases/latest"], check=True, capture_output=True
    )
    return json.loads(out.stdout)


def file(release: dict, pattern: str) -> tuple[re.Match, dict]:
    """The one file of a release whose whole name matches."""
    found = [(m, a) for a in release["assets"] if (m := re.fullmatch(pattern, a["name"]))]
    if len(found) != 1:
        raise SystemExit(f"{len(found)} files match {pattern}")
    match, asset = found[0]
    kind, _, digest = (asset.get("digest") or "").partition(":")
    if kind != "sha256" or len(digest) != 64:
        raise SystemExit(f"{asset['name']} has no SHA-256")
    return match, {"url": asset["browser_download_url"], "size": asset["size"], "sha256": digest}


def update(programs: dict, everything: bool, get=newest) -> bool:
    """Changes the list in place; whether anything was new."""
    before = json.dumps(programs)
    release = get("yt-dlp/yt-dlp")
    programs["ytDlp"] = {
        "version": release["tag_name"],
        "files": {"any": file(release, "yt-dlp")[1]},
    }
    if everything:
        platforms = list(programs["python"]["files"])
        release = get("astral-sh/python-build-standalone")
        files = {}
        for platform in platforms:
            match, files[platform] = file(
                release,
                rf"cpython-({re.escape(PYTHON)}\.\d+)\+\d+-{platform}-install_only_stripped\.tar\.gz",
            )
        programs["python"] = {"version": match[1], "files": files}
        release = get("denoland/deno")
        programs["deno"] = {
            "version": release["tag_name"].removeprefix("v"),
            "files": {p: file(release, rf"deno-{p}\.zip")[1] for p in platforms},
        }
    if json.dumps(programs) == before:
        return False
    programs["revision"] += 1
    return True


def main() -> None:
    programs = json.loads(LIST.read_text())
    if not update(programs, "--all" in sys.argv[1:]):
        print("Already the newest.")
        return
    LIST.write_text(json.dumps(programs, indent=2) + "\n")
    print(", ".join(f"{k} {programs[k]['version']}" for k in ("ytDlp", "python", "deno")))


if __name__ == "__main__":
    main()
