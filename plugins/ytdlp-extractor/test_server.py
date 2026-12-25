"""Tests with a stand-in for yt-dlp: python3 -m unittest test_server"""
import json
import os
import sys
import tempfile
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
    {"format_id": "136", "protocol": "https", "ext": "mp4", "vcodec": "avc1.4d401f", "acodec": "none", "height": 720, "tbr": 1500, "url": "https://rr1.googlevideo.com/videoplayback?itag=136"},
    {"format_id": "248", "protocol": "https", "ext": "webm", "vcodec": "vp9", "acodec": "none", "height": 1080, "url": "https://rr1.googlevideo.com/videoplayback?itag=248"},
    {"format_id": "140-drc", "protocol": "https", "ext": "m4a", "vcodec": "none", "acodec": "mp4a.40.2", "abr": 129, "url": "https://rr1.googlevideo.com/videoplayback?itag=140&drc=1"},
    {"format_id": "140", "protocol": "https", "ext": "m4a", "vcodec": "none", "acodec": "mp4a.40.2", "abr": 129, "url": "https://rr1.googlevideo.com/videoplayback?itag=140"},
    {"format_id": "251", "protocol": "https", "ext": "webm", "vcodec": "none", "acodec": "opus", "abr": 140, "url": "https://rr1.googlevideo.com/videoplayback?itag=251"},
    {"format_id": "sb0", "protocol": "mhtml", "ext": "mhtml", "vcodec": "none", "acodec": "none", "url": "https://i.ytimg.com/sb/x"},
]
calls = []


refused = set()
signed_in = []


class FakeYDL:
    def __init__(self, options):
        self.options = options

    def __enter__(self):
        return self

    def __exit__(self, *a):
        return False

    def extract_info(self, url, download):
        calls.append((url, download, self.options))
        if url.startswith("ytsearch"):
            if "broken" in url:
                raise RuntimeError("ERROR: HTTP Error 429")
            return {"entries": [
                {"id": "Sj_9CiNkkn4", "title": "ABBA - Waterloo", "channel": "ABBA", "duration": 169.0},
                {"id": "LIVENOW0000", "title": "ABBA 24/7", "live_status": "is_live"},
                {"id": "UCnotavideo", "title": ""},
                {"id": "UC0123456789012345678901", "title": "ABBA (channel)"},
                None,
            ]}
        if url.endswith("PRIVATEVID0"):
            raise RuntimeError("ERROR: [youtube] PRIVATEVID0: Private video")
        cookies = self.options.get("cookiefile")
        if cookies:
            with open(cookies) as f:
                signed_in.append(f.read())
            with open(cookies, "a") as f:  # as yt-dlp does when it is done
                f.write("changed")
            if "old" in signed_in[-1]:
                self.options["logger"].warning(
                    "[youtube] The provided YouTube account cookies are no longer valid. They have")
        elif url.endswith("AGELIMIT000"):
            raise RuntimeError("ERROR: [youtube] AGELIMIT000: Sign in to confirm your age. This video may be inappropriate for some users.")
        if url.endswith("ROBOTCHECK0") and not (cookies and "old" not in signed_in[-1]):
            raise RuntimeError("ERROR: [youtube] ROBOTCHECK0: Sign in to confirm you\u2019re not a bot. Use --cookies")
        clients = (self.options.get("extractor_args") or {}).get("youtube", {}).get("player_client")
        if url.endswith("NOEMBEDDING") and clients in (None, ["web_embedded"]):
            raise RuntimeError("Video unavailable" if clients else "The page needs to be reloaded.")
        if url.endswith("RELOADVID00") and not clients:
            raise RuntimeError("ERROR: [youtube] RELOADVID00: The page needs to be reloaded.")
        tag = (clients or ["default"])[0]
        formats = [dict(f, url=f["url"] + "&c=" + tag) for f in FORMATS]
        return {"title": "Full Episode 1 | Crazy For You", "formats": formats}


sys.modules["yt_dlp"] = types.SimpleNamespace(YoutubeDL=FakeYDL)
os.environ["MBL_PLUGIN_TOKEN"] = "test-token"
import server  # noqa: E402

real_serves_hls = server.serves_hls
server.WAIT_SECONDS = 0
server.serves = server.serves_hls = lambda url: not any(r in url for r in refused)


def request(url, **extra):
    data = {"url": url}
    if extra.get("separate"):
        data["separateAudio"] = True
    return {"abi": 1, "capability": "online.resolve", "call": "resolve", "requestId": "r",
            "settings": extra.get("settings", {}), "input": data}


