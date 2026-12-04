/**
 * The audio feed's types. The point-cloud face this file used to simulate
 * is gone; `audioFeed.ts` still imports these from here, so they stay until
 * that file moves them.
 */

/** What the audio feed is asked for: which source to follow. */
export type PresenceMode = 'idle' | 'loading' | 'listening' | 'working' | 'speaking';

export interface AudioSample {
  /** Smoothed, gain-adjusted bands, 0..1. */
  bands: Float32Array;
  /** Overall level 0..1. */
  level: number;
  /** Envelope-driven opening 0..1 (unused by the styles). */
  mouth: number;
  /** Real or synthetic sound is driving the view (not silence). */
  live: boolean;
}
