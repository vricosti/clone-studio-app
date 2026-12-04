/**
 * True inside the Tauri webview. Outside (plain browser during UI work) the
 * API facade routes to the mock backend instead.
 */
export const isTauri =
  typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
