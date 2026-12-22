"""Tests for build-repository.py without a Rust build or minisign:
python3 -m unittest discover -s plugins -p 'test_build_repository.py'"""
import hashlib
import importlib.util
import json
import pathlib
import tempfile
import unittest

spec = importlib.util.spec_from_file_location(
    "build_repository", pathlib.Path(__file__).with_name("build-repository.py")
)
repo = importlib.util.module_from_spec(spec)
spec.loader.exec_module(repo)
BASE = "https://example.com/plugins"


def published(versions, **extra):
    files = {f"{BASE}/se.x.a-{v}.zip": v.encode() for v in versions}
    entries = [
        {"version": v, "abi": 1, "url": "https://evil.example/x.zip",
         "sha256": hashlib.sha256(v.encode()).hexdigest(), **extra}
        for v in versions
    ]
    index = {"name": "x", "plugins": [{"id": "se.x.a", "versions": entries}]}
    files[f"{BASE}/manifest.json"] = json.dumps(index).encode()
    return files


def run(files, newest="1.6.0", key=None):
    plugins = [{"id": "se.x.a", "versions": [{"version": newest}]}]
    with tempfile.TemporaryDirectory() as folder:
        out = pathlib.Path(folder)
        repo.keep_older(plugins, out, BASE, key, files.get)
        kept = sorted(p.name for p in out.glob("*.zip"))
    return plugins[0]["versions"], kept


class KeepOlder(unittest.TestCase):
    def test_first_publication_has_nothing_older(self):
        self.assertEqual(run({})[0], [{"version": "1.6.0"}])

    def test_the_newest_older_versions_stay(self):
        files = published(["1.0.0", "1.1.0", "1.2.0", "1.3.0", "1.10.0", "1.5.0", "1.6.0"])
        versions, kept = run(files, newest="1.11.0")
        self.assertEqual([v["version"] for v in versions], ["1.11.0", "1.10.0", "1.6.0", "1.5.0", "1.3.0"])
        self.assertEqual(len(kept), 4)
        # The address is ours, not what the published index said.
        self.assertEqual(versions[1]["url"], f"{BASE}/se.x.a-1.10.0.zip")

    def test_a_changed_or_missing_package_is_left_out(self):
        files = published(["1.0.0", "1.1.0", "1.2.0"])
        files[f"{BASE}/se.x.a-1.1.0.zip"] = b"changed"
        del files[f"{BASE}/se.x.a-1.0.0.zip"]
        versions, kept = run(files)
        self.assertEqual([v["version"] for v in versions], ["1.6.0", "1.2.0"])
        self.assertEqual(kept, ["se.x.a-1.2.0.zip"])

    def test_with_a_key_only_signed_versions_stay(self):
        files = published(["1.0.0", "1.1.0"], signature="good")
        real = repo.signed_by
        repo.signed_by = lambda package, signature, key: package.read_bytes() == b"1.1.0"
        try:
            versions, kept = run(files, key="KEY")
        finally:
            repo.signed_by = real
        self.assertEqual([v["version"] for v in versions], ["1.6.0", "1.1.0"])
        self.assertEqual(kept, ["se.x.a-1.1.0.zip"])

    def test_the_key_file(self):
        self.assertIsNone(repo.signing_key("untrusted comment: none yet\n"))
        self.assertEqual(repo.signing_key("untrusted comment: x\nRWabc\n"), "RWabc")


if __name__ == "__main__":
    unittest.main()
