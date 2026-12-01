#!/usr/bin/env python3
"""Measure WebTV "By series" against a running MBL server.

For each title in a test list it finds the show on TMDB (through the server), asks for
season 1 and counts episodes with any source, with a source MBL can play, and per
provider. With --play it also starts the first playable episode of each show (the
server verifies the stream) and stops it again. Prints a Markdown report.

    MBL_URL=http://127.0.0.1:8420 MBL_USER=admin MBL_PASSWORD=... \
        scripts/webtv-measure.py docs/audits/webtv-test-list.json [--play] > report.md

MBL_TOKEN can be given instead of user and password. Only the standard library is used.
"""
import json
import os
import sys
import time
import urllib.error
import urllib.parse
import urllib.request

BASE = os.environ.get("MBL_URL", "http://127.0.0.1:8420").rstrip("/")


def call(method, path, token=None, body=None, timeout=120, headers_out=None):
    data = None if body is None else json.dumps(body).encode()
    req = urllib.request.Request(BASE + path, data=data, method=method)
    req.add_header("Accept", "application/json")
    if data is not None:
        req.add_header("Content-Type", "application/json")
    if token:
        req.add_header("Authorization", f"Bearer {token}")
    try:
        with urllib.request.urlopen(req, timeout=timeout) as res:
            raw = res.read()
            return res.status, (json.loads(raw) if raw else None)
    except urllib.error.HTTPError as e:
        if headers_out is not None:
            headers_out.update({k.lower(): v for k, v in e.headers.items()})
        try:
            return e.code, json.loads(e.read() or b"null")
        except ValueError:
            return e.code, None


def token():
    if os.environ.get("MBL_TOKEN"):
        return os.environ["MBL_TOKEN"]
    login = {"username": os.environ["MBL_USER"], "password": os.environ["MBL_PASSWORD"]}
    if os.environ.get("MBL_TOTP"):
        login["totpCode"] = os.environ["MBL_TOTP"]
    for _ in range(2):
        headers = {}
        status, body = call("POST", "/api/v1/auth/login", body=login, headers_out=headers)
        if status == 200:
            return body["token"]
        reason = headers.get("x-mbl-login-reason")
        # The password was right but a 2FA code is needed: ask for it once.
        if reason == "totp_required" and "totpCode" not in login and sys.stdin.isatty():
            # The report goes to stdout, so the question goes to stderr.
            print("2FA code: ", end="", file=sys.stderr, flush=True)
            login["totpCode"] = sys.stdin.readline().strip()
            continue
        hint = {
            "totp_required": "this account needs a 2FA code (set MBL_TOTP)",
            "totp_invalid": "the 2FA code was wrong",
            "admin_totp_setup_required": "set up 2FA for this admin first",
        }.get(reason, "wrong username or password")
        sys.exit(f"login failed: HTTP {status} ({hint})")
    sys.exit("login failed")


def pick(hits, entry):
    if entry.get("tmdbId"):
        return next((h for h in hits if h["tmdbId"] == entry["tmdbId"]), None)
    if entry.get("year"):
        return next((h for h in hits if h.get("year") == entry["year"]), hits[0] if hits else None)
    return hits[0] if hits else None


def main():
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    play = "--play" in sys.argv
    test_list = json.load(open(args[0], encoding="utf-8"))
    tok = token()
    rows, providers, totals = [], {}, {"episodes": 0, "found": 0, "playable": 0, "played": 0}
    for entry in test_list["titles"]:
        q = urllib.parse.quote(entry["query"])
        status, hits = call("GET", f"/api/v1/online/series?q={q}", tok)
        show = pick(hits or [], entry) if status == 200 else None
        if not show:
            rows.append((entry["query"], "-", 0, 0, 0, "", f"not on TMDB (HTTP {status})"))
            continue
        started = time.time()
        status, season = call(
            "GET", f"/api/v1/online/series/{show['tmdbId']}/seasons/1?refresh=true", tok, timeout=180
        )
        took = time.time() - started
        if status != 200:
            rows.append((entry["query"], show["tmdbId"], 0, 0, 0, "", f"season failed (HTTP {status})"))
            continue
        episodes = season["episodes"]
        found = [e for e in episodes if e["sources"]]
        playable = [e for e in episodes if any(not s.get("restriction") for s in e["sources"])]
        for report in season["providers"]:
            p = providers.setdefault(report["name"], {"episodes": 0, "errors": 0})
            p["episodes"] += report["episodes"]
            p["errors"] += 1 if report.get("error") else 0
        played = ""
        if play and playable:
            src = next(s for s in playable[0]["sources"] if not s.get("restriction"))
            status, session = call(
                "POST",
                "/api/v1/online/series/play",
                tok,
                {"provider": src["provider"], "url": src["url"], "streamUrl": src.get("streamUrl")},
                timeout=120,
            )
            played = "yes" if status == 200 else f"no (HTTP {status})"
            if status == 200 and session and session.get("id"):
                call("DELETE", f"/api/v1/online/playback/{session['id']}", tok)
                totals["played"] += 1
        watch = ", ".join(p["name"] for p in season.get("watchOn", [])[:4])
        totals["episodes"] += len(episodes)
        totals["found"] += len(found)
        totals["playable"] += len(playable)
        note = f"{took:.0f} s" + (f"; played: {played}" if played else "")
        rows.append((season["title"], show["tmdbId"], len(episodes), len(found), len(playable), watch, note))

    print(f"# WebTV by series: measurement {time.strftime('%Y-%m-%d %H:%M')}\n")
    print(f"Server `{BASE}`, test list chosen {test_list.get('chosen', '?')}, season 1 of each show.\n")
    print("| Show | TMDB | Episodes | With a source | Playable in MBL | Available on | Notes |")
    print("|---|---|---|---|---|---|---|")
    for r in rows:
        print("| " + " | ".join(str(x) for x in r) + " |")
    e = max(totals["episodes"], 1)
    print(
        f"\n**Total:** {totals['found']} of {totals['episodes']} episodes have a source "
        f"({100 * totals['found'] / e:.0f} %), {totals['playable']} are playable in MBL "
        f"({100 * totals['playable'] / e:.0f} %)."
        + (f" Started playback for {totals['played']} shows." if play else "")
    )
    print("\n| Provider | Episodes found | Errors |\n|---|---|---|")
    for name, p in sorted(providers.items()):
        print(f"| {name} | {p['episodes']} | {p['errors']} |")


if __name__ == "__main__":
    main()
