//! ESC/POS subset used by the YHK/WalkPrint printers.
//!
//! Reverse-engineered from the YHK-E19A hardware: opcodes and reply layouts
//! were measured against the real device (see `docs/PRINTER_E19A.md`).
//! Short command byte sequences are protocol facts; the implementation
//! (parsers, framing, error mapping) is original.
//!
//! All parsers work on raw reply bytes: devices pad replies with NULs and
//! sometimes mix ASCII fields with arbitrary bytes on the same line.

use std::time::Duration;

use cprint_doc::PackedRaster;

use crate::error::JobError;

pub const INIT: [u8; 2] = [0x1B, 0x40];
pub const STATUS_QUERY: [u8; 3] = [0x1E, 0x47, 0x03];
pub const SERIAL_QUERY: [u8; 3] = [0x1D, 0x67, 0x39];
pub const PRODUCT_QUERY: [u8; 3] = [0x1D, 0x67, 0x69];
pub const TEMP_QUERY: [u8; 3] = [0x1D, 0x67, 0x36];
pub const ERROR_QUERY: [u8; 3] = [0x1D, 0x67, 0x53];
/// Error code measured on the E19A when the cover is open or the tape is out
/// (the paper photo-interrupter cannot tell those apart).
pub const ERR_COVER_OR_NO_PAPER: u8 = 0x02;

/// `GS I F0 nn` — print density for the whole following job (WalkPrint's
/// `1D 49 F0 nn`).
///
/// Measured on the E19A (public id `0212`, SV `V1.01`): `0` is the lightest
/// visible strip, `30` is fully saturated, and values above `30` add heat but
/// no visible darkness. WalkPrint's own light/medium/dark presets are
/// `20`/`25`/`30`.
pub fn density(n: u8) -> [u8; 4] {
    [0x1D, 0x49, 0xF0, n]
}

/// `GS v 0 0 xL xH yL yH` — raster dimensions, little-endian.
pub fn raster_header(width_bytes: u16, height_rows: u16) -> [u8; 8] {
    let [xl, xh] = width_bytes.to_le_bytes();
    let [yl, yh] = height_rows.to_le_bytes();
    [0x1D, 0x76, 0x30, 0x00, xl, xh, yl, yh]
}

/// Safety cap for feed commands; a corrupt profile must not allocate gigabytes.
pub const MAX_FEED_LINES: u32 = 255;

/// LF × N — feeds `n` paper lines (clamped to [`MAX_FEED_LINES`]).
pub fn feed(n: u32) -> Vec<u8> {
    vec![0x0A; n.min(MAX_FEED_LINES) as usize]
}

/// `DLE EOT n` — real-time status request.
pub fn realtime(n: u8) -> [u8; 3] {
    [0x10, 0x04, n]
}

/// `GS I F0 19` — the canonical start-job command from the WalkPrint app.
pub fn start_job() -> [u8; 4] {
    density(0x19)
}

/// Decoded fields of the `1E 47 03` reply. Each field is parsed independently:
/// a damaged value must not discard the other ones.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StatusInfo {
    pub hv: Option<String>,
    pub sv: Option<String>,
    pub volt_mv: Option<u32>,
    pub dpi: Option<u32>,
}

/// Transfer settings of one print job. Defaults match the E19A profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JobOptions {
    pub density: u8,
    pub feed_lines: u32,
    pub chunk_bytes: usize,
    pub chunk_pause: Duration,
    pub width_dots: u32,
    /// Disconnect after a successful job (config `disconnect_after_job`).
    pub disconnect_after: bool,
}

impl Default for JobOptions {
    fn default() -> Self {
        Self {
            density: 25,
            feed_lines: 3,
            chunk_bytes: 500,
            chunk_pause: Duration::from_millis(100),
            width_dots: 384,
            disconnect_after: true,
        }
    }
}

/// Refuse invalid rasters before anything is written to the device.
///
/// A zero-height raster breaks the printer's state machine; a wrong width can
/// desynchronise the one-directional paper feed, so both are hard errors.
pub fn validate_raster(raster: &PackedRaster, width_dots: u32) -> Result<(), JobError> {
    if raster.height_rows == 0 {
        return Err(JobError::ZeroHeight);
    }
    if raster.width_bytes == 0 || raster.width_dots() == 0 {
        return Err(JobError::ZeroWidth);
    }
    if width_dots == 0 {
        return Err(JobError::InvalidProfileWidth);
    }
    if raster.width_dots() != width_dots {
        return Err(JobError::WidthMismatch {
            actual: raster.width_dots(),
            expected: width_dots,
        });
    }
    let expected = raster.width_bytes as usize * raster.height_rows as usize;
    if raster.data.len() != expected {
        return Err(JobError::DataLengthMismatch {
            actual: raster.data.len(),
            expected,
        });
    }
    if raster.is_empty() {
        return Err(JobError::EmptyRaster);
    }
    Ok(())
}

