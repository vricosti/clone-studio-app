/**
 * The `audio` message's payload: 24 band bytes in base64 and a level byte.
 * Pure, so the checks run it under Node.
 */

export const BANDS = 24;

/** Base64 of exactly `n` bytes to bytes; null for anything else (a bad frame is dropped). */
export function decodeBands(b64: string, n = BANDS): Uint8Array | null {
  // 24 bytes are 32 base64 characters; refuse long strings before decoding.
  if (typeof b64 !== 'string' || b64.length > 4 * Math.ceil(n / 3) + 4) return null;
  let s: string;
  try {
    s = atob(b64);
  } catch {
    return null;
  }
  if (s.length !== n) return null;
  const out = new Uint8Array(n);
  for (let i = 0; i < n; i++) out[i] = s.charCodeAt(i);
  return out;
}

/** Bytes to base64 (the demo's synthetic frames). */
export function encodeBands(bytes: ArrayLike<number>): string {
  let s = '';
  for (let i = 0; i < bytes.length; i++) s += String.fromCharCode(Math.max(0, Math.min(255, Math.round(bytes[i]))));
  return btoa(s);
}

/** The level byte (dBFS [-60, 0] mapped to 0..255) as dBFS. */
export const levelToDb = (level: number) => (Math.max(0, Math.min(255, level)) / 255) * 60 - 60;

/** The level byte as 0..1, the scale the presence's feed uses. */
export const levelTo01 = (level: number) => Math.max(0, Math.min(255, level)) / 255;
