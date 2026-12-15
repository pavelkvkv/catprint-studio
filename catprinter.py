#!/usr/bin/env python3
"""
catprinter.py — CLI for YHK / WalkPrint "cat" thermal printers over Bluetooth.

Original implementation: the ESC/POS subset below was reverse-engineered by
measuring this hardware's commands and replies (see docs/PRINTER_E19A.md);
short opcode sequences are protocol facts, not borrowed code.

These units expose a Classic Bluetooth SPP/RFCOMM serial port (channel 2 on the
YHK-E19A tested here) and speak a small ESC/POS subset:

    ESC @              (1B 40)            initialise
    RS  G  3           (1E 47 03)         status / firmware / voltage / DPI
    GS  g  9           (1D 67 39)         serial number
    GS  g  i           (1D 67 69)         product id
    GS  I  F0 19       (1D 49 F0 19)      start print job
    GS  v  0  0        (1D 76 30 00 ...)  raster bitmap (1 = black)
    LF                 (0A)               feed one line

Requires: Python 3.9+, Pillow. No root needed (RFCOMM client sockets).
"""

from __future__ import annotations

import argparse
import io
import os
import re
import socket
import struct
import subprocess
import sys
import time
from pathlib import Path

try:
    import PIL.Image
    import PIL.ImageDraw
    import PIL.ImageFont
    import PIL.ImageOps
except ImportError:  # pragma: no cover
    sys.exit("Pillow is required: pip install Pillow")

DEFAULT_WIDTH = 384          # 48 mm @ 203 dpi
DEFAULT_CHANNEL = 2
DEFAULT_FONT = "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf"
CONFIG_PATH = Path.home() / ".config" / "catprinter" / "config"
ANSI = re.compile(r"\x1b\[[0-9;]*m")
NAME_RE = re.compile(r"^(YHK|GB\d|GT\d|MX\d|YT\d|PD\d|Cat)", re.I)


def log(msg: str) -> None:
    print(msg, file=sys.stderr)


# --------------------------------------------------------------------------- #
# Bluetooth discovery
# --------------------------------------------------------------------------- #
def scan(timeout: int = 8) -> list[tuple[str, str]]:
    """Return [(mac, name)] found during a Bluetooth scan (BR/EDR + LE)."""
    try:
        out = subprocess.run(
            ["bluetoothctl", "--timeout", str(timeout), "scan", "on"],
            capture_output=True, text=True, timeout=timeout + 6,
        ).stdout
    except (FileNotFoundError, subprocess.TimeoutExpired) as exc:
        log(f"scan failed: {exc}")
        return []

    found: dict[str, str] = {}
    for line in ANSI.sub("", out).splitlines():
        m = re.search(r"\[NEW\] Device ([0-9A-F:]{17}) (.*)", line)
        if m:
            found[m.group(1)] = m.group(2).strip()
    return sorted(found.items(), key=lambda kv: kv[1])


def pick_printer(devices: list[tuple[str, str]]) -> str | None:
    candidates = [(mac, name) for mac, name in devices if NAME_RE.match(name)]
    if not candidates:
        candidates = devices
    for mac, name in candidates:
        # YHK-XXXX: XXXX are the last four MAC digits.
        if name.upper().startswith("YHK-"):
            suffix = name.split("-", 1)[1].replace(":", "").upper()
            if mac.replace(":", "").upper().endswith(suffix):
                return mac
    return candidates[0][0] if candidates else None


def load_config() -> str | None:
    if not CONFIG_PATH.exists():
        return None
    for line in CONFIG_PATH.read_text().splitlines():
        if "=" in line and not line.lstrip().startswith("#"):
            key, value = line.split("=", 1)
            if key.strip() == "mac":
                return value.strip()
    return None


def save_config(mac: str) -> None:
    CONFIG_PATH.parent.mkdir(parents=True, exist_ok=True)
    CONFIG_PATH.write_text(f"mac={mac}\nchannel={DEFAULT_CHANNEL}\n")


