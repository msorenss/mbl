"""MBL external plugin: YouTube pages → streams, with yt-dlp.

Speaks MBL plugin ABI 1 over HTTP:
  POST /v1/call      Authorization: Bearer <MBL_PLUGIN_TOKEN>, body PluginRequest
  GET  /v1/manifest  the plugin's mbl-plugin.toml
  GET  /healthz      "ok"

Only `online.resolve` is answered. `search` finds YouTube videos by words (MBL's karaoke
search, MBL 3.1). `resolve` accepts YouTube video addresses only and answers with up to three
stream candidates. When MBL says it can combine separate video and
audio (`separateAudio`, MBL 1.6.0 and later), the best H.264 video-only stream with its AAC
audio comes first: MBL combines and relays them, so 720p/1080p works, also away from home.
Then muxed HLS (also relayed), then a progressive MP4 with sound. MBL verifies every stream
before playing.

Configuration (environment): MBL_PLUGIN_TOKEN (required), PORT (default 8790),
BIND (default 0.0.0.0, the container's own interface), CACHE_SECONDS (default 1800),
POT_PROVIDER_URL (a bgutil PO-token provider, optional), COOKIES_FILE (default
/cookies/cookies.txt: an account's cookies in Netscape format, optional). The cookies are only
used for a video YouTube asks a sign-in for; they never leave this machine except to YouTube.

MBL can also run this file itself, without a container (Administration → Plugins → Enable
YouTube). It then sets YTDLP_PATH (yt-dlp's own zip file, imported from there), PORT=0 (any free
port, told in the first line written) and STOP_WITH_STDIN=1 (end when MBL does).
"""
import hashlib
import hmac
import json
import os
import shutil
import subprocess
import sys
import tempfile
import threading
import time
import urllib.parse
import urllib.request
from concurrent.futures import ThreadPoolExecutor
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

ALLOWED_HOSTS = {"www.youtube.com", "m.youtube.com", "youtube.com", "youtu.be"}
MAX_BODY = 1024 * 1024
HERE = os.path.dirname(os.path.abspath(__file__))
if os.environ.get("YTDLP_PATH"):
    sys.path.insert(0, os.environ["YTDLP_PATH"])

_cache = {}
_cache_lock = threading.Lock()
_slots = threading.BoundedSemaphore(2)
# Of their own: a search does not wait for videos being prepared.
_searches = threading.BoundedSemaphore(2)


def video_url(raw):
    """A canonical watch URL for a YouTube video address, or None."""
    try:
        url = urllib.parse.urlsplit(raw)
    except ValueError:
        return None
    host = (url.hostname or "").lower()
    if url.scheme != "https" or host not in ALLOWED_HOSTS or url.username or url.port not in (None, 443):
        return None
    if host == "youtu.be":
        vid = url.path.strip("/")
    elif url.path == "/watch":
        vid = urllib.parse.parse_qs(url.query).get("v", [""])[0]
    elif url.path.startswith(("/shorts/", "/live/", "/embed/")):
        vid = url.path.split("/")[2] if len(url.path.split("/")) > 2 else ""
    else:
        return None
    if len(vid) != 11 or not all(c.isalnum() or c in "-_" for c in vid):
        return None
    return f"https://www.youtube.com/watch?v={vid}"


# Tried in order until one gives a stream YouTube actually serves. `None` is yt-dlp's
# default choice; the others are fallbacks when YouTube refuses its addresses (HTTP 403).
CLIENTS = [None, ["web_embedded"], ["mweb"], ["android_vr"]]

# What YouTube refuses changes by the hour, so the choice that worked last goes first; after
# this long the usual order gets a new chance.
REMEMBER_SECONDS = 3600
_worked = {"clients": None, "at": 0.0}


def client_order():
    """CLIENTS with the one that last gave good streams first."""
    clients, at = _worked["clients"], _worked["at"]
    if clients not in CLIENTS or time.time() - at > REMEMBER_SECONDS:
        return list(CLIENTS)
    return [clients] + [c for c in CLIENTS if c != clients]


def remember(clients):
    if _worked["clients"] != clients or time.time() - _worked["at"] > REMEMBER_SECONDS:
        print(f"YouTube client in use: {(clients or ['default'])[0]}", flush=True)
        _worked.update(clients=clients, at=time.time())


