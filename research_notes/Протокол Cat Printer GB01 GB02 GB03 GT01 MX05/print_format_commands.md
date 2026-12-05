# Print Data Format and Command Set of Cat Printer Mini Thermal Printers (GB01/GB02/GB03, GT01, MX05/MX06/MX10)

## Key Question 1: What is the raster image format sent to the printer? (1-bit, width in bytes, ESC/POS vs proprietary)

### Takeaway
These printers use a **proprietary 0x51 0x78 BLE frame protocol**, not ESC/POS. The print head is **384 dots** wide (~48 mm at ~8 dots/mm); each raw raster row is **48 bytes**, 1 bit per dot, with the **leftmost pixel = least-significant bit (bit 0)** of each byte, and **1 = burn (black), 0 = no burn**. A raw row frame is `51 78 A2 00 30 00 <48 bytes> <CRC8> FF`. Text is not supported natively — everything (text, barcodes, graphics) must be rasterized. Some newer firmware (MXW01/V5X, PD01 with ESC/POS firmware) uses a different protocol; ESC/POS `GS v 0` raster uses MSB-first instead.

### Cited Findings
- Packet format is `51 78 COMMAND DIRECTION LEN_LO LEN_HI [PAYLOAD] CRC8 FF`; little-endian; "1-bit pixels are stored in reverse order (less significant bit first)". [KapitanOczywisty protocol](https://github.com/KapitanOczywisty/Cat-Printer-Protocol/blob/main/README.MD)
- "Less significant bit is printed on left hand side (bit values 01234567)"; `0xA2 Draw Bitmap - Line to draw. 0 bit -> don't draw pixel, 1 bit -> draw pixel`; `0x51 0x78` STX, `0xFF` ETX. [BitBank wiki](https://github.com/bitbank2/Thermal_Printer/wiki/Cat-Rabbit-printer-info)
- "Most printers in this family use a 384-dot head. At about 8 dots/mm, the printable width is about 48 mm. No command for text or barcode data is documented for this family. Text, barcodes, and graphics use raster rows." [meowprint protocol reference](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)
- Raw rows (A2): "Each 384-pixel row becomes 48 bytes. Pixels run from left to right. The leftmost pixel in each group maps to bit 0. Pixel 0 maps to bit 0, through pixel 7 at bit 7. A set bit prints black. A full row frame is `51 78 A2 00 30 00 <48 bytes> <CRC> FF`. No width, height, row number, or job number is present." [meowprint](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)
- `PRINT_WIDTH = 384`; `byte_encode` sets `1 << bit_index` for each pixel in groups of 8, and `run_length_encode` produces compressed rows; chunk fallback when RLE >= 48 bytes. [rbaron/catprinter cmds.py](https://raw.githubusercontent.com/rbaron/catprinter/main/catprinter/cmds.py)
- NaitLee `draw_bitmap()` applies `reverse_bits` to each byte before sending `0xA2`, confirming host-side bit reversal is needed for conventional MSB-first bitmaps. [NaitLee commander.py](https://raw.githubusercontent.com/NaitLee/Cat-Printer/main/printer_lib/commander.py)
- Models with 384-dot/48-byte rows: GB01, GB02, GB03, GT01, YT01, MX05, MX06, MX08–MX11, PD01, SC03h, MXTP; protocol families listed as common 51 78 / Tiny / V5G / V5X. [meowprint](https://docs.rs/meowprint/latest/meowprint/protocol/index.html); [NaitLee models.py](https://raw.githubusercontent.com/NaitLee/Cat-Printer/main/printer_lib/models.py)
- The `@point-of-sale/meow-printer-encoder` summary confirms: "A print job is: ... A2 | 48 bytes | one bitmap row of 384 dots" and "the leftmost dot is the least significant bit of a byte, the opposite of the image format, so every byte is reversed with a 256 entry table before it is sent". [socket.dev package page](https://socket.dev/npm/package/@point-of-sale/meow-printer-encoder)
- Contrast: A different printer (PD01 with ESC/POS firmware, YHK-A133, H1.0/V1.01) uses `1D 76 30 00` (GS v 0) with x=48, y=rows, MSB = leftmost, 1=black, and `0A` line feed — distinct from the common cat-printer protocol. [dasistdaniel PROTOCOL.md](https://github.com/dasistdaniel/CatPrinter/blob/main/docs/PROTOCOL.md)
- The LX-D02 and X6/X6h are also distinct protocols; "cat-printer software cannot drive an LX-D02". [cicloid/printable PROTOCOL.md](https://github.com/cicloid/printable/blob/main/docs/PROTOCOL.md)

### Inferences
- If implementing from a typical image library producing MSB-first 1-bpp rows, a byte-reversal table (NaitLee `reverse_bits`) is mandatory before `A2`. An alternative is to pack pixels LSB-first from the start (rbaron `byte_encode`).
- The 384 dot / 48 byte row is consistent across all listed models in the common family, but exact paper travel and usable print width depend on firmware/model.

### Gaps
- Whether any GB01/GB02 firmware variant uses a different dot width (KISS/other 384 configurations are consistent; no evidence of other widths for these models).
- Exact mapping between "quality" byte and physical DPI; both 200 DPI and ~203 DPI are reported but the head has 384 dots regardless.

## Key Question 2: Are images sent row-by-row with a header per row? Exact command bytes (0xAA 0x55 0x33 / 0xAA 0x55 0x44 etc.)

### Takeaway
Yes — each image row is its own `51 78 A2 00 30 00` frame (48-byte payload), or `51 78 BF ...` for RLE rows. There is no per-row header inside the payload beyond the frame itself. The `0xAA 0x55 ...` sequences are **not** row headers: they are the 11-byte payload of the `A6` "lattice" start/end envelope commands (`AA 55 17 38 44 5F 5F 5F 44 38 2C` at start, `AA 55 17 00 00 00 00 00 00 00 17` at end). The user's example `0xAA 0x55 0x33`/`0xAA 55 0x44` is not found in verified sources; `0x33` appears as the payload of the A4 quality command, and `0x44` is byte 4 of the A6 start lattice payload.

### Cited Findings
- Frame layout: `51 78 CC DD LL LH [payload] CRC FF`, direction `00` = host→printer, `01` = printer→host. Every command has at least one payload byte. Long packets can be split across BLE writes; max packet length observed 4104 bytes. [KapitanOczywisty](https://github.com/KapitanOczywisty/Cat-Printer-Protocol/blob/main/README.MD)
- "One write can contain multiple frames. A frame can also span consecutive writes. For example, one GT01 ATT Write Command carries `51 78 A8 00 01 00 00 00 FF 51 78 A3 00 01 00 00 00 FF`, which is two complete frames in one operation." [meowprint](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)
- A6 lattice frames are 11 fixed payload bytes: start `51 78 A6 00 0B 00 AA 55 17 38 44 5F 5F 5F 44 38 2C A1 FF`; end `51 78 A6 00 0B 00 AA 55 17 00 00 00 00 00 00 00 17 11 FF`. Their internal structure is unknown; preserve unchanged. [meowprint](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)
- Same constants in NaitLee source: `0xaa,0x55,0x17,0x38,0x44,0x5f,0x5f,0x5f,0x44,0x38,0x2c` (start lattice) and `0xaa,0x55,0x17,0x00,...,0x17` (end lattice). [NaitLee commander.py](https://raw.githubusercontent.com/NaitLee/Cat-Printer/main/printer_lib/commander.py)
- A4 quality payload: `0x31`–`0x35` (31 worst, 35 best), "for GB01 printer always 0x33"; another mapping is concentration `01` darkest / `03` / `05` lightest — two incompatible mappings exist. [BitBank wiki](https://github.com/bitbank2/Thermal_Printer/wiki/Cat-Rabbit-printer-info); [meowprint](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)
- rbaron constants verbatim: `CMD_GET_DEV_STATE = 51 78 -93(0xA3) 00 01 00 00 00 FF`; `CMD_SET_QUALITY_200_DPI = 51 78 0xA4 00 01 00 32(50) 0x9E FF` (note: NaitLee/meowprint use 0x32/50 for 200 DPI, while BitBank/GT01 capture use 0x33); `CMD_LATTICE_START = 51 78 0xA6 00 0B 00 AA 55 17 38 44 5F 5F 5F 44 38 2C A1 FF`; `CMD_SET_PAPER = 51 78 0xA1 00 02 00 30 00 F9 FF`; `CMD_PRINT_IMG = 51 78 0xBE 00 01 00 00 00 FF`; `CMD_PRINT_TEXT = 51 78 0xBE 00 01 00 01 07 FF`. [rbaron cmds.py](https://raw.githubusercontent.com/rbaron/catprinter/main/catprinter/cmds.py)
- NaitLee `make_command()` builds `51 78 <cmd> 00 <len_lo> <len_hi> <payload> <crc8(payload)> FF`, with max payload 255 bytes. [NaitLee commander.py](https://raw.githubusercontent.com/NaitLee/Cat-Printer/main/printer_lib/commander.py)
- CRC-8: polynomial x^8+x^2+x+1 (0x107, stored 0x07), init 0, no reflection/XOR; test vectors `00→00`, `01→07`, `32→9E`, `30 00→F9`. [meowprint](https://docs.rs/meowprint/latest/meowprint/protocol/index.html); full 256-byte table in [NaitLee commander.py](https://raw.githubusercontent.com/NaitLee/Cat-Printer/main/printer_lib/commander.py) and [rbaron cmds.py](https://raw.githubusercontent.com/rbaron/catprinter/main/catprinter/cmds.py)
- Note byte 3 (direction) is 00 for commands; PT01-style framing reports 01 for responses. Some incoming frames on other firmware have nonzero byte 3 whose meaning is unknown. [KapitanOczywisty](https://github.com/KapitanOczywisty/Cat-Printer-Protocol/blob/main/README.MD); [meowprint](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)

### Inferences
- The 0xAA/0x55 "magic" is a liberate-style control boundary for the print session (lattice), not a row prefix. The user's `AA 55 33`/`AA 55 44` recollection likely conflates the A4 quality payload 0x33 and the A6 lattice byte 0x44.
- Because frames are a byte stream over ATT writes, an implementation must buffer partial frames and re-sync on `51 78` after invalid frames.

### Gaps
- Meaning of the A6 lattice payload bytes (opaque constants).
- No verified source shows `AA 55 33` or `AA 55 44` as command bytes in this family.

## Key Question 3: How are line feeds, partial feeds, and paper cut handled? Which commands?

### Takeaway
Feeding is done with **`A1` (2-byte little-endian number of dot rows)** and/or by sending blank raster rows (`A2` with 48 zero bytes). **`A0`** is the reverse/retract command (2-byte LE rows). There is **no cut command** in this protocol family — mini printers use a tear bar; the final feed pushes the printed area past it. `BD` sets feeder speed (smaller = faster) and is switched to a slow feed speed before the final feed.

### Cited Findings
- `0xA0 Retract Paper - Data: Number of steps to go backward`; `0xA1 Feed Paper - Data: Number of steps to go forward`; `0xBD Other Feed Paper - Data: one byte, set to device-specific "Speed" value before printing and to 0x19 before feeding blank paper`. [BitBank wiki](https://github.com/bitbank2/Thermal_Printer/wiki/Cat-Rabbit-printer-info)
- `0xA0 probable paper retract, u16le lines`; `0xA1 feed paper, u16le dot rows (30 00 encodes 48 rows)`; `BD motor/print speed, one byte speed divisor, smaller values faster; values below 4 stopped feeding on one unit`. [meowprint](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)
- NaitLee `retract_paper(pixels)` → `0xA0` + u16le; `feed_paper(pixels)` → `0xA1` + u16le; `set_speed(value)` → `0xBD` + 1 byte; "**the lower, the quicker**... < 4 unable to feed". [NaitLee commander.py](https://raw.githubusercontent.com/NaitLee/Cat-Printer/main/printer_lib/commander.py)
- `Speed [lines/s] = 2304 / DIVIDER`; feeder unreliable below 8 and above 192. [KapitanOczywisty](https://github.com/KapitanOczywisty/Cat-Printer-Protocol/blob/main/README.MD)
- rbaron `cmd_feed_paper(how_much)` sends `0xBD`? No — rbaron uses `0xBD` with one-byte count for feed; `CMD_SET_PAPER = 51 78 A1 00 02 00 30 00 F9 FF` (feed 48 rows). [rbaron cmds.py](https://raw.githubusercontent.com/rbaron/catprinter/main/catprinter/cmds.py)
- End-of-job in rbaron: `cmd_feed_paper(25)` (BD), then `CMD_SET_PAPER` ×3 (A1 48 rows each = 144 rows), then lattice end + state query. [rbaron cmds.py](https://raw.githubusercontent.com/rbaron/catprinter/main/catprinter/cmds.py)
- GT01 example job: `BD 19` before final feed, `A1 30 00` twice (48+48=96 rows), `BD 19` again, then A6 end, A3. [meowprint](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)
- NaitLee `_finish()`: `end_lattice(); set_speed(8); if problem_feeding (MX05/MX06/MX08/MX09/MX10): send 128 blank A2 rows; else feed_paper(128); get_device_state(); flush()`. [NaitLee printer.py](https://raw.githubusercontent.com/NaitLee/Cat-Printer/main/printer.py); models flags in [models.py](https://raw.githubusercontent.com/NaitLee/Cat-Printer/main/printer_lib/models.py)
- "Blank A2 rows advance paper without A1. For MX05, MX06, MX08, MX09, and MX10, 128 blank rows may be an alternative feed method." [meowprint](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)
- Partial feed: A1 accepts any u16le row count (e.g. `0x18` = 24 rows = ~3 mm); no separate "partial feed" command exists. Feed via blank A2 rows gives dot-row granularity. [meowprint](https://docs.rs/meowprint/latest/meowprint/protocol/index.html); [rbaron cmds.py](https://raw.githubusercontent.com/rbaron/catprinter/main/catprinter/cmds.py)
- No cutter command is documented for these models; ESC/POS `GS V`/partial cut applies only to different printers. [BitBank wiki](https://github.com/bitbank2/Thermal_Printer/wiki/Cat-Rabbit-printer-info); [meowprint](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)

### Inferences
- `A0` direction semantics ("retract") are tentative in some references but consistently named Retract in NaitLee/BitBank/KapitanOczywisty.
- The large final feed (96–144 rows, or 128 blank rows) is needed so the printed image clears the tear bar.

### Gaps
- No cut command for GB/GT/MX models — confirmed absence in all sources reviewed.
- Physical mm-per-row varies; A1=48 rows does not correspond exactly to 6 mm across units.

## Key Question 4: Is there compression (RLE, zlib) or is raw bitmap sent?

### Takeaway
The classic common/Tiny family uses **optional per-row RLE (`BF`)** with a fallback to raw `A2` when compression is not beneficial; the app/driver chooses per row. Raw `A2` sends 48 bytes/row; RLE encodes runs as `color_bit << 7 | length` (1–127 pixels). Some extended firmware (X6h/V5G) supports **LZO-compressed grayscale (`CF`/`CE`)**; zlib support is tentative/unconfirmed. MXW01/V5X uses raw 1-bpp raster on a different characteristic (AE03), not RLE/zlib.

### Cited Findings
- rbaron: "The app breaks down a black and white image into rows... There are two ways to encode this data: compressed and uncompressed... instead of sending 37 white pixels, the app will send just two values: 'white 37'... encoded in a single byte: `(1 << 7) | 37 = 0xa5`." `cmd_print_row` uses RLE if `len(encoded_img) <= PRINT_WIDTH // 8` (48), otherwise `byte_encode` + `A2 (0xAE? -94 = 0xA2)`. [rbaron blog](https://rbaron.net/blog/2021/08/15/Reverse-engineering-the-cat-printer-bluetooth-protocol); [rbaron cmds.py](https://raw.githubusercontent.com/rbaron/catprinter/main/catprinter/cmds.py)
- `encode_run_length_repetition(n, val)`: while `n > 0x7f` emit `0x7f | (val << 7)`; remainder `(val << 7) | n`; RLE byte = bit7 color (1 black), bits0-6 length 1..127. Example blank 384 row = `7F 7F 7F 03`. [rbaron cmds.py](https://raw.githubusercontent.com/rbaron/catprinter/main/catprinter/cmds.py)
- "0xBF Draw continuous bits... each byte: color_bit << 7 | count, at most 127 single-color pixels... Sum of bits have to be equal to line length, otherwise payload is ignored or treated as bitmap data." [KapitanOczywisty](https://github.com/KapitanOczywisty/Cat-Printer-Protocol/blob/main/README.MD)
- "Row RLE (BF): bit 7 color: 0 white, 1 black; bits 0-6 run length 1..127. Split longer runs. Blank 384-pixel row = `7F 7F 7F 03`. On firmware that accepts both formats, use `A2` when the RLE payload exceeds 48 bytes. Support for raw A2 does not imply support for BF." [meowprint](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)
- "Each 8 pixel group is printed in reverse order, just like in the bitmap command" for BF: `0x84 = 1<<7 | 4` sends four 1 pixels; `0x09` sends nine 0 pixels; `0x8B` sends eleven 1 pixels. [KapitanOczywisty](https://github.com/KapitanOczywisty/Cat-Printer-Protocol/blob/main/README.MD)
- `0xCF Draw grayscale`: 16-color, 2 pixels per byte (low nibble first), compressed with LZO1x_1; payload `<DATA_LEN_LO DATA_LEN_HI LZO_LEN_LO LZO_LEN_HI LZO_DATA...>`; max 4095 uncompressed bytes/packet ≈ 21 lines. [KapitanOczywisty](https://github.com/KapitanOczywisty/Cat-Printer-Protocol/blob/main/README.MD)
- meowprint: "Extended X6h firmware uses CE for 1-bpp and CF for 4-bpp scanlines. Each payload starts with `<raw length u16le> <compressed length u16le> <MiniLZO bytes>`... A zlib variant is tentative. Its firmware support remains unconfirmed." [meowprint](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)
- NaitLee `draw_compressed_bitmap()` is a TODO that currently just calls `draw_bitmap()`; `GB03` is the only model flagged `is_new_kind` (new start command, compressed-capable). [NaitLee commander.py](https://raw.githubusercontent.com/NaitLee/Cat-Printer/main/printer_lib/commander.py); [NaitLee models.py](https://raw.githubusercontent.com/NaitLee/Cat-Printer/main/printer_lib/models.py)
- MXW01 raster is raw 384-dot 1-bpp LSB-first on AE03, with A9 row count and a 90-row (4320-byte) tentative minimum padding; no RLE. [meowprint](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)
- LX-D02 uses uncompressed 96-byte raster packets (`55 <index u16be> <96 bytes> 00`) but is a different family. [cicloid/printable PROTOCOL.md](https://github.com/cicloid/printable/blob/main/docs/PROTOCOL.md)

### Inferences
- For GB01/GB02/GT01, implementing raw A2 alone is sufficient and simplest; BF is an optimization that must be probed per firmware.
- RLE is most effective on simple graphics (large uniform runs); photographic images fall back to A2 automatically in the reference implementation.

### Gaps
- No evidence of zlib in GB01/GB02/GT01/MX05/MX06/MX10 firmware.
- Exact LZO variant compatibility and multi-row banding for V5G remains tentative.

## Key Question 5: What dithering algorithms are used in practice?

### Takeaway
Reference implementations use software dithering before packing bits: **Floyd–Steinberg (default in rbaron), Atkinson, halftone (circle patterns), and mean threshold**. NaitLee delegates to ImageMagick with `-dither FloydSteinberg -monochrome`. All operate on 8-bit grayscale after resizing to 384 px width; threshold 127; final boolean array inverted so `True` means burn. No dithering is done by the printer itself.

### Cited Findings
- rbaron CLI options: `-b {mean-threshold,floyd-steinberg,atkinson,halftone,none}`; "Floyd Steinberg (default)". [rbaron README](https://github.com/rbaron/catprinter)
- rbaron `floyd_steinberg_dither`: standard error diffusion with weights `7/16` right, `3/16` down-left, `5/16` down, `1/16` down-right; threshold `> 127`. [rbaron img.py](https://raw.githubusercontent.com/rbaron/catprinter/main/catprinter/img.py)
- rbaron `atkinson_dither`: six neighbors each `1/8` (right, +2 right, down-left, down, down-right, +2 down); threshold `> 127`. [rbaron img.py](https://raw.githubusercontent.com/rbaron/catprinter/main/catprinter/img.py)
- rbaron `halftone_dither`: 4×4 squares, `jump=4`, `alpha=3`, black circle radius `int(alpha * intensity * side/2)` where `intensity = 1 - avg/255`; threshold `> 127`. [rbaron img.py](https://raw.githubusercontent.com/rbaron/catprinter/main/catprinter/img.py)
- `mean-threshold`: `resized > resized.mean()`; `none`: requires width 384, `im > 127`; final `return ~resized` (invert so burn=True). [rbaron img.py](https://raw.githubusercontent.com/rbaron/catprinter/main/catprinter/img.py)
- NaitLee: `-c image` uses ImageMagick `magick_image()` with `-dither FloydSteinberg -monochrome` (or `-dither None` for text conversion), then PBM (P4) input to the driver. [NaitLee printer.py](https://raw.githubusercontent.com/NaitLee/Cat-Printer/main/printer.py)
- zmras/cat-printer-web chose Floyd–Steinberg dithering (ADR 0007). [zmras repo](https://github.com/zmras/cat-printer-web)
- opuu/cat-printer SDK implements image processing with dithering and bit packing. [DeepWiki overview](https://deepwiki.com/opuu/cat-printer/1-overview)

### Inferences
- Floyd–Steinberg is the de-facto standard; threshold/Atkinson/halftone are optional user choices.
- Dithering must be applied after resizing to exactly 384 px; PBM P4 input with 1-bit pixels is expected by NaitLee's driver.

### Gaps
- Whether the official iPrint app uses Bayer/ordered dithering internally — not documented; its RLE behavior is documented but its binarization algorithm is not.

## Key Question 6: How is printer status queried and decoded (paper out, lid open, battery level, overheating)?

### Takeaway
Status is queried with **`A3`** (payload `00`); the printer replies by **notification on AE02** with a `51 78 A3 01 ...` frame. The most widely cited decoding uses a 1-byte (sometimes 3-byte) payload: bit0 = paper out / door open, bit1 = cover open, bit2 = head hot, bit3 = low battery, bit7 = busy. Additional flow-control notifications use command **`AE`** with direction `01`: pause = `51 78 AE 01 01 00 10 70 FF`, resume = `51 78 AE 01 01 00 00 00 FF`. Exact status schemas vary by firmware; battery level is only reported as a low-battery flag on common models (numeric battery/temperature appear on MXW01 A1 status).

### Cited Findings
- "0xA3 Request device state, PAYLOAD = 0x00... This command will trigger notification with the same command byte." [KapitanOczywisty](https://github.com/KapitanOczywisty/Cat-Printer-Protocol/blob/main/README.MD)
- BitBank: "response bytes for 0xA3 - Get Device State response 1 to 3 bytes; byte 1 bits: 1 - paper sensor (0x01) - paper not found or paper door open; 2 - cover (0x02); 3 - head hot (0x04); 4 - low battery (0x08); 8 - BUSY (0x80) - May be in print progress. bytes 2 and 3 are unknown." Examples given: `51 78 A3 01 03 00 00 00 11 25 B9 FF` (normal after power-on), `...10 25 AC FF` (normal after error), `...01 1B 25 50 FF` (paper door open / no paper). [BitBank wiki](https://github.com/bitbank2/Thermal_Printer/wiki/Cat-Rabbit-printer-info)
- meowprint: pause `51 78 AE 01 01 00 10 70 FF`, resume `51 78 AE 01 01 00 00 00 FF`; "Stop writes after pause. Continue after resume. The zero frame reports readiness to receive data, not necessarily physical completion." Tentative flag bits: 0x01 out of paper, 0x02 cover open, 0x04 overheat, 0x08 low power, 0x10 pause/buffer full, 0x80 busy. "Interpret the flags only after the complete frame passes length, terminator, CRC, command, and direction validation." [meowprint](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)
- NaitLee: notification handler matches exact pause/resume byte strings to set `_paused`; while paused, `flush()` sleeps 0.2 s between writes; data is written in `mtu` (200) chunks with 0.02 s delay. [NaitLee printer.py](https://raw.githubusercontent.com/NaitLee/Cat-Printer/main/printer.py)
- KapitanOczywisty: `0xA8 GetDeviceInfo` (payload 0), `0xBB GetDevId` (payload 0x01), both trigger notifications. [KapitanOczywisty](https://github.com/KapitanOczywisty/Cat-Printer-Protocol/blob/main/README.MD)
- BitBank example A8 reply: `51 78 A8 01 10 00 23 00 03 31 2E 31 2E 32 ... A3 FF` — ASCII `#\0\x03 1.2` (firmware version string), payload length 0x10. [BitBank wiki](https://github.com/bitbank2/Thermal_Printer/wiki/Cat-Rabbit-printer-info)
- PD01 doc: state query `5178 a3 00 01 00 00 00 ff`; reply `5178a301 0300 0001 XXXX ff`; "Print complete" notification `5178ae0101000000ff`. [rhnvrm PD01 protocol](https://github.com/rhnvrm/catprinter/blob/master/docs/pd01-protocol.md)
- MXW01 (V5X): `A1` status query; tentative payload offsets: 6 = state, 9 = battery, 10 = temperature, 12 = overall flag, 13 = error code if flag nonzero; tentative errors 1/9 no paper, 4 overheat, 8 low battery; `AB` battery query, `B1` version, `B0` printer type. [meowprint](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)
- Paper/lid sensor caveat: BitBank notes bit0 lumps "paper not found or paper door open" together; meowprint marks all flag meanings as tentative and model-dependent. [BitBank wiki](https://github.com/bitbank2/Thermal_Printer/wiki/Cat-Rabbit-printer-info); [meowprint](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)
- Overheat wait reference: 60 s; pause/full buffer 15 s; completion signal 30 s; timed wait 3 s. [meowprint](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)

### Inferences
- A robust implementation should register AE02 notifications before sending A3, validate CRC/length/direction, decode flags with model-specific mapping, and honor AE pause/resume as flow control.
- A3 typically does not answer during an active job on some MX10 firmware; AE notifications are the primary flow-control signal.

### Gaps
- Exact numeric battery percentage and temperature for GB/GT/MX common-family printers are not documented — only a low-battery bit and overheat bit.
- Bytes 2–3 of A3 replies are unknown; their meaning differs between firmware variants.
- No reliable capability-negotiation command is known.

## Key Question 7: What is the typical full print session byte sequence from connect to finish?

### Takeaway
A session is: BLE connect → subscribe AE02 notifications → optional info/ID queries → **prepare** (A3 state, A4 quality, BD speed, AF energy, BE mode, A9 update, A6 lattice start) → per-row A2/BF frames (with possible AE pause/resume) → **finish** (A6 lattice end, BD feed speed, A1 feed or 128 blank rows, A3 state) → wait for completion → disconnect. Exact order and values are model/firmware-specific; two end-order variants exist.

### Cited Findings
- meowprint GT01 sequence (valid CRCs): `51 78 A3 00 01 00 00 00 FF`; `51 78 A4 00 01 00 33 99 FF`; `51 78 A6 00 0B 00 AA 55 17 38 44 5F 5F 5F 44 38 2C A1 FF`; `51 78 AF 00 02 00 E0 2E 89 FF` (energy 12000 LE); `51 78 BE 00 01 00 00 00 FF` (image mode); `51 78 BD 00 01 00 1E 5A FF` (speed 30); `51 78 BF 00 04 00 7F 7F 7F 03 A8 FF` (leading blank row); N × `51 78 A2 00 30 00 <48 bytes> <CRC> FF`; trailing blank BF; `51 78 BD 00 01 00 19 4F FF`; `51 78 A1 00 02 00 30 00 F9 FF` ×2; `51 78 BD 00 01 00 19 4F FF`; lattice end `51 78 A6 00 0B 00 AA 55 17 00 00 00 00 00 00 00 17 11 FF`; `51 78 A3 ...`. Setup before job: `A8 00`, `A3 00`, `BB 01`. [meowprint](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)
- rbaron `cmds_print_img`: `CMD_GET_DEV_STATE + CMD_SET_QUALITY_200_DPI + cmd_set_energy(0xffff) + cmd_apply_energy() + CMD_LATTICE_START`, then per-row `cmd_print_row`, then `cmd_feed_paper(25) + CMD_SET_PAPER ×3 + CMD_LATTICE_END + CMD_GET_DEV_STATE`. [rbaron cmds.py](https://raw.githubusercontent.com/rbaron/catprinter/main/catprinter/cmds.py)
- NaitLee `_prepare()`: A3 (state), `start_printing()` = `51 78 A3 00 01 00 00 00 FF` (or `12 51 78 A3...` for new-kind), A4=50, `set_speed(32)`, optional set_energy, BE=1, A9, flush, A6 lattice start. `_finish()`: A6 end, BD=8, feed (A1 128 rows or 128 blank A2 rows), A3, flush. [NaitLee commander.py](https://raw.githubusercontent.com/NaitLee/Cat-Printer/main/printer_lib/commander.py); [NaitLee printer.py](https://raw.githubusercontent.com/NaitLee/Cat-Printer/main/printer.py)
- V5G reference order: optional F2 density, A3 state, A4 quality, A6 start, AF energy, BE mode; `BD 0A`, A2 rows or CF grayscale bands; `BD 19`, A1 feed, A6 end, A3 state, A3 state. [meowprint](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)
- BLE transport: service AE30, write characteristic AE01 (Write Without Response), notify AE02 (subscribe CCCD before first command); AE30 expansions `0000ae30-...-00805f9b34fb` etc. MX10 may advertise AF30. [meowprint](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)
- Transfer pacing (nominal): GB01 63 bytes/6 ms; GB02/GB03 83 bytes/6 ms; GB05 123 bytes/6 ms; GT01 123 bytes/4 ms; MX10/YT01/PD01/MXTP 63 bytes/6 ms. GT01 capture used MTU 123 with 120-byte writes; MX10 accepts 200-byte writes with 20 ms delay. [meowprint](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)
- No job ID, no per-row ACK, no universal cancel, no buffer query; completion evidence is weak — zero AE frame after end sequence is ambiguous (also means resume); timed wait ~3 s is common. "Do not interleave jobs." [meowprint](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)
- opuu SDK uses `writeValueWithoutResponse()` for TX and notifications for RX; commands built with same framing. [DeepWiki](https://deepwiki.com/opuu/cat-printer/1-overview)
- ADR 0006 warns that even same model name (MX06) can have different service UUIDs (AE30/ae01 vs 18f0/2af1) and quality/speed values; trust real captured traffic. [zmras ADR 0006](https://github.com/zmras/cat-printer-web/blob/main/docs/adr/0006-hardware-validation-over-docs.md)

### Inferences
- A minimal working session for GB01/GT01 is rbaron's sequence; for MX05/MX06/MX10, use NaitLee's blank-row feed workaround and smaller chunks.
- Always keep the connection open through the completion wait; a disconnect during a job leaves outcome uncertain.

### Gaps
- No reliable universal completion signal for the common family.
- Setup order varies (A9/A8/BB optional or absent); exact energy/speed safe ranges remain model-specific.
- Cut command: absent; paper is torn manually.
