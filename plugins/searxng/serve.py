"""Serves SearXNG's search to MBL on this computer only, without a container.

MBL runs this with the Python, the packages and the unchanged SearXNG it has downloaded. The
settings come from the environment:
    SEARXNG_SRC, SEARXNG_SITE   the folders with SearXNG and its packages
    SEARXNG_VERSION             shown by SearXNG as its version
    SEARXNG_TOKEN               the first part of every address; others get 404
    SEARXNG_SETTINGS_PATH, SEARXNG_SECRET   SearXNG's own
It prints its port, and stops when its standard input is closed: MBL is gone then."""
import logging
import os
import sys
import threading
import types

SOURCE = "https://github.com/searxng/searxng"
ALLOWED = ("/search", "/healthz")


def only_for_mbl(app, token):
    """Lets through a search or a health check whose address begins with the token."""
    prefix = "/" + token

    def answer(environ, start_response):
        path = environ.get("PATH_INFO", "")
        inner = path[len(prefix):] if path.startswith(prefix + "/") else ""
        if inner not in ALLOWED or environ.get("REQUEST_METHOD") != "GET":
            start_response("404 Not Found", [("Content-Type", "text/plain")])
            return [b"Not found\n"]
        # SearXNG complains in its log about every request without this.
        return app(
            {**environ, "PATH_INFO": inner, "HTTP_X_FORWARDED_FOR": "127.0.0.1"}, start_response
        )

    return answer


def prepare():
    """What SearXNG expects around it and an unpacked archive on Windows does not have."""
    sys.path[:0] = [os.environ["SEARXNG_SRC"], os.environ["SEARXNG_SITE"]]
    if os.name == "nt":
        # `searx.valkeydb` imports it for a message about a database MBL does not use.
        sys.modules["pwd"] = types.ModuleType("pwd")
    version = os.environ.get("SEARXNG_VERSION", "unknown")
    frozen = types.ModuleType("searx.version_frozen")
    frozen.VERSION_STRING = frozen.VERSION_TAG = frozen.DOCKER_TAG = version
    frozen.GIT_URL, frozen.GIT_BRANCH = SOURCE, "master"
    sys.modules["searx.version_frozen"] = frozen


def stop_with_stdin():
    # Not `sys.stdin`: its lock would hide the reason when SearXNG does not start.
    while os.read(0, 4096):
        pass
    os._exit(0)


def main():
    threading.Thread(target=stop_with_stdin, daemon=True).start()
    prepare()
    from searx.webapp import application
    from werkzeug.serving import WSGIRequestHandler, make_server

    # Its warnings about engines hold the addresses it asked, with what someone searched for.
    logging.disable(logging.CRITICAL)

    class Quiet(WSGIRequestHandler):
        def log_request(self, code="-", size="-"):
            """Not every search in the log."""

    server = make_server(
        "127.0.0.1",
        0,
        only_for_mbl(application, os.environ["SEARXNG_TOKEN"]),
        threaded=True,
        request_handler=Quiet,
    )
    print(f"mbl-searxng listening on 127.0.0.1:{server.server_port}", flush=True)
    server.serve_forever()


if __name__ == "__main__":
    main()
