#!/usr/bin/env python3
"""Register an external MBL plugin (for example plugins/ytdlp-extractor) from a terminal.

    scripts/add-external-plugin.py plugins/ytdlp-extractor http://127.0.0.1:8790

Reads the folder's mbl-plugin.toml and the token from its .env (MBL_PLUGIN_TOKEN), asks
for an admin's username, password and 2FA code, and calls
POST /api/v1/plugin-host/plugins/external. MBL_URL picks the server (default 127.0.0.1:8420).
Nothing secret is printed.
"""
import getpass
import json
import os
import sys
import urllib.error
import urllib.request

BASE = os.environ.get("MBL_URL", "http://127.0.0.1:8420").rstrip("/")


def post(path, body, token=None):
    req = urllib.request.Request(BASE + path, data=json.dumps(body).encode(), method="POST")
    req.add_header("Content-Type", "application/json")
    if token:
        req.add_header("Authorization", f"Bearer {token}")
    try:
        with urllib.request.urlopen(req, timeout=30) as res:
            return res.status, json.loads(res.read() or b"null"), {}
    except urllib.error.HTTPError as e:
        headers = {k.lower(): v for k, v in e.headers.items()}
        try:
            return e.code, json.loads(e.read() or b"null"), headers
        except ValueError:
            return e.code, None, headers


def main():
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    folder, base_url = sys.argv[1], sys.argv[2]
    manifest = open(os.path.join(folder, "mbl-plugin.toml"), encoding="utf-8").read()
    token = ""
    for line in open(os.path.join(folder, ".env"), encoding="utf-8"):
        if line.startswith("MBL_PLUGIN_TOKEN="):
            token = line.split("=", 1)[1].strip()
    if not token:
        sys.exit("No MBL_PLUGIN_TOKEN in .env")
    login = {"username": input("MBL admin user: "), "password": getpass.getpass("Password: ")}
    status, body, headers = post("/api/v1/auth/login", login)
    if status != 200 and headers.get("x-mbl-login-reason") == "totp_required":
        login["totpCode"] = input("2FA code: ").strip()
        status, body, headers = post("/api/v1/auth/login", login)
    if status != 200:
        sys.exit(f"login failed: HTTP {status} {headers.get('x-mbl-login-reason', '')}")
    status, body, _ = post(
        "/api/v1/plugin-host/plugins/external",
        {"manifest": manifest, "baseUrl": base_url, "token": token},
        body["token"],
    )
    if status != 200:
        sys.exit(f"adding the plugin failed: HTTP {status} {json.dumps(body)[:300]}")
    print(f"Added {body['manifest']['name']} ({body['manifest']['id']}), loaded: {body.get('loaded')}")


if __name__ == "__main__":
    main()
