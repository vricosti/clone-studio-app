import {openUrl} from '@tauri-apps/plugin-opener';
import {isTauri} from './env';

/**
 * Opens a web page in the user's browser. Rejects when it cannot (in the app
 * this needs the opener plugin registered in `src-tauri`), so the caller can
 * show the link instead.
 */
export async function openInBrowser(url: string): Promise<void> {
  if (isTauri) {
    await openUrl(url);
    return;
  }
  window.open(url, '_blank', 'noopener,noreferrer');
}
