use std::io;

use thiserror::Error;

/// Validation errors detected before a single byte reaches the printer.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum JobError {
    #[error("пустой растр: нет ни одной чёрной точки")]
    EmptyRaster,
    #[error("нулевая высота растра")]
    ZeroHeight,
    #[error("нулевая ширина растра")]
    ZeroWidth,
    #[error("нулевая ширина растра в профиле принтера")]
    InvalidProfileWidth,
    #[error("ширина растра {actual} точек не совпадает с профилем ({expected} точек)")]
    WidthMismatch { actual: u32, expected: u32 },
    #[error("неверный размер данных растра: {actual} байт, ожидалось {expected}")]
    DataLengthMismatch { actual: usize, expected: usize },
    #[error("{0}")]
    Invalid(String),
}

/// Errors raised by a [`Transport`](crate::transport::Transport) implementation.
#[derive(Debug, Error)]
pub enum TransportError {
    #[error("ошибка ввода-вывода: {0}")]
    Io(#[from] io::Error),
    #[error("ошибка подключения: {0}")]
    Connect(String),
    #[error("принтер не подключён")]
    NotConnected,
    #[error("таймаут операции с принтером")]
    TimedOut,
}

impl TransportError {
    /// EBUSY/EAGAIN: the printer still holds the previous RFCOMM link.
    pub fn is_busy(&self) -> bool {
        matches!(
            self,
            TransportError::Io(err)
                if matches!(err.raw_os_error(), Some(16) | Some(11))
        )
    }

    /// Errors that are worth retrying while a sleeping printer wakes up:
    /// EBUSY/EAGAIN, EHOSTDOWN, EHOSTUNREACH, ENETUNREACH, ETIMEDOUT.
    pub fn is_transient(&self) -> bool {
        match self {
            TransportError::Io(err) => {
                matches!(
                    err.raw_os_error(),
                    Some(16) | Some(11) | Some(112) | Some(113) | Some(101) | Some(110)
                )
            }
            TransportError::TimedOut => true,
            TransportError::Connect(_) => true,
            TransportError::NotConnected => false,
        }
    }

    pub fn is_timeout(&self) -> bool {
        match self {
            TransportError::TimedOut => true,
            TransportError::Io(err) => matches!(
                err.kind(),
                io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
            ),
            _ => false,
        }
    }
}
