/**
 * Voices grouped by name: one name may exist with several models (one voice
 * per model), shown as a section (the name) with one line per model. The
 * same rule as cs-server's `current::grouped_by_name`: sections in the order
 * their first voice comes in the list given (so a list already ordered by
 * `currentFirst` keeps the section in use first), and inside a section the
 * current voice first, then those of installed models, then the others in
 * their own order.
 *
 * Names are compared as the engine compares them (`voice_name_key`): case
 * and accents aside, spaces trimmed.
 */

/** The comparison key of a voice name (case and accents aside). */
export function voiceNameKey(name: string): string {
  return name.normalize('NFD').replace(/\p{M}/gu, '').trim().toLowerCase().replace(/\s+/g, ' ');
}

export const sameVoiceName = (a: string, b: string) => voiceNameKey(a) === voiceNameKey(b);

export interface NameGroup<T> {
  /** The key the voices share. */
  key: string;
  /** The name shown: the first voice's. */
  name: string;
  voices: T[];
}

export function groupByName<T>(
  items: readonly T[],
  nameOf: (item: T) => string,
  rank: {current?: (item: T) => boolean; installed?: (item: T) => boolean} = {},
): NameGroup<T>[] {
  const groups = new Map<string, NameGroup<T>>();
  for (const item of items) {
    const key = voiceNameKey(nameOf(item));
    const g = groups.get(key);
    if (g) g.voices.push(item);
    else groups.set(key, {key, name: nameOf(item), voices: [item]});
  }
  const score = (v: T) => (rank.current?.(v) ? 0 : rank.installed?.(v) === false ? 2 : 1);
  return [...groups.values()].map((g) => ({
    ...g,
    voices: g.voices
      .map((v, i) => ({v, i}))
      .sort((a, b) => score(a.v) - score(b.v) || a.i - b.i)
      .map((x) => x.v),
  }));
}

/** {@link groupByName} flattened: same-name voices adjacent. */
export function nameAdjacent<T>(
  items: readonly T[],
  nameOf: (item: T) => string,
  rank: {current?: (item: T) => boolean; installed?: (item: T) => boolean} = {},
): T[] {
  return groupByName(items, nameOf, rank).flatMap((g) => g.voices);
}

/**
 * The voices a new voice named `name` with each of `models` would take the
 * place of (same name, same model): what the overwrite question lists.
 */
export function nameConflicts<T extends {name: string; model: string}>(
  voices: readonly T[],
  name: string,
  models: readonly string[],
): T[] {
  return voices.filter((v) => models.includes(v.model) && sameVoiceName(v.name, name));
}
