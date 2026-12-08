//! Serializable barcode object and byte-input parsing.
//!
//! A code keeps the *draft* the user typed (`input`, `fields`) together with the
//! last successfully decoded `bytes`. Invalid drafts stay editable and survive
//! `.cprint` round-trips; the renderer uses `bytes` when `resolve()` fails.
//! Implemented: DataMatrix ECC-200 (square or one of six standard rectangles),
//! QR, Micro QR, PDF417, MicroPDF417, Code 128 and Aztec.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Barcode family. New variants are additive: no `.cprint` migration needed.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
#[serde(rename_all = "snake_case")]
pub enum CodeSymbology {
    /// Square ECC-200 DataMatrix.
    #[default]
    DataMatrix,
    Qr,
    MicroQr,
    Pdf417,
    MicroPdf417,
    Code128,
    Aztec,
}

impl CodeSymbology {
    pub fn label(self) -> &'static str {
        match self {
            Self::DataMatrix => "DataMatrix",
            Self::Qr => "QR",
            Self::MicroQr => "Микро-QR",
            Self::Pdf417 => "PDF417",
            Self::MicroPdf417 => "Микро-PDF417",
            Self::Code128 => "Code 128",
            Self::Aztec => "Aztec",
        }
    }

    /// Whether this symbology can actually be encoded today.
    pub const fn implemented(self) -> bool {
        matches!(
            self,
            Self::DataMatrix
                | Self::Qr
                | Self::MicroQr
                | Self::Pdf417
                | Self::MicroPdf417
                | Self::Code128
                | Self::Aztec
        )
    }
}

/// Quiet margin above and below a symbol. Code 128 is one-dimensional, so it
/// only keeps the horizontal margin; the renderer must use the same rule.
pub fn vertical_quiet_zone_modules(symbology: CodeSymbology, quiet: u32) -> u32 {
    match symbology {
        CodeSymbology::Code128 => 0,
        _ => quiet,
    }
}

/// QR error correction level. Applies only to the QR family.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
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
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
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

/// DataMatrix ECC-200 symbol. `Square` preserves the previous auto choice
/// among square sizes; the other choices are the six standard ISO 16022
/// rectangles. Labels use ISO's rows×cols order, while [`Self::module_size`]
/// returns `(cols, rows)` to match the raster layout.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
#[serde(rename_all = "snake_case")]
pub enum DataMatrixSymbol {
    #[default]
    Square,
    Rect8x18,
    Rect8x32,
    Rect12x26,
    Rect12x36,
    Rect16x36,
    Rect16x48,
}

impl DataMatrixSymbol {
    /// Every choice offered in properties, in display order.
    pub const fn all() -> [Self; 7] {
        [
            Self::Square,
            Self::Rect8x18,
            Self::Rect8x32,
            Self::Rect12x26,
            Self::Rect12x36,
            Self::Rect16x36,
            Self::Rect16x48,
        ]
    }

    pub const fn is_square(&self) -> bool {
        matches!(self, Self::Square)
    }

    /// Explicit module grid as `(cols, rows)`, or `None` for auto-square.
    pub const fn module_size(self) -> Option<(u32, u32)> {
        match self {
            Self::Square => None,
            Self::Rect8x18 => Some((18, 8)),
            Self::Rect8x32 => Some((32, 8)),
            Self::Rect12x26 => Some((26, 12)),
            Self::Rect12x36 => Some((36, 12)),
            Self::Rect16x36 => Some((36, 16)),
            Self::Rect16x48 => Some((48, 16)),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Square => "Квадрат (авто)",
            Self::Rect8x18 => "8×18",
            Self::Rect8x32 => "8×32",
            Self::Rect12x26 => "12×26",
            Self::Rect12x36 => "12×36",
            Self::Rect16x36 => "16×36",
            Self::Rect16x48 => "16×48",
        }
    }
}

