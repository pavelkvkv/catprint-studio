//! Device profiles, matching rules and the verified capability flags.

use serde::{Deserialize, Serialize};

use crate::calibration::CalibrationConfig;

/// Rule used to bind a discovered device to a profile.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum MatchRule {
    Mac {
        mac: String,
    },
    /// Case-insensitive glob (`*` and `?`) against the advertised Bluetooth name.
    BtNamePattern {
        pattern: String,
    },
    PublicId {
        id: String,
    },
    /// Prefix of the `SV=` field reported by the status command.
    SvPrefix {
        prefix: String,
    },
}

impl MatchRule {
    /// Priority of the rule category. MAC is the strongest signal, SV the weakest.
    pub fn priority(&self) -> u32 {
        match self {
            MatchRule::Mac { .. } => 300,
            MatchRule::BtNamePattern { .. } => 200,
            MatchRule::PublicId { .. } => 100,
            MatchRule::SvPrefix { .. } => 90,
        }
    }

    pub fn matches(&self, id: &DeviceIdentity) -> bool {
        match self {
            MatchRule::Mac { mac } => id
                .mac
                .as_ref()
                .is_some_and(|actual| normalize_mac(actual) == normalize_mac(mac)),
            MatchRule::BtNamePattern { pattern } => id
                .name
                .as_ref()
                .is_some_and(|actual| glob_matches(pattern, actual)),
            MatchRule::PublicId { id: expected } => id.public_id.as_ref().is_some_and(|actual| {
                normalized_public_id(actual) == normalized_public_id(expected)
            }),
            MatchRule::SvPrefix { prefix } => id.sv.as_ref().is_some_and(|actual| {
                actual
                    .trim()
                    .to_ascii_lowercase()
                    .starts_with(&prefix.trim().to_ascii_lowercase())
            }),
        }
    }
}

/// Uppercase MAC with colon separators. Accepts dashes, missing separators and
/// mixed case; non-hexadecimal characters are ignored.
pub fn normalize_mac(mac: &str) -> String {
    let digits: Vec<char> = mac
        .chars()
        .filter(|c| c.is_ascii_hexdigit())
        .map(|c| c.to_ascii_uppercase())
        .collect();
    if !digits.len().is_multiple_of(2) {
        return digits.into_iter().collect();
    }
    digits
        .chunks(2)
        .map(|pair| pair.iter().collect::<String>())
        .collect::<Vec<_>>()
        .join(":")
}

fn normalized_public_id(value: &str) -> String {
    let lowered = value
        .trim()
        .trim_end_matches('.')
        .trim()
        .to_ascii_lowercase();
    let id = lowered.strip_prefix("public id:").unwrap_or(&lowered);
    id.trim().trim_end_matches('.').to_string()
}

