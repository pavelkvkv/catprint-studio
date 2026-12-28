//! Application settings, user profiles and XDG-backed persistence.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{de::DeserializeOwned, Deserialize, Serialize};
use tracing::warn;

use crate::error::ConfigError;
use crate::paper::{builtin_paper_profiles, PaperProfile};
use crate::profile::{builtin_device_profiles, DeviceProfile};
use crate::xdg;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct EditorConfig {
    pub theme: String,
    pub units: String,
    pub snapping: bool,
    pub default_dither: String,
    /// Minimum text line height in printer dots (≈1.5 mm at 203 dpi).
    pub min_text_height_dots: f32,
    pub autosave_secs: u64,
    /// Warn about clipping using actual ink pixels instead of object bounds.
    #[serde(default = "default_true")]
    pub clip_check_ink: bool,
    /// Simulate the head's half-dot column stagger in both preview views.
    #[serde(default = "default_true")]
    pub show_stagger_preview: bool,
    /// Top/bottom margin in mm when shrinking the canvas to fit objects.
    #[serde(default = "default_canvas_fit_margin_mm")]
    pub canvas_fit_margin_mm: f32,
}

fn default_true() -> bool {
    true
}

fn default_canvas_fit_margin_mm() -> f32 {
    2.0
}

impl Default for EditorConfig {
    fn default() -> Self {
        Self {
            theme: "dark".to_string(),
            units: "mm".to_string(),
            snapping: true,
            default_dither: "floyd_steinberg".to_string(),
            min_text_height_dots: 12.0,
            autosave_secs: 60,
            clip_check_ink: true,
            show_stagger_preview: true,
            canvas_fit_margin_mm: default_canvas_fit_margin_mm(),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(default)]
pub struct PrintConfig {
    pub density: u8,
    pub feed_lines: u32,
    pub disconnect_after_job: bool,
    /// Advanced: printer speed command value (0 = firmware default).
    #[serde(default)]
    pub speed: u8,
    /// Free the printer after this many idle seconds (0 = never). Default 5 min.
    #[serde(default = "default_idle_disconnect")]
    pub idle_disconnect_secs: u64,
}

impl Default for PrintConfig {
    fn default() -> Self {
        Self {
            density: 25,
            feed_lines: 3,
            disconnect_after_job: true,
            speed: 0,
            idle_disconnect_secs: 300,
        }
    }
}

fn default_idle_disconnect() -> u64 {
    300
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct ConnectConfig {
    pub auto_connect: bool,
    pub retry_min_secs: f32,
    pub retry_max_secs: f32,
    pub retry_total_secs: u64,
    pub keep_connected: bool,
    pub prevent_sleep: bool,
    pub sleep_poll_mins: u64,
}

impl Default for ConnectConfig {
    fn default() -> Self {
        Self {
            auto_connect: true,
            retry_min_secs: 0.0,
            retry_max_secs: 5.0,
            retry_total_secs: 60,
            keep_connected: false,
            prevent_sleep: false,
            sleep_poll_mins: 3,
        }
    }
}

/// Automatic update checks against GitHub Releases.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct UpdateConfig {
    /// Ask GitHub for a newer release at most once per interval.
    pub auto_check: bool,
    /// Minimum time between automatic checks, in days.
    pub check_interval_days: u64,
}

impl Default for UpdateConfig {
    fn default() -> Self {
        Self {
            auto_check: true,
            check_interval_days: 7,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct AppConfig {
    /// `None` means "no explicit choice"; the app falls back to the built-in
    /// profile/paper. An omitted key also deserialises to `None`.
    #[serde(default)]
    pub active_profile_id: Option<String>,
    #[serde(default)]
    pub active_paper_profile_id: Option<String>,
    pub editor: EditorConfig,
    pub print: PrintConfig,
    #[serde(default)]
    pub connect: ConnectConfig,
    #[serde(default)]
    pub update: UpdateConfig,
    pub output_mode: String,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            active_profile_id: Some("yhk-e19a".to_string()),
            active_paper_profile_id: Some("paper-57".to_string()),
            editor: EditorConfig::default(),
            print: PrintConfig::default(),
            connect: ConnectConfig::default(),
            update: UpdateConfig::default(),
            output_mode: "bw".to_string(),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct ConfigStore {
    pub config: AppConfig,
    pub user_profiles: Vec<DeviceProfile>,
    pub user_papers: Vec<PaperProfile>,
}

/// TOML documents must have a table at the root, hence the wrappers.
#[derive(Serialize, Deserialize, Default)]
struct DeviceProfilesFile {
    #[serde(default)]
    profiles: Vec<DeviceProfile>,
}

#[derive(Serialize, Deserialize, Default)]
struct PaperProfilesFile {
    #[serde(default)]
    profiles: Vec<PaperProfile>,
}

fn read_toml<T: DeserializeOwned>(path: &Path) -> Option<T> {
    match fs::read_to_string(path) {
        Ok(text) => match toml::from_str::<T>(&text) {
            Ok(value) => Some(value),
            Err(err) => {
                warn!(path = %path.display(), %err, "не удалось прочитать конфигурацию, используются значения по умолчанию");
                None
            }
        },
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
        Err(err) => {
            warn!(path = %path.display(), %err, "не удалось прочитать конфигурацию, используются значения по умолчанию");
            None
        }
    }
}

fn merge_by_id<T: Clone>(base: Vec<T>, user: &[T], id_of: impl Fn(&T) -> &str) -> Vec<T> {
    let mut result = base;
    for item in user {
        match result
            .iter()
            .position(|existing| id_of(existing).eq_ignore_ascii_case(id_of(item)))
        {
            Some(index) => result[index] = item.clone(),
            None => result.push(item.clone()),
        }
    }
    result
}

/// Fill capabilities added in later releases into a saved override, but only
/// when the TOML file predates the field. An explicit value (even `false`)
/// is preserved.
fn backfill_builtin_caps(profiles: &mut [DeviceProfile], raw: &toml::Value) {
    let builtins = builtin_device_profiles();
    let Some(items) = raw.get("profiles").and_then(toml::Value::as_array) else {
        return;
    };
    for (profile, item) in profiles.iter_mut().zip(items) {
        let Some(id) = item.get("id").and_then(toml::Value::as_str) else {
            continue;
        };
        let Some(builtin) = builtins
            .iter()
            .find(|builtin| builtin.id.eq_ignore_ascii_case(id))
        else {
            continue;
        };
        let mentioned = item
            .get("caps")
            .and_then(toml::Value::as_table)
            .is_some_and(|caps| caps.contains_key("paper_error_ambiguous"));
        if !mentioned {
            profile.caps.paper_error_ambiguous = builtin.caps.paper_error_ambiguous;
        }
        // Older builds stored `density_effective = false` for the E19A before
        // the command was measured on hardware. Profiles the user explicitly
        // marked as manually overridden keep their caps.
        if !profile.caps.overridden {
            profile.caps.density_effective = builtin.caps.density_effective;
        }
    }
}

impl ConfigStore {
    /// Loads from the XDG config directory; missing or damaged files yield defaults.
    pub fn load() -> Self {
        Self::load_from_dirs(&xdg::config_dir(), &xdg::state_dir())
    }

    pub fn load_from_dirs(config_dir: &Path, state_dir: &Path) -> Self {
        let _ = state_dir; // State currently holds window data, not settings.
        let config: AppConfig = read_toml(&config_dir.join(xdg::CONFIG_FILE)).unwrap_or_default();
        let profiles_path = config_dir.join(xdg::DEVICE_PROFILES_FILE);
        let profiles: DeviceProfilesFile = read_toml(&profiles_path).unwrap_or_default();
        let papers: PaperProfilesFile =
            read_toml(&config_dir.join(xdg::PAPER_PROFILES_FILE)).unwrap_or_default();
        let mut user_profiles = profiles.profiles;
        // Overrides saved by older versions predate newer hardware caps; fill
        // only the fields the file does not mention, so an explicit user
        // choice is never overwritten.
        if let Ok(text) = fs::read_to_string(&profiles_path) {
            if let Ok(raw) = toml::from_str::<toml::Value>(&text) {
                backfill_builtin_caps(&mut user_profiles, &raw);
            }
        }
        Self {
            config,
            user_profiles,
            user_papers: papers.profiles,
        }
    }

    pub fn save(&self) -> Result<(), ConfigError> {
        self.save_to_dirs(&xdg::config_dir(), &xdg::state_dir())
    }

    pub fn save_to_dirs(&self, config_dir: &Path, state_dir: &Path) -> Result<(), ConfigError> {
        fs::create_dir_all(config_dir)?;
        fs::create_dir_all(state_dir)?;

        let profiles = DeviceProfilesFile {
            profiles: self.user_profiles.clone(),
        };
        let papers = PaperProfilesFile {
            profiles: self.user_papers.clone(),
        };
        xdg::atomic_write(
            &config_dir.join(xdg::CONFIG_FILE),
            &toml::to_string_pretty(&self.config)?,
        )?;
        xdg::atomic_write(
            &config_dir.join(xdg::DEVICE_PROFILES_FILE),
            &toml::to_string_pretty(&profiles)?,
        )?;
        xdg::atomic_write(
            &config_dir.join(xdg::PAPER_PROFILES_FILE),
            &toml::to_string_pretty(&papers)?,
        )?;
        Ok(())
    }

    pub fn config_path(&self) -> PathBuf {
        xdg::config_path()
    }

    pub fn state_dir(&self) -> PathBuf {
        xdg::state_dir()
    }

    /// Built-ins plus user profiles; a user profile with the same id overrides
    /// the built-in entry in place.
    pub fn all_profiles(&self) -> Vec<DeviceProfile> {
        merge_by_id(builtin_device_profiles(), &self.user_profiles, |p| &p.id)
    }

    pub fn all_papers(&self) -> Vec<PaperProfile> {
        merge_by_id(builtin_paper_profiles(), &self.user_papers, |p| &p.id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paper::papers_for_device;
    use crate::profile::{DeviceIdentity, MatchRule, PrinterCaps, TransportConfig};
    use crate::xdg::ENV_LOCK;

    #[test]
    fn defaults_are_consistent_with_the_device_profile() {
        let store = ConfigStore::default();
        assert_eq!(store.config.active_profile_id.as_deref(), Some("yhk-e19a"));
        assert_eq!(
            store.config.active_paper_profile_id.as_deref(),
            Some("paper-57")
        );
        assert_eq!(store.config.editor.theme, "dark");
        assert_eq!(store.config.editor.min_text_height_dots, 12.0);
        assert_eq!(store.config.editor.autosave_secs, 60);
        assert!(store.config.editor.show_stagger_preview);
        assert_eq!(store.config.print.density, 25);
        assert_eq!(store.config.print.feed_lines, 3);
        assert!(store.config.print.disconnect_after_job);
        assert_eq!(store.config.output_mode, "bw");
    }

    #[test]
    fn old_toml_without_connect_section_gets_connect_defaults() {
        let config: AppConfig = toml::from_str(
            r#"
active_profile_id = "yhk-e19a"
output_mode = "bw"

[editor]
theme = "dark"
units = "mm"
snapping = true
default_dither = "floyd_steinberg"
min_text_height_dots = 12.0
autosave_secs = 60

[print]
density = 25
feed_lines = 3
disconnect_after_job = true
"#,
        )
        .unwrap();
        assert_eq!(config.connect, ConnectConfig::default());
        assert!(config.connect.auto_connect);
        assert_eq!(config.connect.retry_min_secs, 0.0);
        assert_eq!(config.connect.retry_max_secs, 5.0);
        assert_eq!(config.connect.retry_total_secs, 60);
        assert!(!config.connect.keep_connected);
        assert!(!config.connect.prevent_sleep);
        assert_eq!(config.connect.sleep_poll_mins, 3);
        assert_eq!(config.update, UpdateConfig::default());
        assert!(config.update.auto_check);
        assert_eq!(config.update.check_interval_days, 7);
    }

    #[test]
    fn update_check_can_be_disabled_and_survives_toml_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let config_dir = dir.path().join("config");
        let state_dir = dir.path().join("state");
        let mut store = ConfigStore::default();
        store.config.update.auto_check = false;
        store.save_to_dirs(&config_dir, &state_dir).unwrap();

        let loaded = ConfigStore::load_from_dirs(&config_dir, &state_dir);
        assert!(!loaded.config.update.auto_check);
        assert_eq!(loaded.config.update.check_interval_days, 7);
    }

    #[test]
    fn editor_config_without_stagger_toggle_defaults_to_on() {
        let editor: EditorConfig = toml::from_str("theme = \"dark\"").unwrap();
        assert!(editor.show_stagger_preview);
    }

    #[test]
    fn old_overrides_gain_new_caps_but_keep_explicit_values() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(xdg::DEVICE_PROFILES_FILE);
        std::fs::write(
            &path,
            r#"
[[profiles]]
id = "yhk-e19a"
name = "YHK-E19A (мой)"
builtin = false
"#,
        )
        .unwrap();
        let store = ConfigStore::load_from_dirs(dir.path(), dir.path());
        let profile = store
            .all_profiles()
            .into_iter()
            .find(|p| p.id == "yhk-e19a")
            .unwrap();
        assert!(
            profile.caps.paper_error_ambiguous,
            "a file without the field inherits the builtin hardware cap"
        );

        // An explicit value in the file is authoritative, even when false.
        std::fs::write(
            &path,
            r#"
[[profiles]]
id = "yhk-e19a"
name = "YHK-E19A (мой)"
builtin = false

[profiles.caps]
paper_error_ambiguous = false
"#,
        )
        .unwrap();
        let store = ConfigStore::load_from_dirs(dir.path(), dir.path());
        let profile = store
            .all_profiles()
            .into_iter()
            .find(|p| p.id == "yhk-e19a")
            .unwrap();
        assert!(!profile.caps.paper_error_ambiguous);
    }

    #[test]
    fn stale_density_flag_is_refreshed_unless_manually_overridden() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(xdg::DEVICE_PROFILES_FILE);
        // Older builds saved `density_effective = false`; it is not a choice.
        std::fs::write(
            &path,
            r#"
[[profiles]]
id = "yhk-e19a"
name = "YHK-E19A"
builtin = false

[profiles.caps]
density_effective = false
"#,
        )
        .unwrap();
        let store = ConfigStore::load_from_dirs(dir.path(), dir.path());
        let profile = store
            .all_profiles()
            .into_iter()
            .find(|p| p.id == "yhk-e19a")
            .unwrap();
        assert!(profile.caps.density_effective);

        // A profile the user marked as overridden keeps its caps.
        std::fs::write(
            &path,
            r#"
[[profiles]]
id = "yhk-e19a"
name = "YHK-E19A"
builtin = false

[profiles.caps]
density_effective = false
overridden = true
"#,
        )
        .unwrap();
        let store = ConfigStore::load_from_dirs(dir.path(), dir.path());
        let profile = store
            .all_profiles()
            .into_iter()
            .find(|p| p.id == "yhk-e19a")
            .unwrap();
        assert!(!profile.caps.density_effective);
    }

    #[test]
    fn all_profiles_merge_builtins_and_user_overrides() {
        let mut store = ConfigStore::default();
        let mut edited = store.all_profiles()[0].clone();
        edited.name = "YHK-E19A (мой)".to_string();
        let extra = DeviceProfile {
            id: "my-printer".to_string(),
            name: "Мой принтер".to_string(),
            match_rules: vec![MatchRule::Mac {
                mac: "11:22:33:44:55:66".to_string(),
            }],
            ..DeviceProfile::default()
        };
        store.user_profiles = vec![edited, extra];

        let profiles = store.all_profiles();
        assert_eq!(profiles.len(), 3);
        assert_eq!(profiles[0].id, "yhk-e19a");
        assert_eq!(profiles[0].name, "YHK-E19A (мой)");
        assert_eq!(profiles[2].id, "my-printer");
        let id = DeviceIdentity::new(Some("11:22:33:44:55:66".to_string()), None, None, None);
        assert_eq!(
            crate::profile::match_device(&profiles, &id)
                .unwrap()
                .profile_id,
            "my-printer"
        );
    }

    #[test]
    fn all_papers_merge_builtins_and_user_overrides() {
        let mut store = ConfigStore::default();
        store.user_profiles.push(DeviceProfile {
            id: "my-printer".to_string(),
            name: "Мой принтер".to_string(),
            ..DeviceProfile::default()
        });
        store
            .user_papers
            .push(PaperProfile::new("paper-30", "Моя 30 мм", 30.0, 200, 203.0));
        store.user_papers.push(
            PaperProfile::new("paper-custom", "Своя", 76.0, 608, 203.0).for_device("my-printer"),
        );
        let papers = store.all_papers();
        assert_eq!(papers.len(), 4);
        assert_eq!(papers[2].name, "Моя 30 мм");
        let visible = papers_for_device(&store.all_profiles(), &papers, "my-printer");
        assert!(visible.iter().any(|p| p.id == "paper-custom"));
        let other = papers_for_device(&store.all_profiles(), &papers, "yhk-e19a");
        assert!(other.iter().all(|p| p.id != "paper-custom"));
    }

    #[test]
    fn toml_roundtrip_preserves_profiles_papers_and_settings() {
        let dir = tempfile::tempdir().unwrap();
        let config_dir = dir.path().join("config");
        let state_dir = dir.path().join("state");
        let mut store = ConfigStore::default();
        store.config.active_profile_id = Some("my-printer".to_string());
        store.config.editor.theme = "light".to_string();
        store.config.editor.snapping = false;
        store.config.print.density = 30;
        store.user_profiles.push(DeviceProfile {
            id: "my-printer".to_string(),
            name: "Мой принтер".to_string(),
            match_rules: vec![
                MatchRule::Mac {
                    mac: "aa:bb:cc:dd:ee:ff".to_string(),
                },
                MatchRule::BtNamePattern {
                    pattern: "MyPrinter*".to_string(),
                },
                MatchRule::PublicId {
                    id: "1234".to_string(),
                },
                MatchRule::SvPrefix {
                    prefix: "V2".to_string(),
                },
            ],
            transport: TransportConfig {
                rfcomm_channel: 4,
                chunk_bytes: 256,
                chunk_pause_ms: 50,
                ..TransportConfig::default()
            },
            caps: PrinterCaps {
                overridden: true,
                ..PrinterCaps::default()
            },
            ..DeviceProfile::default()
        });
        store.user_papers.push(
            PaperProfile::new("my-paper", "Моя бумага", 76.0, 608, 203.0)
                .with_offset_dots(2)
                .with_max_length_mm(500.0)
                .for_device("my-printer"),
        );
        let profile = store.user_profiles.last_mut().unwrap();
        profile.calibration.feed_scale = 1.04;
        profile.calibration.stagger = crate::calibration::StaggerPhase::OddHigher;
        profile.calibration.set_paper(
            "paper-57",
            crate::calibration::PaperCalibration::new(0.0, 48.0).with_paper_width(56.1),
        );

        store.save_to_dirs(&config_dir, &state_dir).unwrap();
        assert!(config_dir.join(xdg::CONFIG_FILE).exists());
        assert!(config_dir.join(xdg::DEVICE_PROFILES_FILE).exists());
        assert!(config_dir.join(xdg::PAPER_PROFILES_FILE).exists());
        assert!(state_dir.is_dir());

        let loaded = ConfigStore::load_from_dirs(&config_dir, &state_dir);
        assert_eq!(loaded, store);
    }

    #[test]
    fn calibration_written_to_disk_is_loaded_and_overrides_the_builtin() {
        let dir = tempfile::tempdir().unwrap();
        let config_dir = dir.path().join("config");
        let state_dir = dir.path().join("state");
        std::fs::create_dir_all(&config_dir).unwrap();
        std::fs::write(
            config_dir.join(xdg::DEVICE_PROFILES_FILE),
            r#"[[profiles]]
id = "yhk-e19a"
name = "YHK-E19A"
builtin = false

[profiles.calibration]
feed_scale = 1.03
stagger = "odd_higher"

[profiles.calibration.papers.paper-57]
offset_mm = 0.0
width_mm = 48.0
paper_width_mm = 56.1
"#,
        )
        .unwrap();
        let loaded = ConfigStore::load_from_dirs(&config_dir, &state_dir);
        let profile = loaded
            .all_profiles()
            .into_iter()
            .find(|profile| profile.id == "yhk-e19a")
            .unwrap();
        let paper = profile
            .calibration
            .paper("paper-57")
            .expect("paper calibration parsed");
        assert!((paper.paper_width_mm - 56.1).abs() < 0.001);
        assert_eq!(
            profile.calibration.stagger,
            crate::calibration::StaggerPhase::OddHigher
        );
        assert!((profile.calibration.feed_scale - 1.03).abs() < 0.001);
    }

    #[test]
    fn missing_files_load_as_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let store =
            ConfigStore::load_from_dirs(&dir.path().join("config"), &dir.path().join("state"));
        assert_eq!(store, ConfigStore::default());
        assert_eq!(store.all_profiles().len(), 2);
        assert_eq!(store.all_papers().len(), 3);
    }

    #[test]
    fn optional_ids_survive_toml_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = ConfigStore::default();
        store.config.active_profile_id = None;
        store.config.active_paper_profile_id = None;
        store
            .save_to_dirs(&dir.path().join("config"), &dir.path().join("state"))
            .unwrap();
        let loaded =
            ConfigStore::load_from_dirs(&dir.path().join("config"), &dir.path().join("state"));
        assert_eq!(loaded.config.active_profile_id, None);
        assert_eq!(loaded.config.active_paper_profile_id, None);
    }

    #[test]
    fn damaged_config_falls_back_to_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let config_dir = dir.path().join("config");
        fs::create_dir_all(&config_dir).unwrap();
        fs::write(config_dir.join(xdg::CONFIG_FILE), "this is not = = toml").unwrap();
        let store = ConfigStore::load_from_dirs(&config_dir, &dir.path().join("state"));
        assert_eq!(store.config, AppConfig::default());
    }

    #[test]
    fn load_and_save_use_xdg_paths() {
        let _guard = ENV_LOCK.lock().unwrap();
        let root = tempfile::tempdir().unwrap();
        let conf = root.path().join("xdg-config");
        let state = root.path().join("xdg-state");
        std::env::set_var("XDG_CONFIG_HOME", &conf);
        std::env::set_var("XDG_STATE_HOME", &state);

        let mut store = ConfigStore::load();
        store.config.print.feed_lines = 7;
        store.save().unwrap();
        assert_eq!(
            store.config_path(),
            conf.join("catprint-studio").join(xdg::CONFIG_FILE)
        );
        assert_eq!(store.state_dir(), state.join("catprint-studio"));
        assert_eq!(ConfigStore::load().config.print.feed_lines, 7);

        std::env::remove_var("XDG_CONFIG_HOME");
        std::env::remove_var("XDG_STATE_HOME");
    }
}
