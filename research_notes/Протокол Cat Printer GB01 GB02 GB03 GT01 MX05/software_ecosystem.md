# Software ecosystem for Cat Printer mini thermal printers (GB01/GB02/GB03, GT01, MX05/MX06/MX10)

Research conducted 2026-12-04. Covers GitHub/GitLab/Gitee, package registries (npm, PyPI), firmware/embedded, browser/Web Bluetooth, Home Assistant integrations, and Chinese/Western ecosystems. Note that star counts and "last updated" dates below are those reported by search aggregators at research time; treat them as approximate snapshots.

## Key Question 1: What are the key open-source projects — names, URLs, activity, languages?

### Takeaway
The ecosystem is dominated by two long-running reference implementations — `NaitLee/Cat-Printer` (Python, ~664 stars, the most feature-complete cross-platform toolkit) and `rbaron/catprinter` (Python, ~862 stars, the cleanest minimal CLI/library) — plus `WerWolv/PythonCatPrinter` (~95 stars, the 2021 origin of the reverse-engineering) and a large 2025–2026 wave of Web Bluetooth PWAs/SDKs. Languages span Python (Bleak), TypeScript/JavaScript (Web Bluetooth), Rust (btleplug), Go (TinyGo bluetooth), C/C++ (ESP32/Arduino), C#/.NET, Kotlin/Java (Android), and Dart/Flutter (though Flutter packages found are generic ESC/POS, not cat-protocol).