class SearchTests(unittest.TestCase):
    def setUp(self):
        server._cache.clear()
        calls.clear()

    def ask(self, **given):
        return server.handle({"abi": 1, "capability": "online.resolve", "call": "search", "input": given})

    def test_it_lists_videos_only_and_asks_once(self):
        answer = self.ask(query="  abba   waterloo ", limit=5)
        self.assertEqual(answer, {"ok": {"hits": [{
            "url": "https://www.youtube.com/watch?v=Sj_9CiNkkn4",
            "title": "ABBA - Waterloo", "summary": "ABBA", "durationMs": 169000}]}})
        self.assertEqual(calls[0][0], "ytsearch5:abba waterloo")
        self.assertTrue(calls[0][2]["extract_flat"])
        self.assertEqual(self.ask(query="Abba Waterloo", limit=5), answer)
        self.assertEqual(len(calls), 1)

    def test_the_words_and_the_number_are_checked(self):
        self.assertEqual(self.ask(query=" ")["error"]["code"], "invalid_input")
        self.ask(query="abba", limit=5000)
        self.assertEqual(calls[0][0], "ytsearch20:abba")
        self.assertEqual(self.ask(query="broken")["error"]["code"], "not_found")


class ResolveTests(unittest.TestCase):
    def setUp(self):
        server._cache.clear()
        calls.clear()
        refused.clear()
        server._worked.update(clients=None, at=0.0)

    def test_music_details_for_karaoke(self):
        info = {"artist": "ABBA", "track": "Waterloo", "album": "Waterloo", "duration": 166}
        self.assertEqual(server.pick_music(info),
                         {"artist": "ABBA", "track": "Waterloo", "album": "Waterloo", "durationSecs": 166.0})
        self.assertEqual(server.pick_music({"artists": ["A", "B"], "duration": 0}), {"artist": "A, B"})
        self.assertIsNone(server.pick_music({"title": "No music here"}))
        # Every video sends at least its length.
        answer = server.handle(request("https://youtu.be/gJErXoDixAk"))["ok"]
        self.assertNotIn("music", answer)

    def test_parts_without_music(self):
        asked = []

        def answer(url):
            asked.append(url)
            return [{"videoID": "other", "segments": [{"segment": [1, 9]}]},
                    {"videoID": "gJErXoDixAk", "segments": [{"segment": [200, 210.5]}, {"segment": [0, 23.25]}, {"segment": [5, 5.5]}, {"segment": [212, 300]}]}]

        real, server.ask_json = server.ask_json, answer
        try:
            info = {"id": "gJErXoDixAk", "categories": ["Music"], "duration": 215}
            self.assertEqual(server.pick_skips(info),
                             [{"startMs": 0, "endMs": 23250}, {"startMs": 200000, "endMs": 210500}])
            self.assertNotIn("gJErXoDixAk", asked[0])
            self.assertEqual(server.pick_skips({"id": "gJErXoDixAk", "categories": ["News"]}), [])
            self.assertEqual(len(asked), 1)
        finally:
            server.ask_json = real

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

    def test_separate_video_and_audio_only_when_mbl_can_combine_them(self):
        answer = server.handle(request("https://youtu.be/gJErXoDixAk", separate=True))["ok"]
        first = answer["streams"][0]
        self.assertEqual(first["url"], "https://rr1.googlevideo.com/videoplayback?itag=137&c=default")
        self.assertEqual(first["audioUrl"], "https://rr1.googlevideo.com/videoplayback?itag=140&c=default")
        self.assertEqual((first["format"], first["height"]), ("mp4", 1080))
        self.assertEqual(len(answer["streams"]), 3)
        capped = server.handle(request("https://youtu.be/gJErXoDixAk", separate=True, settings={"maxHeight": 720}))["ok"]
        self.assertTrue(capped["streams"][0]["url"].startswith("https://rr1.googlevideo.com/videoplayback?itag=136"))
        # Older MBL cannot combine them and never gets a video-only stream.
        plain = server.handle(request("https://youtu.be/gJErXoDixAk"))["ok"]
        self.assertFalse(any("audioUrl" in s for s in plain["streams"]))
        # A pair whose audio YouTube refuses is not offered.
        server._cache.clear()
        refused.add("itag=140&")
        answer = server.handle(request("https://youtu.be/gJErXoDixAk", separate=True))["ok"]
        self.assertFalse(any("audioUrl" in s for s in answer["streams"]))

    def test_max_height_and_cache(self):
        answer = server.handle(request("https://youtu.be/gJErXoDixAk", settings={"maxHeight": 720}))["ok"]
        self.assertEqual([s["height"] for s in answer["streams"]], [720, 360])
        server.handle(request("https://youtu.be/gJErXoDixAk", settings={"maxHeight": 720}))
        self.assertEqual(len(calls), 1, "the second call is cached")

    def test_other_clients_when_youtube_refuses(self):
        refused.add("c=default")
        answer = server.handle(request("https://youtu.be/gJErXoDixAk"))["ok"]
        self.assertTrue(all(s["url"].endswith("c=web_embedded") for s in answer["streams"]))
        refused.update({"c=web_embedded", "c=mweb", "c=android_vr"})
        server._cache.clear()
        self.assertEqual(server.handle(request("https://youtu.be/gJErXoDixAk"))["error"]["code"], "unavailable")
        refused.clear()
        server._cache.clear()
        answer = server.handle(request("https://youtu.be/RELOADVID00"))["ok"]
        self.assertTrue(answer["streams"][0]["url"].endswith("c=web_embedded"), "a refused client is skipped")

    def test_a_lone_mp4_is_only_used_when_no_client_has_better(self):
        mp4 = {"url": "https://x/18", "format": "mp4", "height": 360}
        hls = {"url": "https://x/hls", "format": "hls", "height": 1080}
        real = server.pick_streams
        try:
            answers = [[mp4], [hls]]
            server.pick_streams = lambda *a: answers.pop(0)
            answer = server.handle(request("https://youtu.be/LONEMP4VID0"))["ok"]
            self.assertEqual(answer["streams"], [hls, mp4])
            server.pick_streams = lambda *a: [mp4]
            answer = server.handle(request("https://youtu.be/LONEMP4VID1"))["ok"]
            self.assertEqual(answer["streams"], [mp4])
        finally:
            server.pick_streams = real

    def test_the_client_that_worked_goes_first_for_a_while(self):
        refused.add("c=default")
        server.handle(request("https://youtu.be/REMEMBERME0"))
        calls.clear()
        server.handle(request("https://youtu.be/REMEMBERME1"))
        self.assertEqual(len(calls), 1, "the refused default is not asked again")
        self.assertEqual(server.client_order()[0], ["web_embedded"])
        self.assertEqual(len(server.client_order()), len(server.CLIENTS))
        server._worked["at"] -= server.REMEMBER_SECONDS + 1
        self.assertEqual(server.client_order(), server.CLIENTS)

    def test_waits_for_an_address_that_starts_working_soon(self):
        answers = [False, False, True]
        real = server.serves, server.RETRY_SECONDS
        server.serves = lambda url: answers.pop(0)
        server.WAIT_SECONDS, server.RETRY_SECONDS = 5, 0.01
        try:
            self.assertTrue(server.plays({"url": "https://x/v", "format": "mp4"}))
            self.assertEqual(answers, [])
        finally:
            server.serves, server.RETRY_SECONDS = real
            server.WAIT_SECONDS = 0

    def test_hls_needs_its_video_too(self):
        pages = {
            "https://x/master": b"#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1\nlist\n",
            "https://x/list": b"#EXTM3U\n#EXTINF:5,\na.ts\n#EXTINF:5,\nb.ts\n",
            "https://x/b.ts": b"video",
        }
        real = server.fetch
        server.fetch = lambda url, first=0, length=1024: (pages[url], None)
        try:
            self.assertTrue(real_serves_hls("https://x/master"))
            self.assertTrue(real_serves_hls("https://x/list"))
            del pages["https://x/b.ts"]
            self.assertFalse(real_serves_hls("https://x/list"))
        finally:
            server.fetch = real

    def test_subtitles_uploaded_first_then_own_automatic_captions(self):
        info = {
            "language": "ko",
            "subtitles": {
                "en": [{"ext": "srv3", "url": "https://x/en.srv3"}, {"ext": "vtt", "url": "https://x/en.vtt"}],
                "live_chat": [{"ext": "vtt", "url": "https://x/chat"}],
            },
            "automatic_captions": {"ko-orig": [{"ext": "vtt", "url": "https://x/ko.vtt"}]},
        }
        self.assertEqual(
            server.pick_subtitles(info),
            [{"url": "https://x/en.vtt", "language": "en", "format": "vtt"}],
        )
        info["subtitles"] = {}
        info["automatic_captions"]["fr"] = [{"ext": "vtt", "url": "https://x/fr.vtt"}]
        self.assertEqual(
            server.pick_subtitles(info),
            [{"url": "https://x/ko.vtt", "language": "ko", "format": "vtt"}],
        )
        self.assertEqual(server.pick_subtitles({}), [])

    def test_errors(self):
        self.assertEqual(server.handle(request("https://example.com/x"))["error"]["code"], "invalid_input")
        self.assertEqual(server.handle(request("https://youtu.be/PRIVATEVID0"))["error"]["code"], "not_found")
        self.assertEqual(server.handle(request("https://youtu.be/PRIVATEVID0"))["error"]["reason"], "private")
        self.assertEqual(server.handle(dict(request("https://youtu.be/gJErXoDixAk"), call="list"))["error"]["code"], "unsupported")