/// Encoded module grid. Codes are no longer assumed to be square; QR and
/// Micro QR still produce a square grid, as does square DataMatrix.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModuleGrid {
    pub cols: u32,
    pub rows: u32,
}

impl ModuleGrid {
    pub const fn square(side: u32) -> Self {
        Self {
            cols: side,
            rows: side,
        }
    }

    pub const fn is_square(self) -> bool {
        self.cols == self.rows
    }
}

/// One selectable QR-family setting: either a full-QR EC level or one valid
/// Micro QR version+EC pair. This is a *derived* UI choice, not a serialized
/// field: the document keeps `qr_ec_level` and `micro_qr_version` as before,
/// so old `.cprint` files and undo snapshots need no migration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QrCodeOption {
    QrL,
    QrM,
    QrQ,
    QrH,
    MicroAutoL,
    MicroAutoM,
    MicroAutoQ,
    /// M1 is detection-only; its stored EC value is irrelevant to the encoder.
    MicroM1,
    MicroM2L,
    MicroM2M,
    MicroM3L,
    MicroM3M,
    MicroM4L,
    MicroM4M,
    MicroM4Q,
}

impl QrCodeOption {
    /// All choices shown in properties, including QR levels and Micro QR modes.
    pub const fn all() -> [Self; 15] {
        [
            Self::QrL,
            Self::QrM,
            Self::QrQ,
            Self::QrH,
            Self::MicroAutoL,
            Self::MicroAutoM,
            Self::MicroAutoQ,
            Self::MicroM1,
            Self::MicroM2L,
            Self::MicroM2M,
            Self::MicroM3L,
            Self::MicroM3M,
            Self::MicroM4L,
            Self::MicroM4M,
            Self::MicroM4Q,
        ]
    }

    /// The two stored values this choice writes. Full QR leaves the Micro QR
    /// version alone; M1 stores M as a neutral value (the encoder ignores it).
    pub const fn settings(self) -> (QrEcLevel, MicroQrVersion) {
        match self {
            Self::QrL => (QrEcLevel::L, MicroQrVersion::Auto),
            Self::QrM => (QrEcLevel::M, MicroQrVersion::Auto),
            Self::QrQ => (QrEcLevel::Q, MicroQrVersion::Auto),
            Self::QrH => (QrEcLevel::H, MicroQrVersion::Auto),
            Self::MicroAutoL => (QrEcLevel::L, MicroQrVersion::Auto),
            Self::MicroAutoM => (QrEcLevel::M, MicroQrVersion::Auto),
            Self::MicroAutoQ => (QrEcLevel::Q, MicroQrVersion::Auto),
            Self::MicroM1 => (QrEcLevel::M, MicroQrVersion::M1),
            Self::MicroM2L => (QrEcLevel::L, MicroQrVersion::M2),
            Self::MicroM2M => (QrEcLevel::M, MicroQrVersion::M2),
            Self::MicroM3L => (QrEcLevel::L, MicroQrVersion::M3),
            Self::MicroM3M => (QrEcLevel::M, MicroQrVersion::M3),
            Self::MicroM4L => (QrEcLevel::L, MicroQrVersion::M4),
            Self::MicroM4M => (QrEcLevel::M, MicroQrVersion::M4),
            Self::MicroM4Q => (QrEcLevel::Q, MicroQrVersion::M4),
        }
    }

    pub const fn symbology(self) -> CodeSymbology {
        match self {
            Self::QrL | Self::QrM | Self::QrQ | Self::QrH => CodeSymbology::Qr,
            _ => CodeSymbology::MicroQr,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::QrL => "L",
            Self::QrM => "M",
            Self::QrQ => "Q",
            Self::QrH => "H",
            Self::MicroAutoL => "Авто · L",
            Self::MicroAutoM => "Авто · M",
            Self::MicroAutoQ => "Авто · Q",
            Self::MicroM1 => "M1 · обн.",
            Self::MicroM2L => "M2 · L",
            Self::MicroM2M => "M2 · M",
            Self::MicroM3L => "M3 · L",
            Self::MicroM3M => "M3 · M",
            Self::MicroM4L => "M4 · L",
            Self::MicroM4M => "M4 · M",
            Self::MicroM4Q => "M4 · Q",
        }
    }

