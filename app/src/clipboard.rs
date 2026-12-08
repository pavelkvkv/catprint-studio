//! Thin access layer over the OS clipboard.
//!
//! Wrapping `arboard` keeps the paste logic testable without touching the
//! developer's real clipboard, which is especially important for the empty
//! ownership marker written on Ctrl+C.

use std::path::PathBuf;

pub struct ClipboardImage {
    pub width: usize,
    pub height: usize,
    pub bytes: Vec<u8>,
}

/// Everything the editor needs from the system clipboard.
pub trait ClipboardAccess {
    /// Whether a real OS clipboard backend exists at all.
    fn is_available(&self) -> bool;
    /// Current clipboard image, if the owner offers one.
    fn get_image(&mut self) -> Option<ClipboardImage>;
    /// Current file list (`text/uri-list`), if any.
    fn get_files(&mut self) -> Vec<PathBuf>;
    /// Current clipboard text; `None` when the clipboard is empty or holds
    /// only non-text data.
    fn get_text(&mut self) -> Option<String>;
    /// Replace the clipboard with `text`. Returns whether the write succeeded.
    fn set_text(&mut self, text: &str) -> bool;
}

/// Real clipboard backend; all failures degrade to "no data".
pub struct OsClipboard {
    inner: Option<arboard::Clipboard>,
}

impl OsClipboard {
    pub fn new() -> Self {
        Self {
            inner: arboard::Clipboard::new().ok(),
        }
    }

    pub fn is_available(&self) -> bool {
        self.inner.is_some()
    }
}

impl Default for OsClipboard {
    fn default() -> Self {
        Self::new()
    }
}

impl ClipboardAccess for OsClipboard {
    fn is_available(&self) -> bool {
        self.inner.is_some()
    }

    fn get_image(&mut self) -> Option<ClipboardImage> {
        let image = self.inner.as_mut()?.get_image().ok()?;
        Some(ClipboardImage {
            width: image.width,
            height: image.height,
            bytes: image.bytes.into_owned(),
        })
    }

    fn get_files(&mut self) -> Vec<PathBuf> {
        self.inner
            .as_mut()
            .and_then(|clipboard| clipboard.get().file_list().ok())
            .unwrap_or_default()
    }

    fn get_text(&mut self) -> Option<String> {
        self.inner.as_mut()?.get_text().ok()
    }

    fn set_text(&mut self, text: &str) -> bool {
        self.inner
            .as_mut()
            .map(|clipboard| clipboard.set_text(text.to_owned()).is_ok())
            .unwrap_or(false)
    }
}
