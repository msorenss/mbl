#!/usr/bin/env python3
"""Build MBL's own plugin repository: every WASM plugin under plugins/ is packed with
package.sh and listed in <out>/manifest.json with its SHA-256, so MBL's catalogue can install
it. Used by .github/workflows/pages.yml; run locally with
    plugins/build-repository.py _site/plugins https://msorenss.github.io/mbl/plugins
Needs the wasm32-unknown-unknown Rust target and zip. External plugins (containers) are left
out: they are run by the administrator and added under Plugins → Add an external plugin."""
import hashlib
import json
import pathlib
import shutil
import subprocess
import sys
import tomllib

ROOT = pathlib.Path(__file__).resolve().parent


def main() -> None:
    out = pathlib.Path(sys.argv[1]).resolve()
    base = sys.argv[2].rstrip("/")
    out.mkdir(parents=True, exist_ok=True)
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
    index = {"name": "MBL plugins", "plugins": plugins}
    (out / "manifest.json").write_text(json.dumps(index, indent=2) + "\n")
    print(f"{len(plugins)} plugins in {out / 'manifest.json'}")


if __name__ == "__main__":
    main()