    pub const fn hint(self) -> &'static str {
        match self {
            Self::MicroM1 => "M1: только цифры, обнаружение ошибок без коррекции",
            Self::MicroAutoQ => "Авто с Q выбирает M4, потому что только M4 поддерживает Q",
            _ => "",
        }
    }

    /// Inapplicable choices stay visible in properties but are disabled.
    pub fn enabled_for(self, code: &CodeObject) -> bool {
        if self.symbology() != code.symbology {
            return false;
        }
        if self.symbology() == CodeSymbology::MicroQr {
            let (level, version) = self.settings();
            if micro_qr_incompatible_ec(version, level).is_some() {
                return false;
            }
            if version == MicroQrVersion::M1 && !code.micro_payload_is_numeric() {
                return false;
            }
        }
        true
    }
}

/// The level that a Micro QR version cannot carry, if any. Shared by the model
/// validation and the property rows so the two cannot drift apart.
pub fn micro_qr_incompatible_ec(version: MicroQrVersion, level: QrEcLevel) -> Option<&'static str> {
    if level == QrEcLevel::H {
        return Some("H");
    }
    if level == QrEcLevel::Q && !matches!(version, MicroQrVersion::Auto | MicroQrVersion::M4) {
        return Some("Q");
    }
    None
}

/// How `input` is interpreted when no prefix template is selected.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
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
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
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
                ("note", "Заметка", "Пропуск до 20.12"),
            ],
            Self::Mailto => &[
                ("subject", "Тема", "Тема письма"),
                ("body", "Заметка (текст письма)", "Привет!"),
            ],
            Self::Wifi => &[
                ("password", "Пароль", "secret"),
                ("auth", "Шифрование", "WPA"),
            ],
            Self::Tel | Self::Url => &[],
        }
    }

    /// Visible label of the main input. Also used in the missing-field error.
    pub fn primary_label(self) -> &'static str {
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
    /// Vertical module size when [`Self::lock_aspect`] is false. `None` (old
    /// projects) follows `module_dots`. Additive field, no migration.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub module_dots_y: Option<u32>,
    /// Square modules by default. Unlocking allows stretching a symbol so one
    /// cell covers several dots horizontally and a different number vertically.
    #[serde(default = "default_true", skip_serializing_if = "is_true")]
    pub lock_aspect: bool,
    #[serde(default = "default_quiet_zone_modules")]
    pub quiet_zone_modules: u32,
    /// QR family only. Additive field: old projects load with `M`.
    #[serde(default)]
    pub qr_ec_level: QrEcLevel,
    /// Micro QR version. Additive field: old projects load with `Auto`.
    #[serde(default)]
    pub micro_qr_version: MicroQrVersion,
    /// DataMatrix symbol shape. Additive field: old projects load as `Square`
    /// and serialize without it, so existing `.cprint` files are unchanged.
    #[serde(default, skip_serializing_if = "DataMatrixSymbol::is_square")]
    pub data_matrix_symbol: DataMatrixSymbol,
}

pub fn default_module_dots() -> u32 {
    3
}

fn default_true() -> bool {
    true
}

