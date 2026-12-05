# BLE Protocol of Cat Printer Mini Thermal Printers (GB01, GB02, GB03, GT01, MX05, MX06, MX10 and similar)

Scope note: All findings below concern the proprietary BLE application protocol used by the "cat printer" family. There is **no official vendor protocol documentation**; every detail is reverse-engineered from the iPrint Android app, BLE packet captures, and open-source reimplementations. The single most comprehensive technical reference found is the `meowprint::protocol` Rust crate documentation ([meowprint protocol reference](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)), which itself cites primary captures and drivers. The canonical Python reference implementation is NaitLee's `printer_lib/commander.py` ([source](https://raw.githubusercontent.com/NaitLee/Cat-Printer/master/printer_lib/commander.py)).

## Key Question 1: BLE service UUIDs and characteristic UUIDs (including advertising names)

### Takeaway
The GB01/GB02/GB03/GT01/MX05/MX06/MX10 family uses GATT service `0xAE30` (full UUID `0000ae30-0000-1000-8000-00805f9b34fb`) with a write-without-response characteristic `0xAE01` and a notify characteristic `0xAE02`. Devices advertise a model-name string (e.g. "GT01", "GB02") and often an advertised service UUID `0xAF30` that does not match the GATT service. Some units also expose auxiliary characteristics and a second service `0xAE3A`. The unrelated MXW01 family reuses the same service UUIDs but a completely different wire protocol.

