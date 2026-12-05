# Cat Printer GB01 / GB02 / GB03 (and GB-family) model identity and differentiation

Research date: 2026-12-04. Sources are mostly primary/near-primary: source code and data files of community reverse-engineering projects (several of which explicitly derived their data from the original vendor Android app), plus GitHub issue trackers. The websearch integration returned no results for all queries, so discovery was done through the GitHub REST API (`api.github.com/search/repositories`, `/search/issues`, `/repos/.../contents`) and raw file fetches. No FCC/CE filings, retail manuals, or Google Play/App Store pages were found via the available tools — those are listed as gaps.

## Are GB01/GB02/GB03 the same hardware with different firmware? What is actually different?

### Takeaway
GB01, GB02 and GB03 are **not identical from the protocol/driver point of view**: they share the same "classic/tiny" `51 78` BLE command family, 384-dot 200-dpi geometry, and mostly the same job sequence, but the vendor-app-derived model data assigns each a distinct profile (packet/chunk size, speed, energy, paper-feed behavior, and image encoding). GB01/GB02 use **raw `A2` bitmap rows** (`tiny_raw`); GB03 uses **RLE rows** (`BF`-style "new kind"/compressed data) and a **modified status/start packet with a leading `0x12` byte**. GB02 has SPP/BLE variants (GB02SH) with further differences.

