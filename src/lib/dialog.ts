import {open, save} from '@tauri-apps/plugin-dialog';
import {AUDIO_FILE_EXTENSIONS} from './api';
import {isTauri} from './env';

const defaultFileName = () => {
  const d = new Date();
  const pad = (n: number) => String(n).padStart(2, '0');
  return (
    `clone-studio-${d.getFullYear()}${pad(d.getMonth() + 1)}${pad(d.getDate())}` +
    `-${pad(d.getHours())}${pad(d.getMinutes())}.wav`
  );
};

/** Asks where to save the generated WAV. null when the user cancels. */
export async function pickExportPath(
  title: string,
  filterName: string,
): Promise<string | null> {
  const name = defaultFileName();
  if (!isTauri) return `~/Desktop/${name}`;
  const path = await save({
    title,
    defaultPath: name,
    filters: [{name: filterName, extensions: ['wav']}],
  });
  if (!path) return null;
  return /\.wav$/i.test(path) ? path : `${path}.wav`;
}

/**
 * Asks for an audio or video file to take a voice from. Resolves with its
 * absolute path, or null when the user cancels. In the browser (mock) a
 * made-up path stands for the file; `?pick=<name>` chooses its name.
 */
export async function pickAudioFile(title: string, filterName: string): Promise<string | null> {
  if (!isTauri) {
    const name = new URLSearchParams(window.location.search).get('pick') ?? 'Interview radio.mp3';
    return `/Users/you/Music/${name}`;
  }
  const path = await open({
    title,
    multiple: false,
    directory: false,
    filters: [{name: filterName, extensions: AUDIO_FILE_EXTENSIONS}],
  });
  return typeof path === 'string' ? path : null;
}