### Cited Findings
- The primary printing service is `0000ae30-0000-1000-8000-00805f9b34fb`; the host sends all commands and raster rows to write-without-response characteristic `0000ae01-0000-1000-8000-00805f9b34fb`; replies/status/flow control arrive on notify characteristic `0000ae02-0000-1000-8000-00805f9b34fb` — [NaitLee discussion #79](https://github.com/NaitLee/Cat-Printer/discussions/79); [NaitLee driver `printer.py`](https://github.com/dropalltables/catprinter/blob/main/PROTOCOL.md); [MeowPrinterEncoder](https://github.com/at-point-of-sale/MeowPrinterEncoder)
- A GT01 BLE capture (lisp3r) found service `0xAE30` with characteristics: `0xAE01` (Write Without Response), `0xAE02` (Notify, CCCD `0x2902`), `0xAE03` (Write Without Response), `0xAE04` (Notify, CCCD `0x2902`), `0xAE05` (Indicate, CCCD `0x2902`), `0xAE10` (Read, Write); plus second service `0xAE3A` with `0xAE3B` (Write Without Response) and `0xAE3C` (Notify, CCCD `0x2902`) — [lisp3r/bluetooth-thermal-printer](https://github.com/lisp3r/bluetooth-thermal-printer); [meowprint protocol reference §BLE transport](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)
- The `AE02` purpose is receiving responses to `A3` (device state) and `A8` (device info); the other characteristics' purposes are unknown — [bitbank2 wiki](https://github.com/bitbank2/Thermal_Printer/wiki/Cat-Rabbit-printer-info)
- WerWolv's original GB01 work identified the same characteristics and noted that the Read/Write characteristic `0000AE10-0000-1000-8000-00805F9B34FB` allowed direct reads/writes but that actual printing used `AE01` — [WerWolv blog](https://werwolv.net/posts/cat_printer/)
- Advertised names observed: "GT01" (rbaron, lisp3r captures), "GB01" (WerWolv, amber-sixel), "GB02", "GB03", "GB05", "MX10", "PD01" — [rbaron blog](https://rbaron.net/blog/2021/08/15/Reverse-engineering-the-cat-printer-bluetooth-protocol); [JJJollyjim hardware list](https://github.com/jjjollyjim/catprinter); [meowprint protocol reference §Printer names](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)
- Some devices advertise service UUID `0xAF30` instead of `0xAE30`; one MX10 advertising payload is `03 03 30 AF 02 01 06`, where `03 03 30 AF` is a complete 16-bit service UUID list containing `AF30` little-endian. The relationship between advertised `AF30` and the discovered GATT layout is unresolved — [meowprint protocol reference §Discovery](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)
- NaitLee explicitly warns not to filter printers by advertised name, and notes the advertised service UUID does not correspond to the real GATT service — [NaitLee discussion #79](https://github.com/NaitLee/Cat-Printer/discussions/79)
- NaitLee's supported model list: GB01, GB02, GB03, GT01, YT01, MX05, MX06, MX08, MX10, MXTP — [NaitLee/Cat-Printer README](https://github.com/NaitLee/Cat-Printer/blob/master/README.md)
- `MeowPrinterEncoder` confirms the same service/write/notify UUID set works on GB01, GB02, GB03, GT01, MX05, MX06 and MX10 — [MeowPrinterEncoder](https://github.com/at-point-of-sale/MeowPrinterEncoder)
- Connection procedure: after connecting, discover services, enable notifications on `AE02` via its CCCD (`0x2902`, write `01 00`), then send commands; pairing/bonding are not required; devices may sleep after idle — [meowprint protocol reference §Connection rules](https://docs.rs/meowprint/latest/meowprint/protocol/index.html); [lisp3r capture](https://github.com/lisp3r/bluetooth-thermal-printer)
- The iPrint app enables notifications on both `AE02` and `AE04`, and indications on `AE05` (CCCD writes `01 00` and `02 00`) before printing — [lisp3r capture](https://github.com/lisp3r/bluetooth-thermal-printer)
- Other related projects use different UUID families unrelated to this cat-printer protocol: `0x18F0`/`0x2AF1`, `0xFF00`/`0xFF02`, and 128-bit `49535343-FE7D-4AE5-8FA9-9FAFD205E455`/`49535343-8841-43F4-A8D4-ECBE34729BB3` (BitBank `Thermal_Printer` library, which also supports `0xAE30`), and LX-D02 uses `0xFFE6` — [Thermal_Printer.cpp](https://github.com/bitbank2/Thermal_Printer/blob/master/src/Thermal_Printer.cpp); [printable PROTOCOL.md](https://github.com/cicloid/printable/blob/main/docs/PROTOCOL.md)
- The MXW01 ("V5X") family uses the same `AE30`/`AE01`/`AE02` UUIDs but adds `0xAE03` as a data channel for raster bytes; it is wire-incompatible with the common family — [dropalltables/catprinter PROTOCOL.md](https://github.com/dropalltables/catprinter/blob/main/PROTOCOL.md); [meowprint protocol reference §MXW01 summary](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)

### Inferences
- The 16-bit UUIDs expand with the standard Bluetooth base UUID `0000xxxx-0000-1000-8000-00805F9B34FB`.
- For a Linux driver, filtering on advertised `0xAF30` OR `0xAE30` service UUIDs plus model-name prefix, then verifying GATT `AE30`/`AE01`/`AE02` after connection, is the most robust discovery strategy; name-only matching is explicitly discouraged.
- `0x18F0`/`0x2AF1` and `0xFF00`/`0xFF02` belong to *other* printer families supported by multi-printer libraries and should not be assumed to apply to GB01/GT01/MX05.

### Gaps
- The function of `AE03`, `AE04`, `AE05`, `AE10`, and the secondary `AE3A` service on common-family devices remains unknown.
- Whether `AF30` advertising correlates with a specific firmware variant is unresolved.

## Key Question 2: Packet/frame format (length fields, command bytes, checksums, sequence numbers)

### Takeaway
The common family uses an 8-byte-header-plus-payload frame: `51 78 CC DD LL LH <payload> CRC FF` — a 2-byte magic (`51 78`), command byte, a direction byte (00 request / 01 response), a little-endian 16-bit payload length, payload, CRC-8 over payload only, and terminator `FF`. There are no sequence numbers or job IDs; ATT Write Command boundaries are independent of frame boundaries (multiple frames can be concatenated in one write, and frames can span writes).

### Cited Findings
- Frame layout: offset 0–1 preamble `51 78`; offset 2 command; offset 3 observed type/direction (usually `00` request, `01` response); offset 4–5 payload length, unsigned little-endian; offset 6..6+N payload; then CRC-8 of payload only; then terminator `FF` — [meowprint protocol reference §Common 51 78 frame](https://docs.rs/meowprint/latest/meowprint/protocol/index.html); [bitbank2 wiki](https://github.com/bitbank2/Thermal_Printer/wiki/Cat-Rabbit-printer-info)
- NaitLee's reference implementation builds frames as `prefix + [0x51, 0x78, cmd, 0x00, payload_size, 0x00] + payload + [crc8(payload), 0xff] + suffix`, rejecting payloads larger than 255 bytes — [commander.py](https://raw.githubusercontent.com/NaitLee/Cat-Printer/master/printer_lib/commander.py)
- WerWolv's independently RE'd format: Magic0 `0x51`, Magic1 `0x78`, CommandID, AlwaysZero0 `0x00`, Data Size (one byte, followed by another `0x00`), Data, DataCRC8, Magic4 `0xFF` — [WerWolv blog](https://werwolv.net/posts/cat_printer/)
- CRC-8 parameters: polynomial `0x07` (generator `0x107`), initial register `0x00`, no input/output reflection, no final XOR, MSB first; only payload bytes are included. Test vectors: `00 → 00`, `01 → 07`, `32 → 9E`, `30 00 → F9`; example frame `51 78 A4 00 01 00 32 9E FF` — [meowprint protocol reference §CRC-8](https://docs.rs/meowprint/latest/meowprint/protocol/index.html); full 256-entry table in [commander.py](https://raw.githubusercontent.com/NaitLee/Cat-Printer/master/printer_lib/commander.py)
- One GT01 ATT Write Command carries two complete frames in a single write: `51 78 A8 00 01 00 00 00 FF 51 78 A3 00 01 00 00 00 FF`; a frame can also span consecutive writes. The receiver must buffer bytes, validate length/terminator/CRC, resynchronise on the next `51 78` after an invalid frame, and retain a trailing `51` — [meowprint protocol reference §Common 51 78 frame](https://docs.rs/meowprint/latest/meowprint/protocol/index.html); [lisp3r capture](https://github.com/lisp3r/bluetooth-thermal-printer)
- There is no job ID, row number, transaction ID, or per-row acknowledgment in the common protocol; the two-byte length field's 65,535-byte maximum must not be treated as a safe payload size — [meowprint protocol reference §Delivery and completion evidence](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)
- On one MX10 variant, a malformed `BC` frame declares 513 payload bytes but supplies one, causing subsequent commands and raster rows to be consumed as payload — [meowprint protocol reference §Common 51 78 frame](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)
- The MXW01 family uses a different frame: `22 21 CC 00 LL LH <payload> CRC FF` (same CRC parameters, frame size = payload length + 8); incoming notification headers can have nonzero byte 3 and the CRC field in notifications is unresolved — [dropalltables/catprinter PROTOCOL.md](https://github.com/dropalltables/catprinter/blob/main/PROTOCOL.md); [meowprint protocol reference §MXW01](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)
- Some GB03/JXM800/LY10/LY11/LP100 firmware prefixes only the *initial* `A3` frame with an extra `0x12` byte: `12 51 78 A3 00 01 00 00 00 FF`; later frames use normal `51 78` — [commander.py `start_printing_new()`](https://raw.githubusercontent.com/NaitLee/Cat-Printer/master/printer_lib/commander.py); [meowprint protocol reference §Protocol families](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)
- Security: CRC-8 is only an error detector; there is no authentication or encryption in the application frames, and raster content is sent in plain form — [meowprint protocol reference §Security properties](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)

### Inferences
- The byte at offset 3 is best treated as a request/response flag; most host commands use `00`, most printer replies use `01`, though the meowprint reference calls it "observed type/direction" rather than a formally specified field.
- A robust parser should not assume one frame per BLE write; stream parsing is required.

### Gaps
- No documented maximum payload length per command beyond NaitLee's self-imposed 255-byte cap.
- The direction byte's exact semantics on extended/V5G firmware are not fully documented.

## Key Question 3: Command opcodes and initialization/handshake sequence

### Takeaway
Commands include `A0` retract, `A1` feed, `A2` raw bitmap row, `A3` state query/start, `A4` quality, `A6` lattice start/end, `A8` device info, `A9` update/start, `AF` energy, `BD` speed, `BE` print mode, `BF` RLE row, `AE` flow control, `BB` device ID. A typical GT01 job begins with setup (`A8`, `A3`, `BB`), then `A3`, `A4`, `A6` start, `AF`, `BE`, `BD`, blank row, per-row `A2`/`BF`, then feed/end sequence. Exact byte sequences are documented below.

### Cited Findings
- Command map (common family), from NaitLee's commander and the meowprint reference — [commander.py](https://raw.githubusercontent.com/NaitLee/Cat-Printer/master/printer_lib/commander.py); [meowprint protocol reference §Common command map](https://docs.rs/meowprint/latest/meowprint/protocol/index.html):
  - `A0` retract paper, payload `u16le` dot rows (direction/units tentative)
  - `A1` feed paper, payload `u16le` dot rows; `30 00` = 48 rows
  - `A2` raw bitmap row, usually 48 bytes (384 dots, LSB-first)
  - `A3` state query / start printing, payload usually `00`
  - `A4` quality/concentration, one byte — two incompatible mappings exist: `31`–`35` (31 worst, 35 best) vs `01`/`03`/`05` (01 darkest, 05 lightest); GB01 app uses `0x33` — [bitbank2 wiki](https://github.com/bitbank2/Thermal_Printer/wiki/Cat-Rabbit-printer-info)
  - `A6` lattice envelope, 11 fixed bytes (start/end forms below)
  - `A8` device info query, payload `00`
  - `A9` update/start command, payload `00` (tentative)
  - `AE` status/flow control, flag byte
  - `AF` thermal energy, `u16le` (little-endian), range `0000`–`FFFF`
  - `BB` probable device ID, payload `01` on GT01
  - `BD` motor/print speed, one byte divisor (smaller = faster); values below 4 stopped feeding on one unit
  - `BE` print mode: `00` image, `01` text, `02` tattoo, `03` label; optional second byte for grayscale (Gray8=00, Gray16=01) on extended firmware
  - `BF` RLE bitmap row
  - Extended: `BA` battery query (tentative), `D3` temperature query, `CE` 1-bpp LZO raster, `CF` 4-bpp LZO raster, `F2` V5G density `01 <density 1–200>`; meanings of `A5`, `BC`, `D2` unverified
- Exact lattice frames (CRC included) — [meowprint protocol reference §A6 lattice frames](https://docs.rs/meowprint/latest/meowprint/protocol/index.html); [commander.py](https://raw.githubusercontent.com/NaitLee/Cat-Printer/master/printer_lib/commander.py):
  - lattice start: `51 78 A6 00 0B 00 AA 55 17 38 44 5F 5F 5F 44 38 2C A1 FF`
  - lattice end: `51 78 A6 00 0B 00 AA 55 17 00 00 00 00 00 00 00 17 11 FF`
- Note on "0xAA 0x55": `AA 55 17` is the prefix of the A6 lattice payload, **not** a printer status frame. It appears inside the A6 command payload — [meowprint protocol reference §A6 lattice frames](https://docs.rs/meowprint/latest/meowprint/protocol/index.html); [bitbank2 wiki](https://github.com/bitbank2/Thermal_Printer/wiki/Cat-Rabbit-printer-info)
- GT01 setup/handshake observed in iPrint capture (lisp3r): after enabling notifications and negotiating MTU 123, the app writes `5178a80001000000ff5178a30001000000ff` (A8 + A3 in one write) then `5178bb0001000107ff` (BB) to `AE01`, then begins image transmission — [lisp3r capture](https://github.com/lisp3r/bluetooth-thermal-printer)
- Complete GT01-style job with valid CRCs (one firmware variant) — [meowprint protocol reference §Complete GT01-style job](https://docs.rs/meowprint/latest/meowprint/protocol/index.html); [lisp3r capture](https://github.com/lisp3r/bluetooth-thermal-printer):
  - `51 78 A3 00 01 00 00 00 FF` (A3 state query)
  - `51 78 A4 00 01 00 33 99 FF` (A4 quality 3)
  - `51 78 A6 00 0B 00 AA 55 17 38 44 5F 5F 5F 44 38 2C A1 FF` (lattice start)
  - `51 78 AF 00 02 00 E0 2E 89 FF` (energy 12000 = 0x2EE0, little-endian)
  - `51 78 BE 00 01 00 00 00 FF` (image mode)
  - `51 78 BD 00 01 00 1E 5A FF` (print speed 30)
  - `51 78 BF 00 04 00 7F 7F 7F 03 A8 FF` (blank leading row)
  - N rows: `51 78 A2 00 30 00 <48 bytes> <CRC> FF`
  - `51 78 BF 00 04 00 7F 7F 7F 03 A8 FF` (blank trailing row)
  - `51 78 BD 00 01 00 19 4F FF` (feed speed 25)
  - `51 78 A1 00 02 00 30 00 F9 FF` (feed 48 rows), twice
  - `51 78 BD 00 01 00 19 4F FF`
  - `51 78 A6 00 0B 00 AA 55 17 00 00 00 00 00 00 00 17 11 FF` (lattice end)
  - `51 78 A3 00 01 00 00 00 FF` (final state query)
- The X6h reverse-engineering article independently documents the same command structure and step-by-step job: quality `51 78 A4 00 01 00 33 99 FF`, energy `51 78 AF 00 02 00 <lo> <hi> FF`, print type `51 78 BE 00 01 00 <00|01|03> FF`, speed `51 78 BD 00 01 00 FF`, per-row `A2`/`BF`, feed `51 78 BD 00 01 00 19 4F FF`, paper `51 78 A1 00 02 00 30 00 F9 FF` — [X6h article (search result)](https://tildeforge.dev/gigog27/thermal-printer/src/branch/main/ARTICLE.md)
- Reference energy values: GT01 image job 12000; common image configurations 5000/7500/10000/12000; text 8000/10000; light/normal/dark presets `0x2000`/`0x4000`/`0x6000`; default on one variant ~`0x3000`; maximum encodable `FFFF`. No universally safe range; do not sweep values on unknown hardware — [meowprint protocol reference §Energy and speed](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)
- V5G reference order: optional `F2` density, `A3`, `A4`, `A6` start, `AF`, `BE`, `BD 0A`, rows (`A2` or `CF` grayscale bands), `BD 19`, `A1`, `A6` end, `A3`, `A3` — [meowprint protocol reference §V5G reference sequence](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)
- MXW01 ("V5X") job: optional `A2` intensity (`0x5D` reference), `A1` status query, `A9` start with payload `<line_count u16le> 30 00`, wait for acknowledgment (first payload byte 0 = accepted), stream raster to `AE03`, `AD` flush, wait for `AA` completion — [dropalltables/catprinter PROTOCOL.md](https://github.com/dropalltables/catprinter/blob/main/PROTOCOL.md); [meowprint protocol reference §MXW01 summary](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)

### Inferences
- The "handshake" is not a cryptographic or pairing exchange: it is a sequence of A8/A3/BB configuration/state commands plus CCCD notification subscription. Many drivers simply send A3/A4/AF/BE/BD/A6 start before rows.
- Blank rows at job boundaries are used to move startup artifacts outside the printed area; the required count is model-dependent.
- Two end orders exist: (A) feed inside the lattice session (GT01), and (B) close lattice first, then `BD 08`, `A1`, `A3`.

### Gaps
- Complete schemas for `A3` and `A9` replies and the `A8` device-info reply beyond observed examples.
- Full payload formats for `BA`, `BB`, `B2`, `B3` on extended firmware.

## Key Question 4: Notification/ack responses from the printer (status frames, battery/paper/temperature)

### Takeaway
The common family's notify channel (`AE02`) carries framed responses with the same `51 78 ... FF` structure and direction byte `01`. Device state comes from an `A3` response whose first payload byte is a bitmask (paper, cover, overheat, low battery, busy). Flow control uses `AE` frames: `51 78 AE 01 01 00 10 70 FF` (pause/buffer full) and `51 78 AE 01 01 00 00 00 FF` (resume/ready). `A8` responses contain a device-info string. The `AA 55` bytes are part of the A6 lattice command, not status. Battery/temperature/status byte layouts are better documented for the MXW01 family.

### Cited Findings
- Pause/resume notifications — [meowprint protocol reference §Status and flow control](https://docs.rs/meowprint/latest/meowprint/protocol/index.html); [MeowPrinterEncoder](https://github.com/at-point-of-sale/MeowPrinterEncoder); [commander.py](https://raw.githubusercontent.com/NaitLee/Cat-Printer/master/printer_lib/commander.py):
  - pause: `51 78 AE 01 01 00 10 70 FF`
  - resume: `51 78 AE 01 01 00 00 00 FF`
  - Stop writes after pause; resume means buffer has room, not necessarily physical completion.
- `AE` status flag bit meanings (tentative, model-dependent) — [meowprint protocol reference §Status and flow control](https://docs.rs/meowprint/latest/meowprint/protocol/index.html): bit 0 `01` out of paper; bit 1 `02` cover open; bit 2 `04` overheat; bit 3 `08` low power; bit 4 `10` pause/buffer full; bit 7 `80` busy. Flags can combine; validate full frame before interpreting; do not compare whole notification to one fixed byte string.
- `A3` (device state) response examples from bitbank2 wiki, with payload byte 0 a bitmask (`01` paper sensor/paper out or door open, `02` cover, `04` head hot, `08` low battery, `80` busy) — [bitbank2 wiki](https://github.com/bitbank2/Thermal_Printer/wiki/Cat-Rabbit-printer-info):
  - `51 78 A3 01 03 00 00 11 25 B9 FF` — normal, powered on
  - `51 78 A3 01 03 00 00 10 25 AC FF` — normal after error
  - `51 78 A3 01 03 00 01 1B 25 50 FF` — paper door open / no paper
  - Response length is 1–3 payload bytes; bytes 2 and 3 are unknown.
- An ESP32 implementation parses `A3` notifications as `notif_data[0]==0x51, [1]==0x78, [2]==0xa3`, with `notif_data[6]` nonzero meaning "paper empty" — [renzenicolai/catprinter-test main.c](https://github.com/renzenicolai/catprinter-test/blob/main/main/main.c)
- `A8` (device info) response example, containing ASCII firmware string "1.1.2" — [bitbank2 wiki](https://github.com/bitbank2/Thermal_Printer/wiki/Cat-Rabbit-printer-info):
  - `51 78 A8 01 10 00 23 00 03 31 2E 31 2E 32 00 00 00 00 00 00 00 00 A3 FF`
  - A PD01 reply similarly contains a version string such as `1.0.11` — [meowprint protocol reference §Common command map](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)
- Completion evidence for the common family is weak: no per-row ACK, no job ID, no universal cancel; a zero `AE` frame after the end sequence is ambiguous (also means resume); timed wait is the only other option. MXW01 has an explicit `AA` print-complete notification after `AD` flush — [meowprint protocol reference §Delivery and completion evidence](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)
- MXW01 status layout (tentative): `A1` status response payload offsets 6 = state (0 standby), 9 = battery, 10 = temperature, 12 = overall flag (0 OK), 13 = error code if flag nonzero (1 or 9 no paper, 4 overheat, 8 low battery); incoming header byte 3 can be nonzero; CRC presence in notifications unresolved — [dropalltables/catprinter PROTOCOL.md](https://github.com/dropalltables/catprinter/blob/main/PROTOCOL.md); [meowprint protocol reference §MXW01](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)
- MXW01 command/reply table: `A1` status query/reply, `A2` intensity, `A9` start print (first payload byte 0 = accepted), `AD` flush, `AA` print complete, `AB` battery query/reply, `B1` version, `B0` printer type, `A7` count query, `AC` cancel (tentative) — [dropalltables/catprinter PROTOCOL.md](https://github.com/dropalltables/catprinter/blob/main/PROTOCOL.md)
- `MaikelChan/CatPrinterBLE` (MXW01) exposes CLI commands for printer status (battery level, paper, temperature, state: standby/printing/feeding/ejecting/no paper/overheated/low battery) and battery level — [PacoChan article](https://pacochan.net/software/cat-printer-ble/); [MaikelChan/CatPrinterBLE](https://github.com/MaikelChan/CatPrinterBLE/)
- Early implementations note that sending data too fast jams the printer until restart; the official app implements flow control — [WerWolv blog](https://werwolv.net/posts/cat_printer/)

### Inferences
- The `A3` `03 00` length in the bitbank examples means 3 payload bytes: e.g. `00 11 25`, `00 10 25`, `01 1B 25`; the second and third bytes may be battery/temperature-like values but are explicitly documented as unknown.
- The `AE` flag bitmask and `A3` bitmask overlap conceptually (paper/cover/overheat/battery/busy) but are separate message types; do not conflate them.

### Gaps
- No authoritative decoding of `A3` payload bytes 1 and 2 (possible battery/temperature) for the common family.
- No reliable completion notification for the common family; exact timing after end sequence is device-dependent.
- The user's hypothesis of "`0xAA 0x55` status frames" appears to be a misattribution: documented `AA 55 17` sequences are A6 lattice payloads sent host-to-printer, not status notifications.

## Key Question 5: MTU/packet-size constraints and chunking rules

### Takeaway
Default ATT MTU is 23 (20 value bytes per Write Command); iPrint negotiates MTU 123 and writes 120-byte chunks in one GT01 capture. Reference chunk sizes/delays are model-specific (GB01: 63 bytes/6 ms; GB02/GB03: 83 bytes/6 ms; GT01: 123 bytes/4 ms; MX10: 63 bytes/6 ms), while the reference driver uses 200-byte writes. Honoring `AE` pause/resume notifications and pacing writes is essential to avoid printer jams.

### Cited Findings
- ATT Write Command carries at most `ATT_MTU - 3` value bytes; default MTU 23 leaves 20 bytes — [meowprint protocol reference §Transfer size and pacing](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)
- Reference transfer values — [meowprint protocol reference §Transfer size and pacing](https://docs.rs/meowprint/latest/meowprint/protocol/index.html) (citing TiMini profiles):
  - GB01: 63-byte chunks, 6 ms delay
  - GB02, GB03: 83-byte chunks, 6 ms delay
  - GB05: 12-byte chunks, 6 ms delay
  - GT01: 123-byte chunks, 4 ms delay
  - MX10, YT01, PD01, MXTP: 63-byte chunks, 6 ms delay
  - Across configs 20–512 bytes and 2–30 ms; most common 180 bytes/4 ms
- lisp3r's GT01 capture: iPrint exchanges MTU request to 123, writes two frames in one 30-byte ATT Write Command, then streams 132-byte ATT write packets; writes are 120-byte chunks — [lisp3r capture](https://github.com/lisp3r/bluetooth-thermal-printer)
- `rbaron/catprinter` example run reports "MTU: 104" and sends 2353 bytes in chunks of 101 bytes — [rbaron/catprinter README](https://github.com/rbaron/catprinter/)
- NaitLee's driver sets `mtu = 200`; `MeowPrinterEncoder` notes the reference implementation writes at most 200 bytes per write and sleeps between writes — [NaitLee `printer.py`](https://github.com/dropalltables/catprinter/blob/main/PROTOCOL.md); [MeowPrinterEncoder](https://github.com/at-point-of-sale/MeowPrinterEncoder)
- One MX10 variant accepts 200-byte writes with 20 ms delay (also documented 25 ms default) — [meowprint protocol reference §Transfer size and pacing](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)
- Without usable flow control, 10–25 ms between small writes is a reference starting delay, not a universal value; never assume the Bluetooth stack splits oversized writes — [meowprint protocol reference §Transfer size and pacing](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)
- Reference wait times: scan 4–10 s, connect 5–10 s, pause/full 15 s, overheat 60 s, completion signal 30 s, timed wait 3 s — [meowprint protocol reference §Reference wait times](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)
- CAUTION: On one MX10 variant, low battery correlates with resets during dense print jobs; on one unit `BD` values below 4 stop paper movement — [meowprint protocol reference §Energy and speed](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)

### Inferences
- A safe portable strategy: negotiate the highest MTU available, but chunk writes to ≤ min(ATT_MTU−3, model-specific reference size), insert the model's delay, and honor `AE` pause frames by blocking until resume.
- Padding raster data to 90 rows (4320 bytes) is documented for MXW01, not the common family.

### Gaps
- Exact printer buffer size and maximum rows per job are not documented.
- Flow control behavior on firmware that does not send `AE` notifications is unknown.

## Key Question 6: Differences between model families and known quirks

### Takeaway
The family splits into several variants: common/Tiny `51 78` (GB01–GB05, GT01), Tiny with prefixed `12` start (some GB03, JXM800, LY10/LY11/LP100), extended 51 78/V5G (some MX, YT, PD01), and MXW01/V5X (`22 21` control + `AE03` raster). Model names and GATT UUIDs do not guarantee compatibility; behavior differences include energy/speed handling, RLE vs raw row support, feed counts, and blank-row requirements.

### Cited Findings
- Protocol families table (preamble, data path, examples) — [meowprint protocol reference §Protocol families](https://docs.rs/meowprint/latest/meowprint/protocol/index.html):
  - Common/Tiny: `51 78`, commands and rows on `AE01`, GB01–GB05, GT01, some PD01/MX
  - Tiny with prefixed start: `12 51 78` for initial `A3`, GB03, JXM800, LY10, LY11, LP100
  - Extended 51 78 / V5G: `51 78` on `AE01`, some MX, YT, PD01
  - MXW01 / V5X: `22 21` control on `AE01`, raster on `AE03`
  - Other families: ESC/POS, TSPL, Bluetooth Classic, etc.
- Per-model summary — [meowprint protocol reference §Printer names and variants](https://docs.rs/meowprint/latest/meowprint/protocol/index.html):
  - GB01: common `51 78`, raw `A2`; energy and pacing vary by unit
  - GB02: common `51 78`, raw `A2`; feed and energy controls can have no effect
  - GB03: Tiny, raw `A2` or RLE; initial `12` prefix requirement uncertain
  - GB05: Tiny RLE; hardware compatibility unconfirmed
  - GT01: common, raw `A2` and RLE; job example applies to one firmware
  - MX05, MX06, MX08–MX11: basic `51 78`, V5G, or V5X depending on unit
  - YT01: basic/V5G/V5X; MAC suffix `59` tentative V5X indicator
  - PD01: basic/V5G/V5X; firmware variants use different job formats
  - X6h/X6H: Tiny RLE or extended with CE/CF LZO; extended behavior confirmed for one unit only
  - MXW01: incompatible `22 21` + `AE03` raster
- GB02 quirks documented via issues: feed and energy commands can have no effect on some units, so blank-row feeding may be needed — [GB02 compatibility issue](https://github.com/NaitLee/Cat-Printer/issues) (as cited by [meowprint sources](https://docs.rs/meowprint/latest/meowprint/protocol/index.html))
- MX05/MX06/MX08/MX09/MX10: 128 blank rows may be an alternative feed method; on one MX10 variant blank-row feeding works but `A1` behavior is unconfirmed; low battery correlates with resets during dense jobs — [meowprint protocol reference §Print job](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)
- `A4` has two incompatible mappings (`31`–`35` vs `01`/`03`/`05`), so GB01's `33` is out of range for the other mapping — [meowprint protocol reference §A4 has two incompatible mappings](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)
- Some extended X6h firmware prints without A6 lattice frames; CE/CF carry MiniLZO-compressed scanlines (payload: raw length u16le, compressed length u16le, MiniLZO bytes); V5G groups CF data into 20-row LZO bands — [meowprint protocol reference §LZO and grayscale extensions](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)
- Raster encoding quirks: A2 row is 48 bytes with leftmost dot = bit 0 (LSB-first); if source bitmaps use MSB-first, reverse bits per byte with a 256-entry table. If 1 means white, invert. BF RLE: bit 7 color (1 black), bits 0–6 run length 1–127; a blank 384-dot row encodes as `7F 7F 7F 03`; per-row choose A2 when RLE payload exceeds 48 bytes — [commander.py `reverse_bits`](https://raw.githubusercontent.com/NaitLee/Cat-Printer/master/printer_lib/commander.py); [meowprint protocol reference §Raster image format](https://docs.rs/meowprint/latest/meowprint/protocol/index.html); [rbaron blog](https://rbaron.net/blog/2021/08/15/Reverse-engineering-the-cat-printer-bluetooth-protocol)
- No fonts or barcodes: all text/barcodes must be rasterized; printable width 384 dots (~48 mm at ~8 dots/mm) — [MeowPrinterEncoder](https://github.com/at-point-of-sale/MeowPrinterEncoder); [meowprint protocol reference §Raster image format](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)
- Hardware: GB01/GB02/GT01 teardowns show a Jieli (Zhuhai JieLi) MCU with integrated BLE (GT01 marking JL BP02989-56C4); YHK-C200 uses GD32F303 + BARROT module and enumerates as USB HID — [JJJollyjim hardware notes](https://github.com/jjjollyjim/catprinter); [bitbank2 wiki](https://github.com/bitbank2/Thermal_Printer/wiki/Cat-Rabbit-printer-info)
- No capability-negotiation command is documented; a matching name or service UUID does not prove compatibility; name matching can be case-sensitive (X6h vs X6H) — [meowprint protocol reference §Identification limits](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)

### Inferences
- For a Linux driver targeting GB01/GB02/GB03/GT01/MX05, implement the common `51 78` family first, with a config table for chunk size/delay, energy, speed, feed count, RLE support, and optional `12`-prefixed start. Detect MXW01 by its `22 21` frames/`AE03` channel and treat it as a separate protocol implementation.
- Because no in-band completion ACK exists for the common family, drivers should keep the connection open for a bounded post-print wait and treat a zero `AE` frame as weak evidence only.

### Gaps
- Real compatibility matrix across individual units/firmware revisions is incomplete; identical model names can contain incompatible electronics.
- Exact scope of the `AF30` advertising difference, `AE3A` service purpose, and the `12` prefix requirement remain unresolved.