def resolve_mac(explicit: str | None, do_scan: bool = True) -> str:
    if explicit:
        return explicit
    mac = load_config()
    if mac:
        return mac
    if do_scan:
        log("scanning for a printer...")
        devices = scan()
        mac = pick_printer(devices)
        if mac:
            log(f"found {dict(devices)[mac]} ({mac})")
            save_config(mac)
            return mac
    sys.exit("printer not found; pass --mac or run 'catprinter.py scan'")


# --------------------------------------------------------------------------- #
# Printer
# --------------------------------------------------------------------------- #
class Printer:
    def __init__(self, mac: str, channel: int = DEFAULT_CHANNEL, timeout: float = 10.0,
                 retries: int = 6):
        self.mac = mac
        self.channel = channel
        last: OSError | None = None
        for attempt in range(1, retries + 1):
            sock = socket.socket(
                socket.AF_BLUETOOTH, socket.SOCK_STREAM, socket.BTPROTO_RFCOMM
            )
            sock.settimeout(timeout)
            try:
                sock.connect((mac, channel))
            except OSError as exc:
                sock.close()
                last = exc
                # EBUSY/EAGAIN: the printer still holds the previous RFCOMM link.
                if exc.errno in (16, 11) and attempt < retries:
                    time.sleep(1.5)
                    continue
                raise
            self.sock = sock
            return
        raise last  # pragma: no cover

    def close(self) -> None:
        self.sock.close()

    def send(self, data: bytes) -> None:
        self.sock.sendall(data)

    def _query(self, cmd: bytes) -> bytes:
        self.send(cmd)
        time.sleep(0.4)
        try:
            return self.sock.recv(128)
        except socket.timeout:
            return b""

    def status(self) -> str:
        return self._query(b"\x1e\x47\x03").rstrip(b"\x00").decode("utf-8", "replace")

    def serial(self) -> str:
        return self._query(b"\x1d\x67\x39").rstrip(b"\x00").decode("utf-8", "replace")

    def product(self) -> str:
        return self._query(b"\x1d\x67\x69").rstrip(b"\x00").decode("utf-8", "replace")

    def init(self) -> None:
        self.send(b"\x1b\x40")

    def feed(self, lines: int = 1) -> None:
        self.send(b"\x0a" * max(1, lines))

    def print_image(self, image: "PIL.Image.Image", width: int = DEFAULT_WIDTH,
                    feed: int = 3, pause: float = 0.4, density: int = 25) -> None:
        im = image
        if im.width > width:
            im = im.resize((width, max(1, round(im.height * width / im.width))))
        if im.width < width:
            canvas = PIL.Image.new("1", (width, im.height), 1)
            canvas.paste(im.convert("1"), (0, 0))
            im = canvas

        im = im.rotate(180)                       # exit direction of the paper
        if im.mode != "1":
            im = im.convert("1")
        if im.width % 8:
            padded = PIL.Image.new("1", (im.width + 8 - im.width % 8, im.height), 1)
            padded.paste(im, (0, 0))
            im = padded
        # GS v 0 wants 1 = black, while PIL mode "1" uses 1 = white.
        im = PIL.ImageOps.invert(im.convert("L")).convert("1")

        x_bytes = im.width // 8
        header = b"\x1d\x76\x30\x00" + struct.pack(
            "<HH", x_bytes, im.height
        )
        raster = header + im.tobytes()

        # WalkPrint order: density -> init -> raster -> feed.
        # 1D 49 F0 nn is the density command (nn = 20/25/30 for public id >= 200).
        self.send(bytes([0x1D, 0x49, 0xF0, density & 0xFF]))
        time.sleep(pause)
        self.init()
        time.sleep(pause)
        for i in range(0, len(raster), 2048):     # pace large transfers
            self.send(raster[i:i + 2048])
            time.sleep(0.01)
        time.sleep(pause)
        self.feed(feed)


# --------------------------------------------------------------------------- #
# Rendering
# --------------------------------------------------------------------------- #
def text_image(text: str, width: int, font_path: str, size: int) -> "PIL.Image.Image":
    try:
        font = PIL.ImageFont.truetype(font_path, size)
    except OSError:
        font = PIL.ImageFont.load_default()
    # rough canvas, cropped afterwards
    img = PIL.Image.new("RGB", (width, 4000), "white")
    draw = PIL.ImageDraw.Draw(img)
    draw.multiline_text((0, 0), text, fill="black", font=font, spacing=2)
    bbox = PIL.ImageOps.invert(img.convert("L")).getbbox()
    if bbox:
        img = img.crop((0, 0, width, min(4000, bbox[3] + 6)))
    return img