fn is_true(value: &bool) -> bool {
    *value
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
            module_dots_y: None,
            lock_aspect: true,
            quiet_zone_modules: default_quiet_zone_modules(),
            qr_ec_level: QrEcLevel::M,
            micro_qr_version: MicroQrVersion::Auto,
            data_matrix_symbol: DataMatrixSymbol::Square,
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
    /// `data_matrix_symbol` is shape, not validity: like the QR settings it is
    /// ignored by other symbologies, so old projects never gain a false error.
    pub fn settings_error(&self) -> Option<CodeInputError> {
        match self.symbology {
            CodeSymbology::MicroQr => {
                if let Some(level) =
                    micro_qr_incompatible_ec(self.micro_qr_version, self.qr_ec_level)
                {
                    return Some(CodeInputError::IncompatibleMicroEc(level));
                }
                if self.micro_qr_version == MicroQrVersion::M1 && !self.micro_payload_is_numeric() {
                    return Some(CodeInputError::MicroQrNumericOnly);
                }
                None
            }
            CodeSymbology::DataMatrix
            | CodeSymbology::Qr
            | CodeSymbology::Pdf417
            | CodeSymbology::MicroPdf417
            | CodeSymbology::Code128
            | CodeSymbology::Aztec => None,
        }
    }

    /// M1 only carries ASCII digits. Judge the bytes that will actually be
    /// encoded: format autodetection and prefix expansion both change them.
    /// A half-typed draft has its own parse error, so fall back to the last
    /// valid bytes in that case instead of adding a second, misleading error.
    pub fn micro_payload_is_numeric(&self) -> bool {
        match self.resolve() {
            Ok(bytes) => !bytes.is_empty() && bytes.iter().all(|b| b.is_ascii_digit()),
            Err(_) => !self.bytes.is_empty() && self.bytes.iter().all(|b| b.is_ascii_digit()),
        }
    }

    /// Apply one combined QR-family choice. Returns `false` when the choice is
    /// for another symbology or is already active. Full QR leaves the Micro QR
    /// version untouched; a Micro QR choice writes both stored fields at once.
    pub fn apply_qr_option(&mut self, option: QrCodeOption) -> bool {
        if option.symbology() != self.symbology {
            return false;
        }
        let (level, version) = option.settings();
        match option.symbology() {
            CodeSymbology::Qr => {
                if self.qr_ec_level == level {
                    return false;
                }
                self.qr_ec_level = level;
            }
            CodeSymbology::MicroQr => {
                if (self.qr_ec_level, self.micro_qr_version) == (level, version) {
                    return false;
                }
                // M1 ignores EC in the encoder. Re-applying M1 to an already
                // valid M1 object must not create a no-op undo entry. For all
                // other versions the EC alone is a real, separate choice.
                if version == MicroQrVersion::M1
                    && self.micro_qr_version == MicroQrVersion::M1
                    && micro_qr_incompatible_ec(version, self.qr_ec_level).is_none()
                {
                    return false;
                }
                self.qr_ec_level = level;
                self.micro_qr_version = version;
            }
            _ => return false,
        }
        true
    }

    /// Horizontal module size in printer dots.
    pub fn module_dots_x(&self) -> u32 {
        self.module_dots.max(1)
    }

    /// Vertical module size in printer dots. Locked symbols stay square.
    pub fn module_dots_y(&self) -> u32 {
        if self.lock_aspect {
            self.module_dots_x()
        } else {
            self.module_dots_y
                .unwrap_or_else(|| self.module_dots_x())
                .max(1)
        }
    }

    /// Quiet zone modules above and below the symbol. Code 128 needs the
    /// margin beside the bars only, so its raster has no vertical margin.
    pub fn quiet_zone_y_modules(&self) -> u32 {
        vertical_quiet_zone_modules(self.symbology, self.quiet_zone_modules)
    }

    /// Full symbol extent in printer dots for a module grid. The horizontal
    /// quiet zone is added on both sides; a 1D symbol has no vertical one.
    pub fn extent_dots(&self, cols: u32, rows: u32) -> Option<(u32, u32)> {
        let quiet_x = self.quiet_zone_modules.checked_mul(2)?;
        let quiet_y = self.quiet_zone_y_modules().checked_mul(2)?;
        let width = cols
            .checked_add(quiet_x)?
            .checked_mul(self.module_dots_x())?;
        let height = rows
            .checked_add(quiet_y)?
            .checked_mul(self.module_dots_y())?;
        Some((width, height))
    }

    /// Square helper kept for QR, Micro QR and square DataMatrix callers.
    pub fn side_dots(&self, modules: u32) -> Option<u32> {
        self.extent_dots(modules, modules).map(|(width, _)| width)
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
            if let Some(note) = field(fields, "note") {
                out.push_str("NOTE:");
                out.push_str(&escape_vcard(note));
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
    fn vcard_note_is_escaped_and_skipped_when_empty() {
        let mut fields = BTreeMap::new();
        fields.insert("note".into(), "a\\b;c,d\ne".into());
        let vcard = expand_prefix(CodePrefix::VCard, &fields, "Иван").unwrap();
        assert!(vcard.contains("NOTE:a\\\\b\\;c\\,d\\ne\n"));

        fields.insert("note".into(), "  ".into());
        let vcard = expand_prefix(CodePrefix::VCard, &fields, "Иван").unwrap();
        assert!(!vcard.contains("NOTE:"));
    }

    #[test]
    fn every_offered_prefix_field_reaches_the_payload() {
        for prefix in [
            CodePrefix::None,
            CodePrefix::VCard,
            CodePrefix::Mailto,
            CodePrefix::Wifi,
            CodePrefix::Tel,
            CodePrefix::Url,
        ] {
            assert!(!prefix.primary_label().is_empty());
            for (key, _, _) in prefix.fields() {
                let mut fields = BTreeMap::new();
                fields.insert((*key).to_owned(), "SENTINEL".to_owned());
                let payload = expand_prefix(prefix, &fields, "base").unwrap();
                assert!(payload.contains("SENTINEL"), "{prefix:?}/{key}");
            }
        }
        assert_eq!(CodePrefix::Wifi.primary_label(), "SSID");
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
    fn data_matrix_symbols_cover_only_six_standard_rectangles() {
        assert_eq!(DataMatrixSymbol::all().len(), 7);
        assert_eq!(DataMatrixSymbol::default(), DataMatrixSymbol::Square);
        assert!(DataMatrixSymbol::Square.is_square());
        assert_eq!(DataMatrixSymbol::Square.module_size(), None);
        assert_eq!(DataMatrixSymbol::Square.label(), "Квадрат (авто)");
        for (symbol, size, label) in [
            (DataMatrixSymbol::Rect8x18, (18, 8), "8×18"),
            (DataMatrixSymbol::Rect8x32, (32, 8), "8×32"),
            (DataMatrixSymbol::Rect12x26, (26, 12), "12×26"),
            (DataMatrixSymbol::Rect12x36, (36, 12), "12×36"),
            (DataMatrixSymbol::Rect16x36, (36, 16), "16×36"),
            (DataMatrixSymbol::Rect16x48, (48, 16), "16×48"),
        ] {
            assert!(!symbol.is_square());
            assert_eq!(symbol.module_size(), Some(size));
            assert_eq!(symbol.label(), label);
        }
        assert_eq!(ModuleGrid::square(10), ModuleGrid { cols: 10, rows: 10 });
        assert!(ModuleGrid::square(10).is_square());
        assert!(!(ModuleGrid { cols: 18, rows: 8 }).is_square());
    }

    #[test]
    fn extent_dots_applies_quiet_zone_to_both_axes() {
        let code = CodeObject {
            input: "HELLO".into(),
            module_dots: 3,
            quiet_zone_modules: 1,
            ..Default::default()
        };
        assert_eq!(code.extent_dots(10, 10), Some((36, 36)));
        assert_eq!(code.extent_dots(18, 8), Some((60, 30)));
        assert_eq!(code.side_dots(10), Some(36));

        // Unlocked modules may differ by axis and still count whole dots.
        let mut stretched = code.clone();
        stretched.lock_aspect = false;
        stretched.module_dots_y = Some(2);
        assert_eq!(stretched.extent_dots(10, 10), Some((36, 24)));
        stretched.lock_aspect = true;
        assert_eq!(stretched.extent_dots(10, 10), Some((36, 36)));

        // Code 128 keeps the horizontal margin only; its extent must match
        // the raster the renderer produces (no vertical quiet zone).
        let one_d = CodeObject {
            symbology: CodeSymbology::Code128,
            module_dots: 3,
            quiet_zone_modules: 10,
            ..Default::default()
        };
        assert_eq!(one_d.extent_dots(90, 50), Some((330, 150)));
        assert_eq!(one_d.quiet_zone_y_modules(), 0);

        // Old projects omit both fields; defaults keep square modules.
        let old: CodeObject = serde_json::from_str("{}").unwrap();
        assert!(old.lock_aspect);
        assert_eq!(old.module_dots_y, None);
        assert!(!serde_json::to_string(&old).unwrap().contains("lock_aspect"));
        let mut overflow = code.clone();
        overflow.quiet_zone_modules = u32::MAX;
        assert_eq!(overflow.extent_dots(18, 8), None);
    }

    #[test]
    fn data_matrix_symbol_does_not_affect_other_symbology_validation() {
        let mut code = CodeObject {
            input: "HELLO".into(),
            data_matrix_symbol: DataMatrixSymbol::Rect8x18,
            ..Default::default()
        };
        assert_eq!(code.settings_error(), None);
        code.symbology = CodeSymbology::Qr;
        assert_eq!(code.settings_error(), None);
        code.symbology = CodeSymbology::MicroQr;
        assert_eq!(code.settings_error(), None);
    }

    #[test]
    fn pdf417_symbologies_are_implemented_and_ignore_qr_settings() {
        assert_eq!(CodeSymbology::Pdf417.label(), "PDF417");
        assert_eq!(CodeSymbology::MicroPdf417.label(), "Микро-PDF417");
        for symbology in [CodeSymbology::Pdf417, CodeSymbology::MicroPdf417] {
            assert!(symbology.implemented());
            let code = CodeObject {
                symbology,
                input: "HELLO".into(),
                qr_ec_level: QrEcLevel::H,
                micro_qr_version: MicroQrVersion::M3,
                data_matrix_symbol: DataMatrixSymbol::Rect8x18,
                ..Default::default()
            };
            assert_eq!(code.settings_error(), None);
        }
        assert!(CodeSymbology::Code128.implemented());
        assert!(CodeSymbology::Aztec.implemented());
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

        let aztec = CodeObject {
            symbology: CodeSymbology::Aztec,
            ..base
        };
        assert_eq!(aztec.settings_error(), None);
    }

    #[test]
    fn qr_options_cover_valid_pairs_and_are_scoped_to_their_symbology() {
        let all = QrCodeOption::all();
        assert_eq!(all.len(), 15);
        let mut seen = Vec::new();
        for option in all {
            let (level, version) = option.settings();
            if option.symbology() == CodeSymbology::MicroQr {
                assert_eq!(micro_qr_incompatible_ec(version, level), None);
                assert_ne!(level, QrEcLevel::H);
            }
            let key = (option.symbology(), level, version);
            assert!(!seen.contains(&key));
            seen.push(key);
        }

        let mut micro = CodeObject {
            symbology: CodeSymbology::MicroQr,
            input: "12345".into(),
            input_format: CodeInputFormat::Text,
            ..Default::default()
        };
        assert!(QrCodeOption::MicroM1.enabled_for(&micro));
        for option in all {
            assert_eq!(
                option.enabled_for(&micro),
                option.symbology() == CodeSymbology::MicroQr
            );
        }
        micro.input = "HELLO".into();
        micro.micro_qr_version = MicroQrVersion::M1;
        assert!(!QrCodeOption::MicroM1.enabled_for(&micro));
        assert_eq!(
            micro.settings_error(),
            Some(CodeInputError::MicroQrNumericOnly)
        );

        let qr = CodeObject {
            symbology: CodeSymbology::Qr,
            ..Default::default()
        };
        for option in all {
            assert_eq!(
                option.enabled_for(&qr),
                option.symbology() == CodeSymbology::Qr
            );
        }
    }

    #[test]
    fn applying_a_qr_option_writes_only_its_own_symbology_state() {
        let mut qr = CodeObject {
            symbology: CodeSymbology::Qr,
            micro_qr_version: MicroQrVersion::M3,
            ..Default::default()
        };
        assert!(qr.apply_qr_option(QrCodeOption::QrQ));
        assert_eq!(qr.qr_ec_level, QrEcLevel::Q);
        assert_eq!(qr.micro_qr_version, MicroQrVersion::M3);
        assert!(!qr.apply_qr_option(QrCodeOption::QrQ));
        assert!(!qr.apply_qr_option(QrCodeOption::MicroM4Q));

        let mut micro = CodeObject {
            symbology: CodeSymbology::MicroQr,
            input: "12345".into(),
            bytes: b"12345".to_vec(),
            ..Default::default()
        };
        assert!(micro.apply_qr_option(QrCodeOption::MicroM4Q));
        assert_eq!(micro.qr_ec_level, QrEcLevel::Q);
        assert_eq!(micro.micro_qr_version, MicroQrVersion::M4);
        assert!(!micro.apply_qr_option(QrCodeOption::MicroM4Q));
        assert!(micro.apply_qr_option(QrCodeOption::MicroM4M));
        assert_eq!(micro.qr_ec_level, QrEcLevel::M);
        assert_eq!(micro.micro_qr_version, MicroQrVersion::M4);
        assert!(!micro.apply_qr_option(QrCodeOption::QrL));
        assert!(micro.apply_qr_option(QrCodeOption::MicroM1));
        assert_eq!(micro.qr_ec_level, QrEcLevel::M);
        assert_eq!(micro.micro_qr_version, MicroQrVersion::M1);
        assert_eq!(micro.input, "12345");
        assert_eq!(micro.bytes, b"12345");
        assert_eq!(micro.settings_error(), None);
    }

    #[test]
    fn m1_numeric_check_uses_the_encoded_payload() {
        let auto = CodeObject {
            symbology: CodeSymbology::MicroQr,
            input: "1234".into(),
            ..Default::default()
        };
        assert_eq!(auto.resolve(), Ok(vec![0x12, 0x34]));
        assert!(!auto.micro_payload_is_numeric());
        assert!(!QrCodeOption::MicroM1.enabled_for(&auto));

        let text = CodeObject {
            symbology: CodeSymbology::MicroQr,
            input: "12345".into(),
            input_format: CodeInputFormat::Text,
            ..Default::default()
        };
        assert!(QrCodeOption::MicroM1.enabled_for(&text));

        let prefixed = CodeObject {
            prefix: CodePrefix::Tel,
            ..text.clone()
        };
        assert_eq!(prefixed.resolve().unwrap(), b"tel:12345");
        assert!(!QrCodeOption::MicroM1.enabled_for(&prefixed));

        let mut draft = text;
        draft.bytes = b"12345".to_vec();
        draft.input_format = CodeInputFormat::Auto;
        draft.input = "CAF".into();
        assert!(draft.resolve().is_err());
        assert!(QrCodeOption::MicroM1.enabled_for(&draft));
        draft.bytes.clear();
        assert!(!QrCodeOption::MicroM1.enabled_for(&draft));

        let invalid = CodeObject {
            symbology: CodeSymbology::MicroQr,
            input_format: CodeInputFormat::Hex,
            input: "CAZ".into(),
            bytes: b"HELLO".to_vec(),
            micro_qr_version: MicroQrVersion::M1,
            ..Default::default()
        };
        assert!(invalid.resolve().is_err());
        assert!(!invalid.micro_payload_is_numeric());
        assert_eq!(
            invalid.settings_error(),
            Some(CodeInputError::MicroQrNumericOnly)
        );
    }
}
