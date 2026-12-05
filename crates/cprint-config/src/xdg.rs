//! XDG base directories and atomic file writes for configuration files.

use std::env;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[cfg(test)]
pub(crate) static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

use crate::error::ConfigError;

const APP_DIR: &str = "catprint-studio";
pub const CONFIG_FILE: &str = "config.toml";
pub const DEVICE_PROFILES_FILE: &str = "device_profiles.toml";
pub const PAPER_PROFILES_FILE: &str = "paper_profiles.toml";
pub const STATE_FILE: &str = "state.json";

/// An XDG variable is only honoured when it contains an absolute path.
fn base_dir(variable: &str, fallback: &Path) -> PathBuf {
    match env::var_os(variable) {
        Some(value) => {
            let path = PathBuf::from(value);
            if path.is_absolute() {
                path
            } else {
                fallback.to_path_buf()
            }
        }
        None => fallback.to_path_buf(),
    }
}

fn home() -> PathBuf {
    dirs::home_dir().unwrap_or_else(|| PathBuf::from("/"))
}

/// `$XDG_CONFIG_HOME/catprint-studio`, falling back to `~/.config/catprint-studio`.
pub fn config_dir() -> PathBuf {
    base_dir("XDG_CONFIG_HOME", &home().join(".config")).join(APP_DIR)
}

/// `$XDG_STATE_HOME/catprint-studio`, falling back to `~/.local/state/catprint-studio`.
pub fn state_dir() -> PathBuf {
    base_dir("XDG_STATE_HOME", &home().join(".local").join("state")).join(APP_DIR)
}

pub fn config_path() -> PathBuf {
    config_dir().join(CONFIG_FILE)
}

pub fn device_profiles_path() -> PathBuf {
    config_dir().join(DEVICE_PROFILES_FILE)
}

pub fn paper_profiles_path() -> PathBuf {
    config_dir().join(PAPER_PROFILES_FILE)
}

pub fn state_path() -> PathBuf {
    state_dir().join(STATE_FILE)
}

/// Writes through a temporary file in the same directory and renames it into
/// place, so readers never observe a partially written configuration file.
pub fn atomic_write(path: &Path, contents: &str) -> Result<(), ConfigError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }

    let name = path.file_name().and_then(|n| n.to_str()).ok_or_else(|| {
        ConfigError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "некорректный путь файла конфигурации",
        ))
    })?;
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let tmp = path.with_file_name(format!(".{name}.{}.{nonce}.tmp", std::process::id()));

    let write_result = (|| -> Result<(), ConfigError> {
        let mut file = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        file.write_all(contents.as_bytes())?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, path)?;
        Ok(())
    })();

    if write_result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    write_result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xdg_paths_follow_environment() {
        let _guard = ENV_LOCK.lock().unwrap();
        let root = std::env::temp_dir().join(format!("cprint-xdg-test-{}", std::process::id()));
        let conf = root.join("conf");
        let state = root.join("state");
        env::set_var("XDG_CONFIG_HOME", &conf);
        env::set_var("XDG_STATE_HOME", &state);

        assert_eq!(config_dir(), conf.join(APP_DIR));
        assert_eq!(state_dir(), state.join(APP_DIR));
        assert_eq!(config_path(), conf.join(APP_DIR).join(CONFIG_FILE));
        assert_eq!(
            device_profiles_path(),
            conf.join(APP_DIR).join(DEVICE_PROFILES_FILE)
        );
        assert_eq!(
            paper_profiles_path(),
            conf.join(APP_DIR).join(PAPER_PROFILES_FILE)
        );
        assert_eq!(state_path(), state.join(APP_DIR).join(STATE_FILE));

        env::remove_var("XDG_CONFIG_HOME");
        env::remove_var("XDG_STATE_HOME");
    }

    #[test]
    fn relative_xdg_variables_are_ignored() {
        let _guard = ENV_LOCK.lock().unwrap();
        env::set_var("XDG_CONFIG_HOME", "relative/path");
        let path = config_dir();
        env::remove_var("XDG_CONFIG_HOME");
        assert!(path.is_absolute());
        assert!(path.ends_with(APP_DIR));
    }

    #[test]
    fn atomic_write_replaces_existing_file_without_leaving_temporaries() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested").join("config.toml");
        atomic_write(&path, "first = 1\n").unwrap();
        atomic_write(&path, "first = 2\n").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "first = 2\n");
        let leftovers: Vec<_> = fs::read_dir(dir.path().join("nested"))
            .unwrap()
            .filter_map(Result::ok)
            .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(leftovers.is_empty());
    }
}
