#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.11"
# ///
"""Serve the AVC444 checks: whether a browser's H.264 decoder gets an RDP
host's 4:4:4 stream right, and what a session shows of it.

``/`` is the decode check. ``units.bin`` is 64 units a Windows host encoding on
its GPU sent for H.264 full screen, a luma view or a chroma view each, in decode
order, of a synthetic animation (``[tag 'L' or 'C'][u32 little-endian
length][Annex B]``). The page decodes them with the browser's ``VideoDecoder``
once for each ``hardwareAcceleration`` setting and compares every sample with
FFmpeg's decode, which H.264 makes bit-exact: one verdict per setting, and the
result as JSON on the page and posted back here, written under
``tmp/avc444/results/``. A last run decodes ``units-limited.bin`` in hardware:
the same units with ``video_full_range_flag`` cleared in each sequence parameter
set, made here, which is how the page hands the stream to a decoder that would
otherwise convert its range (``frontend/src/h264Range.ts``). ``vtdec.m`` decodes
either file of units with VideoToolbox itself, apart from any browser.

``/card.html`` is the visual check, opened in a browser on the host, inside a
session: one-pixel stripes of colour pairs of equal brightness, which 4:2:0
turns grey, coloured text on grounds of equal brightness, and a card that moves
for five seconds and rests for five. Look at it through the session at 1x.

``/strokes.html`` is a second visual check, opened the same way: lettering of
square pixels and line patches, in white as the reference and in saturated
colours on black and on each other, at strokes of one, two or three device
pixels. With full chroma every coloured row is as sharp as the white one and
each line patch is its two colours; with chroma lost its lines are left as light
and dark of one colour, grey for magenta and green, purple for red and blue.

    uv run tests/avc444/serve.py [--port 52899]

then open https://<this machine>:52899/ (or a visual check's page) and accept its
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


def said_limited(sps: bytes) -> bytes:
    """The recording's sequence parameter set with video_full_range_flag cleared."""
    rbsp = bytearray(sps.replace(b"\0\0\3", b"\0\0"))
    at = 8

    def bits(count: int) -> int:
        nonlocal at
        value = 0
        for _ in range(count):
            value = value << 1 | rbsp[at >> 3] >> (7 - (at & 7)) & 1
            at += 1
        return value

    def unsigned() -> int:
        zeros = 0
        while bits(1) == 0:
            zeros += 1
        return (1 << zeros) - 1 + bits(zeros)

    # Main profile, picture order count type 2, frames only, uncropped, with a
    # VUI that gives an aspect ratio by its number, no overscan and a signal type.
    main = bits(8) == 77
    bits(16)
    fields = [unsigned(), unsigned(), unsigned(), unsigned(), bits(1), unsigned()]
    fields += [unsigned(), bits(1), bits(1), bits(1), bits(1), bits(1), bits(8)]
    fields += [bits(1), bits(1), bits(3)]
    shape = (fields[2], *fields[7:12], fields[12] != 255, *fields[13:15])
    if not main or shape != (2, 1, 1, 0, 1, 1, True, 0, 1) or bits(1) != 1:
        raise SystemExit("units.bin is not the recording this was written for")
    rbsp[(at - 1) >> 3] &= ~(1 << (7 - ((at - 1) & 7))) & 0xFF
    out, zeros = bytearray(), 0
    for byte in rbsp:
        if zeros >= 2 and byte <= 3:
            out.append(3)
            zeros = 0
        out.append(byte)
        zeros = zeros + 1 if byte == 0 else 0
    return bytes(out)


def limited_units() -> None:
    """The units with every sequence parameter set saying limited range."""
    out = WORK / "units-limited.bin"
    if out.exists():
        return
    raw, at, units = (HERE / "units.bin").read_bytes(), 0, bytearray()
    while at < len(raw):
        (n,) = struct.unpack_from("<I", raw, at + 1)
        unit, nals = raw[at + 5 : at + 5 + n], []
        # Each NAL unit behind its start code, the zeros before a code its own.
        starts = [m for m in range(len(unit) - 2) if unit[m : m + 3] == b"\0\0\1"]
        for k, start in enumerate(starts):
            end = starts[k + 1] if k + 1 < len(starts) else len(unit)
            nal = (
                unit[start + 3 : end].rstrip(b"\0")
                if end < len(unit)
                else unit[start + 3 :]
            )
            nals.append(said_limited(nal) if nal[0] & 0x1F == 7 else nal)
        unit = b"".join(b"\0\0\0\1" + nal for nal in nals)
        units += raw[at : at + 1] + struct.pack("<I", len(unit)) + unit
        at += 5 + n
    out.write_bytes(units)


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
        if name in ("ref.yuv.gz", "units-limited.bin"):
            return str(WORK / name)
        return (
            str(HERE / name)
            if name
            in ("index.html", "card.html", "strokes.html", "units.bin", "units.json")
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
    limited_units()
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