### Cited Findings
- All known GB profiles use protocol family "tiny" (`51 78` frames), `dev_dpi: 200`, `one_length: 8`, `size: 2`, 384-dot paper (`default_384r`), JPEG/bw1 only, and `post_print_feed_count: 2`. — [printer_profiles.json, Dejniel/TiMini-Print](https://raw.githubusercontent.com/Dejniel/TiMini-Print/master/timiniprint/data/printer_profiles.json)
- Profile differences from the same vendor-derived catalog (all values sourced from the original vendor apps per the project's `origin_ids`):
  - `gb01`: chunk 63 bytes, delay 6 ms, speed image 35 / text 25, energy image low/mid/high 8000/12000/17500, `has_id: false`, `use_spp: false`, encoding `tiny_raw`, `can_print_label: false`, `back_paper_num: 0`. — [printer_profiles.json](https://raw.githubusercontent.com/Dejniel/TiMini-Print/master/timiniprint/data/printer_profiles.json)
  - `gb02`: chunk 83 bytes, delay 6 ms, speed image 26 / text 25, energy 8600/12000/16000, `has_id: false`, `use_spp: false`, encoding `tiny_raw`, no label support. — [printer_profiles.json](https://raw.githubusercontent.com/Dejniel/TiMini-Print/master/timiniprint/data/printer_profiles.json)
  - `gb03` (two profiles): `gb03` chunk 83 ms/6 ms, speed image 30 / text 10, energy 7500 flat; `gb03_2` (the one actually mapped to advertised name `GB03`/`GB06`) speed image 10 / text 10, energy 9000 image / 8000 text. Both have `has_id: true`, `use_spp: false`, encoding `tiny_rle`, `can_print_label: true`, `label_value: "1"`, `back_paper_num: 45`. — [printer_profiles.json](https://raw.githubusercontent.com/Dejniel/TiMini-Print/master/timiniprint/data/printer_profiles.json); [printer_models.json](https://raw.githubusercontent.com/Dejniel/TiMini-Print/master/timiniprint/data/printer_models.json)
  - SPP-equipped GB variants (`gb02sh`, `gb03ph`/`GB03PH`+`GB03SH`, `gb03sl`): `use_spp: true`, `has_id: true`, `tiny_rle`, chunk 180 bytes, delays 4 ms (GB03SL 10 ms), `can_print_label: true`, `back_paper_num: 40`. Energies: GB02SH 7000 image/9500 text; GB03PH 9500 both; GB03SL 5000 image/8000 text. — [printer_profiles.json](https://raw.githubusercontent.com/Dejniel/TiMini-Print/master/timiniprint/data/printer_profiles.json)
  - GB04: like GB02 but `has_id: true` and raw encoding; GB05: `has_id: true`, RLE encoding, chunk 123 bytes, energy 10000/12000. — [printer_profiles.json](https://raw.githubusercontent.com/Dejniel/TiMini-Print/master/timiniprint/data/printer_profiles.json)
- NaitLee/Cat-Printer's model table defines all of `_ZZ00 GB01 GB02 GB03 GT01 MX05 MX06 MX08 MX09 MX10 MX11 PD01 YT01 SC03h MXTP` with default `paper_width = 384`, but flags **only GB03** as `is_new_kind = True`, i.e. "can receive compressed data / new start print command". `problem_feeding` is set only for MX05/MX06/MX08/MX09/MX10. — [models.py](https://raw.githubusercontent.com/NaitLee/Cat-Printer/main/printer_lib/models.py)
- The companion commander implements both `start_printing()` (`51 78 A3...`) and `start_printing_new()` with a **leading `0x12`**: `12 51 78 A3 00 01 00 00 00 FF`; `draw_bitmap()` (A2, bit-reversed) and a separate `draw_compressed_bitmap()` stub. — [commander.py](https://raw.githubusercontent.com/NaitLee/Cat-Printer/main/printer_lib/commander.py)
- Independent design notes ( Swedish) confirm: classic GB01–GB03/GT01/MX05–MX13 use `51 78` frames, CRC8 poly 0x07/init 0 over payload only, LSB-first 384-dot rows; "GB03 wants a start packet with `12` in front"; "GB models need the A4 (quality) command, MX models do not"; model-specific timing 4–6 ms from vendor app, 15–20 ms as safe default. — [docs/design/classic-printers.md, Menturan/inkless-studio](https://raw.githubusercontent.com/Menturan/inkless-studio/main/docs/design/classic-printers.md)
- Historically, WerWolv's reverse-engineering repo is titled "Reverse engineered printer commands for the GB01 Cat Thermal Printer that use the 'iPrint' app" (created 2021-04-28), showing GB01 was one of the first documented models. — [WerWolv/PythonCatPrinter](https://github.com/WerWolv/PythonCatPrinter); [README](https://raw.githubusercontent.com/WerWolv/PythonCatPrinter/master/README.md)

### Inferences
- The hardware is likely a common 200-dpi 384-dot platform (same frame format, CRC, bit order, geometry) with per-model firmware/app configuration rather than wholly different silicon. The observable differences are in command parameters and encoding, not in the framing.
- The `GB03` `0x12` prefix and RLE support are real protocol quirks that older libraries (written for GB01/GB02 raw `A2`) did not handle — consistent with the historical GB03 issue "Examples only advance the paper until empty without printing" from a GB03 owner ([WerWolv/PythonCatPrinter#3](https://github.com/WerWolv/PythonCatPrinter/issues/3), 2021).
- GB0x suffixes like SH/PH/SL appear to encode hardware/transport variants (SPP-capable, different energy/delay), not just relabeling.

### Gaps
- No teardown/BOM or firmware image was found; cannot confirm whether the MCUs/print heads are literally identical across GB01/GB02/GB03. One issue asks about the MCU ("seems to be a Jieli") but has no confirmed answer — [issue #4](https://github.com/WerWolv/PythonCatPrinter/issues/4).
- Exact meaning of the `0x12` prefix (e.g. packet index vs. command class) is not documented; empirically it is needed on GB03.
- No battery capacity/charging specs found for GB models.

## What device names appear in BLE advertising (e.g. "GB01", "GB02", "GB03", "Cat Printer", random suffixes)?

### Takeaway
The advertised BLE name normally **is the model name** (`GB01`, `GB02`, `GB03`), sometimes with vendor suffixes (`GB02SH`, `GB03SL`, `GB03PH`, `GB03SH`, `GB03PL`, `GB06`). Some units advertise generic names (`YHK-9B51`, `Pocket Printer`) and some names end in MAC-derived digits. The same name can be shared by different protocols from different app sources, so name alone is not a safe protocol identifier.

### Cited Findings
- TiMini catalog detection rules: `gb01` = prefix `GB01`; `gb02` = prefix `GB02`; `gb03` = prefix `GB03` **and `GB06`**; `gb02sh` = prefix `GB02SH`; `gb03ph` = prefixes `GB03PH`,`GB03SH`; `gb03sl` = prefix `GB03SL`; plus `cmt_0510` uses `gb03` profile for prefixes `CMT-0510`,`SC03`,`SC04`,`GV-MA211`; `GB03PL` is grouped with generic "Pocket Printer" devices (`d1` profile). All use `whitespace_mode: "preserve"`. — [printer_models.json](https://raw.githubusercontent.com/Dejniel/TiMini-Print/master/timiniprint/data/printer_models.json)
- Vendor-app source IDs for these models: `com.frogtosea.tinyPrint` → "Tiny Print"; other app sources include `com.fun.mxw` (Fun Print), `com.bleem.liugm` (iBleem), `com.project.aimotech.printmaster` (Print Master), `com.lailaixiong.funnyprint` (Funny Print), `com.dingdang.newprint` (Luck Jingle), `com.gengcon.android.jccloudprinter` (NIIMBOT), `com.quyin.phomemo` (Phomemo). — [origins.json](https://raw.githubusercontent.com/Dejniel/TiMini-Print/master/timiniprint/data/origins.json)
- CMT-0510/SC03/SC04/GV-MA211 names map to the `gb03` profile in Tiny Print's app data — evidence that rebranded devices reuse the GB03 protocol. — [printer_models.json](https://raw.githubusercontent.com/Dejniel/TiMini-Print/master/timiniprint/data/printer_models.json); [README model groups](https://raw.githubusercontent.com/Dejniel/TiMini-Print/master/README.md)
- A user reports their printer advertised as `YHK-9B51` instead of "the more common GB01, GB02"; the last four digits matched the MAC suffix in the printer's own QR-code printout, though the scanned BLE MAC differed. — [rbaron/catprinter#7](https://github.com/rbaron/catprinter/issues/7)
- rbaron/catprinter originally hard-coded device name `GT01`; a user with a Wish.com printer reported the advertised name `GB02`. — [rbaron/catprinter#2](https://github.com/rbaron/catprinter/issues/2)
- Catalog docs warn: the same advertised name may exist in two protocol families from different app sources (e.g. `MX05`, `MX10`, `YT01`), distinguished in the vendor apps using BLE manufacturer AD data (e.g. suffix `59`, lengths 5/7), which Web Bluetooth cannot always read. Manufacturers may also use BLE Device Information (DIS) fields, but these may describe the Bluetooth module rather than the printer and must not select a protocol alone. — [docs/catalog.md](https://raw.githubusercontent.com/Dejniel/TiMini-Print/master/docs/catalog.md); [docs/protocol.md](https://raw.githubusercontent.com/Dejniel/TiMini-Print/master/docs/protocol.md); [inkless-studio classic-printers.md](https://raw.githubusercontent.com/Menturan/inkless-studio/main/docs/design/classic-printers.md)
- Inkless Studio lists name prefixes it looks for: `MX`, `GB` (GB01, GB02, GB03), `GT0` (GT01), `YT0`, `BQ`, `PD01`, `SC03`, plus exact names such as X1/X2/X5/X6/C17/KERUI/REKA/XOPOPPY/INSTANTPRINTPLUS/PORTABLEPRINTER/CYLOBT… — [Inkless Studio README](https://raw.githubusercontent.com/Menturan/inkless-studio/main/README.md)
- NaitLee's CLI example scans for `-s 2,GB03`, i.e. name matching is the standard discovery method. — [NaitLee/Cat-Printer FAQ #10](https://github.com/NaitLee/Cat-Printer/issues/10)
- `bitbank2/Thermal_Printer` demo log: "Found a compatible device - GB02" over BLE. — [bitbank2/Thermal_Printer#12](https://github.com/bitbank2/Thermal_Printer/issues/12)

### Inferences
- Treat `GB*` prefixes as strong but not authoritative; resolve ambiguous names by probing status commands in each protocol family (the approach proposed by inkless-studio) or by manufacturer data when available.
- Suffixes like `-9B51` appear to be MAC-derived and are not documented as model variants.

### Gaps
- No FCC/CE filing or official datasheet was found that documents the advertised name or module.
- No evidence found of a device literally advertising the string "Cat Printer" for GB models (that name appears mostly as a generic product category or app name).

## Which official apps support them and what pairing flow do they use?

### Takeaway
GB models originate from Chinese white-label vendors and are controlled by a rotating set of near-identical apps — **Tiny Print / iPrint / Fun Print / Funny Print / iBleem / Print Master / Luck Jingle / Phomemo / Niimbot-style apps** — rather than one canonical vendor app. TiMini-Print's catalog attributes GB01–GB05/GB03 variants specifically to the **Tiny Print** app (`com.frogtosea.tinyPrint`). Connection is BLE without system pairing in community implementations; the original apps may prompt for Android pairing depending on variant (SPP ones do).

### Cited Findings
- TiMini-Print README: its printer list is compiled from original mobile apps such as "Tiny Print", "Fun Print", "Funny Print", "Dolewa", "iBleem", "Luck Jingle", "Phomemo", "Print Master", "InstaPrint", "ToPrint", "Eleph-label", and "NIIMBOT"; the catalog "models printer behavior to match the original apps as closely as possible, down to the packet level". — [TiMini-Print README](https://raw.githubusercontent.com/Dejniel/TiMini-Print/master/README.md)
- Every GB model entry in `printer_models.json` has `origin_ids: ["com.frogtosea.tinyPrint"]` → "Tiny Print"; GB03-derived CMT-0510/SC03/SC04 are also Tiny Print. — [printer_models.json](https://raw.githubusercontent.com/Dejniel/TiMini-Print/master/timiniprint/data/printer_models.json); [origins.json](https://raw.githubusercontent.com/Dejniel/TiMini-Print/master/timiniprint/data/origins.json)
- WerWolv's earliest GB01 repo states the printer uses the "iPrint" app. — [WerWolv/PythonCatPrinter](https://github.com/WerWolv/PythonCatPrinter)
- A GB03 owner reports the "Default Android application (iPrint)" darkens correctly while the Linux library did not. — [NaitLee/Cat-Printer#42](https://github.com/NaitLee/Cat-Printer/issues/42)
- ProxyPrinterService (Android) describes itself as a non-official native Android Print Service for "cat printer" family printers (GB01/GB02/GT01 and clones: GuKKK, PeriPage, Paperang,...) without the manufacturer's app; it connects via Classic SPP **or** BLE GATT and explicitly avoids the manufacturer's pairing flow by scanning via a generic Bluetooth Scanner and opening an RFCOMM "insecure" socket or GATT directly; requires nearby-device/Bluetooth-connect permissions. — [ProxyPrinterService README](https://raw.githubusercontent.com/RobertoMatarrese/ProxyPrinterService/main/README.md)
- Labelburg PR: "prints on the GB01, GB02, GB03, GT01, MX05, MX06, MX08, MX09, MX10, MX11, PD01 and YT01 over Bluetooth LE, **without pairing**, and the search finds them by their Bluetooth names"; models are addressed as `Cat/<name>`. — [DL6ER/labelburg#336](https://github.com/DL6ER/labelburg/pull/336)
- pdb-print PR likewise adds BLE cat printers (GB01–GB03, GT01, YT01, MX05–MX10) using the `51 78` protocol with flow control. — [francisrath/pdb-print#22](https://github.com/francisrath/pdb-print/pull/22)
- TiMini-Print notes: "On first Classic connection on Windows/macOS, the system may request pairing confirmation" — i.e. only the SPP variants need OS pairing; BLE model profiles set `use_spp: false`. — [TiMini-Print README](https://raw.githubusercontent.com/Dejniel/TiMini-Print/master/README.md); [printer_profiles.json](https://raw.githubusercontent.com/Dejniel/TiMini-Print/master/timiniprint/data/printer_profiles.json)
- Inkless Studio: the app simply lists nearby printers by their advertised name; "the printer name is the one it shows in the Bluetooth list when you press Print", and "Close other printer apps" is needed because the printer allows only one connection at a time. — [Inkless Studio README](https://raw.githubusercontent.com/Menturan/inkless-studio/main/README.md); [classic-printers.md](https://raw.githubusercontent.com/Menturan/inkless-studio/main/docs/design/classic-printers.md)
- WerWolv/PythonCatPrinter README: "Reverse engineered printer commands for the Cat Thermal Printer that use the iPrint app" (Apr 2021). — [README](https://raw.githubusercontent.com/WerWolv/PythonCatPrinter/master/README.md)

### Inferences
- The "official" app depends on which white-label batch/vendor the unit came from; Tiny Print/iPrint dominate for GB01–GB03 according to the catalog data, but identically named devices may be driven by other apps (Print Master, iBleem, Funny Print, etc.). Users should identify the app by the vendor/listing, not the model number.
- Standard community flow: BLE scan by name → connect GATT without pairing → write to service `AE30` (classic) characteristics `AE01` (write), `AE02` (flow-control notifications); status via `A3`. SPP variants additionally expose RFCOMM. — [classic-printers.md](https://raw.githubusercontent.com/Menturan/inkless-studio/main/docs/design/classic-printers.md); [ProxyPrinterService README](https://raw.githubusercontent.com/RobertoMatarrese/ProxyPrinterService/main/README.md)

### Gaps
- No Google Play/App Store listing pages were retrievable with the available tools; cannot cite official app descriptions, install counts, or exact package names beyond the package IDs in the TiMini catalog.
- No evidence of a single "Cat Printer" app being the official GB-series app; treat as generic category name.
- "Laka" / "Goojest" apps were not found in any of the sources examined (only "Luck Jingle", "GuKKK", "Guguji" appear; "Goojest" may be a misspelling of one of these). No confirmation.

## What print resolution, paper width (57mm/50mm?), and image pixel width are used?

### Takeaway
GB01/GB02/GB03 are **200 dpi, 384 pixels per line** printers using ~48–50 mm receipt paper (384 px at 200 dpi ≈ 48.3 mm; 8 px/mm). The catalog's `default_384r` preset is 384 px wide with no separate render limit; some libraries also expose a 48-mm/384-pixel canvas. A 576-dot (300 dpi) width is a different family, not GB.

### Cited Findings
- All GB profiles (`gb01`, `gb02`, `gb02sh`, `gb03`, `gb03_2`, `gb03ph`, `gb03sl`, `gb04`, `gb05`) specify `dev_dpi: 200`, `size: 2`, `one_length: 8` and paper preset `default_384r`; that preset is `paper_width_px: 384`, `render_width_px: 384`. — [printer_profiles.json](https://raw.githubusercontent.com/Dejniel/TiMini-Print/master/timiniprint/data/printer_profiles.json); [printer_paper_presets.json](https://raw.githubusercontent.com/Dejniel/TiMini-Print/master/timiniprint/data/printer_paper_presets.json)
- NaitLee/Cat-Printer's `Model.paper_width` default is 384 for GB01/GB02/GB03 and all other supported classic models. — [models.py](https://raw.githubusercontent.com/NaitLee/Cat-Printer/main/printer_lib/models.py)
- ProxyPrinterService defines `PRINT_R_WIDTH_PX = 384` and notes "for tests 2″/56 mm"; it also warns that 576-dot machines are a different class. — [ProxyPrinterService README](https://raw.githubusercontent.com/RobertoMatarrese/ProxyPrinterService/main/README.md)
- Inkless Studio design notes: classic drivers advertise `384` dots, `8` dots/mm, only `1bpp`, and explicitly exclude "MX03 and A4 printers (GT08, GT10…) with 576 dots" as out of scope. — [classic-printers.md](https://raw.githubusercontent.com/Menturan/inkless-studio/main/docs/design/classic-printers.md)
- `cihanyakar/catprint` converts content to "a 384 pixel wide black and white image" for GB01/GB02/GB03. — [catprint README](https://raw.githubusercontent.com/cihanyakar/catprint/main/README.md)
- TiMini catalog defines 50×15 … 50×120 mm label presets at 384 px/203 dpi for label-capable families (GB03 uses `default_384r` but has `can_print_label: true`, `label_value: "1"`), showing 384 px ≈ 50 mm nominal in practice. — [printer_paper_presets.json](https://raw.githubusercontent.com/Dejniel/TiMini-Print/master/timiniprint/data/printer_paper_presets.json); [printer_profiles.json](https://raw.githubusercontent.com/Dejniel/TiMini-Print/master/timiniprint/data/printer_profiles.json)
- Inkless Studio's general "what you need" section says a "small Bluetooth thermal printer (a 'cat printer') with 58 mm paper" for its tested MXW01; this is a different, MXW01-focused statement, not a GB spec. — [Inkless Studio README](https://raw.githubusercontent.com/Menturan/inkless-studio/main/README.md)

### Inferences
- 57 mm paper is not supported by these profiles; 384 px at 200 dpi is ~48 mm of printable width and is normally marketed with 50 mm rolls. The 58 mm figure quoted by some apps refers to other models (MXW01) or the outer roll/spool size.
- A 576-px/300-dpi image width indicates a different protocol family (V5X/label printers), not GB.

### Gaps
- No authoritative statement of physical printable width vs. paper width for GB01/02/03 found; mm figures are inferred from dpi/pixel counts and catalog metadata.
- No datasheet giving battery capacity or print-head dwell specifications.

## Are there known issues specific to GB models (e.g. command set differences, new firmware breaking older libraries)?

### Takeaway
Yes. Documented GB-specific issues include: GB03 requiring the `0x12`-prefixed start packet and RLE rows; GB03 darkness/energy controls behaving incorrectly or having no effect in older libraries; GB01/GB02 raw-bitmap libraries failing on GB03 ("feeds paper until empty"); SPP/BLE variant confusion; single-connection lock; naming ambiguity across protocols; platform-specific BLE discovery failures. No verified case of "new firmware breaking older libraries" was found — the problems are better explained by per-model command differences than by firmware updates.

### Cited Findings
- GB03 owner: scripts connect and send print data but "the unit doesn't print anything and it advances the paper until it runs out" with WerWolv's GB01-oriented code (2021). — [WerWolv/PythonCatPrinter#3](https://github.com/WerWolv/PythonCatPrinter/issues/3)
- GB03 darkness "virtually unaffected in server mode" while the iPrint app darkens correctly; issue open 2022-09-21, closed 2023-02-12. — [NaitLee/Cat-Printer#42](https://github.com/NaitLee/Cat-Printer/issues/42)
- GB03 "Strength" parameter behaves weirdly: near the top of the slider output becomes almost illegible, and at maximum a `TypeError` occurs; opened 2024-06-16, still open as of 2025-10-24. — [NaitLee/Cat-Printer#107](https://github.com/NaitLee/Cat-Printer/issues/107)
- inkless-studio design notes: GB03 needs a different start packet (`12 51 78 A3…`); GB models need the `A4` quality command while MX models do not; energy `AF` is little-endian (some older libs used big-endian and got wrong results); flag `0x10` in status is interpreted differently by sources (pause vs charging); classic printers lack grayscale; long dark jobs can overheat; low battery yields blank prints; one-connection-at-a-time causes "Communication failed". — [classic-printers.md](https://raw.githubusercontent.com/Menturan/inkless-studio/main/docs/design/classic-printers.md)
- ProxyPrinterService documents byte-order pitfalls: `ImageRasterizer.rasterize()` produces MSB-first pixels but many implementations expect LSB-first; `GET_DEVICE_STATE` uses a different status ID from `FEED_PAPER`, so they must not be conflated; requires a 20 ms pause after BLE init and 800 ms after chunks; and warns that "the protocol is reconstructed from public documentations and may be wrong for some models". — [ProxyPrinterService README](https://raw.githubusercontent.com/RobertoMatarrese/ProxyPrinterService/main/README.md)
- TiMini-Print catalog warns of model names shared across protocol families and requires explicit model selection in ambiguous cases; "Marketing names never trigger automatic Bluetooth detection". — [docs/catalog.md](https://raw.githubusercontent.com/Dejniel/TiMini-Print/master/docs/catalog.md)
- GB02 discovered under Linux 6.3.4 but not 6.4.x with an Intel Bluetooth adapter (BlueZ 5.66); attributed to Intel firmware. — [NaitLee/Cat-Printer#73](https://github.com/NaitLee/Cat-Printer/issues/73)
- `bitbank2/Thermal_Printer#12`: an ESP32 project connecting to a "GB02" failed to print even though the device was found. — [issue #12](https://github.com/bitbank2/Thermal_Printer/issues/12)
- rbaron/catprinter#36: `cmd_feed_paper`, `cmd_set_energy`, dark mode appear to have no effect on some units; iOS app prints much darker. — [issue #36](https://github.com/rbaron/catprinter/issues/36)
- WerWolv/PythonCatPrinter issue #2 documents the status response semantics (paper sensor 0x01, cover 0x02, head hot 0x04, low battery 0x08, busy ~0x80) and the `51 78 XX YY LM LH … CRC FF` frame layout. — [issue #2](https://github.com/WerWolv/PythonCatPrinter/issues/2)

### Inferences
- The recurring "no print / only feeds paper" and "darkness has no effect" reports on GB03 are consistent with the GB03-specific `0x12` start packet, RLE encoding, and different energy/speed defaults in the vendor profile — not with generic firmware obsolescence.
- Libraries that hard-code one model (GB01/GB02 or GT01) are the main compatibility hazard. Modern implementations (TiMini-Print, labelburg, pdb-print, inkless-studio) move model behavior into data profiles and/or probe the printer.
- No source supports the claim that a *new firmware update* broke an older library; the differences appear to be model/variant-level from the start.

### Gaps
- No firmware version numbers, changelogs, or field-update reports for GB printers were found.
- No confirmation whether the `0x12` prefix is present in all GB03 firmware versions or only some.
- No quantified report on how often GB02SH/GB03PH/SL units appear in the wild.

## What evidence exists from community repos and issue trackers?

### Takeaway
Substantial evidence exists in at least seven active repos (2021–2026), with two large "vendor-app-derived" model/profile datasets that are the strongest source for GB differentiation: NaitLee/Cat-Printer (CC0) and Dejniel/TiMini-Print (Apache-2.0). Newer projects (labelburg, pdb-print, inkless-studio) reuse and corroborate those findings.

### Cited Findings
- NaitLee/Cat-Printer (created 2021): supports GB01/GB02/GB03/GT01/YT01/MX05/…; README explicitly says "NOTICE: I will no longer actively maintain Cat-Printer. Some info here should be treated historical." — [README](https://raw.githubusercontent.com/NaitLee/Cat-Printer/main/README.md)
- Dejniel/TiMini-Print (created 2026-01-08, 161 stars as of research date): Apache-2.0; models original apps "down to the packet level"; catalog data explicitly includes GB01, GB02, GB02SH, GB03SL, GB03PH/SH, GB04, GB05, GB06 and GB03PL aliases. — [README](https://raw.githubusercontent.com/Dejniel/TiMini-Print/master/README.md); [repo API](https://api.github.com/repos/Dejniel/TiMini-Print)
- Menturan/inkless-studio (created 2026-11-30): AGPL-3.0 PWA; topics include gb01/gb02/gb03; its `classic-printers.md` (last updated 2026-12-02) is an explicit plan to add classic `51 78` support and documents GB03's start packet, status flags, CRC vectors, and timing. Notably, its author states **classic support is still a proposal and untested on real hardware**; GB-series printers are labeled "Experimental". — [repo README](https://raw.githubusercontent.com/Menturan/inkless-studio/main/README.md); [classic-printers.md](https://raw.githubusercontent.com/Menturan/inkless-studio/main/docs/design/classic-printers.md)
- RobertoMatarrese/ProxyPrinterService (2026-08): Android Print Service for GB01/GB02/GT01/GuKKK/Peripage/Paperang; reconstructs protocol from public docs, warns some model bytes are unverified. — [README](https://raw.githubusercontent.com/RobertoMatarrese/ProxyPrinterService/main/README.md)
- DL6ER/labelburg#336 (opened 2026-11-22): adds BLE cat-printer driver using Cat-Printer packets, kitty-printer status and TiMini-Print model data. — [PR #336](https://github.com/DL6ER/labelburg/pull/336)
- francisrath/pdb-print#22 (merged 2026-11-20): adds `51 78` cat-printer driver with flow control, A2/BF rows, status flags; job completion when buffer-empty notification arrives after busy. — [PR #22](https://github.com/francisrath/pdb-print/pull/22)
- `zmras/cat-printer-web` (2026-08): web app explicitly for "MX06/GB01-family" printers. — [repo API](https://api.github.com/repos/zmras/cat-printer-web)
- `loky98/printer-cat` (2026-10): PWA for "SC03h, GB01..." cat printers. — [repo API](https://api.github.com/repos/loky98/printer-cat)
- `cihanyakar/catprint` (2026-11): macOS CLI for GB01/GB02/GB03; documents 384-px conversion and the `51 78 AE30/AE01/AE02` BLE flow. — [README](https://raw.githubusercontent.com/cihanyakar/catprint/main/README.md)
- Earliest reverse-engineering: WerWolv/PythonCatPrinter (2021-04-28, MIT, 95 stars) for GB01/iPrint. — [repo API](https://api.github.com/repos/WerWolv/PythonCatPrinter)

### Inferences
- Community consensus converges on one classic protocol family for GB01/GB02/GB03, with per-model data tables rather than separate protocol implementations.
- The most reliable differentiation source is the TiMini vendor-app-derived profile data (speed, energy, chunk size, encoding, label flags) plus NaitLee's `is_new_kind` flag for GB03.

### Gaps
- No Reddit/Telegram/Gitee/CSDN/Jianshu threads were retrieved (websearch unavailable); no Chinese-language primary sources were examined.
- FCC/CE filings not located; manufacturer identity (OEM/ODM) remains undocumented beyond white-label app/package names.
- No retail product listings or manuals were retrieved, so branding claims (e.g. "Goojest", "Laka") cannot be confirmed.
