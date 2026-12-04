/**
 * The system the window runs on, for texts that name its keys: ⌘ and ⌥ on
 * macOS, Ctrl and Alt elsewhere. Read from the user agent, which WebKit
 * (macOS), WebView2 (Windows) and WebKitGTK (Linux) all fill.
 */
export const isMac = typeof navigator !== 'undefined' && /Mac|iPhone|iPad/.test(navigator.userAgent);
