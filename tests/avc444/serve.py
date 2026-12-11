#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.11"
# ///
"""Serve the two AVC444 checks: whether a browser's H.264 decoder gets an RDP
host's 4:4:4 stream right, and what a session shows of it.

``/`` is the decode check. ``units.bin`` is 64 units a Windows host encoding on
its GPU sent for H.264 full screen, a luma view or a chroma view each, in decode
order, of a synthetic animation (``[tag 'L' or 'C'][u32 little-endian
length][Annex B]``). The page decodes them with the browser's ``VideoDecoder``
once for each ``hardwareAcceleration`` setting and compares every sample with
FFmpeg's decode, which H.264 makes bit-exact: one verdict per setting, and the
result as JSON on the page and posted back here, written under
``tmp/avc444/results/``.

``/card.html`` is the visual check, opened in a browser on the host, inside a
session: one-pixel stripes of colour pairs of equal brightness, which 4:2:0
turns grey, coloured text on grounds of equal brightness, and a card that moves
for five seconds and rests for five. Look at it through the session at 1x.

    uv run tests/avc444/serve.py [--port 52899]

then open https://<this machine>:52899/ (or /card.html) and accept its
self-signed certificate; WebCodecs needs a secure context, and Chrome on the
host takes ``thisisunsafe`` typed on its warning page. Needs ``ffmpeg`` and
``openssl`` on PATH. See docs/rdp-client.md, 4:4:4 and the host's policy.
"""

import argparse
import functools
import gzip
import http.server
import pathlib
import ssl
import struct
import subprocess
import time

HERE = pathlib.Path(__file__).resolve().parent
WORK = HERE.parents[1] / "tmp" / "avc444"
# A result is some 5 KB of JSON.
MAX_RESULT = 1 << 20


def reference() -> None:
    """FFmpeg's decode of the units, as planar 4:2:0, gzipped for the page."""
    out = WORK / "ref.yuv.gz"
    if out.exists():
        return
    raw, at, stream = (HERE / "units.bin").read_bytes(), 0, bytearray()
    while at < len(raw):
        (n,) = struct.unpack_from("<I", raw, at + 1)
        stream += raw[at + 5 : at + 5 + n]
        at += 5 + n
    yuv = subprocess.run(
        [
            "ffmpeg",
            "-v",
            "error",
            "-f",
            "h264",
            "-i",
            "-",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "yuv420p",
            "-",
        ],
        input=bytes(stream),
        capture_output=True,
        check=True,
    ).stdout
    out.write_bytes(gzip.compress(yuv, 6))


def certificate() -> tuple[pathlib.Path, pathlib.Path]:
    cert, key = WORK / "cert.pem", WORK / "key.pem"
    if not cert.exists():
        subprocess.run(
            [
                "openssl",
                "req",
                "-x509",
                "-newkey",
                "rsa:2048",
                "-nodes",
                "-days",
                "30",
                "-subj",
                "/CN=avc444-check",
                "-keyout",
                str(key),
                "-out",
                str(cert),
            ],
            check=True,
            capture_output=True,
        )
    return cert, key


class Handler(http.server.SimpleHTTPRequestHandler):
    def translate_path(self, path: str) -> str:
        name = path.split("?", 1)[0].lstrip("/") or "index.html"
        if name == "ref.yuv.gz":
            return str(WORK / name)
        return (
            str(HERE / name)
            if name in ("index.html", "card.html", "units.bin", "units.json")
            else ""
        )

    def do_POST(self) -> None:
        try:
            length = int(self.headers.get("Content-Length", ""))
        except ValueError:
            length = -1
        if self.path != "/result" or not 0 < length <= MAX_RESULT:
            self.send_error(400)
            return
        body = self.rfile.read(length)
        out = (
            WORK
            / "results"
            / f"{time.strftime('%Y%m%d-%H%M%S')}-{time.time_ns() % 10**9:09d}.json"
        )
        out.parent.mkdir(exist_ok=True)
        out.write_bytes(body)
        print("result:", out, flush=True)
        self.send_response(204)
        self.end_headers()


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--port", type=int, default=52899)
    port = parser.parse_args().port
    WORK.mkdir(parents=True, exist_ok=True)
    reference()
    cert, key = certificate()
    httpd = http.server.ThreadingHTTPServer(
        ("0.0.0.0", port), functools.partial(Handler)
    )
    ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    ctx.load_cert_chain(cert, key)
    httpd.socket = ctx.wrap_socket(httpd.socket, server_side=True)
    print(f"serving https://0.0.0.0:{port}/", flush=True)
    httpd.serve_forever()


if __name__ == "__main__":
    main()
