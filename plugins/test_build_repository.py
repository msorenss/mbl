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
spec = importlib.util.spec_from_file_location(
    "update_programs", pathlib.Path(__file__).with_name("update-programs.py")
)
programs = importlib.util.module_from_spec(spec)
spec.loader.exec_module(programs)
spec = importlib.util.spec_from_file_location(
    "update_searxng", pathlib.Path(__file__).with_name("update-searxng.py")
)
searxng = importlib.util.module_from_spec(spec)
spec.loader.exec_module(searxng)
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


class YoutubePrograms(unittest.TestCase):
    listed = json.loads((repo.ROOT / "ytdlp-extractor" / "programs.json").read_text())

    def publish(self, published, key="KEY"):
        """The names of the files published over `published`; a stand-in signs."""
        files = {} if published is None else {
            f"{BASE}/youtube-programs.json": json.dumps(published).encode()
        }
        real = repo.sign
        repo.sign = lambda file, secret: file.with_name(file.name + ".minisig").write_text("signed")
        try:
            with tempfile.TemporaryDirectory() as folder:
                out = pathlib.Path(folder)
                repo.publish_programs(out, BASE, key, out / "secret", files.get)
                return sorted(p.name for p in out.iterdir())
        finally:
            repo.sign = real

    def test_the_list_is_published_with_its_signature(self):
        both = [
            "searxng-programs.json", "searxng-programs.json.minisig",
            "youtube-programs.json", "youtube-programs.json.minisig",
        ]
        self.assertEqual(self.publish(None), both)
        self.assertEqual(self.publish(self.listed), both)
        self.assertEqual(self.publish({**self.listed, "revision": self.listed["revision"] - 1}), both)

    def test_without_a_key_nothing_is_published(self):
        self.assertEqual(self.publish(None, key=None), [])

    def test_a_changed_list_needs_a_higher_revision(self):
        with self.assertRaises(SystemExit):
            self.publish({**self.listed, "deno": {}})

    def test_updating_takes_the_newest_files_and_raises_the_revision(self):
        def asset(name, digest="sha256:" + "a" * 64):
            return {"name": name, "size": 7, "digest": digest, "browser_download_url": f"https://x/{name}"}

        new = {"tag_name": "2099.01.01", "assets": [asset("yt-dlp"), asset("yt-dlp.exe")]}
        changed = json.loads(json.dumps(self.listed))
        self.assertTrue(programs.update(changed, False, lambda _: new))
        self.assertEqual(changed["revision"], self.listed["revision"] + 1)
        self.assertEqual(changed["ytDlp"]["version"], "2099.01.01")
        self.assertEqual(
            changed["ytDlp"]["files"]["any"], {"url": "https://x/yt-dlp", "size": 7, "sha256": "a" * 64}
        )
        self.assertEqual(changed["python"], self.listed["python"])
        # The same release again is no change.
        self.assertFalse(programs.update(changed, False, lambda _: new))
        with self.assertRaises(SystemExit):
            programs.update(changed, False, lambda _: {**new, "assets": [asset("yt-dlp", None)]})


class SearxngPrograms(unittest.TestCase):
    def test_wheels_for_every_computer_are_listed_once_and_missing_ones_stop_it(self):
        def wheel(name, file, version="1"):
            return {"name": name, "version": version, "url": f"https://x/{file}", "sha256": file}

        flask, arm, win = wheel("flask", "any"), wheel("lxml", "arm"), wheel("lxml", "win")
        listed = searxng.packages({"arm": [flask, arm], "win": [win, flask]}, lambda _: 7)
        self.assertEqual(list(listed), ["flask", "lxml"])
        self.assertEqual(
            listed["flask"]["files"], {"any": {"url": "https://x/any", "size": 7, "sha256": "any"}}
        )
        self.assertEqual(set(listed["lxml"]["files"]), {"arm", "win"})
        with self.assertRaises(SystemExit):
            searxng.packages({"arm": [flask, arm], "win": [flask]}, lambda _: 7)
        with self.assertRaises(SystemExit):
            searxng.packages({"arm": [flask], "win": [wheel("flask", "any", "2")]}, lambda _: 7)


class SearxngServe(unittest.TestCase):
    def test_only_a_search_with_the_token_comes_through(self):
        spec = importlib.util.spec_from_file_location("serve", repo.ROOT / "searxng" / "serve.py")
        serve = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(serve)
        app = serve.only_for_mbl(lambda environ, _: [environ["PATH_INFO"]], "secret")

        def ask(path, method="GET"):
            said = []
            answer = app({"PATH_INFO": path, "REQUEST_METHOD": method}, lambda s, _: said.append(s))
            return said or answer

        self.assertEqual(ask("/secret/search"), ["/search"])
        self.assertEqual(ask("/secret/healthz"), ["/healthz"])
        for path in ["/search", "/secret", "/secret/", "/secret/preferences", "/wrong/search", "/secretsearch"]:
            self.assertEqual(ask(path), ["404 Not Found"], path)
        self.assertEqual(ask("/secret/search", "POST"), ["404 Not Found"])


if __name__ == "__main__":
    unittest.main()
