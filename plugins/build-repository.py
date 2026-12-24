#!/usr/bin/env python3
"""Build MBL's own plugin repository: every WASM plugin under plugins/ is packed with
package.sh and listed in <out>/manifest.json with its SHA-256, so MBL's catalogue can install
it. Used by .github/workflows/pages.yml; run locally with
    plugins/build-repository.py _site/plugins https://msorenss.github.io/mbl/plugins
Needs the wasm32-unknown-unknown Rust target and zip.

Signing: when plugins/signing.pub holds a key, every package is signed with the secret key in
MINISIGN_SECRET_KEY (the text of the key file, made without a password) and the build stops
without it, so an unsigned index is never published over a signed one. Needs minisign.

Older versions: the published index is read first and the KEEP newest versions of each plugin
stay, so an older MBL still finds one it can run. With a key, only versions that carry its
valid signature are kept. External plugins (containers) are left
out: they are run by the administrator and added under Plugins → Add an external plugin.

YouTube and SearXNG without a container: the lists of the programs MBL downloads for them
(PROGRAMS) are published with their signatures, so a newer yt-dlp or SearXNG reaches servers
without a new MBL. update-programs.py and update-searxng.py write the lists."""
import hashlib
import json
import os
import pathlib
import shutil
import subprocess
import sys
import tempfile
import tomllib
import urllib.error
import urllib.request

ROOT = pathlib.Path(__file__).resolve().parent
KEEP = 5
# Published name: the list in this folder.
PROGRAMS = {
    "youtube-programs.json": "ytdlp-extractor/programs.json",
    "searxng-programs.json": "searxng/programs.json",
}
MAX_BYTES = 40 * 1024 * 1024


def signing_key(text: str) -> str | None:
    """The key in a minisign .pub file, or None while it only holds a comment."""
    for line in text.splitlines():
        if line.strip() and not line.startswith("untrusted comment:"):
            return line.strip()
    return None


def order(version: str) -> tuple[int, ...]:
    return tuple(int(n) for n in version.split("-")[0].split("+")[0].split("."))


def sign(package: pathlib.Path, secret: pathlib.Path) -> str:
    out = package.with_name(package.name + ".minisig")
    subprocess.run(
        ["minisign", "-S", "-s", secret, "-m", package, "-x", out, "-t", package.name], check=True
    )
    return out.read_text()


def signed_by(package: pathlib.Path, signature: str, key: str) -> bool:
    out = package.with_name(package.name + ".minisig")
    out.write_text(signature)
    done = subprocess.run(
        ["minisign", "-V", "-q", "-P", key, "-m", package, "-x", out], capture_output=True
    )
    return done.returncode == 0


def fetch(url: str) -> bytes | None:
    """None when there is nothing at the address; any other failure stops the build, so a
    network fault does not make the older versions disappear."""
    try:
        with urllib.request.urlopen(url, timeout=60) as answer:
            data = answer.read(MAX_BYTES + 1)
    except urllib.error.HTTPError as error:
        if error.code == 404:
            return None
        raise
    if len(data) > MAX_BYTES:
        raise SystemExit(f"{url} is too large")
    return data


def keep_older(plugins: list[dict], out: pathlib.Path, base: str, key: str | None, get) -> None:
    """Adds the published older versions of the plugins that are still built."""
    raw = get(f"{base}/manifest.json")
    published = json.loads(raw)["plugins"] if raw else []
    older = {plugin["id"]: plugin["versions"] for plugin in published}
    for plugin in plugins:
        newest = plugin["versions"][0]["version"]
        candidates = [v for v in older.get(plugin["id"], []) if order(v["version"]) < order(newest)]
        for entry in sorted(candidates, key=lambda v: order(v["version"]), reverse=True):
            if len(plugin["versions"]) >= KEEP:
                break
            # The name is made here: nothing in the published index decides a path.
            numbers = ".".join(str(n) for n in order(entry["version"]))
            name = f"{plugin['id']}-{numbers}.zip"
            package = get(f"{base}/{name}")
            if package is None or hashlib.sha256(package).hexdigest() != entry["sha256"]:
                print(f"left out {name}: missing or changed", file=sys.stderr)
                continue
            (out / name).write_bytes(package)
            if key and not signed_by(out / name, entry.get("signature") or "", key):
                print(f"left out {name}: not signed with MBL's key", file=sys.stderr)
                (out / name).unlink()
                continue
            plugin["versions"].append({**entry, "url": f"{base}/{name}"})


def main() -> None:
    out = pathlib.Path(sys.argv[1]).resolve()
    base = sys.argv[2].rstrip("/")
    out.mkdir(parents=True, exist_ok=True)
    key = signing_key((ROOT / "signing.pub").read_text())
    secret_text = os.environ.get("MINISIGN_SECRET_KEY", "")
    if key and not secret_text:
        raise SystemExit("plugins/signing.pub holds a key, but MINISIGN_SECRET_KEY is not set")
    with tempfile.TemporaryDirectory() as private:
        secret = pathlib.Path(private) / "minisign.key"
        if key:
            secret.touch(mode=0o600)
            secret.write_text(secret_text.rstrip("\n") + "\n")
        build(out, base, key, secret)


def publish_programs(out: pathlib.Path, base: str, key: str | None, secret: pathlib.Path, get) -> None:
    """The signed lists of programs. MBL takes no unsigned one, so without a key there is nothing
    to publish. A changed list must have a higher revision, or no server would take it."""
    if not key:
        return
    for name, source in PROGRAMS.items():
        listed = (ROOT / source).read_bytes()
        published = get(f"{base}/{name}")
        if published is not None and json.loads(published) != json.loads(listed):
            if json.loads(listed)["revision"] <= json.loads(published)["revision"]:
                raise SystemExit(f"{source} changed without a higher revision")
        (out / name).write_bytes(listed)
        sign(out / name, secret)


def build(out: pathlib.Path, base: str, key: str | None, secret: pathlib.Path) -> None:
    plugins = []
    for folder in sorted(p for p in ROOT.iterdir() if (p / "mbl-plugin.toml").is_file()):
        manifest = tomllib.loads((folder / "mbl-plugin.toml").read_text())
        if manifest.get("kind") != "wasm":
            continue
        subprocess.run([str(ROOT / "package.sh"), folder.name], check=True)
        name = f"{manifest['id']}-{manifest['version']}.zip"
        package = ROOT / "dist" / name
        shutil.copy(package, out / name)
        version = {
            "version": manifest["version"],
            "abi": manifest["abi"],
            "url": f"{base}/{name}",
            "sha256": hashlib.sha256(package.read_bytes()).hexdigest(),
        }
        if key:
            version["signature"] = sign(out / name, secret)
            if not signed_by(out / name, version["signature"], key):
                raise SystemExit("MINISIGN_SECRET_KEY does not belong to plugins/signing.pub")
        if manifest.get("min_mbl"):
            version["minMbl"] = manifest["min_mbl"]
        plugins.append(
            {
                "id": manifest["id"],
                "name": manifest["name"],
                "description": manifest.get("description"),
                "versions": [version],
            }
        )
    keep_older(plugins, out, base, key, fetch)
    publish_programs(out, base, key, secret, fetch)
    index = {"name": "MBL plugins", "plugins": plugins}
    if key:
        index["publicKey"] = key
    (out / "manifest.json").write_text(json.dumps(index, indent=2) + "\n")
    print(f"{len(plugins)} plugins in {out / 'manifest.json'}")


if __name__ == "__main__":
    main()
