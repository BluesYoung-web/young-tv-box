#!/usr/bin/env python3
"""Local HLS fixture server with Range support and required request headers."""
import argparse
import json
import os
import re
import sys
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

RANGE_RE = re.compile(r"bytes=(\d*)-(\d*)$")


def parse_args():
    p = argparse.ArgumentParser()
    p.add_argument("--root", required=True)
    p.add_argument("--port", type=int, default=8791)
    p.add_argument("--host", default="127.0.0.1")
    p.add_argument("--require-ua")
    p.add_argument("--require-referer")
    p.add_argument("--log", required=True)
    return p.parse_args()


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    args = None
    log_file = None

    def log_message(self, fmt, *args):
        pass

    def record(self, status, extra=None):
        entry = {
            "method": self.command,
            "path": self.path,
            "status": status,
            "ua": self.headers.get("User-Agent"),
            "referer": self.headers.get("Referer"),
            "range": self.headers.get("Range"),
        }
        if extra:
            entry.update(extra)
        with open(self.args.log, "a", encoding="utf-8") as fh:
            fh.write(json.dumps(entry, ensure_ascii=False) + "\n")
        print(json.dumps(entry, ensure_ascii=False), flush=True)

    def check_headers(self):
        if self.args.require_ua and self.headers.get("User-Agent") != self.args.require_ua:
            return False
        if self.args.require_referer and self.headers.get("Referer") != self.args.require_referer:
            return False
        return True

    def respond(self, status, body=b"", headers=None):
        self.send_response(status)
        for key, value in (headers or {}).items():
            self.send_header(key, value)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        if self.command != "HEAD" and body:
            try:
                self.wfile.write(body)
            except (BrokenPipeError, ConnectionResetError):
                pass

    def handle_request(self):
        path = self.path.split("?", 1)[0]
        if not self.check_headers():
            self.record(403)
            self.respond(403, b"forbidden: required headers missing")
            return
        rel = os.path.normpath(path.lstrip("/"))
        if rel.startswith("..") or os.path.isabs(rel):
            self.record(400)
            self.respond(400, b"bad path")
            return
        full = os.path.join(self.args.root, rel)
        if not os.path.isfile(full):
            self.record(404)
            self.respond(404, b"not found")
            return
        size = os.path.getsize(full)
        ctype = "application/vnd.apple.mpegurl" if full.endswith(".m3u8") else "video/mp2t"
        range_header = self.headers.get("Range")
        if range_header:
            m = RANGE_RE.match(range_header.strip())
            if not m:
                self.record(416)
                self.respond(416, b"bad range")
                return
            start = int(m.group(1)) if m.group(1) else 0
            end = int(m.group(2)) if m.group(2) else size - 1
            end = min(end, size - 1)
            if start >= size or start > end:
                self.record(416)
                self.respond(
                    416,
                    b"range not satisfiable",
                    {"Content-Range": f"bytes */{size}"},
                )
                return
            length = end - start + 1
            with open(full, "rb") as fh:
                fh.seek(start)
                body = fh.read(length)
            self.record(206, {"bytes": f"{start}-{end}/{size}"})
            self.respond(
                206,
                body,
                {
                    "Content-Type": ctype,
                    "Accept-Ranges": "bytes",
                    "Content-Range": f"bytes {start}-{end}/{size}",
                },
            )
            return
        with open(full, "rb") as fh:
            body = fh.read()
        self.record(200, {"bytes": f"0-{max(size - 1, 0)}/{size}"})
        self.respond(
            200,
            body,
            {"Content-Type": ctype, "Accept-Ranges": "bytes"},
        )

    def do_GET(self):
        self.handle_request()

    def do_HEAD(self):
        self.handle_request()


def main():
    args = parse_args()
    Handler.args = args
    server = ThreadingHTTPServer((args.host, args.port), Handler)
    print(f"serving {os.path.abspath(args.root)} on http://{args.host}:{args.port}", flush=True)
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        pass


if __name__ == "__main__":
    main()
