//! Error type for project I/O.

use thiserror::Error;

#[derive(Error, Debug)]
pub enum ProjectError {
    #[error("ошибка ввода-вывода: {0}")]
    Io(#[from] std::io::Error),

    #[error("ошибка ZIP-контейнера: {0}")]
    Zip(#[from] zip::result::ZipError),

    #[error("ошибка JSON проекта: {0}")]
    Json(#[from] serde_json::Error),

    #[error("повреждённый проект: {0}")]
    Corrupt(String),

    #[error("версия формата {0} новее поддерживаемой")]
    UnsupportedVersion(u32),
}