### Cited Findings
- **WerWolv/PythonCatPrinter** — https://github.com/WerWolv/PythonCatPrinter — "Reverse engineered printer commands for the GB01 Cat Thermal Printer that use the 'iPrint' app"; MIT; 95 stars, 25 forks, 8 commits, last commit 2021-07-24 (dormant but foundational). Its `cat_printer.py` contains the CRC8 table "extracted from APK" and the first published frame builder. — [GitHub](https://github.com/WerWolv/PythonCatPrinter)
- **rbaron/catprinter** — https://github.com/rbaron/catprinter — Python + Bleak CLI/library, MIT, 862 stars, 93 commits, created 2021-08-14, last activity ~2026-05. Reverse engineered from the official Android app; blog write-up: https://rbaron.net/blog/2021/08/15/Reverse-engineering-the-cat-printer-bluetooth-protocol . — [GitHub](https://github.com/rbaron/catprinter), [RelatedRepos snapshot](https://relatedrepos.com/gh/rbaron/catprinter)
- **NaitLee/Cat-Printer** — https://github.com/NaitLee/Cat-Printer — Python (Bleak), GPL-3.0 (some files CC0); 664–668 stars, 207+ commits, created 2021-09-06, last activity ~2026-07. Full stack: Web UI server (`server.py`), CLI (`printer.py`), Android APK (python-for-android), CUPS/IPP support, WASM. Included in IzzyOnDroid F-Droid repo (app id `io.github.naitlee.catprinter`, last F-Droid app update 2023-04-16, v0.6.3.0). — [GitHub](https://github.com/NaitLee/Cat-Printer), [IzzyOnDroid](https://apt.izzysoft.de/fdroid/index/apk/io.github.naitlee.catprinter)
- **NaitLee/kitty-printer** — https://github.com/NaitLee/kitty-printer — TypeScript/Deno/Preact Web Bluetooth app; AGPL-3.0 overall, but `common/cat-protocol.ts` is explicitly CC0 ("No rights reserved to this file"); 97 stars, 33 commits, last activity ~2025-11. Hosted demo: print.unseen-site.fun. — [GitHub](https://github.com/NaitLee/kitty-printer), [cat-protocol.ts source](https://raw.githubusercontent.com/NaitLee/kitty-printer/main/common/cat-protocol.ts)
- **JJJollyjim/catprinter** — https://github.com/JJJollyjim/catprinter — documentation hub (README only, 82 stars, 9 commits, last activity 2022-04). Lists protocol implementations in chronological order: WerWolv/PythonCatPrinter, amber-sixel/PythonCatPrinter, the6p4c/catteprinter (Rust), JJJollyjim/PyCatte (Python, 19 stars, 2021), xssfox/print_server.py (HTTP API + PostScript). Also documents hardware internals and that GT01 carries a JL BP02989-56C4 MCU. — [GitHub](https://github.com/JJJollyjim/catprinter)
- **amber-sixel/gb01print** — https://github.com/amber-sixel/gb01print — Python fork of WerWolv's, 23 stars, last activity 2022-06. — [RelatedRepos snapshot](https://relatedrepos.com/gh/JJJollyjim/catprinter)
- **the6p4c/catteprinter** — https://github.com/the6p4c/catteprinter — Rust library using btleplug; 13 stars, last activity 2025-01; verified on Windows only (Linux broken per JJJollyjim hub because btleplug misses dbus property-change). — [GitHub hub](https://github.com/JJJollyjim/catprinter), [RelatedRepos](https://relatedrepos.com/gh/the6p4c/catteprinter)
- **piger/gattoprint** — https://github.com/piger/gattoprint — Go client using TinyGo's `github.com/go-ble/ble`; MIT; 16 stars, 52 commits, created 2022-07-30, last activity ~2025-12. Tested on Debian 11/Raspberry Pi 4 and macOS Monterey. Install via `go install github.com/piger/gattoprint@latest`. — [GitHub](https://github.com/piger/gattoprint)
- **Dejniel/TiMini-Print** — https://github.com/Dejniel/TiMini-Print — Python desktop GUI + CLI, Apache-2.0, 161 stars, 31 forks, 480 commits, actively maintained; huge model catalog (100+ models incl. GB01/GB02/GB03/GT01/MX05/MX06/MX08/MX09/MX10/MXW01/X6h/TD-11308). "Models printer behavior to match the original apps as closely as possible, down to the packet level." Docs: docs/protocol.md, docs/catalog.md. — [GitHub](https://github.com/Dejniel/TiMini-Print)
- **opuu/cat-printer** — https://github.com/opuu/cat-printer — TypeScript SDK `@opuu/cat-printer` on npm, AGPL-3.0, 27 stars, 14 commits, created 2025-03-24; demo at https://opuu.github.io/cat-printer/. Inspired by NaitLee projects. — [GitHub](https://github.com/opuu/cat-printer), [demo](https://opuu.github.io/cat-printer)
- **s8n/cataclysm** — https://github.com/s8n/cataclysm — Svelte 5 + TypeScript Web Bluetooth PWA, MIT, 35 commits, created 2026-07-23; 13 dithering algorithms, PDF support, MX10 hardware quirks; deployed at cat-acylsm.pages.dev. — [GitHub](https://github.com/s8n/cataclysm)
- **zmras/cat-printer-web** — https://github.com/zmras/cat-printer-web — Vite + React 19 + strict TypeScript PWA, no backend, 22 commits, created 2026-08-02; architecture ADRs under docs/adr/. — [GitHub](https://github.com/zmras/cat-printer-web)
- **aoscarius/meowprinter** — https://github.com/aoscarius/meowprinter — vanilla HTML5/JS (no build step), GPL-3.0, 4 commits, created 2026-04-28; block-based composer + `PROTOCOL.md`. — [GitHub](https://github.com/aoscarius/meowprinter), [PROTOCOL.md](https://raw.githubusercontent.com/aoscarius/meowprinter/master/PROTOCOL.md)
- **elyez-dev/MeowPrinter** — https://github.com/elyez-dev/MeowPrinter — Python (FastAPI) + Preact/Vite web UI + CLI + Android APK via Buildozer; created 2026-04-02, 3 commits; supports PD01, GB01/02/03, GT01/YT01, MX05/06/08. — [GitHub](https://github.com/elyez-dev/MeowPrinter)
- **thiagokokada/MeowPrinter** — https://github.com/thiagokokada/MeowPrinter — native Android (Kotlin/Java, Gradle), GPL-3.0, 156 commits, created 2026-03-12; Android 13+, Compose tab, QR blocks. — [GitHub](https://github.com/thiagokokada/MeowPrinter)
- **cicloid/printable** ("printa-ble") — https://github.com/cicloid/printable — Rust sans-IO core compiled to WASM, macOS CLI + HTTP server + AirPrint bridge + Web Bluetooth app; supports LX-D02/X6/X6h cat family; model detected from advertised name or 0xAF30 service. — [GitHub](https://github.com/cicloid/printable)
- **at-point-of-sale/WebBluetoothReceiptPrinter** — https://github.com/NielsLeenheer/WebBluetoothReceiptPrinter (also indexed under at-point-of-sale) — JS/npm library with explicit "Cat printers" support (GB01, GB02, GB03, GT01, MX05, MX06; MXW01 not supported); renders ESC/POS receipts to raster via @point-of-sale/receipt-printer-renderer. — [GitHub](https://github.com/at-point-of-sale/WebBluetoothReceiptPrinter)
- **PyPI packages**: `bleprinter` 0.2.0 (https://pypi.org/project/bleprinter — text-oriented Python library for cat printers, AGPL-3.0-or-later, Python ≥3.13, released 2025-12-08, depends on bleak + opencv-python); `purrint` 0.1.1 (https://pypi.org/project/purrint — clean-room Python lib+CLI, MIT, Python ≥3.9, released 2026-11-14, 107 recognized models, verified on MX10 V5G hardware, supports MXW01/V5X 4-bit grayscale, built-in simulator). — [bleprinter](https://pypi.org/project/bleprinter), [purrint](https://pypi.org/project/purrint)
- **bitbank2/Thermal_Printer** — https://github.com/bitbank2/Thermal_Printer — C++ Arduino library (Apache-2.0, 87 commits, created 2020-01-07) supporting ESP32, Adafruit nRF52, Arduino Nano BLE 33; supports GOOJPRT PT-210, MTP-3, PeriPage+, and "cat" printers. — [GitHub](https://github.com/bitbank2/Thermal_Printer)
- **TheNitek/CatGFX** — https://github.com/TheNitek/CatGFX — C++ Adafruit_GFX-compatible ESP32 driver, Unlicense, 44 stars, 39 commits; `CatGFX.cpp` hardcodes service `0000AE30-...`, char `0000AE01-...`, and scans names GT01/GB01/GB02/MX09/MX10. — [GitHub](https://github.com/TheNitek/CatGFX), [source](https://raw.githubusercontent.com/TheNitek/CatGFX/master/src/CatGFX.cpp)
- **MaikelChan/CatPrinterBLE** — https://github.com/MaikelChan/CatPrinterBLE — C#/.NET 8 CLI, MIT, 49 stars, 27 commits; **MXW01 only** (different protocol: 1bpp/4bpp grayscale, Bayer/Floyd dithering, battery/temperature telemetry). — [GitHub](https://github.com/MaikelChan/CatPrinterBLE)
- **Mywk/iPrintUtility** — https://github.com/Mywk/iPrintUtility — Windows C#/.NET app (WebView2 + Quill editor), 53 stars, last activity 2026-01; supports GB01 and many clones (GB02/03/04, LY01-03, AI01, GT01, MX10XW001...). — [GitHub](https://github.com/Mywk/iPrintUtility)
- **Flutter/pub.dev**: no cat-protocol-specific package found. `flutter_thermal_printer` (v2.3.0, 143 likes), `thermal_printer_flutter` (v2.1.0), and `flutter_bt_print` (v0.0.2) are all generic ESC/POS plugins, not the 0x51/0x78 proprietary protocol. — [pub.dev flutter_thermal_printer](https://pub.dev/packages/flutter_thermal_printer), [thermal_printer_flutter](https://pub.dev/packages/thermal_printer_flutter)
- **Chinese ecosystem (Gitee)**: direct Gitee hits for the cat-printer protocol are sparse; found generic BLE thermal printing projects such as https://gitee.com/bigmanLau/wx_ble_print_express (WeChat mini-program BLE 汉印/Hanyin printer, 3 stars) and https://gitee.com/7351/wx_ble_print_express — i.e., ESC/POS-oriented, not the GB/MX proprietary protocol. NaitLee's project itself is Chinese-authored and maintains full Chinese (Simplified/Traditional/HK) translations. — [Gitee](https://gitee.com/bigmanLau/wx_ble_print_express)

### Inferences
- The ecosystem is mostly Western-hosted but heavily dependent on Chinese-origin reverse engineering (WerWolv decompiled the iPrint app; NaitLee is Chinese-language-facing).
- 2026 saw a surge of fresh Web Bluetooth implementations (opuu SDK, cataclysm, zmras, aoscarius, MeowPrinter) indicating the protocol is now well understood and being reimplemented with modern tooling.
- Python+Bleak remains the most reliable desktop path; Rust/Go exist but are niche and platform-limited.

### Gaps
- Exact current star counts for every repo (aggregator snapshots may lag).
- No dedicated Flutter/Dart cat-protocol library was found; absence confirmed only for packages surfaced by searches, not exhaustive.
- GitLab had no notable cat-printer implementations surfaced.

## Key Question 2: Which models does each support and how do they detect/select them?

### Takeaway
Detection is almost universally by the BLE **advertised device name** (GB01, GB02, GB03, GT01, YT01, MX05, MX06, MX08, MX09, MX10, MXTP-100, X5/X6h etc.), with model-specific behavior encoded in a small table. NaitLee's `printer_lib/models.py` is the canonical table: all models use 384 px paper width; only GB03 is flagged `is_new_kind` (compressed data capable); MX05/MX06/MX08/MX09/MX10 are flagged `problem_feeding` (broken `0xA1` feed → feed via blank raster rows).

### Cited Findings
- NaitLee `models.py` source (verbatim key lines): `for name in '_ZZ00 GB01 GB02 GB03 GT01 MX05 MX06 MX08 MX09 MX10 MX11 PD01 YT01 SC03h MXTP'.split(' '): Models[name] = Model()`; `for name in 'GB03'.split(' '): Models[name].is_new_kind = True`; `for name in 'MX05 MX06 MX08 MX09 MX10'.split(' '): Models[name].problem_feeding = True`. Also implements `ModelRegistry.get()` fallback to longest matching prefix so `MXTP-01` resolves to `MXTP`. — [models.py](https://raw.githubusercontent.com/NaitLee/Cat-Printer/main/printer_lib/models.py)
- NaitLee README supported list: GB01, GB02, GB03, GT01, YT01, MX05, MX06, MX08, MX10, MXTP; unlisted devices can be tried via Web UI "Settings → Test Unknown Device". DeepWiki adds MX09 and notes all models are 384 px / 57 mm paper. — [README](https://github.com/NaitLee/Cat-Printer), [DeepWiki hardware](https://deepwiki.com/NaitLee/Cat-Printer/1.2-supported-hardware)
- rbaron/catprinter: `-d DEVICE` accepts BLE MAC/UUID **or advertisement name** (e.g. "GT01", "GB02", "GB03"); if omitted, auto-discovers by advertised BLE services. — [README](https://github.com/rbaron/catprinter)
- xome4ok/cat-printer and aayaffe/ThermalPrinterBLE: scan for first BLE device named "GB01", "MX06", or "X6h-0000". — [xome4ok](https://github.com/xome4ok/cat-printer), [aayaffe](https://github.com/aayaffe/ThermalPrinterBLE)
- kitty-printer's `isNewModel()` returns true for `GB03` or names starting with `MX`; `compressOk()` mirrors that (optimistic — treats MX10 as compressed-capable, which cataclysm's hardware testing says is wrong for MX10). — [cat-protocol.ts](https://raw.githubusercontent.com/NaitLee/kitty-printer/main/common/cat-protocol.ts)
- opuu/cat-printer SDK: GB01, GB02, GB03, GT01, YT01, MX05, MX06, MX08, MX10, X5; connects via Web Bluetooth service filter `0xAF38` (44848, `CAT_ADV_SRV`) for discovery and `0xAE30` (44592, `CAT_PRINT_SRV`) for printing; all models use same protocol. — [DeepWiki](https://deepwiki.com/opuu/cat-printer), [getting started](https://deepwiki.com/opuu/cat-printer/2-getting-started)
- ThiagoKokada MeowPrinter: GB01/02/03, GT01, YT01, MX05/06/08/10, C9; "model identifier shown in Bluetooth advertising is usually the useful compatibility clue"; explicitly excludes YHK-xxxx/WalkPrint Classic Bluetooth printers. — [GitHub](https://github.com/thiagokokada/MeowPrinter)
- TiMini-Print catalog: hundreds of names mapped to model keys, with clone groups (e.g. "MX05 and clones: MX06, MXTP-100, CYLOBTPRINTER, EWTTOET-Z0499", "MX10 and clones: AZ-P2108X, MXW009, KP-IM606", "Pocket Printer and clones: ... X6h, X2h, TD-11308, SC03h"). Supports `--list-models`, `--printer-model KEY`, `--bluetooth NAME_OR_ADDRESS`, `--printer-config JSON`. — [README](https://github.com/Dejniel/TiMini-Print)
- cicloid/printa-ble: detects from advertised name (`LX*` vs `X6h-*`/`x6h-*`/`SC05-*`) or by `0xAF30` service for other cat-family units; `--model lx-d02|x6` forces it. — [GitHub](https://github.com/cicloid/printable)
- MXW01 is a distinct, mostly incompatible newer family — MaikelChan/CatPrinterBLE and purrint handle it; cataclysm explicitly warns "Do not confuse MX10 with MXW01". — [MaikelChan](https://github.com/MaikelChan/CatPrinterBLE), [cataclysm research](https://raw.githubusercontent.com/s8n/cataclysm/main/docs/mx10-cat-printer-research.md)
- YHK-C200/Print-M200 is another distinct family using **Classic Bluetooth RFCOMM** (WalkPrint app), not BLE GATT; documented by abhigkar/YHK-Cat-Thermal-Printer and JJJollyjim hardware notes. — [GitHub](https://github.com/abhigkar/YHK-Cat-Thermal-Printer), [Hackster](https://www.hackster.io/abhinav-golwalkar/yhk-cat-thermal-printer-f2b01a)

### Inferences
- The de-facto model-selection API is: scan advertisements → match name prefix against a registry → apply per-model quirks; forcing an explicit model is common for clones.
- GB03 vs MX-family compression capability is the main disputed point; kitty-printer is optimistic, Cat-Printer and cataclysm are conservative (plain `0xA2` rows only).

### Gaps
- No authoritative vendor model list; clone names are community-crowdsourced.
- Exact mapping of MX09/MX11/PD01/SC03h to hardware variants is undocumented.

## Key Question 3: What protocol logic is implemented (init, image conversion, dithering, framing)?

### Takeaway
Across implementations the protocol is stable: GATT service `0xAE30` (write `0xAE01`, notify `0xAE02`), frames `51 78 <CMD> <DIR> <LEN_LO> <LEN_HI> <PAYLOAD> <CRC8(payload)> FF`, CRC-8 poly 0x07, 384-dot (48-byte) raster rows, commands A0/A1/A2/A3/A4/A6/A8/A9/AF/BD/BE/BF, lattice start/end magic, status flags at payload byte 0, and flow control via pause flag or fixed pacing. Differences are in init ordering, feed handling, and dithering algorithms.

### Cited Findings
- **Canonical frame builder** (kitty-printer `cat-protocol.ts`, CC0) — short critical snippet:
```ts
export enum Command { ApplyEnergy=0xbe, GetDeviceState=0xa3, GetDeviceInfo=0xa8,
  UpdateDevice=0xa9, SetDpi=0xa4, Lattice=0xa6, Retract=0xa0, Feed=0xa1,
  Speed=0xbd, Energy=0xaf, Bitmap=0xa2 }
export enum CommandType { Transfer = 0, Response = 1 }
export enum StateFlag { out_of_paper=1<<0, cover=1<<1, overheat=1<<2,
  low_power=1<<3, pause=1<<4, busy=0x80 }

make(command: Command, payload: Uint8Array, type: CommandType = CommandType.Transfer) {
  return new Uint8Array([
    0x51, 0x78, command, type,
    payload.length & 0xff, payload.length >> 8,
    ...payload, crc8(payload), 0xff
  ]);
}
pause  = [0x51,0x78,0xa3,0x01,0x01,0x00,0x10,0x70,0xff];
resume = [0x51,0x78,0xa3,0x01,0x01,0x00,0x00,0x00,0xff];
```
  `prepare()` order: flush → GetDeviceState → prepareCamera (0xBC) → SetDpi(50) → SetSpeed → SetEnergy → ApplyEnergy → UpdateDevice → Lattice start → flush. `finish()`: flush → Lattice end → SetSpeed(8) → Feed → GetDeviceState → flush. `draw()` sends Command.Bitmap rows; MTU 200 bytes with 20 ms flush delay; `notify()` parses state byte at message[6]. — [cat-protocol.ts](https://raw.githubusercontent.com/NaitLee/kitty-printer/main/common/cat-protocol.ts)
- **WerWolv formatMessage** (earliest published, 2021) — comment verbatim: "General message format: Magic number: 2 bytes 0x51, 0x78; Command: 1 byte; 0x00; Data length: 1 byte; 0x00; Data; CRC8 of Data: 1 byte; 0xFF". Commands: RetractPaper=0xA0, FeedPaper=0xA1, DrawBitmap=0xA2, DrawingMode=0xBE, SetEnergy=0xAF, SetQuality=0xA4; characteristic `0000AE01-0000-1000-8000-00805F9B34FB`. Its `_printImage` packs 1bpp LSB shifting into bytes, skips empty lines, sends DrawBitmap then FeedPaper([0,1]) per line, sleeps 0.04 s, final feed [0x05,0x00]. — [cat_printer.py](https://raw.githubusercontent.com/WerWolv/PythonCatPrinter/master/cat_printer.py)
- **rbaron RLE compression** (from blog, the app's second encoding mode): `(color << 7) | run_count` per run; e.g. 37 white pixels → `(1<<7)|37 = 0xA5`. If compressed row > PRINT_WIDTH//8 (48 bytes), fall back to fixed 48-byte bit encoding; CMD `0xBF` compressed vs `0xA2` raw. — [rbaron blog](https://rbaron.net/blog/2021/08/15/Reverse-engineering-the-cat-printer-bluetooth-protocol)
- **cataclysm MX10 research doc** — full command table and sequence; GATT AE30/AE01/AE02/AE03/AE04/AE05/AE10, second service AE3A with AE3B/AE3C; frame identical to above, DIR 0x00 host→printer, 0x01 reply, LEN little-endian, CRC8 poly 0x07 over payload only; lattice start `AA 55 17 38 44 5F 5F 5F 44 38 2C`, end `AA 55 17 00 00 00 00 00 00 00 17`; status bits 0x01 paper-out, 0x02 cover, 0x04 overheat, 0x08 low battery, 0x10 pause/buffer-full, 0x80 busy. Print sequence: subscribe AE02 → GetState(0xA3) → SetQuality(0xA4,0x32) → SetSpeed(0xBD) → SetEnergy(0xAF,u16) → ApplyEnergy(0xBE) → UpdateDevice(0xA9) → Lattice start → N×Bitmap(0xA2,48B) → Lattice end → speed 8 + feed → GetState. Energy range 0x0000–0xFFFF; Cat-Printer defaults 0x4000 images / 0x6000 text; rbaron up to 0xFFFF. — [research doc](https://raw.githubusercontent.com/s8n/cataclysm/main/docs/mx10-cat-printer-research.md)
- **Critical hardware findings in that doc (MX10, 2026 firmware)**: (1) start-of-print light line ~6 mm in — pre-feed blank rows; (2) consecutive prints crash mid-job → per-job reconnect + keep feed inside lattice; residual ~1-in-4 crash correlates with low battery (brownout); (3) **do not send kitty-printer's 0xBC "prepareCamera" frame** — malformed length bytes 0x0201 are honored by this firmware, swallowing ~513 bytes of config + ~8 rows → pale prints; (4) MX10 doesn't reply to GetState mid-job, so ack flow control stalls; fixed pacing 200 B / 20 ms works; (5) 0xBE is drawing mode (0=image, 1=text), not "apply energy"; (6) blank-row feeding works, 0xA1 untested. — [research doc](https://raw.githubusercontent.com/s8n/cataclysm/main/docs/mx10-cat-printer-research.md)
- **aoscarius PROTOCOL.md** independently documents an alternate init ordering: GetDeviceInfo(0xA8) → Init/Handshake(0xBB, [0x01]) → GetState → SetDPI(0xA4,[52]) → lattice start → SetEnergy → SetMode(0xBE) → SetSpeed → rows → speed → feed → lattice end → state. Notes multi-byte params are little-endian; MSB-first bit packing (row[x/8] |= 0x80 >> x%8); 20-byte ATT MTU chunking; CRC8 table-based poly 0x07. Also documents alternate service `49535343-fe7d-4ae5-8fa9-9fafd205e455` / char `49535343-8841-43f4-a8d4-ecbe34729bb3`. — [PROTOCOL.md](https://raw.githubusercontent.com/aoscarius/meowprinter/master/PROTOCOL.md)
- **Imaging/dithering**: rbaron CLI offers mean-threshold, Floyd–Steinberg (default), Atkinson, halftone, none (requires pre-sized 384 px image); `--energy` 0x0000–0xFFFF. Cat-Printer uses PBM pipeline (ImageMagick/Ghostscript for CUPS/IPP). opuu SDK offers none/threshold/Bayer/Floyd–Steinberg/dot dithering. aoscarius offers Atkinson + Floyd–Steinberg with Draft/Normal/Bold/Max density presets. cataclysm offers 13 algorithms (Floyd–Steinberg, Atkinson, Burkes, Sierra, Sierra Lite, Stucki, Jarvis–Judice–Ninke, Bayer 4×4/8×8, clustered-dot halftone, sketch/edges, auto-contrast, threshold). — [rbaron README](https://github.com/rbaron/catprinter), [DeepWiki features](https://deepwiki.com/NaitLee/Cat-Printer/4-features), [opuu README](https://github.com/opuu/cat-printer), [aoscarius](https://github.com/aoscarius/meowprinter), [cataclysm](https://github.com/s8n/cataclysm)
- **Flow control**: Cat-Printer/kitty-printer pause TX while status pause bit (0x10) set, 100 ms poll, 20 ms inter-flush; rbaron/commercial app fixed pacing ~20–25 ms; xome4ok/aayaffe CLI expose `--throttle` (default 0.01 s) and `--packetsize` (default 60 bytes); HA coreinnovations uses 200-byte chunks with write-with-response for proxy reliability. — [cat-protocol.ts](https://raw.githubusercontent.com/NaitLee/kitty-printer/main/common/cat-protocol.ts), [research doc](https://raw.githubusercontent.com/s8n/cataclysm/main/docs/mx10-cat-printer-research.md), [xome4ok](https://github.com/xome4ok/cat-printer), [coreinnovations](https://github.com/taylorcoffelt/hass-coreinnovations)
- **ESP32/CatGFX source** implements its own RLE: `sendLine(..., compressed=true)` builds runs `(color<<7)|run_count`, falls back to raw if runs exceed 48 bytes; raw path byte-reverses via `MIRROR_TABLE`; commands PRINT/PRINT_COMPRESSED/PAPER_FEED with service `0000AE30`. — [CatGFX.cpp](https://raw.githubusercontent.com/TheNitek/CatGFX/master/src/CatGFX.cpp)
- **Adafruit CircuitPython tutorial** (https://learn.adafruit.com/ble-thermal-cat-printer-with-circuitpython/installing-the-code) scans for complete_name == "GB02", requires 384-px 1-bpp PBM/BMP images. — [Adafruit](https://learn.adafruit.com/ble-thermal-cat-printer-with-circuitpython/installing-the-code)

### Inferences
- The 0x51/0x78 protocol is effectively a de-facto standard across GB01–MX13 clones; implementations differ mostly at the margins (init order, compression, pacing).
- MX-family `problem_feeding` workaround (blank raster rows instead of 0xA1) is widely adopted, including by Home Assistant integrations.

### Gaps
- Lattice magic payload internal semantics remain unknown (captured verbatim only).
- 0xA9 "UpdateDevice" and 0xBB "init/handshake" are inconsistently present across implementations; purpose not fully established.
- Conflicting bit-order statements between kitty-printer (drawPbm reverses bits, raw row appears LSB-first) and aoscarius PROTOCOL.md (MSB-first); both produce working prints on different hardware lineages — likely a PBM-vs-canvas representation difference, not a true protocol conflict.

## Key Question 4: CLI tools, browser/Web Bluetooth implementations, and integrations

### Takeaway
Every major paradigm is covered: CLI tools (rbaron, xome4ok/aayaffe, gattoprint, TiMini-Print, purrint, MeowPrinter), Web Bluetooth apps/SDKs (kitty-printer, opuu SDK + demo, cataclysm, zmras, aoscarius, at-point-of-sale), CUPS/IPP + AppleTalk bridging (NaitLee, hamin.se blog), Home Assistant (three separate integrations/add-ons), and ESP32/Arduino firmware (bitbank2, CatGFX, WeMos example).

### Cited Findings
- **CLI**: rbaron `print.py` supports `--img-binarization-algo`, `--device`, `--energy`, `--show-preview`; xome4ok/aayaffe `gb01print.py` adds `--pipe` (named pipe so `cat file > cat_printer` prints), `--assume-text`, light/medium/dark presets, `--throttle`, `--packetsize`; gattoprint is a Go CLI; TiMini-Print GUI+CLI with PDF/text/image and `--serial` export; `purrint` CLI (`purrint scan/info/models`); MeowPrinter CLI (`scan`, `print-image`, `print-text`, `serve`). — [rbaron](https://github.com/rbaron/catprinter), [xome4ok](https://github.com/xome4ok/cat-printer), [aayaffe](https://github.com/aayaffe/ThermalPrinterBLE), [gattoprint](https://github.com/piger/gattoprint), [TiMini](https://github.com/Dejniel/TiMini-Print), [purrint](https://pypi.org/project/purrint/), [MeowPrinter](https://github.com/elyez-dev/MeowPrinter)
- **Browser/Web Bluetooth**: kitty-printer (Deno/Preact), opuu npm SDK `@opuu/cat-printer` with demo page, cataclysm PWA (cat-acylsm.pages.dev), zmras PWA (Vite/React 19), aoscarius vanilla JS composer, at-point-of-sale WebBluetoothReceiptPrinter (ESC/POS renderer for cat printers). All note Chrome/Edge/Opera/Brave work; Safari/Firefox do not; on iOS only Bluefy browser works because WebKit lacks Web Bluetooth. — [kitty-printer](https://github.com/NaitLee/kitty-printer), [opuu](https://github.com/opuu/cat-printer), [cataclysm](https://github.com/s8n/cataclysm), [zmras](https://github.com/zmras/cat-printer-web), [aoscarius](https://github.com/aoscarius/meowprinter), [at-point-of-sale](https://github.com/at-point-of-sale/WebBluetoothReceiptPrinter)
- **CUPS/IPP**: NaitLee server is CUPS/IPP capable; blog http://hamin.se/post/catPrinterWithAppleTalk documents adding `ipp://127.0.0.1:8095/` as Generic PostScript Printer in CUPS, optional suffix for model/MAC, plus Netatalk/papd AppleTalk sharing. — [blog](http://hamin.se/post/catPrinterWithAppleTalk)
- **Home Assistant**: `howard/home-assistant-catprinter` (https://github.com/howard/home-assistant-catprinter; HACS, auto-discovery, `print_image`/`print_text` services, MIT, created 2026-06-16, based on rbaron/catprinter); `eigger/hass-catprinter` (HACS, GB0x/GT01/X5/X6/X7, tested on X6h, announced 2026-09-18); `taylorcoffelt/hass-coreinnovations` (https://github.com/taylorcoffelt/hass-coreinnovations; CTP500/M02 cat printer, 184 commits, ESPHome Bluetooth proxy compatible, 200-byte write-with-response chunks, full protocol notes); `dslytech/ha-timini-print-addon` (wraps TiMini-Print CLI in HTTP server; notes Bleak/BlueZ reliability problems with Cat-Printer on Linux). — [howard](https://github.com/howard/home-assistant-catprinter), [HA community](https://community.home-assistant.io/t/cat-printer-custom-integration/1025545), [coreinnovations](https://github.com/taylorcoffelt/hass-coreinnovations), [add-on](https://github.com/dslytech/ha-timini-print-addon)
- **ESP32/embedded**: bitbank2/Thermal_Printer (C++ Arduino, ESP32/nRF52/Nano BLE 33, auto-detect by name); TheNitek/CatGFX (ESP32 Adafruit_GFX driver, names GT01/GB01/GB02/MX09/MX10); moeux/cat-printer (WeMos D1 mini ESP32 example using Thermal_Printer, requires adding printer ID to `szPrinterIDs[]`); Adafruit CircuitPython tutorial with BLE CatPrinter class. — [bitbank2](https://github.com/bitbank2/Thermal_Printer), [CatGFX](https://github.com/TheNitek/CatGFX), [moeux](https://github.com/moeux/cat-printer), [Adafruit](https://learn.adafruit.com/ble-thermal-cat-printer-with-circuitpython/installing-the-code)
- **Linux-specific derivative**: Caeden01/wb-library-poem-collector-printer-drivers (https://github.com/Caeden01/wb-library-poem-collector-printer-drivers; GPL-3.0, 20 commits, 2024) — Raspberry Pi soldered into GB01–MX10 printer for a library poem collector, built on NaitLee/Cat-Printer. — [GitHub](https://github.com/Caeden01/wb-library-poem-collector-printer-drivers)

### Inferences
- Browser implementations are numerous but fragile across firmware; the most careful ones (cataclysm, zmras) document hardware-verified quirks and pacing rather than blindly trusting earlier code.
- Home Assistant support arrived only in 2026 and is fragmented across three independent integrations, reflecting maturity of the protocol but lack of a single canonical HA component.

### Gaps
- No evidence of a Home Assistant *core* (official) integration as of 2026-12; all found are custom/HACS.
- No ESP32 firmware that acts as a printer emulator/server was found — only clients that drive printers.

## Key Question 5: Notable forks, maintained versions, and current state (2026)

### Takeaway
The 2021-era pioneers (WerWolv, amber-sixel, JJJollyjim/PyCatte, the6p4c/catteprinter) are dormant; maintenance has shifted to NaitLee/Cat-Printer (still active to ~2026-07), rbaron/catprinter (~2026-05), Dejniel/TiMini-Print (very active, 480 commits), and a 2026 cohort of web/mobile/HACS projects. Licenses are predominantly permissive (MIT, Apache-2.0, Unlicense) for libraries and copyleft (GPL-3.0, AGPL-3.0) for applications.

### Cited Findings
- Fork chain: WerWolv/PythonCatPrinter → amber-sixel/gb01print → xome4ok/cat-printer → aayaffe/ThermalPrinterBLE (adds X6h and pipe/text features). — [JJJollyjim hub](https://github.com/JJJollyjim/catprinter), [xome4ok](https://github.com/xome4ok/cat-printer), [aayaffe](https://github.com/aayaffe/ThermalPrinterBLE)
- Cat-Printer lineage: NaitLee/Cat-Printer → Caeden01/wb-library-poem-collector-printer-drivers → elyez-dev/MeowPrinter (explicitly credits Cat-Printer as "original open-source cat printer toolkit"); also a MaddoScientisto fork with native Android support mentioned in the HA add-on README. — [MeowPrinter](https://github.com/elyez-dev/MeowPrinter), [add-on](https://github.com/dslytech/ha-timini-print-addon)
- kitty-printer lineage → opuu/cat-printer SDK (README: "Inspired By NaitLee/Cat-Printer, NaitLee/kitty-printer"); aoscarius/meowprinter credits NaitLee's cat-protocol.ts as key cross-reference. — [opuu](https://github.com/opuu/cat-printer), [aoscarius PROTOCOL.md](https://raw.githubusercontent.com/aoscarius/meowprinter/master/PROTOCOL.md)
- License inventory from sources: MIT (WerWolv, rbaron, amber-sixel, gattoprint, cataclysm, MaikelChan, purrint, howard HA, xome4ok presumably LICENSE file present), GPL-3.0 (NaitLee/Cat-Printer application; aoscarius; thiagokokada; Caeden01), AGPL-3.0 (kitty-printer app, opuu SDK, bleprinter PyPI), CC0 (cat-protocol.ts and parts of Cat-Printer models.py), Apache-2.0 (TiMini-Print, bitbank2), Unlicense (CatGFX). — [respective repo URLs cited above]
- Maintenance dates snapshot: WerWolv 2021, amber-sixel 2022, JJJollyjim hub 2022, the6p4c 2025-01, gattoprint ~2025-12, piger 16 stars, NaitLee Cat-Printer ~2026-07, kitty-printer ~2025-11, rbaron ~2026-05, TiMini-Print highly active 2026, MeowPrinter (elyez) 2026-04, thiagokokada 2026-03, aoscarius 2026-04, opuu last activity ~2025-08 (14 commits), cataclysm 2026-07, zmras 2026-08, HACS integrations 2026. — [RelatedRepos](https://relatedrepos.com/gh/NaitLee/Cat-Printer), [GitHub search results above]

### Inferences
- The canonical protocol reference for new implementations is kitty-printer's CC0 `cat-protocol.ts` (license-friendly) plus NaitLee's model quirk table (battle-tested).
- Recent projects tend to be AI-assisted ("Developed with the assistance of Anthropic Claude" in dslytech add-on; "AI Assisted" on itch.io MeowPrinter listing), with correspondingly variable hardware verification quality; cataclysm and zmras stand out for documented real-hardware validation.

### Gaps
- No precise commit-date chronology beyond aggregator summaries.
- Some repos' LICENSE content wasn't fetched directly (e.g. xome4ok, JJJollyjim/PyCatte); license inferred from GitHub metadata in search results.

## Key Question 6: Comparative table of repositories and their approach

### Takeaway
The table below consolidates language/platform, models, detection, protocol depth, and license for the main implementations.

### Cited Findings
| Repository (URL) | Language / BLE stack | Models | Detection / selection | Protocol logic encoded | License / state |
|---|---|---|---|---|---|
| [WerWolv/PythonCatPrinter](https://github.com/WerWolv/PythonCatPrinter) | Python / Bleak | GB01 | Fixed address; name from adv | CRC8 table from APK, formatMessage, A0/A1/A2/A4/AF/BE, 1bpp rows, 40 ms/line | MIT; 2021 dormant |
| [rbaron/catprinter](https://github.com/rbaron/catprinter) | Python / Bleak | GT01, GB02, GB03 (name examples) | Name or address, else service auto-discovery | A2/AF/A4/BE, RLE (0xBF) vs raw 0xA2, 5 dithering algos, energy 0–0xFFFF | MIT; active to 2026 |
| [NaitLee/Cat-Printer](https://github.com/NaitLee/Cat-Printer) | Python / Bleak + Web UI/Android/CUPS | GB01/02/03, GT01, YT01, MX05/06/08/09/10/11, MXTP, PD01, SC03h | Name-prefix registry (`models.py`), unknown-device test mode | Full command set, CRC8, status flow control, MX feed workaround, GB03 compression flag, lattice | GPL-3.0 (+CC0 parts); active 2026 |
| [NaitLee/kitty-printer](https://github.com/NaitLee/kitty-printer) | TypeScript / Web Bluetooth (Deno+Preact) | GB/MX family (isNewModel = GB03/MX*) | Model string from Web Bluetooth | CC0 `cat-protocol.ts`: frame builder, commands, status flags, pause/resume frames, 200-byte MTU buffering | AGPL-3.0 app / CC0 protocol; 2025 |
| [opuu/cat-printer](https://github.com/opuu/cat-printer) | TypeScript SDK / Web Bluetooth, npm | GB01/02/03, GT01, YT01, MX05/06/08/10, X5 | Service 0xAF38 discovery, 0xAE30 print | makeCommand/write/notification handler, 5 dithering methods, state/speed/energy/feed APIs, queue | AGPL-3.0; 2025 |
| [s8n/cataclysm](https://github.com/s8n/cataclysm) | Svelte 5 + TS PWA / Web Bluetooth | MX10 family (GB01/02, GT01, YT01, MX*) | Name/service; per-job reconnect | 13 dithering algos, PDF, hardware-verified quirks (0xBC trap, 0xBE mode, brownout, pre-feed) | MIT; 2026 |
| [zmras/cat-printer-web](https://github.com/zmras/cat-printer-web) | React 19 + strict TS PWA / Web Bluetooth | MX06/GB01 family | Service detection | Tested driver/image/pacing/transport modules; Floyd–Steinberg; FixedDelay + NotifyAck pacing | (see repo LICENSE); 2026 |
| [aoscarius/meowprinter](https://github.com/aoscarius/meowprinter) | Vanilla HTML/JS / Web Bluetooth | GB01/02/03, MX05/06/08/10 | Name | Own PROTOCOL.md: 0xBB init, LE fix, post-lattice config order, MSB-first packing, 20-byte MTU | GPL-3.0; 2026 |
| [piger/gattoprint](https://github.com/piger/gattoprint) | Go / TinyGo ble | Cat printer generic | Address/name | Go port of protocol | MIT; 2022–2025 |
| [the6p4c/catteprinter](https://github.com/the6p4c/catteprinter) | Rust / btleplug | GB02 | BLE scan | Rust library; Windows only (Linux broken) | (check repo); 2021–2025 |
| [Dejniel/TiMini-Print](https://github.com/Dejniel/TiMini-Print) | Python GUI+CLI | 100+ models incl. all listed | Extensive catalog + clone groups + explicit model/config | Packet-level emulation of original apps; PDF/text/image | Apache-2.0; very active 2026 |
| [elyez-dev/MeowPrinter](https://github.com/elyez-dev/MeowPrinter) | Python FastAPI + Preact + Android | PD01, GB01/02/03, GT01, YT01, MX05/06/08 | `--model` + name | GB03 compressed start, MX feed quirk, Floyd/Bayer/threshold, QR/barcode detection | (see repo); 2026 |
| [thiagokokada/MeowPrinter](https://github.com/thiagokokada/MeowPrinter) | Android (Kotlin/Java, Gradle) | GB01/02/03, GT01, YT01, MX05/06/08/10, C9 | BLE advertising name | ae30/ae01/ae02, Markdown/QR compose, dithering, energy control | GPL-3.0; 2026 |
| [MaikelChan/CatPrinterBLE](https://github.com/MaikelChan/CatPrinterBLE) | C#/.NET 8 CLI | MXW01 **only** (different protocol) | — | 1bpp/4bpp raster, Bayer2–16, Floyd, telemetry | MIT; 2025 |
| [bitbank2/Thermal_Printer](https://github.com/bitbank2/Thermal_Printer) | C++ Arduino (ESP32/nRF52/Nano BLE) | PeriPage+, cat printers, PT-210, MTP-3 | BLE name or auto-detect | Text/barcodes/graphics RAM buffer | Apache-2.0; 2020–2025 |
| [TheNitek/CatGFX](https://github.com/TheNitek/CatGFX) | C++ ESP32 Adafruit_GFX | GT01, GB01, GB02, MX09, MX10 | Hardcoded name list | RLE compressed + raw raster, mirror table | Unlicense; 2021 |
| [howard/home-assistant-catprinter](https://github.com/howard/home-assistant-catprinter) | Python HACS integration | BLE cat printers (rbaron-based) | HA auto-discovery | image/text services, dithering, energy | MIT; 2026 |
| [taylorcoffelt/hass-coreinnovations](https://github.com/taylorcoffelt/hass-coreinnovations) | Python HACS integration | CTP500/M02 (MX family) | HA discovery + ESPHome proxy | Full frame/doc, 48-byte rows, blank-row feed, 200-B write-with-response | (see repo); 2026 |
| [bleprinter (PyPI)](https://pypi.org/project/bleprinter) | Python lib (bleak + opencv) | Generic cat printers | — | Text-oriented rendering → image → wire | AGPL-3.0+; 2025 |
| [purrint (PyPI)](https://pypi.org/project/purrint) | Python lib+CLI (bleak) | 107 models incl. MX10, MX06, GB01, MXW01 | Name probe + protocol probing | 6 dithering algos, telemetry, simulator, asyncio+sync APIs | MIT; 2026 |
| [JJJollyjim/catprinter](https://github.com/JJJollyjim/catprinter) | Docs hub | GB01/02, GT01, YHK-C200 | — | Links implementations, hardware photos, MCU info | (docs); 2022 |

### Inferences
- If choosing a base for new Linux work: `NaitLee/Cat-Printer` (models.py + printer_lib) gives the broadest model coverage; `kitty-printer`'s CC0 cat-protocol.ts is the cleanest portable protocol core; TiMini-Print is the best-maintained broad-catalog Python app.

### Gaps
- Some repos' exact license files not fetched; marked "(see repo)".
- No direct quantitative activity metrics (commit frequency per month) beyond commit counts and last-activity dates.
