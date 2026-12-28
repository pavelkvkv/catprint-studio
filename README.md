# CatPrint Studio

[Русский](README.ru.md)

![CatPrint Studio](docs/screenshot.png)

CatPrint Studio is a desktop editor and thermal-print driver for the pocket-sized
**YHK-E19A** thermal printer (“Cat Printer”, YHK/WalkPrint family) on Linux/Wayland.
The canvas is both the editor and an exact 1-bit print preview: the bytes shown in
**Print** view are the bytes sent to the printer.

The application is written in Rust (egui/eframe, wgpu) and prints over Classic
Bluetooth RFCOMM (channel 2) without root and without CUPS.

> **Only one printer is supported — the YHK-E19A** (384 dots, 203 dpi, 57 mm paper;
> identifiers and protocol notes are in [the YHK-E19A notes](docs/PRINTER_E19A.md)).
> Other YHK/WalkPrint models are described by profiles in code, but have not been
> tested on hardware; printing to an untested model is at your own risk.
>
> Status: milestones M0–M5 and the interface redesign (R-31) are implemented. M6
> remains future work for grayscale printing (see [Roadmap](#roadmap)). Automated
> tests, golden rasters, and headless UI runs are green; remaining live-hardware
> checks are listed in the roadmap and linked documents.

## System requirements

| | Minimum | Recommended |
|---|---|---|
| OS | Linux with Wayland (X11 starts, but is not tested) | a current distribution with Wayland |
| Package | Debian `amd64` package (Ubuntu/Debian and derivatives) | same |
| Rust (source build) | 1.85+ | 1.93 (tested) |
| Window | 980×620 minimum (enforced by the application) | 1366×768 or larger; HiDPI supported |
| Bluetooth | Classic Bluetooth (BR/EDR), SPP/RFCOMM, running `bluetoothd` | built-in adapter with RFCOMM support |
| GPU | any adapter with wgpu (Vulkan or GL); software rendering is untested | Intel iGPU (tested: Iris Xe, Mesa driver) |
| Disk / RAM | not application-critical | a few hundred MB for crates when building from source |

Root rights are not required: printing uses an ordinary user-session RFCOMM socket.

## License

The code is distributed under the **MIT License** (see [LICENSE](LICENSE)).
Dependencies use MIT/Apache-2.0/BSD licenses; the vendored patches in
[`vendor/`](vendor/) retain their upstream licenses (see their READMEs).
Embedded fonts are listed in [NOTICE](NOTICE); most are under the SIL Open Font
License.

## Documentation

Most project documents are currently written in Russian.

| Document | Contents |
|---|---|
| [Specification (ТЗ)](docs/ТЗ_CatPrint_Studio.md) | Requirements, protocol, milestones, and acceptance criteria (v1.0) |
| [Architecture](docs/ARCHITECTURE.md) | Decisions, render pipeline, document model, undo, calibration |
| [Requirements traceability](docs/REQUIREMENTS_TRACE.md) | Status of R-01…R-31 and the live-printer acceptance checklist |
| [YHK-E19A notes](docs/PRINTER_E19A.md) | Device parameters, live measurements, calibration, and barcode print results |
| [DataMatrix padding research](docs/RESEARCH_DATAMATRIX_PADDING.md) | Why padding does not increase ECC share, and what to verify before implementing it |
| [Backlog](docs/BACKLOG.md) | Open tasks and priorities |
| [research_notes/](research_notes/), [reports/](reports/) | Raw dumps and analysis of the YHK/WalkPrint protocol family |
| [CLAUDE.md](CLAUDE.md) | Repository, SemVer, and publication rules |

## Features

- **Canvas editor**: images, text, shapes, drawing layers, and machine-readable
  codes (square and rectangular ECC-200 DataMatrix, QR, Micro QR, PDF417,
  MicroPDF417, Code 128, and Aztec); move, rotate, and resize with handles,
  snapping (Alt disables it), selection frame, the **Objects and Layers** panel
  (z-order, visibility, locking, renaming, drag-reorder), and undo/redo with
  coalescing for drags, resizes, and sliders. New objects are placed in the
  visible canvas area at a size appropriate for the current zoom.
- **Original / Print** (Tab or P): anti-aliased grayscale on the left and the
  final 1-bit raster on the right; a dot grid appears at zoom ≥400%.
- **Effects**: brightness, contrast, gamma, and invert; threshold,
  Floyd–Steinberg, Atkinson, and Bayer 4×4/8×8 quantization; Photo, Text,
  Logo, and Pixel-art presets. Everything is non-destructive.
- **Pixel-to-dot mode** for images: each source pixel becomes an integer
  k×k block, with nearest-neighbour scaling. Drawing layers remain a separate
  object type.
- **Text**: height in millimetres rather than points, font family with live
  previews, style, wrapping within the block, alignment, line spacing, and a
  minimum height while resizing with the mouse (with handle highlighting).
- **Print-head safety**: a hard mask guarantees that no bit outside the printable
  area reaches the raster under any settings (an invariant in the packer).
- **Printer profiles** (`YHK-E19A`, `Generic YHK/WalkPrint`, custom): DPI/width,
  RFCOMM channel, chunks/pauses, battery model (1S + voltage correction), and
  capabilities (grayscale, density effectiveness, retraction). Automatic
  selection by MAC → name → public ID → SV.
- **Printing**: job manager with chunks, progress in mm/%, cancellation between
  chunks, honest disconnect errors, a movable print dialog with thumbnail and
  warnings, and automatic reconnection before a print request when the printer
  is disconnected.
- **Auto-connect**: after a failed attempt, retries use doubling delays and stop
  when the configured total time budget expires. Opening the print dialog
  restarts the cycle; the optional anti-sleep wake periodically restarts it too.
  A successful connection ends the cycle.
- **`.cprint` projects**: ZIP (`project.json` plus original assets), atomic
  saving, autosave and crash recovery, PNG export, and raw ESC/POS `.bin` export.
- **System integration**: Wayland (winit), HiDPI, clipboard text/images through
  `arboard`, file drag-and-drop, native dialogs (`rfd`, XDG portal), `.desktop`
  entry, and `.cprint` MIME association.
- **Drawing**: select, hand, pencil, pixel pencil, eraser, and zoom tools;
  non-destructive strokes in source coordinates, brush size, Shift for a straight
  line, Ctrl for 90° steps, stroke clearing, and undo. A paint layer can be
  created without importing an image.
- **Guides and rulers**: pull guides from either ruler, drag them, and drop them
  back onto a ruler to remove them; each marker sits on its corresponding ruler.
- **Paper tools**: fit content to the canvas, grow or shrink the canvas around
  objects with a configurable margin (2 mm by default), and clipping checks by
  bounding box or by real ink pixels.
- **Printer status**: battery percentage, temperature, paper/cover state, a
  10-second status poll, and configurable idle disconnect.
- **Auto-update**: checks GitHub Releases once every 7 days, shows a popup with
  release notes, downloads the `.deb`, verifies its SHA-256, installs it via
  `pkexec` (root password prompt) and restarts. Can be disabled in
  “Settings → Updates”, which also has a “Check now” button.

## Build and run

Rust 1.85+ (tested on 1.93) and Wayland development packages are required:

```bash
# Debian/Ubuntu example
sudo apt install build-essential pkg-config libwayland-dev libxkbcommon-dev \
                 libssl-dev libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev

cargo build --release
./target/release/catprint-studio
```

Or use `cargo run --release`. The application is Wayland-first; the X11 backend
is included as a debugging fallback but is not required.

Optional `.cprint` association and icon installation:

```bash
install -Dm644 packaging/catprint-studio.desktop \
  ~/.local/share/applications/catprint-studio.desktop
install -Dm644 packaging/icons/catprint-studio.svg \
  ~/.local/share/icons/hicolor/scalable/apps/catprint-studio.svg
install -Dm644 packaging/application-x-cprint.xml \
  ~/.local/share/mime/packages/application-x-cprint.xml
update-mime-database ~/.local/share/mime
update-desktop-database ~/.local/share/applications
```

Bluetooth: `bluetoothd` must be running and the printer switched on. Root is not
needed — an ordinary RFCOMM socket is used (as in `catprinter.py`). The device
keeps one connection; on `EBUSY`/`EAGAIN`/`EHOSTDOWN`/`EHOSTUNREACH`/
`ENETUNREACH` or timeout, connection retries use a 1.5 s pause (up to 8 attempts
in the transport layer). This matters immediately after wake-up: the printer may
report “Host is down” for a few seconds until the BR/EDR page succeeds.

## Quick start

1. Click **Connect** in the top bar (discovery through `bluetoothctl`, about
   8 seconds) or **Discover printers** in Settings. The profile is selected
   automatically.
2. Drag an image into the window, use **Add image**, or press Ctrl+V.
3. Add text, set its height in millimetres, and choose a font.
4. Switch to **Print** (P) and verify that the raster looks as intended.
5. Press Ctrl+P → **Print**. The printer is disconnected automatically after
   the job when that option is enabled.

Keyboard shortcuts are listed in §2.8 of the specification and in the
application menu (Ctrl+Z/Shift+Z, Ctrl+S/O/N/P, Tab/P, Delete, arrows,
Ctrl+0/1, Ctrl+L, F2, Esc).

## Architecture

```text
app (catprint-studio)  — eframe UI, canvas, panels, dialogs, background rendering
 ├─ cprint-doc        — document model, undo/redo, `.cprint` (ZIP)
 ├─ cprint-config     — DeviceProfile, PaperProfile, 1S battery, XDG/TOML
 ├─ cprint-render     — effects, resize, dithering, text, mask, packing
 └─ cprint-printer    — ESC/POS, RFCOMM, discovery, job manager
```

Dependency rule: `render` and `printer` do not know about egui; `doc` does not
know about transport. The only contract between editor and printer is
`PackedRaster` (MSB-first, 1 = ink, rotated 180°). See
[`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) for the decisions.

## Configuration (XDG)

- `$XDG_CONFIG_HOME/catprint-studio/config.toml` — active profile, printing,
  editor.
- `.../device_profiles.toml`, `.../paper_profiles.toml` — user profiles and
  presets (built-ins are always available and cannot be deleted).
- `$XDG_STATE_HOME/catprint-studio/` — `state.json` (window, recent files,
  last MAC), `autosave.cprint`, and `catprint-studio.log`.

## Debian package and releases

```bash
# Build .deb into dist/
scripts/build-deb.sh
# result: dist/catprint-studio_X.Y.Z-N_amd64.deb

# Install the package
sudo apt install ./dist/catprint-studio_*_amd64.deb
```

The project version is SemVer in `Cargo.toml`; the build number is in
`BUILD_NUMBER`:

```bash
scripts/version.sh current
scripts/version.sh bump patch|minor|major
scripts/release.sh --bump minor   # tests, .deb, commit, tag, push, GitHub Release
```

Releases are published to `pavelkvkv/catprint-studio` with the `.deb` and its
`.sha256` file attached. The token comes from the git credential store or
`GH_TOKEN`; see [CLAUDE.md](CLAUDE.md) for details and for the
major/minor/patch rules. The installed app checks the latest release once every
7 days and offers to update itself; installing requires `pkexec` (polkit) and
`apt`, listed in the package dependencies.

## Tests

```bash
cargo test --workspace
```

Coverage includes the protocol (golden command bytes and parsers for real
replies), raster packing and the paper mask (property test: “no bit outside the
area”), dithering, effects, resize, text, the render pipeline, undo/coalescing,
ZIP project round-trip and migration, profile matching, 1S/2S battery, XDG,
mock transport (success, cancel, disconnect, timeout, EBUSY retry), GrayEncoder,
and barcodes (golden files plus decoder round-trips for PDF417, Code 128, and
Aztec).

## Hardware and protocol

The target device is the `YHK-E19A` (Classic Bluetooth SPP, RFCOMM channel 2):
384 dots × 203 dpi, 48 bytes per row, MSB-first, 1 = black. Commands, firmware,
live measurements, and device-specific behavior are documented in
[the YHK-E19A notes](docs/PRINTER_E19A.md); raw dumps are in `research_notes/`
and `reports/`. `catprinter.py` remains the reference CLI prototype and the
source of golden bytes.

## Roadmap

Work is grouped by readiness rather than by the internal requirement IDs. The
maintained task list remains in [docs/BACKLOG.md](docs/BACKLOG.md); requirement
status lives in [docs/REQUIREMENTS_TRACE.md](docs/REQUIREMENTS_TRACE.md).

### Next validation and reliability work

- Finish live calibration for the narrow 40/30 mm paper presets and measure
  `volt_scale` on hardware.
- Complete the remaining physical acceptance checks: scanner verification for
  Micro QR and the rectangular DataMatrix forms, and printer/scanner checks for
  PDF417, MicroPDF417, Code 128, and Aztec.
- Move `rfd` file dialogs off the UI thread (backlog #17), so environments
  without an XDG portal do not freeze while a dialog is open.

### Planned editor improvements

- Incremental tile rendering (R-21) for larger documents; full regeneration with
  generation checks and debounce remains the current default.
- Direct on-canvas text editing (R-24); double-clicking currently focuses the
  text field in the properties panel.
- Embed the used font in `.cprint` projects (R-25); projects currently store
  family and style and fall back with a warning when a font is missing.
- Advanced drawing tools (backlog #16): richer brushes, stamps, and WordArt.
  Pencil, pixel pencil, and eraser are already available.
- Barcode finishing work: captions and a non-standard centre cut-out, after
  scanner verification establishes that the symbols remain readable.

### Firmware-dependent future work (M6)

- Activate `GrayEncoder` (`1D 78`) only when a future firmware/profile explicitly
  permits it. The encoder and tests exist, but the current E19A firmware does
  not accept the command, so grayscale mode stays disabled by capability.
- Add a printer speed command only after its exact format is confirmed for the
  target firmware; the configuration field exists but intentionally sends
  nothing today.

## Repository layout

- `app/` — GUI; `crates/` — doc/config/render/printer libraries.
- `vendor/egui-winit/` — local patch for Ctrl+V with an image clipboard (see
  `vendor/egui-winit/README.catprint.md`); `vendor/pdf417/` — local patch to the
  PDF417/MicroPDF417 encoder (see `vendor/pdf417/README.catprint.md`).
- `packaging/` — `.desktop` entry and `application/x-cprint` MIME type;
  `catprinter.py` — reference CLI (scan/info/status/print/feed/raw).
- See [Documentation](#documentation) above for the full document index.