/// Simple `*`/`?` glob, case-insensitive. `*` spans any characters, `?` one.
fn glob_matches(pattern: &str, text: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    let text: Vec<char> = text.chars().collect();
    let (mut p, mut t) = (0usize, 0usize);
    let mut star: Option<usize> = None;
    let mut star_text = 0usize;

    while t < text.len() {
        if p < pattern.len() && (pattern[p] == '?' || pattern[p].eq_ignore_ascii_case(&text[t])) {
            p += 1;
            t += 1;
        } else if p < pattern.len() && pattern[p] == '*' {
            star = Some(p);
            p += 1;
            star_text = t;
        } else if let Some(star_pos) = star {
            p = star_pos + 1;
            star_text += 1;
            t = star_text;
        } else {
            return false;
        }
    }
    while p < pattern.len() && pattern[p] == '*' {
        p += 1;
    }
    p == pattern.len()
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MatchSource {
    Mac,
    Name,
    PublicId,
    Sv,
}

impl MatchSource {
    pub fn priority(self) -> u32 {
        match self {
            MatchSource::Mac => 300,
            MatchSource::Name => 200,
            MatchSource::PublicId => 100,
            MatchSource::Sv => 90,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct ProfileMatch {
    pub profile_id: String,
    pub source: MatchSource,
    pub priority: u32,
}

/// Fields discovered through scan / handshake; absent fields are simply skipped.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(default)]
pub struct DeviceIdentity {
    pub mac: Option<String>,
    pub name: Option<String>,
    pub public_id: Option<String>,
    pub sv: Option<String>,
}

impl DeviceIdentity {
    pub fn new(
        mac: Option<String>,
        name: Option<String>,
        public_id: Option<String>,
        sv: Option<String>,
    ) -> Self {
        Self {
            mac,
            name,
            public_id,
            sv,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(default)]
pub struct TransportConfig {
    pub rfcomm_channel: u8,
    pub chunk_bytes: usize,
    pub chunk_pause_ms: u64,
    pub connect_timeout_ms: u64,
    pub write_timeout_ms: u64,
}

impl Default for TransportConfig {
    fn default() -> Self {
        Self {
            rfcomm_channel: 2,
            chunk_bytes: 500,
            chunk_pause_ms: 100,
            connect_timeout_ms: 10_000,
            write_timeout_ms: 5_000,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(default)]
pub struct HeadConfig {
    pub dpi: f32,
    pub width_dots: u32,
}

impl Default for HeadConfig {
    fn default() -> Self {
        Self {
            dpi: 203.0,
            width_dots: 384,
        }
    }
}

impl HeadConfig {
    /// Printable width in millimetres of one row (0 for an invalid DPI).
    pub fn width_mm(&self) -> f32 {
        if !self.dpi.is_finite() || self.dpi <= 0.0 {
            return 0.0;
        }
        self.width_dots as f32 / (self.dpi / 25.4)
    }
}

/// Battery correction and state-of-charge curve, expressed in cell volts.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct BatteryConfig {
    pub cells: u8,
    /// Firmware ADC divider correction (E19A reports roughly twice cell voltage).
    pub volt_scale: f32,
    /// `(volts, percent)` points; interpolated linearly, may be unsorted.
    pub curve: Vec<(f32, f32)>,
    pub warn_v: f32,
    pub crit_v: f32,
}

impl Default for BatteryConfig {
    fn default() -> Self {
        Self {
            cells: 1,
            volt_scale: 0.5,
            curve: default_1s_curve(),
            warn_v: 3.6,
            crit_v: 3.45,
        }
    }
}

/// Default 1S Li-ion curve: 3.30 V empty, ~3.7-3.9 V plateau, 4.20 V full.
pub fn default_1s_curve() -> Vec<(f32, f32)> {
    vec![
        (3.30, 0.0),
        (3.50, 10.0),
        (3.60, 20.0),
        (3.70, 45.0),
        (3.80, 65.0),
        (3.90, 80.0),
        (4.00, 86.0),
        (4.10, 92.0),
        (4.20, 100.0),
    ]
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(default)]
pub struct PrinterCaps {
    pub gray_1d78: bool,
    pub density_effective: bool,
    pub retract: bool,
    pub speed_cmd: bool,
    /// Capabilities checked on real hardware (false for templates).
    pub verified: bool,
    /// Manually overridden in profile settings.
    pub overridden: bool,
    /// The device does not report "no paper" explicitly: an error answer or
    /// silence on the error-status query is treated as "possibly no paper".
    pub paper_error_ambiguous: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct DeviceProfile {
    pub id: String,
    pub name: String,
    pub builtin: bool,
    pub match_rules: Vec<MatchRule>,
    pub transport: TransportConfig,
    pub head: HeadConfig,
    pub battery: BatteryConfig,
    pub caps: PrinterCaps,
    pub paper_profiles: Vec<String>,
    /// Measured margins, feed scale and detected column stagger.
    pub calibration: CalibrationConfig,
}

/// Built-in profiles: the verified E19A and an unverified generic template.
pub fn builtin_device_profiles() -> Vec<DeviceProfile> {
    vec![builtin_e19a(), builtin_generic()]
}

fn builtin_e19a() -> DeviceProfile {
    DeviceProfile {
        id: "yhk-e19a".to_string(),
        name: "YHK-E19A".to_string(),
        builtin: true,
        match_rules: vec![
            MatchRule::Mac {
                mac: "26:00:01:01:E1:9A".to_string(),
            },
            MatchRule::BtNamePattern {
                pattern: "YHK-E19A*".to_string(),
            },
            MatchRule::PublicId {
                id: "0212".to_string(),
            },
            MatchRule::SvPrefix {
                prefix: "V1.0".to_string(),
            },
        ],
        transport: TransportConfig::default(),
        head: HeadConfig::default(),
        battery: BatteryConfig::default(),
        caps: PrinterCaps {
            verified: true,
            density_effective: true,
            paper_error_ambiguous: true,
            ..PrinterCaps::default()
        },
        paper_profiles: vec![
            "paper-57".to_string(),
            "paper-40".to_string(),
            "paper-30".to_string(),
        ],
        calibration: CalibrationConfig::default(),
    }
}

fn builtin_generic() -> DeviceProfile {
    DeviceProfile {
        id: "generic-yhk".to_string(),
        name: "Generic YHK/WalkPrint".to_string(),
        builtin: true,
        match_rules: ["YHK-*", "GB*", "GT*", "MX*", "Cat*"]
            .into_iter()
            .map(|pattern| MatchRule::BtNamePattern {
                pattern: pattern.to_string(),
            })
            .collect(),
        transport: TransportConfig::default(),
        head: HeadConfig::default(),
        battery: BatteryConfig::default(),
        caps: PrinterCaps::default(),
        paper_profiles: vec![
            "paper-57".to_string(),
            "paper-40".to_string(),
            "paper-30".to_string(),
        ],
        calibration: CalibrationConfig::default(),
    }
}

/// The verified E19A profile is the session default.
pub fn default_device_profile() -> DeviceProfile {
    builtin_e19a()
}

/// Picks the highest-priority matching rule across profiles. Within one
/// profile the strongest matching rule wins; ties go to the earlier profile,
/// with a verified profile winning over an unverified template.
pub fn match_device(profiles: &[DeviceProfile], id: &DeviceIdentity) -> Option<ProfileMatch> {
    let mut best: Option<ProfileMatch> = None;
    let mut best_verified = false;

    for profile in profiles {
        let mut profile_best: Option<&MatchRule> = None;
        for rule in &profile.match_rules {
            if !rule.matches(id) {
                continue;
            }
            if profile_best.is_none_or(|current| rule.priority() > current.priority()) {
                profile_best = Some(rule);
            }
        }
        let Some(rule) = profile_best else {
            continue;
        };
        let priority = rule.priority();
        let source = match rule {
            MatchRule::Mac { .. } => MatchSource::Mac,
            MatchRule::BtNamePattern { .. } => MatchSource::Name,
            MatchRule::PublicId { .. } => MatchSource::PublicId,
            MatchRule::SvPrefix { .. } => MatchSource::Sv,
        };
        let verified = profile.caps.verified;
        let stronger = match &best {
            None => true,
            Some(current) => {
                priority > current.priority
                    || (priority == current.priority && verified && !best_verified)
            }
        };
        if stronger {
            best = Some(ProfileMatch {
                profile_id: profile.id.clone(),
                source,
                priority,
            });
            best_verified = verified;
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_profiles_have_expected_hardware_defaults() {
        let profiles = builtin_device_profiles();
        assert_eq!(profiles.len(), 2);
        let e19a = &profiles[0];
        assert_eq!(e19a.id, "yhk-e19a");
        assert!(e19a.builtin);
        assert_eq!(e19a.transport.rfcomm_channel, 2);
        assert_eq!(e19a.transport.chunk_bytes, 500);
        assert_eq!(e19a.transport.chunk_pause_ms, 100);
        assert_eq!(e19a.transport.connect_timeout_ms, 10_000);
        assert_eq!(e19a.transport.write_timeout_ms, 5_000);
        assert_eq!(e19a.head.dpi, 203.0);
        assert_eq!(e19a.head.width_dots, 384);
        assert_eq!(e19a.battery.cells, 1);
        assert_eq!(e19a.battery.volt_scale, 0.5);
        assert_eq!(e19a.battery.warn_v, 3.6);
        assert_eq!(e19a.battery.crit_v, 3.45);
        assert!(e19a.caps.verified);
        assert!(!e19a.caps.gray_1d78);
        assert!(e19a.caps.density_effective);
        assert!(!e19a.caps.retract);
        assert!(e19a.caps.paper_error_ambiguous);
        assert_eq!(default_device_profile().id, "yhk-e19a");
    }

    #[test]
    fn old_profiles_without_the_paper_flag_default_to_strict() {
        let caps: PrinterCaps = toml::from_str("").unwrap();
        assert!(!caps.paper_error_ambiguous);
        let profiles = builtin_device_profiles();
        assert!(!profiles[1].caps.paper_error_ambiguous);
    }

    #[test]
    fn generic_template_is_unverified_and_covers_family_names() {
        let profiles = builtin_device_profiles();
        let generic = &profiles[1];
        assert_eq!(generic.id, "generic-yhk");
        assert!(!generic.caps.verified);
        for name in ["YHK-A4", "GB01", "GT01", "MX05", "CatPrinter"] {
            let id = DeviceIdentity::new(None, Some(name.to_string()), None, None);
            assert_eq!(
                match_device(&profiles, &id).unwrap().profile_id,
                "generic-yhk"
            );
        }
    }

    #[test]
    fn normalize_mac_accepts_common_spellings() {
        assert_eq!(normalize_mac("26:00:01:01:E1:9A"), "26:00:01:01:E1:9A");
        assert_eq!(normalize_mac("26-00-01-01-e1-9a"), "26:00:01:01:E1:9A");
        assert_eq!(normalize_mac("26000101e19a"), "26:00:01:01:E1:9A");
        assert_eq!(normalize_mac(" 26:00:01:01:E1:9A "), "26:00:01:01:E1:9A");
    }

    #[test]
    fn match_by_mac_is_case_and_separator_insensitive() {
        let profiles = builtin_device_profiles();
        let id = DeviceIdentity::new(
            Some("26000101e19a".to_string()),
            Some("Something else".to_string()),
            None,
            None,
        );
        let found = match_device(&profiles, &id).unwrap();
        assert_eq!(found.profile_id, "yhk-e19a");
        assert_eq!(found.source, MatchSource::Mac);
        assert_eq!(found.priority, 300);
    }

    #[test]
    fn match_by_name_glob_is_case_insensitive() {
        let profiles = builtin_device_profiles();
        let id = DeviceIdentity::new(None, Some("yhk-e19a".to_string()), None, None);
        let found = match_device(&profiles, &id).unwrap();
        assert_eq!(found.profile_id, "yhk-e19a");
        assert_eq!(found.source, MatchSource::Name);
        assert_eq!(found.priority, 200);
        assert!(glob_matches("YHK-????", "yhk-e19a"));
        assert!(!glob_matches("YHK-*", "GB01"));
    }

    #[test]
    fn match_by_public_id_and_sv_prefix() {
        let profiles = builtin_device_profiles();
        let id = DeviceIdentity::new(None, None, Some("public id:0212.".to_string()), None);
        let found = match_device(&profiles, &id).unwrap();
        assert_eq!(found.profile_id, "yhk-e19a");
        assert_eq!(found.source, MatchSource::PublicId);
        assert_eq!(found.priority, 100);

        let id = DeviceIdentity::new(None, None, None, Some("v1.01".to_string()));
        let found = match_device(&profiles, &id).unwrap();
        assert_eq!(found.profile_id, "yhk-e19a");
        assert_eq!(found.source, MatchSource::Sv);
        assert_eq!(found.priority, 90);
    }

    #[test]
    fn match_priority_mac_beats_name_id_and_sv() {
        let profile = DeviceProfile {
            id: "custom".to_string(),
            match_rules: vec![
                MatchRule::SvPrefix {
                    prefix: "V1".to_string(),
                },
                MatchRule::PublicId {
                    id: "0212".to_string(),
                },
                MatchRule::BtNamePattern {
                    pattern: "YHK-*".to_string(),
                },
                MatchRule::Mac {
                    mac: "26:00:01:01:E1:9A".to_string(),
                },
            ],
            ..DeviceProfile::default()
        };
        let id = DeviceIdentity::new(
            Some("26:00:01:01:E1:9A".to_string()),
            Some("YHK-E19A".to_string()),
            Some("0212".to_string()),
            Some("V1.01".to_string()),
        );
        let found = match_device(&[profile], &id).unwrap();
        assert_eq!(found.source, MatchSource::Mac);
        assert_eq!(found.priority, 300);
    }

    #[test]
    fn verified_profile_wins_name_tie_against_template() {
        let profiles = builtin_device_profiles();
        let id = DeviceIdentity::new(None, Some("YHK-E19A-1234".to_string()), None, None);
        let found = match_device(&profiles, &id).unwrap();
        assert_eq!(found.profile_id, "yhk-e19a");
    }

    #[test]
    fn unknown_device_returns_none() {
        let profiles = builtin_device_profiles();
        let id = DeviceIdentity::new(
            Some("11:22:33:44:55:66".to_string()),
            Some("Mystery Printer".to_string()),
            Some("9999".to_string()),
            Some("V9.99".to_string()),
        );
        assert!(match_device(&profiles, &id).is_none());
        assert!(match_device(&[], &DeviceIdentity::default()).is_none());
        assert!(match_device(&profiles, &DeviceIdentity::default()).is_none());
    }

    #[test]
    fn old_profiles_without_calibration_load_neutral_settings() {
        let profile: DeviceProfile = toml::from_str(r#"id = "old""#).unwrap();
        assert_eq!(profile.calibration, CalibrationConfig::default());
        assert_eq!(profile.calibration.feed_scale, 1.0);
        assert_eq!(
            profile.calibration.stagger,
            crate::calibration::StaggerPhase::Unknown
        );
    }

    #[test]
    fn calibration_survives_a_toml_roundtrip() {
        let mut profile = DeviceProfile {
            id: "calibrated".to_string(),
            ..DeviceProfile::default()
        };
        profile.calibration.feed_scale = 1.04;
        profile.calibration.stagger = crate::calibration::StaggerPhase::OddHigher;
        profile.calibration.set_paper(
            "paper-30",
            crate::calibration::PaperCalibration::new(9.5, 28.0),
        );
        let text = toml::to_string(&profile).unwrap();
        let back: DeviceProfile = toml::from_str(&text).unwrap();
        assert_eq!(back.calibration, profile.calibration);
    }

    #[test]
    fn match_rules_serialize_with_tagged_type() {
        let rule = MatchRule::BtNamePattern {
            pattern: "YHK-*".to_string(),
        };
        let json = serde_json::to_string(&rule).unwrap();
        assert!(json.contains(r#""type":"bt_name_pattern""#));
        assert!(json.contains(r#""pattern":"YHK-*""#));
        let back: MatchRule = serde_json::from_str(&json).unwrap();
        assert_eq!(back, rule);
    }
}
