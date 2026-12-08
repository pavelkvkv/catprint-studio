//! Serializable barcode object and byte-input parsing.
//!
//! A code keeps the *draft* the user typed (`input`, `fields`) together with the
//! last successfully decoded `bytes`. Invalid drafts stay editable and survive
//! `.cprint` round-trips; the renderer uses `bytes` when `resolve()` fails.
//! Implemented: square DataMatrix, QR and Micro QR. `Code128`/`Aztec` are
//! reserved enumeration values for the next stage.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Barcode family. New variants are additive: no `.cprint` migration needed.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum CodeSymbology {
    /// Square ECC-200 DataMatrix.
    #[default]
    DataMatrix,
    Qr,
    MicroQr,
    Code128,
    Aztec,
}

impl CodeSymbology {
    pub fn label(self) -> &'static str {
        match self {
            Self::DataMatrix => "DataMatrix",
            Self::Qr => "QR",
            Self::MicroQr => "Микро-QR",
            Self::Code128 => "Code 128",
            Self::Aztec => "Aztec",
        }
    }
}

/// QR error correction level. Applies only to the QR family.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "UPPERCASE")]
pub enum QrEcLevel {
    L,
    #[default]
    M,
    Q,
    H,
}

impl QrEcLevel {
    pub fn label(self) -> &'static str {
        match self {
            Self::L => "L — 7%",
            Self::M => "M — 15%",
            Self::Q => "Q — 25%",
            Self::H => "H — 30%",
        }
    }
}

/// Micro QR version. `Auto` picks the smallest that fits the payload.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum MicroQrVersion {
    #[default]
    Auto,
    M1,
    M2,
    M3,
    M4,
}

impl MicroQrVersion {
    pub fn number(self) -> Option<i16> {
        match self {
            Self::Auto => None,
            Self::M1 => Some(1),
            Self::M2 => Some(2),
            Self::M3 => Some(3),
            Self::M4 => Some(4),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Авто",
            Self::M1 => "M1 (11×11)",
            Self::M2 => "M2 (13×13)",
            Self::M3 => "M3 (15×15)",
            Self::M4 => "M4 (17×17)",
        }
    }
}

/// How `input` is interpreted when no prefix template is selected.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum CodeInputFormat {
    /// HEX first, then padded strict base64, then UTF-8 text.
    #[default]
    Auto,
    Hex,
    Base64,
    /// Forces UTF-8 bytes verbatim, even for strings that look like base64.
    Text,
}

impl CodeInputFormat {
    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Авто (HEX/base64/текст)",
            Self::Hex => "HEX",
            Self::Base64 => "base64",
            Self::Text => "Текст (UTF-8)",
        }
    }
}

/// Text payload templates. The multiline input is the primary value (name,
/// e-mail address, SSID, phone number, URL); `fields` holds optional extras.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum CodePrefix {
    #[default]
    None,
    VCard,
    Mailto,
    Wifi,
    Tel,
    Url,
}

impl CodePrefix {
    pub fn label(self) -> &'static str {
        match self {
            Self::None => "Без префикса (байты)",
            Self::VCard => "vCard",
            Self::Mailto => "mailto",
            Self::Wifi => "Wi-Fi",
            Self::Tel => "tel",
            Self::Url => "URL",
        }
    }

    /// Label of the primary input and its example, shown as placeholder text.
    pub fn example(self) -> &'static str {
        match self {
            Self::None => "CAFEdeadbeef или SGVsbG8= или просто текст",
            Self::VCard => "Иван Иванов",
            Self::Mailto => "user@example.com",
            Self::Wifi => "MyNetwork",
            Self::Tel => "+79001234567",
            Self::Url => "example.com/price",
        }
    }

    /// Optional fields with their placeholders: (key, label, example).
    pub fn fields(self) -> &'static [(&'static str, &'static str, &'static str)] {
        match self {
            Self::None => &[],
            Self::VCard => &[
                ("phone", "Телефон", "+79001234567"),
                ("email", "E-mail", "user@example.com"),
                ("org", "Организация", "ООО «Пример»"),
            ],
            Self::Mailto => &[
                ("subject", "Тема", "Тема письма"),
                ("body", "Текст", "Привет!"),
            ],
            Self::Wifi => &[
                ("password", "Пароль", "secret"),
                ("auth", "Шифрование", "WPA"),
            ],
            Self::Tel | Self::Url => &[],
        }
    }

    fn primary_label(self) -> &'static str {
        match self {
            Self::VCard => "имя",
            Self::Mailto => "адрес",
            Self::Wifi => "SSID",
            Self::Tel => "номер",
            Self::Url => "URL",
            Self::None => "данные",
        }
    }
}

