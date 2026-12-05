//! Configuration I/O errors. User-facing messages are in Russian.

use thiserror::Error;

#[derive(Error, Debug)]
pub enum ConfigError {
    #[error("ошибка ввода-вывода конфигурации: {0}")]
    Io(#[from] std::io::Error),

    #[error("ошибка разбора TOML: {0}")]
    TomlParse(#[from] toml::de::Error),

    #[error("ошибка записи TOML: {0}")]
    TomlWrite(#[from] toml::ser::Error),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_messages_are_user_facing_russian() {
        let err = ConfigError::Io(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "нет файла",
        ));
        let text = err.to_string();
        assert!(text.starts_with("ошибка ввода-вывода конфигурации"));
        assert!(text.contains("нет файла"));
    }
}