/// Full job byte stream: density → init → raster → feed (WalkPrint order).
pub fn build_job(raster: &PackedRaster, opts: &JobOptions) -> Result<Vec<u8>, JobError> {
    validate_raster(raster, opts.width_dots)?;
    if opts.feed_lines > MAX_FEED_LINES {
        return Err(JobError::Invalid(format!(
            "слишком большая подача после печати: {} строк (максимум {MAX_FEED_LINES})",
            opts.feed_lines
        )));
    }

    let mut out = Vec::with_capacity(6 + 8 + raster.data.len() + opts.feed_lines as usize);
    out.extend_from_slice(&density(opts.density));
    out.extend_from_slice(&INIT);
    out.extend_from_slice(&raster_header(raster.width_bytes, raster.height_rows));
    out.extend_from_slice(&raster.data);
    out.extend_from_slice(&feed(opts.feed_lines));
    Ok(out)
}

/// Parse `HV=…,SV=…,VOLT=…mv,DPI=…` replies. Control bytes (including NUL)
/// become separators, so junk around the fields is harmless.
pub fn parse_status(data: &[u8]) -> Option<StatusInfo> {
    let text = normalized(data);
    let info = StatusInfo {
        hv: ascii_field(&text, b"HV").map(str::to_owned),
        sv: ascii_field(&text, b"SV").map(str::to_owned),
        volt_mv: ascii_field(&text, b"VOLT").and_then(leading_uint),
        dpi: ascii_field(&text, b"DPI").and_then(leading_uint),
    };
    if info.hv.is_none() && info.sv.is_none() && info.volt_mv.is_none() && info.dpi.is_none() {
        None
    } else {
        Some(info)
    }
}

/// Parse `sn:CCHW26000101E19A.` replies.
pub fn parse_serial(data: &[u8]) -> Option<String> {
    let text = normalized(data);
    labeled_value(&text, &["sn", "serial"])
}

/// Parse `public id:0212.` replies.
pub fn parse_product(data: &[u8]) -> Option<String> {
    let text = normalized(data);
    labeled_value(&text, &["public id", "publicid"])
}

/// Parse `temp:31` / `temperature=31.5` replies (device-specific, best effort).
pub fn parse_temperature(data: &[u8]) -> Option<f32> {
    let text = normalized(data);
    let lower = text.to_ascii_lowercase();
    let idx = lower.find("temp")?;
    let mut rest = &text[idx + 4..];
    if rest.to_ascii_lowercase().starts_with("erature") {
        rest = &rest[7..];
    }
    let rest = rest.trim_start_matches(|c: char| c == ':' || c == '=' || c.is_whitespace());
    let number: String = rest
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.' || *c == '-')
        .collect();
    number.trim_end_matches('.').parse::<f32>().ok()
}

/// Parse the reply to the error-status query (`1D 67 53`).
///
/// The E19A answers with a **raw control byte**, not ASCII text. Measured on
/// hardware: `65 72 72 3A 02 2E` (`err:` `0x02` `.`) with the cover open and
/// `... 00 ...` with it closed. Byte `0x02` is reported by the paper
/// photo-interrupter, which trips both when the cover is lifted and when the
/// tape is absent.
///
/// Returns `None` when the reply has no recognizable `err:` frame; the caller
/// must also track whether the printer replied at all.
pub fn parse_error(data: &[u8]) -> Option<u8> {
    let mut pos = 0;
    while pos + 3 <= data.len() {
        let boundary = pos == 0 || {
            let prev = data[pos - 1];
            !(prev.is_ascii_alphanumeric() || prev == b'_')
        };
        if boundary && data[pos..pos + 3].eq_ignore_ascii_case(b"err") {
            let mut cursor = pos + 3;
            while cursor < data.len() && matches!(data[cursor], b' ' | b'\t') {
                cursor += 1;
            }
            if cursor < data.len() && matches!(data[cursor], b':' | b'=') {
                cursor += 1;
                while cursor < data.len() && matches!(data[cursor], b' ' | b'\t') {
                    cursor += 1;
                }
                // `err:.` (empty) and truncated frames carry no code.
                if cursor < data.len() && data[cursor] != b'.' {
                    return Some(data[cursor]);
                }
                return None;
            }
        }
        pos += 1;
    }
    None
}