def load_image(path: str) -> "PIL.Image.Image":
    return PIL.Image.open(path)


# --------------------------------------------------------------------------- #
# CLI
# --------------------------------------------------------------------------- #
def main() -> None:
    ap = argparse.ArgumentParser(
        description="YHK/WalkPrint cat thermal printer over Bluetooth RFCOMM."
    )
    ap.add_argument("--mac", help="printer MAC, e.g. 26:00:01:01:E1:9A")
    ap.add_argument("--channel", type=int, default=DEFAULT_CHANNEL)
    ap.add_argument("--width", type=int, default=DEFAULT_WIDTH)
    sub = ap.add_subparsers(dest="cmd", required=True)

    sub.add_parser("scan", help="scan Bluetooth and remember the printer")
    sub.add_parser("info", help="read firmware/status/serial/product")
    sub.add_parser("status", help="read status line")

    p_print = sub.add_parser("print", help="print text, a file, or stdin")
    p_print.add_argument("text", nargs="*", help="text to print (\\n for newlines)")
    p_print.add_argument("--file", action="append", help="image or text file")
    p_print.add_argument("--font", default=DEFAULT_FONT)
    p_print.add_argument("--font-size", type=int, default=16)
    p_print.add_argument("--feed", type=int, default=3, help="blank lines after print")
    p_print.add_argument("--density", type=int, default=25,
                         help="print density: 20/25/30 (public id >= 200)")

    p_feed = sub.add_parser("feed", help="feed blank lines")
    p_feed.add_argument("lines", type=int, nargs="?", default=3)

    p_raw = sub.add_parser("raw", help="send raw hex bytes (advanced)")
    p_raw.add_argument("hex")

    args = ap.parse_args()

    if args.cmd == "scan":
        devices = scan()
        if not devices:
            sys.exit("nothing found")
        for mac, name in devices:
            mark = "*" if NAME_RE.match(name) else " "
            print(f"{mark} {mac}  {name}")
        mac = pick_printer(devices)
        if mac:
            save_config(mac)
            log(f"saved {mac} to {CONFIG_PATH}")
        return

    mac = resolve_mac(args.mac)
    printer = Printer(mac, args.channel)
    try:
        if args.cmd == "info":
            print(f"MAC:      {mac}")
            print(f"Status:   {printer.status()}")
            print(f"Serial:   {printer.serial()}")
            print(f"Product:  {printer.product()}")
        elif args.cmd == "status":
            print(printer.status())
        elif args.cmd == "feed":
            printer.feed(args.lines)
            print(f"fed {args.lines} line(s)")
        elif args.cmd == "raw":
            printer.send(bytes.fromhex(args.hex.replace(" ", "")))
            print("sent")
        elif args.cmd == "print":
            sources: list[object] = []
            for f in args.file or []:
                sources.append(Path(f))
            if args.text:
                sources.append(" ".join(args.text).replace("\\n", "\n"))
            if not sources and not sys.stdin.isatty():
                data = sys.stdin.buffer.read()
                if data:
                    sources.append(data)

            if not sources:
                sys.exit("nothing to print")

            for src in sources:
                if isinstance(src, bytes):
                    try:
                        img = PIL.Image.open(io.BytesIO(src))
                    except PIL.UnidentifiedImageError:
                        img = text_image(src.decode("utf-8", "replace"),
                                         args.width, args.font, args.font_size)
                elif isinstance(src, Path):
                    if not src.exists():
                        sys.exit(f"no such file: {src}")
                    try:
                        img = load_image(str(src))
                    except PIL.UnidentifiedImageError:
                        img = text_image(src.read_text(), args.width,
                                         args.font, args.font_size)
                else:
                    img = text_image(str(src), args.width, args.font, args.font_size)

                printer.print_image(img, width=args.width, feed=args.feed,
                                    density=args.density)
                print("printed")
    finally:
        printer.close()


if __name__ == "__main__":
    main()
