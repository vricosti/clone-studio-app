export type InstallationPhase = 'preparing' | 'downloading' | 'installing' | 'finishing' | 'installed' | 'cancelled' | 'failed';

export interface InstallationStatus {
  revision: number;
  model: string;
  name: string;
  phase: InstallationPhase;
  downloadedBytes: number | null;
  totalBytes: number | null;
  detail: string | null;
}

/** Percentage from real byte counts, rounded down until the last byte arrives. */
export function downloadPercent(s: InstallationStatus): number | null {
  if (s.phase !== 'downloading' || s.totalBytes === null || s.totalBytes <= 0 || s.downloadedBytes === null) return null;
  return Math.min(100, Math.floor(100 * s.downloadedBytes / s.totalBytes));
}

/**
 * The window's banner for this install steps aside: the stage is on screen
 * and one of its steps shows that same install (one display per install).
 * Anything else (another screen, the stage showing something else, the
 * install over) keeps the banner.
 */
export function stageShowsInstall(s: InstallationStatus | null, stageInstall: string | null): boolean {
  if (!s || !stageInstall) return false;
  const running = s.phase !== 'installed' && s.phase !== 'failed' && s.phase !== 'cancelled';
  return running && s.model === stageInstall;
}