/// Replace NUL and other control bytes with spaces while preserving UTF-8.
fn normalized(data: &[u8]) -> String {
    let cleaned: Vec<u8> = data
        .iter()
        .map(|b| if *b < 0x20 || *b == 0x7F { b' ' } else { *b })
        .collect();
    String::from_utf8_lossy(&cleaned).into_owned()
}

/// Find `KEY = value` case-insensitively. A key glued to another word (e.g.
/// `XXDPI=`) is not accepted; fields may be separated by commas or NULs.
fn ascii_field<'a>(text: &'a str, key: &[u8]) -> Option<&'a str> {
    let bytes = text.as_bytes();
    if key.is_empty() || bytes.len() < key.len() {
        return None;
    }
    for i in 0..=bytes.len() - key.len() {
        if i > 0 && (bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_') {
            continue;
        }
        if !bytes[i..i + key.len()].eq_ignore_ascii_case(key) {
            continue;
        }
        let mut cursor = i + key.len();
        while cursor < bytes.len() && bytes[cursor].is_ascii_whitespace() {
            cursor += 1;
        }
        if cursor >= bytes.len() || bytes[cursor] != b'=' {
            continue;
        }
        cursor += 1;
        while cursor < bytes.len() && bytes[cursor].is_ascii_whitespace() {
            cursor += 1;
        }
        let start = cursor;
        while cursor < bytes.len() && !matches!(bytes[cursor], b',' | b';' | b'\n' | b'\r' | b'\t')
        {
            // NUL-padded replies have no commas: stop at the next `KEY=`
            // instead of swallowing the remaining fields into this value.
            if bytes[cursor].is_ascii_whitespace() && field_start(bytes, cursor) {
                break;
            }
            cursor += 1;
        }
        let value = text[start..cursor].trim();
        if !value.is_empty() {
            return Some(value);
        }
    }
    None
}

/// True when `pos` starts a `KEY =` or `KEY:` token after optional spaces.
fn field_start(bytes: &[u8], mut pos: usize) -> bool {
    while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
        pos += 1;
    }
    let start = pos;
    while pos < bytes.len() && bytes[pos].is_ascii_alphanumeric() {
        pos += 1;
    }
    if pos == start {
        return false;
    }
    while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
        pos += 1;
    }
    pos < bytes.len() && matches!(bytes[pos], b'=' | b':')
}

/// Read the leading unsigned integer, tolerating spaces inside the number and
/// a unit suffix (`8200 mv`). Returns `None` on overflow or non-numeric input.
fn leading_uint(text: &str) -> Option<u32> {
    let mut value: u64 = 0;
    let mut seen = false;
    for ch in text.chars() {
        if ch.is_ascii_whitespace() {
            continue;
        }
        if !ch.is_ascii_digit() {
            break;
        }
        seen = true;
        value = value
            .saturating_mul(10)
            .saturating_add(u64::from(ch as u8 - b'0'));
        if value > u64::from(u32::MAX) {
            return None;
        }
    }
    seen.then_some(value as u32)
}