/// Problems with a draft. Displayed as a red line in the properties panel.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum CodeInputError {
    #[error("введите данные")]
    Empty,
    #[error("HEX: нечётное число полубайтов")]
    OddHexLength,
    #[error("HEX: неверный символ в позиции {0}")]
    InvalidHex(usize),
    #[error("base64: неверная последовательность или дополнение")]
    InvalidBase64,
    #[error("заполните поле «{0}»")]
    MissingField(&'static str),
    #[error("недопустимый перевод строки в поле «{0}»")]
    InvalidField(&'static str),
    #[error("символ {0} пока не поддерживается рендером")]
    UnsupportedSymbology(&'static str),
    #[error("уровень {0} недоступен для этого микро-QR")]
    IncompatibleMicroEc(&'static str),
    #[error("микро-QR M1 поддерживает только цифры")]
    MicroQrNumericOnly,
}

/// One editable barcode object. `bytes` is the last valid decoding, so a
/// half-typed HEX string does not erase the printed code.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct CodeObject {
    #[serde(default)]
    pub symbology: CodeSymbology,
    #[serde(default)]
    pub input_format: CodeInputFormat,
    #[serde(default)]
    pub prefix: CodePrefix,
    #[serde(default)]
    pub input: String,
    #[serde(default)]
    pub fields: BTreeMap<String, String>,
    #[serde(default)]
    pub bytes: Vec<u8>,
    #[serde(default = "default_module_dots")]
    pub module_dots: u32,
    #[serde(default = "default_quiet_zone_modules")]
    pub quiet_zone_modules: u32,
    /// QR family only. Additive field: old projects load with `M`.
    #[serde(default)]
    pub qr_ec_level: QrEcLevel,
    /// Micro QR version. Additive field: old projects load with `Auto`.
    #[serde(default)]
    pub micro_qr_version: MicroQrVersion,
}

pub fn default_module_dots() -> u32 {
    3
}

pub fn default_quiet_zone_modules() -> u32 {
    1
}

impl Default for CodeObject {
    fn default() -> Self {
        Self {
            symbology: CodeSymbology::DataMatrix,
            input_format: CodeInputFormat::Auto,
            prefix: CodePrefix::None,
            input: String::new(),
            fields: BTreeMap::new(),
            bytes: Vec::new(),
            module_dots: default_module_dots(),
            quiet_zone_modules: default_quiet_zone_modules(),
            qr_ec_level: QrEcLevel::M,
            micro_qr_version: MicroQrVersion::Auto,
        }
    }
}

impl CodeObject {
    /// Bytes to encode, or a validation error for the current draft.
    pub fn resolve(&self) -> Result<Vec<u8>, CodeInputError> {
        if self.prefix == CodePrefix::None {
            decode_input(&self.input, self.input_format)
        } else {
            let text = expand_prefix(self.prefix, &self.fields, &self.input)?;
            if text.is_empty() {
                Err(CodeInputError::Empty)
            } else {
                Ok(text.into_bytes())
            }
        }
    }

    /// Invalid combinations of symbology, EC level and version. Unlike a
    /// half-typed draft these are stable settings and should be shown inline.
    pub fn settings_error(&self) -> Option<CodeInputError> {
        match self.symbology {
            CodeSymbology::Code128 | CodeSymbology::Aztec => {
                Some(CodeInputError::UnsupportedSymbology(self.symbology.label()))
            }
            CodeSymbology::MicroQr => {
                let ec = self.qr_ec_level;
                if ec == QrEcLevel::H {
                    return Some(CodeInputError::IncompatibleMicroEc("H"));
                }
                if ec == QrEcLevel::Q
                    && !matches!(
                        self.micro_qr_version,
                        MicroQrVersion::Auto | MicroQrVersion::M4
                    )
                {
                    return Some(CodeInputError::IncompatibleMicroEc("Q"));
                }
                if self.micro_qr_version == MicroQrVersion::M1 {
                    // Judge the *payload*, not the parser result: a half-typed
                    // HEX draft has its own error and must not be reported as
                    // a numeric-mode violation.
                    let raw = self.input.trim();
                    let raw_digits = !raw.is_empty() && raw.bytes().all(|b| b.is_ascii_digit());
                    let saved_digits =
                        !self.bytes.is_empty() && self.bytes.iter().all(|b| b.is_ascii_digit());
                    if !raw_digits && !saved_digits {
                        return Some(CodeInputError::MicroQrNumericOnly);
                    }
                }
                None
            }
            CodeSymbology::DataMatrix | CodeSymbology::Qr => None,
        }
    }

    /// Full symbol side in printer dots for a known module count.
    pub fn side_dots(&self, modules: u32) -> Option<u32> {
        let quiet = self.quiet_zone_modules.checked_mul(2)?;
        let total = modules.checked_add(quiet)?;
        total.checked_mul(self.module_dots.max(1))
    }
}

fn hex_value(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn decode_hex(text: &str) -> Result<Vec<u8>, CodeInputError> {
    let text = text.trim();
    let text = text
        .strip_prefix("0x")
        .or_else(|| text.strip_prefix("0X"))
        .unwrap_or(text);
    let clean: Vec<u8> = text.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if clean.is_empty() {
        return Err(CodeInputError::Empty);
    }
    if !clean.len().is_multiple_of(2) {
        return Err(CodeInputError::OddHexLength);
    }
    let mut out = Vec::with_capacity(clean.len() / 2);
    for (chunk, pair) in clean.chunks(2).enumerate() {
        let base = chunk * 2;
        let hi = hex_value(pair[0]).ok_or(CodeInputError::InvalidHex(base))?;
        let lo = hex_value(pair[1]).ok_or(CodeInputError::InvalidHex(base + 1))?;
        out.push((hi << 4) | lo);
    }
    Ok(out)
}

fn base64_value(b: u8) -> Option<u8> {
    match b {
        b'A'..=b'Z' => Some(b - b'A'),
        b'a'..=b'z' => Some(b - b'a' + 26),
        b'0'..=b'9' => Some(b - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

/// Strict standard base64: no URL-safe alphabet, padding only at the end and
/// canonical (zero) unused bits. Whitespace is ignored.
fn decode_base64(text: &str) -> Result<Vec<u8>, CodeInputError> {
    let clean: Vec<u8> = text.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    let mut vals = Vec::with_capacity(clean.len());
    let mut padding = 0usize;
    for &b in &clean {
        if b == b'=' {
            padding += 1;
            if padding > 2 {
                return Err(CodeInputError::InvalidBase64);
            }
            continue;
        }
        // Any base64 character after padding is invalid.
        if padding > 0 {
            return Err(CodeInputError::InvalidBase64);
        }
        vals.push(base64_value(b).ok_or(CodeInputError::InvalidBase64)?);
    }
    if vals.len() % 4 == 1 {
        return Err(CodeInputError::InvalidBase64);
    }
    let expected_padding = (4 - vals.len() % 4) % 4;
    if padding != 0 && padding != expected_padding {
        return Err(CodeInputError::InvalidBase64);
    }
    if let Some(&last) = vals.last() {
        if expected_padding > 0 && last & ((1 << (expected_padding * 2)) - 1) != 0 {
            return Err(CodeInputError::InvalidBase64);
        }
    }
    let mut out = Vec::with_capacity(vals.len() * 3 / 4);
    for chunk in vals.chunks(4) {
        let bits = chunk.len() * 6;
        let mut acc = 0u32;
        for &v in chunk {
            acc = (acc << 6) | u32::from(v);
        }
        acc <<= 24 - bits;
        for i in 0..chunk.len() - 1 {
            out.push((acc >> (16 - 8 * i)) as u8);
        }
    }
    Ok(out)
}

fn looks_like_base64(text: &str) -> bool {
    let clean: Vec<u8> = text.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if clean.len() < 4 {
        return false;
    }
    let mut data_len = 0usize;
    let mut padding = 0usize;
    let mut saw_padding = false;
    for &b in &clean {
        if b == b'=' {
            saw_padding = true;
            padding += 1;
            if padding > 2 {
                return false;
            }
        } else {
            if saw_padding || base64_value(b).is_none() {
                return false;
            }
            data_len += 1;
        }
    }
    // Autodetect only accepts *padded* base64: ordinary English words are
    // valid base64 alphabet too, and must stay text unless the user explicitly
    // chooses the base64 format.
    padding > 0 && data_len >= 2 && padding == (4 - data_len % 4) % 4
}

/// Autodetect rule: `0x` prefix → HEX; all-HEX text → HEX (odd length is an
/// error, never truncated); padded strict base64 → bytes; otherwise UTF-8.
pub fn decode_input(input: &str, format: CodeInputFormat) -> Result<Vec<u8>, CodeInputError> {
    if format == CodeInputFormat::Text {
        // Verbatim: leading/trailing spaces are part of the payload.
        return if input.is_empty() {
            Err(CodeInputError::Empty)
        } else {
            Ok(input.as_bytes().to_vec())
        };
    }
    let text = input.trim();
    if text.is_empty() {
        return Err(CodeInputError::Empty);
    }
    match format {
        CodeInputFormat::Hex => decode_hex(text),
        CodeInputFormat::Base64 => decode_base64(text),
        CodeInputFormat::Text => unreachable!(),
        CodeInputFormat::Auto => {
            if text.starts_with("0x") || text.starts_with("0X") {
                return decode_hex(text);
            }
            if text.bytes().all(|b| hex_value(b).is_some()) {
                return decode_hex(text);
            }
            if looks_like_base64(text) {
                return decode_base64(text);
            }
            Ok(text.as_bytes().to_vec())
        }
    }
}

fn escape_vcard(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace(';', "\\;")
        .replace(',', "\\,")
        .replace("\r\n", "\\n")
        .replace(['\n', '\r'], "\\n")
}

fn escape_wifi(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace(';', "\\;")
        .replace(',', "\\,")
        .replace(':', "\\:")
        .replace('"', "\\\"")
}

fn percent_encode(value: &str, extra_keep: &[u8]) -> String {
    let mut out = String::new();
    for &b in value.as_bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) || extra_keep.contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn field<'a>(fields: &'a BTreeMap<String, String>, key: &str) -> Option<&'a str> {
    fields
        .get(key)
        .map(|value| value.trim())
        .filter(|v| !v.is_empty())
}

/// Expands a text template into the bytes that will actually be encoded.
/// The primary `body` value must be present for every prefix.
pub fn expand_prefix(
    prefix: CodePrefix,
    fields: &BTreeMap<String, String>,
    body: &str,
) -> Result<String, CodeInputError> {
    let body = body.trim();
    if body.is_empty() {
        return Err(CodeInputError::MissingField(prefix.primary_label()));
    }
    match prefix {
        CodePrefix::None => Ok(body.to_owned()),
        CodePrefix::VCard => {
            let mut out = String::from("BEGIN:VCARD\nVERSION:3.0\nFN:");
            out.push_str(&escape_vcard(body));
            out.push('\n');
            if let Some(phone) = field(fields, "phone") {
                out.push_str("TEL;TYPE=CELL:");
                out.push_str(&escape_vcard(phone));
                out.push('\n');
            }
            if let Some(email) = field(fields, "email") {
                out.push_str("EMAIL:");
                out.push_str(&escape_vcard(email));
                out.push('\n');
            }
            if let Some(org) = field(fields, "org") {
                out.push_str("ORG:");
                out.push_str(&escape_vcard(org));
                out.push('\n');
            }
            out.push_str("END:VCARD");
            Ok(out)
        }
        CodePrefix::Mailto => {
            let mut out = String::from("mailto:");
            out.push_str(&percent_encode(body, b"@+-."));
            if let Some(subject) = field(fields, "subject") {
                out.push_str("?subject=");
                out.push_str(&percent_encode(subject, b""));
                if let Some(text) = field(fields, "body") {
                    out.push_str("&body=");
                    out.push_str(&percent_encode(text, b""));
                }
            } else if let Some(text) = field(fields, "body") {
                out.push_str("?body=");
                out.push_str(&percent_encode(text, b""));
            }
            Ok(out)
        }
        CodePrefix::Wifi => {
            let auth = field(fields, "auth").unwrap_or("WPA");
            let password = field(fields, "password").unwrap_or("");
            // Wi-Fi escaping has no representation for a newline: silently
            // dropping it would describe a different network than the user typed.
            for (label, value) in [("Шифрование", auth), ("SSID", body), ("Пароль", password)]
            {
                if value.chars().any(|c| c == '\n' || c == '\r') {
                    return Err(CodeInputError::InvalidField(label));
                }
            }
            Ok(format!(
                "WIFI:T:{};S:{};P:{};;",
                escape_wifi(auth),
                escape_wifi(body),
                escape_wifi(password)
            ))
        }
        CodePrefix::Tel => Ok(format!("tel:{}", percent_encode(body, b"+"))),
        CodePrefix::Url => {
            let keep = b":/?&=%#@+-._~";
            let lower = body.to_ascii_lowercase();
            if let Some(rest) = lower
                .strip_prefix("http://")
                .or_else(|| lower.strip_prefix("https://"))
            {
                let scheme = &body[..body.len() - rest.len()];
                Ok(format!("{}{}", scheme, percent_encode(rest, keep)))
            } else {
                Ok(format!("https://{}", percent_encode(body, keep)))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_is_decoded_with_either_case_and_0x_prefix() {
        assert_eq!(
            decode_input("CAFE", CodeInputFormat::Auto).unwrap(),
            [0xca, 0xfe]
        );
        assert_eq!(
            decode_input("0xcafe", CodeInputFormat::Auto).unwrap(),
            [0xca, 0xfe]
        );
        assert_eq!(
            decode_input("de ad be ef", CodeInputFormat::Hex).unwrap(),
            [0xde, 0xad, 0xbe, 0xef]
        );
        assert_eq!(
            decode_input("0xCAFE", CodeInputFormat::Hex).unwrap(),
            [0xca, 0xfe]
        );
    }

    #[test]
    fn odd_hex_and_bad_digits_are_rejected_not_truncated() {
        assert_eq!(
            decode_input("CAF", CodeInputFormat::Auto),
            Err(CodeInputError::OddHexLength)
        );
        assert_eq!(
            decode_input("CAFZ", CodeInputFormat::Hex),
            Err(CodeInputError::InvalidHex(3))
        );
        assert_eq!(
            decode_input("", CodeInputFormat::Auto),
            Err(CodeInputError::Empty)
        );
    }

    #[test]
    fn base64_is_strict_and_autodetect_prefers_hex() {
        assert_eq!(
            decode_input("SGVsbG8=", CodeInputFormat::Auto).unwrap(),
            b"Hello"
        );
        assert_eq!(decode_input("QQ==", CodeInputFormat::Auto).unwrap(), b"A");
        assert_eq!(decode_input("QUI=", CodeInputFormat::Auto).unwrap(), b"AB");
        // Unpadded base64 is only decoded when the format is chosen explicitly;
        // in Auto it is ordinary text.
        assert_eq!(
            decode_input("SGVsbG8", CodeInputFormat::Base64).unwrap(),
            b"Hello"
        );
        assert_eq!(
            decode_input("SGVsbG8", CodeInputFormat::Auto).unwrap(),
            b"SGVsbG8"
        );
        assert_eq!(
            decode_input("deadbeef", CodeInputFormat::Auto).unwrap(),
            [0xde, 0xad, 0xbe, 0xef]
        );
        assert_eq!(
            decode_input("SGVsbG9=", CodeInputFormat::Auto),
            Err(CodeInputError::InvalidBase64)
        );
        assert_eq!(
            decode_input("AB", CodeInputFormat::Base64),
            Err(CodeInputError::InvalidBase64)
        );
        assert!(decode_input("SGVs-bG8=", CodeInputFormat::Base64).is_err());
    }

    #[test]
    fn arbitrary_text_falls_back_to_utf8_bytes() {
        for text in [
            "WIFI:T:WPA;S:сеть;P:пароль;;",
            "test",
            "user name",
            "Hello world",
        ] {
            assert_eq!(
                decode_input(text, CodeInputFormat::Auto).unwrap(),
                text.as_bytes(),
                "{text} must stay text"
            );
        }
        assert_eq!(
            decode_input("test", CodeInputFormat::Text).unwrap(),
            b"test"
        );
        assert_eq!(
            decode_input(" test ", CodeInputFormat::Text).unwrap(),
            b" test "
        );
    }

    #[test]
    fn prefixes_expand_with_examples_and_optional_fields() {
        let mut fields = BTreeMap::new();
        fields.insert("phone".into(), "+79001234567".into());
        fields.insert("email".into(), "a@b.c".into());
        let vcard = expand_prefix(CodePrefix::VCard, &fields, "Иван; Иванов").unwrap();
        assert!(vcard.starts_with("BEGIN:VCARD\nVERSION:3.0\nFN:Иван\\; Иванов\n"));
        assert!(vcard.contains("TEL;TYPE=CELL:+79001234567\n"));
        assert!(vcard.ends_with("END:VCARD"));

        assert_eq!(
            expand_prefix(CodePrefix::Wifi, &BTreeMap::new(), "My:Net").unwrap(),
            "WIFI:T:WPA;S:My\\:Net;P:;;"
        );
        assert_eq!(
            expand_prefix(CodePrefix::Wifi, &BTreeMap::new(), "SS\r\nID"),
            Err(CodeInputError::InvalidField("SSID"))
        );
        let mut newline_password = BTreeMap::new();
        newline_password.insert("password".to_owned(), "a\nb".to_owned());
        assert_eq!(
            expand_prefix(CodePrefix::Wifi, &newline_password, "Net"),
            Err(CodeInputError::InvalidField("Пароль"))
        );
        assert_eq!(
            expand_prefix(CodePrefix::Tel, &BTreeMap::new(), "+7 900").unwrap(),
            "tel:+7%20900"
        );
        assert_eq!(
            expand_prefix(CodePrefix::Url, &BTreeMap::new(), "example.com/a b").unwrap(),
            "https://example.com/a%20b"
        );
        assert_eq!(
            expand_prefix(CodePrefix::Mailto, &BTreeMap::new(), "a@b.c").unwrap(),
            "mailto:a@b.c"
        );
    }

    #[test]
    fn missing_primary_value_and_fields_are_validation_errors() {
        assert_eq!(
            expand_prefix(CodePrefix::Wifi, &BTreeMap::new(), "  "),
            Err(CodeInputError::MissingField("SSID"))
        );
        let code = CodeObject {
            prefix: CodePrefix::Wifi,
            input: "Net".into(),
            ..Default::default()
        };
        assert_eq!(code.resolve().unwrap(), b"WIFI:T:WPA;S:Net;P:;;");
    }

    #[test]
    fn invalid_draft_keeps_last_valid_bytes_and_defaults() {
        let code = CodeObject {
            bytes: vec![0xca, 0xfe],
            input: "CAF".into(),
            ..Default::default()
        };
        assert!(code.resolve().is_err());
        assert_eq!(code.bytes, [0xca, 0xfe]);
        assert_eq!(code.module_dots, 3);
        assert_eq!(code.quiet_zone_modules, 1);
        assert_eq!(code.side_dots(10), Some(36));
    }

    #[test]
    fn symbology_settings_validate_micro_qr_limits() {
        let base = CodeObject {
            input: "HELLO".into(),
            ..Default::default()
        };
        assert_eq!(base.settings_error(), None);
        assert_eq!(CodeSymbology::Qr.label(), "QR");

        let mut micro = CodeObject {
            symbology: CodeSymbology::MicroQr,
            ..base.clone()
        };
        assert_eq!(micro.settings_error(), None);
        micro.qr_ec_level = QrEcLevel::H;
        assert_eq!(
            micro.settings_error(),
            Some(CodeInputError::IncompatibleMicroEc("H"))
        );
        micro.qr_ec_level = QrEcLevel::Q;
        micro.micro_qr_version = MicroQrVersion::M2;
        assert_eq!(
            micro.settings_error(),
            Some(CodeInputError::IncompatibleMicroEc("Q"))
        );
        micro.micro_qr_version = MicroQrVersion::M4;
        assert_eq!(micro.settings_error(), None);

        let mut numeric = CodeObject {
            symbology: CodeSymbology::MicroQr,
            input: "12345".into(),
            input_format: CodeInputFormat::Text,
            micro_qr_version: MicroQrVersion::M1,
            ..Default::default()
        };
        assert_eq!(numeric.settings_error(), None);
        numeric.input = "HELLO".into();
        assert_eq!(
            numeric.settings_error(),
            Some(CodeInputError::MicroQrNumericOnly)
        );

        let reserved = CodeObject {
            symbology: CodeSymbology::Aztec,
            ..base
        };
        assert_eq!(
            reserved.settings_error(),
            Some(CodeInputError::UnsupportedSymbology("Aztec"))
        );
    }
}
