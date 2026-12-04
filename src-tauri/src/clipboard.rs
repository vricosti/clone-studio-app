//! The clipboard's text, read natively for a workflow step's Paste button
//! when the stage page could not read it itself (its web clipboard API
//! refused or unavailable in the frame). Called only on that click; the
//! text is never logged nor sent to a model.

/// The general pasteboard's plain text (`None`: none, or not readable on
/// this platform).
#[cfg(target_os = "macos")]
pub fn text() -> Option<String> {
    use objc2_app_kit::{NSPasteboard, NSPasteboardTypeString};
    let board = NSPasteboard::generalPasteboard();
    // SAFETY: an AppKit constant, initialised by the framework before any
    // code of the app runs.
    let kind = unsafe { NSPasteboardTypeString };
    board.stringForType(kind).map(|s| s.to_string())
}

/// No native read is wired on this platform: the page's own clipboard API
/// is the only path (or the keyboard's paste).
#[cfg(not(target_os = "macos"))]
pub fn text() -> Option<String> {
    None
}

/// `readClipboardText` in api.ts: the New voice link field's Paste button
/// when the webview's own clipboard API is refused.
#[tauri::command]
pub async fn read_clipboard_text() -> Option<String> {
    tauri::async_runtime::spawn_blocking(text)
        .await
        .ok()
        .flatten()
}