/// Find `label: value` or `label = value` and return a trimmed value without
/// the trailing full stop used by the firmware.
fn labeled_value(text: &str, labels: &[&str]) -> Option<String> {
    let bytes = text.as_bytes();
    for (i, _) in text.char_indices() {
        if i > 0 && (bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_') {
            continue;
        }
        for label in labels {
            let label_bytes = label.as_bytes();
            if bytes.len() - i < label_bytes.len()
                || !bytes[i..i + label_bytes.len()].eq_ignore_ascii_case(label_bytes)
            {
                continue;
            }
            let mut cursor = i + label_bytes.len();
            while cursor < bytes.len() && bytes[cursor].is_ascii_whitespace() {
                cursor += 1;
            }
            if cursor >= bytes.len() || !matches!(bytes[cursor], b':' | b'=') {
                continue;
            }
            cursor += 1;
            while cursor < bytes.len() && bytes[cursor].is_ascii_whitespace() {
                cursor += 1;
            }
            let start = cursor;
            while cursor < bytes.len() && !matches!(bytes[cursor], b',' | b';' | b'\n' | b'\r') {
                cursor += 1;
            }
            let value = std::str::from_utf8(&bytes[start..cursor])
                .unwrap_or("")
                .trim()
                .trim_end_matches('.')
                .trim();
            if !value.is_empty() {
                return Some(value.to_owned());
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02X}")).collect()
    }

    fn raster(rows: u16, fill: u8) -> PackedRaster {
        PackedRaster::new(2, rows, vec![fill; 2 * rows as usize]).unwrap()
    }

    #[test]
    fn command_builders_produce_golden_bytes() {
        assert_eq!(hex(&INIT), "1B40");
        assert_eq!(hex(&STATUS_QUERY), "1E4703");
        assert_eq!(hex(&SERIAL_QUERY), "1D6739");
        assert_eq!(hex(&PRODUCT_QUERY), "1D6769");
        assert_eq!(hex(&density(25)), "1D49F019");
        assert_eq!(hex(&density(30)), "1D49F01E");
        assert_eq!(hex(&start_job()), "1D49F019");
        assert_eq!(hex(&feed(3)), "0A0A0A");
        assert!(feed(0).is_empty());
        assert_eq!(hex(&realtime(1)), "100401");
        assert_eq!(hex(&realtime(4)), "100404");
        assert_eq!(hex(&raster_header(48, 12)), "1D76300030000C00");
        assert_eq!(hex(&raster_header(0x0102, 0x0304)), "1D76300002010403");
    }

    #[test]
    fn status_parser_handles_real_reply_and_garbage() {
        let real = b"HV=H1.0,SV=V1.01,VOLT=8200mv,DPI=384,\x00";
        assert_eq!(
            parse_status(real),
            Some(StatusInfo {
                hv: Some("H1.0".into()),
                sv: Some("V1.01".into()),
                volt_mv: Some(8200),
                dpi: Some(384),
            })
        );

        let noisy =
            b"\xff\xfe trash\0 HV = H2.0 ; SV = V9.99 ; VOLT = 8 200 mv ; DPI = 203 \0 junk";
        let parsed = parse_status(noisy).unwrap();
        assert_eq!(parsed.hv.as_deref(), Some("H2.0"));
        assert_eq!(parsed.sv.as_deref(), Some("V9.99"));
        assert_eq!(parsed.volt_mv, Some(8200));
        assert_eq!(parsed.dpi, Some(203));

        assert_eq!(parse_status(b"garbage\x00\xff"), None);
        assert_eq!(parse_status(&[]), None);
    }

    #[test]
    fn status_parser_handles_nul_separated_fields() {
        let reply = b"HV=H1.0\0SV=V1.01\0VOLT=8200mv\0DPI=384\0";
        let parsed = parse_status(reply).unwrap();
        assert_eq!(parsed.hv.as_deref(), Some("H1.0"));
        assert_eq!(parsed.sv.as_deref(), Some("V1.01"));
        assert_eq!(parsed.volt_mv, Some(8200));
        assert_eq!(parsed.dpi, Some(384));
    }

    #[test]
    fn status_fields_are_independent() {
        let partial = parse_status(b"\x00junk HDPI=9 DPI=384 VOLT=abc\0").unwrap();
        assert_eq!(partial.dpi, Some(384));
        assert_eq!(partial.volt_mv, None);
        assert_eq!(partial.hv, None);
        assert_eq!(partial.sv, None);

        let no_dpi = parse_status(b"SV=V1.01\0").unwrap();
        assert_eq!(no_dpi.sv.as_deref(), Some("V1.01"));
        assert_eq!(no_dpi.dpi, None);
        let overflow = parse_status(b"HV=H1.0,VOLT=4294967296mv").unwrap();
        assert_eq!(overflow.hv.as_deref(), Some("H1.0"));
        assert_eq!(overflow.volt_mv, None);
    }

    #[test]
    fn serial_and_product_parsers_handle_real_replies() {
        assert_eq!(
            parse_serial(b"sn:CCHW26000101E19A.\x00").as_deref(),
            Some("CCHW26000101E19A")
        );
        assert_eq!(
            parse_product(b"public id:0212.\x00").as_deref(),
            Some("0212")
        );
        assert_eq!(
            parse_serial(b"junk\xff SN = X7-9, tail\0").as_deref(),
            Some("X7-9")
        );
        assert_eq!(parse_product(b"public id = \0"), None);
        assert_eq!(parse_product(b"nonsense"), None);
        assert_eq!(parse_serial(&[]), None);
    }

    #[test]
    fn validator_rejects_bad_geometry_and_blank_rasters() {
        let good = raster(2, 0x55);
        assert_eq!(validate_raster(&good, 16), Ok(()));

        assert_eq!(
            validate_raster(
                &PackedRaster {
                    width_bytes: 2,
                    height_rows: 0,
                    data: vec![]
                },
                16
            ),
            Err(JobError::ZeroHeight)
        );
        assert_eq!(
            validate_raster(
                &PackedRaster {
                    width_bytes: 0,
                    height_rows: 1,
                    data: vec![]
                },
                16
            ),
            Err(JobError::ZeroWidth)
        );
        assert_eq!(
            validate_raster(&good, 0),
            Err(JobError::InvalidProfileWidth)
        );
        assert_eq!(
            validate_raster(&good, 24),
            Err(JobError::WidthMismatch {
                actual: 16,
                expected: 24
            })
        );
        assert_eq!(
            validate_raster(
                &PackedRaster {
                    width_bytes: 2,
                    height_rows: 3,
                    data: vec![1; 4]
                },
                16
            ),
            Err(JobError::DataLengthMismatch {
                actual: 4,
                expected: 6
            })
        );
        assert_eq!(
            validate_raster(&raster(2, 0), 16),
            Err(JobError::EmptyRaster)
        );
    }

    #[test]
    fn build_job_uses_walkprint_order() {
        let sample = PackedRaster::new(2, 2, vec![0xA5, 0x5A, 0xFF, 0x00]).unwrap();
        let opts = JobOptions {
            width_dots: 16,
            density: 30,
            feed_lines: 2,
            ..JobOptions::default()
        };

        let job = build_job(&sample, &opts).unwrap();
        assert_eq!(
            hex(&job),
            concat!("1D49F01E", "1B40", "1D76300002000200", "A55AFF00", "0A0A")
        );
        assert!(job.starts_with(&density(30)));
        assert_eq!(build_job(&raster(2, 0), &opts), Err(JobError::EmptyRaster));
        assert_eq!(build_job(&sample, &opts).unwrap().len(), 14 + 4 + 2);
    }

    #[test]
    fn defaults_match_e19a_profile() {
        let opts = JobOptions::default();
        assert_eq!(opts.density, 25);
        assert_eq!(opts.feed_lines, 3);
        assert_eq!(opts.chunk_bytes, 500);
        assert_eq!(opts.chunk_pause, Duration::from_millis(100));
        assert_eq!(opts.width_dots, 384);
    }
}

#[cfg(test)]
mod extra_tests {
    use super::*;

    #[test]
    fn parses_full_temperature_word() {
        assert_eq!(parse_temperature(b"temp:31\x00"), Some(31.0));
        assert_eq!(parse_temperature(b"temperature=31.5."), Some(31.5));
        assert_eq!(parse_temperature(b"TEMP 42"), Some(42.0));
        assert_eq!(parse_temperature(b"humidity=50"), None);
    }

    #[test]
    fn parses_binary_error_code() {
        // Real E19A replies: one raw control byte between `err:` and `.`.
        assert_eq!(parse_error(b"err:\x02.\x00"), Some(0x02));
        assert_eq!(parse_error(b"err:\x00."), Some(0x00));
        assert_eq!(parse_error(b"ERR = \x01."), Some(0x01));
        assert_eq!(parse_error(b"junk\x00err:\x02."), Some(0x02));
        assert_eq!(parse_error(b"err:."), None);
        assert_eq!(parse_error(b"err:"), None);
        assert_eq!(parse_error(b"error"), None);
        assert_eq!(parse_error(b""), None);
    }

    #[test]
    fn feed_is_bounded() {
        assert_eq!(feed(3), vec![0x0A; 3]);
        assert_eq!(feed(u32::MAX).len(), MAX_FEED_LINES as usize);
    }

    #[test]
    fn build_job_rejects_huge_feed() {
        use cprint_doc::PackedRaster;
        let raster = PackedRaster::new(1, 1, vec![0x80]).unwrap();
        let opts = JobOptions {
            feed_lines: MAX_FEED_LINES + 1,
            width_dots: 8,
            ..JobOptions::default()
        };
        assert!(build_job(&raster, &opts).is_err());
    }
}