class CookieTests(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.TemporaryDirectory()
        self.path = os.path.join(self.dir.name, "cookies.txt")
        os.environ["COOKIES_FILE"] = self.path
        server._cache.clear()
        signed_in.clear()

    def tearDown(self):
        del os.environ["COOKIES_FILE"]
        self.dir.cleanup()

    def write(self, text):
        with open(self.path, "w") as f:
            f.write(text)

    def test_a_sign_in_without_cookies_is_told_apart(self):
        robot = server.handle(request("https://youtu.be/ROBOTCHECK0"))["error"]
        self.assertEqual((robot["code"], robot["reason"]), ("unavailable", "signIn"))
        age = server.handle(request("https://youtu.be/AGELIMIT000"))["error"]
        self.assertEqual((age["code"], age["reason"]), ("not_found", "ageLimit"))

    def test_cookies_only_where_a_sign_in_is_asked_for(self):
        self.write("good")
        self.assertIn("ok", server.handle(request("https://youtu.be/gJErXoDixAk")))
        self.assertEqual(signed_in, [])
        self.assertIn("ok", server.handle(request("https://youtu.be/AGELIMIT000")))
        self.assertIn("ok", server.handle(request("https://youtu.be/ROBOTCHECK0")))
        self.assertEqual(signed_in, ["good", "good"])
        with open(self.path) as f:
            self.assertEqual(f.read(), "good", "the admin's file is left as it was")

    def test_cookies_youtube_no_longer_takes(self):
        self.write("old")
        answer = server.handle(request("https://youtu.be/ROBOTCHECK0"))["error"]
        self.assertEqual(answer["reason"], "cookiesRejected")

    def test_embedding_turned_off_is_not_a_removed_video(self):
        self.assertIn("ok", server.handle(request("https://youtu.be/NOEMBEDDING")))

    def test_reasons(self):
        for text, reason in [
            ("Video unavailable. The uploader has not made this video available in your country", "region"),
            ("Video unavailable. This video has been removed by the uploader", "removed"),
            ("Join this channel to get access to members-only content like this video", "membersOnly"),
            ("This video is unavailable", "removed"),
            ("Premieres in 3 hours", "notStarted"),
            ("The current session has been rate-limited by YouTube for up to an hour", "busy"),
            ("The page needs to be reloaded.", None),
        ]:
            self.assertEqual(server.reason_of(text), reason, text)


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

    def test_the_check_says_what_does_not_start(self):
        """MBL asks this before it uses new versions."""
        def ask(deno):
            with tempfile.TemporaryDirectory() as folder:
                if deno:
                    with open(os.path.join(folder, "deno"), "w") as f:
                        f.write("#!/bin/sh\necho 'deno 2.9.10 (stable)'\n")
                    os.chmod(f.name, 0o755)
                path = os.environ["PATH"]
                os.environ["PATH"] = folder if not deno else folder + os.pathsep + path
                version = types.ModuleType("yt_dlp.version")
                version.__version__ = "2026.12.12"
                sys.modules["yt_dlp.version"] = version
                try:
                    return server.handle({"abi": 1, "capability": "setup.check"})
                finally:
                    os.environ["PATH"] = path
                    del sys.modules["yt_dlp.version"]
        self.assertIn("Deno does not start", ask(False)["error"]["message"])
        if os.name != "nt":
            self.assertEqual(ask(True), {"ok": {"ytDlp": "2026.12.12", "deno": "2.9.10"}})


if __name__ == "__main__":
    unittest.main()