def cookies_file():
    """The admin's cookies file, or None when there is none."""
    path = os.environ.get("COOKIES_FILE", "/cookies/cookies.txt")
    return path if path and os.path.isfile(path) else None


class Warnings:
    """yt-dlp's warnings, kept: it only warns when an account's cookies no longer work."""

    def __init__(self):
        self.lines = []

    def debug(self, message):
        pass

    info = debug

    def warning(self, message):
        self.lines.append(str(message))

    error = warning


# What yt-dlp says, in lower case, and the reason MBL gets (it words them for the viewer).
# The first match counts.
REASONS = [
    ("cookies are no longer valid", "cookiesRejected"),
    ("rate-limited", "busy"),
    ("not a bot", "signIn"),
    ("confirm your age", "ageLimit"),
    ("age-restricted", "ageLimit"),
    ("inappropriate for some users", "ageLimit"),
    ("private video", "private"),
    ("members-only", "membersOnly"),
    ("available to this channel's members", "membersOnly"),
    ("in your country", "region"),
    ("premieres in", "notStarted"),
    ("live event will begin", "notStarted"),
    ("video unavailable", "removed"),
    ("video is unavailable", "removed"),
    ("has been removed", "removed"),
    ("account associated with this video has been terminated", "removed"),
    ("please sign in", "signIn"),
]
# Reasons that hold for every client and account: no use trying the others.
FINAL = {"private", "membersOnly", "region", "notStarted", "removed"}
# Reasons an account's cookies can help with.
SIGNED_IN = {"signIn", "ageLimit"}


def reason_of(text):
    text = text.lower().replace("\u2019", "'")
    return next((reason for words, reason in REASONS if words in text), None)


def extract(url, clients=None, cookies=None):
    """yt-dlp's info for one video, without downloading it. With `cookies` (a file), signed in;
    raises when YouTube no longer takes them."""
    if not cookies:
        return run_ytdlp(url, clients)
    # yt-dlp writes the file back when it is done: it gets a copy of its own.
    handle, copy = tempfile.mkstemp(prefix="cookies-")
    os.close(handle)
    try:
        shutil.copyfile(cookies, copy)
        warnings = Warnings()
        info = run_ytdlp(url, clients, {"cookiefile": copy, "logger": warnings})
        rejected = [w for w in warnings.lines if reason_of(w) == "cookiesRejected"]
        if rejected and not (info or {}).get("formats"):
            raise RuntimeError(rejected[0])
        return info
    except Exception as e:
        if any(reason_of(w) == "cookiesRejected" for w in warnings.lines):
            raise RuntimeError("cookies are no longer valid") from e
        raise
    finally:
        os.unlink(copy)


def run_ytdlp(url, clients=None, more=None):
    import yt_dlp  # imported lazily so tests can provide a stand-in

    options = {
        **(more or {}),
        "quiet": True,
        "no_warnings": True,
        "skip_download": True,
        "noplaylist": True,
        "socket_timeout": 15,
        # yt-dlp's default clients. In December 2026 they give YouTube's 360p MP4 with picture
        # and sound (itag 18); higher qualities come as separate video and audio streams,
        # which MBL cannot combine yet. The iOS/TV clients that used to give muxed HLS fail.
    }
    args = {}
    if clients:
        args["youtube"] = {"player_client": clients}
    pot = os.environ.get("POT_PROVIDER_URL")
    if pot:
        # PO tokens from the bgutil provider container (see docker-compose.yml).
        args["youtubepot-bgutilhttp"] = {"base_url": [pot]}
    if args:
        options["extractor_args"] = args
    with yt_dlp.YoutubeDL(options) as ydl:
        return ydl.extract_info(url, download=False)


def has(value):
    return bool(value) and value != "none"


