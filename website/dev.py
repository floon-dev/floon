#!/usr/bin/env python3
"""Serves the website on http://127.0.0.1:8000 while editing it, and
reloads the page in the browser when a file of it changes, e.g. the CSS
that `tailwindcss --watch` rebuilds. Only for local use: `mise run
website-dev` starts both. Not deployed."""

import os
import sys
import time
from functools import partial
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

ROOT = Path(__file__).resolve().parent
PORT = int(os.environ.get("PORT", "8000"))
RELOAD = b"<script>new EventSource('/__reload').onmessage = () => location.reload();</script>"


def stamp():
    """When the newest served file changed: the page, the CSS, the assets."""
    served = [ROOT / "index.html", ROOT / "styles.css", ROOT / "favicon.svg"]
    files = served + [p for folder in ("fonts", "img") for p in (ROOT / folder).glob("*")]
    files = [p for p in files if p.is_file()]
    return max((p.stat().st_mtime_ns for p in files), default=0)


class Handler(SimpleHTTPRequestHandler):
    def do_GET(self):
        if self.path == "/__reload":
            return self.reload_stream()
        path = self.path.split("?")[0].split("#")[0]
        if path.endswith("/") or path.endswith(".html"):
            return self.page(path)
        return super().do_GET()

    def page(self, path):
        file = ROOT / (path.lstrip("/") or "index.html")
        if file.is_dir():
            file = file / "index.html"
        if not file.is_file():
            return self.send_error(404)
        body = file.read_bytes().replace(b"</body>", RELOAD + b"</body>")
        self.send_response(200)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def reload_stream(self):
        """Tells the page once something changed; it then reloads."""
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        seen = stamp()
        try:
            while True:
                time.sleep(0.3)
                now = stamp()
                if now != seen:
                    # A moment for the writer to finish.
                    time.sleep(0.1)
                    self.wfile.write(b"data: reload\n\n")
                    self.wfile.flush()
                    return
                # Keeps the connection, and notices a closed tab.
                self.wfile.write(b": \n\n")
                self.wfile.flush()
        except (BrokenPipeError, ConnectionResetError):
            pass

    def end_headers(self):
        self.send_header("Cache-Control", "no-store")
        super().end_headers()

    def log_message(self, format, *args):
        pass


if __name__ == "__main__":
    server = ThreadingHTTPServer(("127.0.0.1", PORT), partial(Handler, directory=str(ROOT)))
    server.daemon_threads = True
    print(f"Website on http://127.0.0.1:{PORT}/ (reloads on changes; Ctrl+C stops)", file=sys.stderr)
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        pass
