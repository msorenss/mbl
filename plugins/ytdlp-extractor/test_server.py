"""Tests with a stand-in for yt-dlp: python3 -m unittest test_server"""
import json
import os
import sys
import threading
import types
import unittest
import urllib.error
import urllib.request

FORMATS = [
    {"format_id": "18", "protocol": "https", "ext": "mp4", "vcodec": "avc1.42001E", "acodec": "mp4a.40.2", "height": 360, "url": "https://rr1.googlevideo.com/videoplayback?itag=18"},
    {"format_id": "137", "protocol": "https", "ext": "mp4", "vcodec": "avc1.640028", "acodec": "none", "height": 1080, "url": "https://rr1.googlevideo.com/videoplayback?itag=137"},
    {"format_id": "95", "protocol": "m3u8_native", "ext": "mp4", "vcodec": "avc1.4D401F", "acodec": "mp4a.40.2", "height": 720, "url": "https://manifest.googlevideo.com/api/manifest/hls_playlist/itag/95/index.m3u8"},
    {"format_id": "96", "protocol": "m3u8_native", "ext": "mp4", "vcodec": "avc1.640028", "acodec": "mp4a.40.2", "height": 1080, "url": "https://manifest.googlevideo.com/api/manifest/hls_playlist/itag/96/index.m3u8"},
    {"format_id": "616", "protocol": "m3u8_native", "ext": "mp4", "vcodec": "vp09.00.40.08", "acodec": "none", "height": 1080, "url": "https://manifest.googlevideo.com/vp9.m3u8"},
    {"format_id": "sb0", "protocol": "mhtml", "ext": "mhtml", "vcodec": "none", "acodec": "none", "url": "https://i.ytimg.com/sb/x"},
]
calls = []


refused = set()


class FakeYDL:
    def __init__(self, options):
        self.options = options

    def __enter__(self):
        return self

    def __exit__(self, *a):
        return False

    def extract_info(self, url, download):
        calls.append((url, download, self.options))
        if url.endswith("PRIVATEVID0"):
            raise RuntimeError("ERROR: [youtube] PRIVATEVID0: Private video")
        clients = (self.options.get("extractor_args") or {}).get("youtube", {}).get("player_client")
        if url.endswith("RELOADVID00") and not clients:
            raise RuntimeError("ERROR: [youtube] RELOADVID00: The page needs to be reloaded.")
        tag = (clients or ["default"])[0]
        formats = [dict(f, url=f["url"] + "&c=" + tag) for f in FORMATS]
        return {"title": "Full Episode 1 | Crazy For You", "formats": formats}


sys.modules["yt_dlp"] = types.SimpleNamespace(YoutubeDL=FakeYDL)
os.environ["MBL_PLUGIN_TOKEN"] = "test-token"
import server  # noqa: E402

server.serves = lambda url: not any(r in url for r in refused)


def request(url, **extra):
    return {"abi": 1, "capability": "online.resolve", "call": "resolve", "requestId": "r",
            "settings": extra.get("settings", {}), "input": {"url": url}}


class ResolveTests(unittest.TestCase):
    def setUp(self):
        server._cache.clear()
        calls.clear()
        refused.clear()

    def test_video_addresses(self):
        canon = "https://www.youtube.com/watch?v=gJErXoDixAk"
        for raw in [canon, "https://youtu.be/gJErXoDixAk", "https://m.youtube.com/watch?v=gJErXoDixAk&t=3",
                    "https://www.youtube.com/shorts/gJErXoDixAk"]:
            self.assertEqual(server.video_url(raw), canon, raw)
        for raw in ["http://www.youtube.com/watch?v=gJErXoDixAk", "https://evil.example/watch?v=gJErXoDixAk",
                    "https://www.youtube.com/playlist?list=PLx", "https://www.youtube.com/watch?v=short",
                    "https://www.youtube.com:8443/watch?v=gJErXoDixAk", "https://u@www.youtube.com/watch?v=gJErXoDixAk"]:
            self.assertIsNone(server.video_url(raw), raw)

    def test_muxed_hls_first_then_progressive_mp4(self):
        answer = server.handle(request("https://youtu.be/gJErXoDixAk"))["ok"]
        self.assertEqual([s["format"] for s in answer["streams"]], ["hls", "hls", "mp4"])
        self.assertEqual([s["height"] for s in answer["streams"]], [1080, 720, 360])
        self.assertEqual(answer["title"]["title"], "Full Episode 1 | Crazy For You")
        self.assertEqual(calls[0][0], "https://www.youtube.com/watch?v=gJErXoDixAk")
        self.assertFalse(calls[0][1], "never downloads")

    def test_max_height_and_cache(self):
        answer = server.handle(request("https://youtu.be/gJErXoDixAk", settings={"maxHeight": 720}))["ok"]
        self.assertEqual([s["height"] for s in answer["streams"]], [720, 360])
        server.handle(request("https://youtu.be/gJErXoDixAk", settings={"maxHeight": 720}))
        self.assertEqual(len(calls), 1, "the second call is cached")

    def test_other_clients_when_youtube_refuses(self):
        refused.add("c=default")
        answer = server.handle(request("https://youtu.be/gJErXoDixAk"))["ok"]
        self.assertTrue(all(s["url"].endswith("c=mweb") for s in answer["streams"]))
        refused.update({"c=mweb", "c=android_vr"})
        server._cache.clear()
        self.assertEqual(server.handle(request("https://youtu.be/gJErXoDixAk"))["error"]["code"], "unavailable")
        refused.clear()
        server._cache.clear()
        answer = server.handle(request("https://youtu.be/RELOADVID00"))["ok"]
        self.assertTrue(answer["streams"][0]["url"].endswith("c=mweb"), "a refused client is skipped")

    def test_errors(self):
        self.assertEqual(server.handle(request("https://example.com/x"))["error"]["code"], "invalid_input")
        self.assertEqual(server.handle(request("https://youtu.be/PRIVATEVID0"))["error"]["code"], "not_found")
        self.assertEqual(server.handle(dict(request("https://youtu.be/gJErXoDixAk"), call="search"))["error"]["code"], "unsupported")


class HttpTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.httpd = server.ThreadingHTTPServer(("127.0.0.1", 0), server.Handler)
        cls.base = f"http://127.0.0.1:{cls.httpd.server_address[1]}"
        threading.Thread(target=cls.httpd.serve_forever, daemon=True).start()

    @classmethod
    def tearDownClass(cls):
        cls.httpd.shutdown()

    def post(self, token):
        data = json.dumps(request("https://youtu.be/gJErXoDixAk")).encode()
        req = urllib.request.Request(self.base + "/v1/call", data=data, method="POST")
        req.add_header("Content-Type", "application/json")
        if token:
            req.add_header("Authorization", f"Bearer {token}")
        try:
            with urllib.request.urlopen(req) as res:
                return res.status, json.loads(res.read())
        except urllib.error.HTTPError as e:
            return e.code, None

    def test_token_is_required(self):
        self.assertEqual(self.post(None)[0], 401)
        self.assertEqual(self.post("wrong")[0], 401)
        status, body = self.post("test-token")
        self.assertEqual(status, 200)
        self.assertEqual(body["ok"]["streams"][0]["format"], "hls")

    def test_manifest_and_health(self):
        with urllib.request.urlopen(self.base + "/v1/manifest") as res:
            self.assertIn(b'id = "se.mbl.ytdlp"', res.read())
        with urllib.request.urlopen(self.base + "/healthz") as res:
            self.assertEqual(res.read(), b"ok")


if __name__ == "__main__":
    unittest.main()