def separate_pair(formats, max_height):
    """The best H.264 video-only MP4 and the best AAC audio-only stream, or None."""
    videos, audios = [], []
    for f in formats:
        url = f.get("url") or ""
        if not url.startswith("https://") or f.get("protocol") not in ("https", "http"):
            continue
        vcodec, acodec = str(f.get("vcodec") or ""), str(f.get("acodec") or "")
        if str(vcodec).startswith("avc1") and not has(acodec) and f.get("ext") == "mp4":
            height = f.get("height") or 0
            if 0 < height <= max_height:
                videos.append((height, f.get("tbr") or 0, url))
        elif acodec.startswith("mp4a") and not has(vcodec) and "drc" not in str(f.get("format_id")):
            # The original language before dubbed tracks, then the higher bit rate.
            audios.append((f.get("language_preference") or 0, f.get("abr") or 0, url))
    if not videos or not audios:
        return None
    videos.sort(reverse=True)
    audios.sort(reverse=True)
    height, _, video = videos[0]
    return {"url": video, "audioUrl": audios[0][2], "format": "mp4", "height": height}


def pick_streams(info, max_height=1080, separate_audio=False):
    """Up to three candidates, best first: separate video+audio (when MBL can combine them),
    muxed HLS (H.264 preferred), then progressive MP4."""
    formats = info.get("formats") or []
    pair = separate_pair(formats, max_height) if separate_audio else None
    hls, mp4 = [], []
    for f in formats:
        url = f.get("url") or ""
        if not url.startswith("https://") or not has(f.get("vcodec")) or not has(f.get("acodec")):
            continue
        height = f.get("height") or 0
        if height > max_height:
            continue
        h264 = str(f.get("vcodec", "")).startswith("avc1")
        protocol = f.get("protocol") or ""
        if protocol.startswith("m3u8"):
            hls.append((h264, height, url))
        elif protocol in ("https", "http") and f.get("ext") == "mp4":
            mp4.append((h264, height, url))
    hls.sort(reverse=True)
    mp4.sort(reverse=True)
    streams = [pair] if pair else []
    streams += [{"url": u, "format": "hls", "height": h or None} for _, h, u in hls[:2]]
    streams += [{"url": u, "format": "mp4", "height": h or None} for _, h, u in mp4[:1]]
    for s in streams:
        if s.get("height") is None:
            s.pop("height", None)
    return streams[:3]


def pick_subtitles(info, limit=8):
    """Subtitles the uploader added (WebVTT), else YouTube's automatic captions in the video's
    own language. YouTube translates automatic captions into 100+ languages; those are left
    out."""
    def vtt(entries):
        for entry in entries or []:
            if entry.get("ext") == "vtt" and str(entry.get("url", "")).startswith("https://"):
                return entry["url"]
        return None

    found = []
    for lang, entries in sorted((info.get("subtitles") or {}).items()):
        if lang == "live_chat":
            continue
        url = vtt(entries)
        if url:
            found.append({"url": url, "language": lang, "format": "vtt"})
    if not found:
        own = info.get("language")
        auto = info.get("automatic_captions") or {}
        for lang in ([f"{own}-orig", own] if own else []):
            url = vtt(auto.get(lang))
            if url:
                found.append({"url": url, "language": own, "format": "vtt"})
                break
    return found[:limit]


def pick_music(info):
    """The song in a music video, as YouTube describes it (MBL 2.11 uses it for lyrics and
    karaoke). yt-dlp fills `artist`/`track`/`album` for videos YouTube knows as music; the
    length is sent for every video. None when there is nothing to send."""
    music = {}
    artist = info.get("artist") or info.get("creator")
    if not artist and info.get("artists"):
        artist = ", ".join(str(a) for a in info["artists"] if a)
    for key, value in (("artist", artist), ("track", info.get("track")), ("album", info.get("album"))):
        if isinstance(value, str) and value.strip():
            music[key] = value.strip()[:200]
    duration = info.get("duration")
    if isinstance(duration, (int, float)) and 0 < duration < 86400:
        music["durationSecs"] = float(duration)
    return music or None


SPONSORBLOCK = "https://sponsor.ajay.app/api/skipSegments/"


