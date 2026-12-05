# Local egui-winit patch (CatPrint Studio)

Upstream `egui-winit` handles Ctrl+V itself: it asks the clipboard for text and
returns early even when the clipboard holds only an image (e.g. image/png from a
screenshot tool), so the app never sees the key press. The user-visible symptom
is `smithay paste error: supported mime-type is not found` and Ctrl+V doing
nothing while the Edit→Paste menu works.

This vendored copy (version 0.32.3, MIT/Apache-2.0) makes one behavioural change
in `src/lib.rs`: if the clipboard has no non-empty text, the paste key is passed
through as a normal key event instead of returning. `CatPrint Studio` then reads
`image/png` itself through `arboard`. In `src/clipboard.rs` the expected
"no text MIME" error is logged at debug level instead of error.

Wired in the workspace Cargo.toml via `[patch.crates-io]`.