def pick_skips(info):
    """The parts of a music video that are not music (a scene, speech), which viewers have
    marked in SponsorBlock. Asked with the first characters of the video id's hash, so the site
    does not learn which video it is. Empty when there are none or it does not answer."""
    vid = str(info.get("id") or "")
    if not vid or not (info.get("track") or "Music" in (info.get("categories") or [])):
        return []
    length = info.get("duration") or 86400
    query = urllib.parse.urlencode({"service": "YouTube", "category": "music_offtopic", "actionType": "skip"})
    prefix = hashlib.sha256(vid.encode()).hexdigest()[:4]
    try:
        videos = ask_json(f"{SPONSORBLOCK}{prefix}?{query}")
        parts = [s["segment"] for v in videos if v.get("videoID") == vid for s in v["segments"]]
        return [{"startMs": round(a * 1000), "endMs": round(b * 1000)}
                # One that ends after the video was marked on an earlier cut of it.
                for a, b in sorted(parts) if 0 <= a and b - a >= 1 and b <= length + 2][:20]
    except Exception:  # 404: nothing marked for any video with this prefix
        return []


def ask_json(url):
    req = urllib.request.Request(url, headers={"User-Agent": "mbl-ytdlp"})
    with urllib.request.urlopen(req, timeout=4) as res:
        return json.loads(res.read(4 * MAX_BODY))


def fetch(url, first=0, length=1024):
    """Up to `length` bytes of `url` from `first`, and the whole size when the site says it."""
    headers = {"Range": f"bytes={first}-{first + length - 1}", "User-Agent": "Mozilla/5.0"}
    with urllib.request.urlopen(urllib.request.Request(url, headers=headers), timeout=8) as res:
        size = (res.headers.get("Content-Range") or "").rpartition("/")[2]
        return res.read(length), int(size) if size.isdigit() else None


def serves(url):
    """Whether YouTube serves a file's start and its middle (it refuses some with 403)."""
    try:
        data, size = fetch(url)
        if data and size and size > 4096:
            data, _ = fetch(url, size // 2)
        return bool(data)
    except Exception:
        return False


def serves_hls(url):
    """Whether YouTube serves an HLS playlist and a piece of the video in it: the playlist can
    answer while its video is refused."""
    try:
        for _ in range(2):  # a list of qualities first, perhaps
            text = fetch(url, length=2 * MAX_BODY)[0].decode("utf-8", "replace")
            parts = [line for line in text.splitlines() if line and not line.startswith("#")]
            if not text.startswith("#EXTM3U") or not parts:
                return False
            master = "#EXT-X-STREAM-INF" in text
            url = urllib.parse.urljoin(url, parts[0 if master else len(parts) // 2])
            if not master:
                return bool(fetch(url)[0])
        return False
    except Exception:
        return False


# YouTube answers 403 for the first seconds after it gives out an address (yt-dlp's
# `available_at`); most work within two. Asked again until then before calling it refused.
WAIT_SECONDS = 5
RETRY_SECONDS = 0.7


def plays(stream):
    """Whether the stream can be played, waiting a little for its address to start working."""
    until = time.time() + WAIT_SECONDS
    while True:
        if stream["format"] == "hls":
            ok = serves_hls(stream["url"])
        else:
            ok = serves(stream["url"]) and (not stream.get("audioUrl") or serves(stream["audioUrl"]))
        if ok or time.time() + RETRY_SECONDS > until:
            return ok
        time.sleep(RETRY_SECONDS)


def resolve(request):
    url = video_url(str((request.get("input") or {}).get("url") or ""))
    if not url:
        return error("invalid_input", "not a YouTube video address")
    settings = request.get("settings") or {}
    try:
        max_height = max(144, min(int(settings.get("maxHeight") or 1080), 4320))
    except (TypeError, ValueError):
        max_height = 1080
    separate_audio = bool((request.get("input") or {}).get("separateAudio"))
    skip = settings.get("skipNonMusic") is not False
    key = (url, max_height, separate_audio, skip)
    ttl = int(os.environ.get("CACHE_SECONDS", "1800"))
    with _cache_lock:
        hit = _cache.get(key)
        if hit and time.time() - hit[0] < ttl:
            return {"ok": hit[1]}
    if not _slots.acquire(timeout=30):
        return error("rate_limited", "busy", retry_after_ms=5000)
    # `about` is the first client's answer; they all tell the same about the video.
    about, streams, last = None, [], error("not_found", "no stream with picture and sound")
    # Without the account first: YouTube may limit an account that is used a lot.
    tries = [(clients, None) for clients in client_order()]
    asked = None  # the sign-in YouTube wanted
    try:
        while tries:
            clients, cookies = tries.pop(0)
            try:
                info = extract(url, clients, cookies)
            except Exception as e:  # yt-dlp raises DownloadError and friends
                text = str(e)
                reason = reason_of(text)
                if reason == "removed" and clients == ["web_embedded"]:
                    # Also what this client says when the owner turned embedding off.
                    reason = None
                if reason in FINAL:
                    return error("not_found", text[:300], reason=reason)
                if reason in SIGNED_IN and not cookies and not asked:
                    asked = error(
                        # An age limit is the video's own, not a failure of the plugin.
                        "not_found" if reason == "ageLimit" else "unavailable",
                        text[:300],
                        reason=reason,
                    )
                    if cookies_file():
                        # yt-dlp picks the clients that can sign in.
                        tries.insert(0, (None, cookies_file()))
                # "The page needs to be reloaded" and friends: YouTube refusing this client.
                last = error("unavailable", text[:300], reason=reason)
                if reason == "cookiesRejected":
                    print("YouTube no longer accepts cookies.txt: export it again", flush=True)
                    asked = last
                continue
            about = about or info
            offered = pick_streams(info or {}, max_height, separate_audio)
            with ThreadPoolExecutor(max_workers=3) as pool:
                served = [s for s, ok in zip(offered, pool.map(plays, offered)) if ok]
            # A lone MP4 is 360p, and MBL hands its address out as it is instead of relaying
            # it: kept for when no other client has something better.
            if any(s.get("audioUrl") or s["format"] == "hls" for s in served):
                if not cookies:
                    remember(clients)
                streams = (served + streams)[:3]
                break
            streams = streams or served
            if not served:
                last = error("unavailable", "YouTube refused the stream addresses")
    finally:
        _slots.release()
    if not streams:
        return asked or last
    answer = {
        "title": {"kind": "episode", "title": (about or {}).get("title")},
        "streams": streams,
    }
    subtitles = pick_subtitles(about or {})
    if subtitles:
        answer["subtitles"] = subtitles
    music = pick_music(about or {})
    if music:
        answer["music"] = music
    parts = pick_skips(about or {}) if skip else []
    if parts:
        answer["skip"] = parts
    remember_answer(key, answer)
    return {"ok": answer}


MAX_HITS = 20


def search(request):
    """YouTube videos for some words, as YouTube's own search orders them. Only the result list
    is read, so it takes a second or two and no video is asked for."""
    asked = request.get("input") or {}
    query = " ".join(str(asked.get("query") or "").split())[:160]
    if not query:
        return error("invalid_input", "no words to search for")
    try:
        limit = max(1, min(int(asked.get("limit") or MAX_HITS), MAX_HITS))
    except (TypeError, ValueError):
        limit = MAX_HITS
    key = ("search", query.lower(), limit)
    ttl = int(os.environ.get("CACHE_SECONDS", "1800"))
    with _cache_lock:
        hit = _cache.get(key)
        if hit and time.time() - hit[0] < ttl:
            return {"ok": hit[1]}
    # `not_found` for both failures below: MBL pauses a plugin after the other codes, and a
    # search that fails must not stop videos from playing.
    if not _searches.acquire(timeout=10):
        return error("not_found", "busy with other searches")
    try:
        found = run_ytdlp(f"ytsearch{limit}:{query}", more={"extract_flat": True})
    except Exception as e:  # yt-dlp raises DownloadError and friends
        return error("not_found", f"YouTube's search did not answer: {e}"[:300])
    finally:
        _searches.release()
    hits = []
    for entry in (found or {}).get("entries") or []:
        url = video_url(f"https://www.youtube.com/watch?v={(entry or {}).get('id')}")
        title = str((entry or {}).get("title") or "").strip()
        # A stream that is on now or has not begun is no song.
        if not url or not title or entry.get("live_status") in ("is_live", "is_upcoming"):
            continue
        one = {"url": url, "title": title[:300]}
        channel = entry.get("channel") or entry.get("uploader")
        if channel:
            one["summary"] = str(channel)[:200]
        length = entry.get("duration")
        if isinstance(length, (int, float)) and 0 < length < 86400:
            one["durationMs"] = round(length * 1000)
        hits.append(one)
    answer = {"hits": hits}
    remember_answer(key, answer)
    return {"ok": answer}


def remember_answer(key, answer):
    with _cache_lock:
        if len(_cache) > 512:
            _cache.clear()
        _cache[key] = (time.time(), answer)


def error(code, message, retry_after_ms=None, reason=None):
    e = {"code": code, "message": message}
    if reason:
        e["reason"] = reason
    if retry_after_ms:
        e["retryAfterMs"] = retry_after_ms
    return {"error": e}


def self_check():
    """Whether yt-dlp and its JavaScript runtime start: MBL asks before it uses new versions."""
    try:
        from yt_dlp.version import __version__ as version
        import yt_dlp  # noqa: F401  (all of it, so the first video does not wait for this)
    except Exception as e:
        return error("not_configured", f"yt-dlp does not start: {e}"[:300])
    try:
        said = subprocess.run(
            ["deno", "--version"], capture_output=True, text=True, timeout=30, check=True
        ).stdout.split()
        return {"ok": {"ytDlp": version, "deno": said[1]}}
    except Exception as e:
        return error("not_configured", f"Deno does not start: {e}"[:300])


def handle(request):
    if request.get("abi") != 1:
        return error("unsupported", "plugin ABI 1 only")
    if request.get("capability") == "setup.check":
        return self_check()
    if request.get("capability") == "online.resolve" and request.get("call") == "resolve":
        return resolve(request)
    if request.get("capability") == "online.resolve" and request.get("call") == "search":
        return search(request)
    return error("unsupported", "only online.resolve is implemented")


class Handler(BaseHTTPRequestHandler):
    server_version = "mbl-ytdlp/0.1"

    def send(self, status, body, kind="application/json"):
        data = body if isinstance(body, bytes) else json.dumps(body).encode()
        self.send_response(status)
        self.send_header("Content-Type", kind)
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def authorized(self):
        token = os.environ.get("MBL_PLUGIN_TOKEN", "")
        given = self.headers.get("Authorization", "")
        return bool(token) and hmac.compare_digest(given.encode(), f"Bearer {token}".encode())

    def do_GET(self):
        if self.path == "/healthz":
            return self.send(200, b"ok", "text/plain")
        if self.path == "/v1/manifest":
            with open(os.path.join(HERE, "mbl-plugin.toml"), "rb") as f:
                return self.send(200, f.read(), "application/toml")
        self.send(404, {"error": "not found"})

    def do_POST(self):
        if self.path != "/v1/call":
            return self.send(404, {"error": "not found"})
        if not self.authorized():
            return self.send(401, error("not_configured", "wrong or missing token"))
        length = int(self.headers.get("Content-Length") or 0)
        if length <= 0 or length > MAX_BODY:
            return self.send(413, error("invalid_input", "body too large"))
        try:
            request = json.loads(self.rfile.read(length))
        except ValueError:
            return self.send(400, error("invalid_input", "invalid JSON"))
        self.send(200, handle(request))

    def log_message(self, fmt, *args):
        sys.stderr.write("%s %s\n" % (self.log_date_time_string(), fmt % args))


def stop_with_stdin():
    """Ends the program when MBL, which holds the other end, is gone (even if it was killed)."""
    while sys.stdin.buffer.read(1024):
        pass
    os._exit(0)


def main():
    if not os.environ.get("MBL_PLUGIN_TOKEN"):
        sys.exit("Set MBL_PLUGIN_TOKEN (the same token you enter in MBL).")
    port = int(os.environ.get("PORT", "8790"))
    bind = os.environ.get("BIND", "0.0.0.0")
    server = ThreadingHTTPServer((bind, port), Handler)
    print(f"mbl-ytdlp listening on {bind}:{server.server_address[1]}", flush=True)
    if os.environ.get("STOP_WITH_STDIN"):
        threading.Thread(target=stop_with_stdin, daemon=True).start()
    server.serve_forever()


if __name__ == "__main__":
    main()
