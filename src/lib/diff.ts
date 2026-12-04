/**
 * Word-level comparison of two transcriptions, to point at what a model heard
 * differently. Case and the punctuation around a word are ignored: they say
 * little about fidelity, and Whisper sizes differ mostly on them. Accents
 * count ("a" and "à" are different words).
 */

/** A piece of the text to display: a word or the spacing between words. */
export interface Segment {
  text: string;
  /** A word missing from the reference text at that place. */
  changed: boolean;
}

const EDGE_PUNCTUATION = /^[\p{P}\p{S}]+|[\p{P}\p{S}]+$/gu;

const normalise = (word: string) => word.toLocaleLowerCase().replace(EDGE_PUNCTUATION, '');

/** Beyond this many cells the table is not worth building for a hint. */
const MAX_CELLS = 250_000;

/**
 * Splits `text` into segments, marking its words that are not part of the
 * longest common word sequence with `reference`. Null when the texts are too
 * long to compare cheaply.
 */
export function diffWords(text: string, reference: string): Segment[] | null {
  const tokens = text.split(/(\s+)/).filter((t) => t !== '');
  const words: {index: number; key: string}[] = [];
  tokens.forEach((t, index) => {
    if (/^\s+$/.test(t)) return;
    const key = normalise(t);
    // A dash or a lone symbol is neither right nor wrong.
    if (key !== '') words.push({index, key});
  });
  const ref = reference
    .split(/\s+/)
    .map(normalise)
    .filter((k) => k !== '');
  const n = words.length;
  const m = ref.length;
  if ((n + 1) * (m + 1) > MAX_CELLS) return null;

  // Longest common subsequence, suffix lengths, one flat array.
  const width = m + 1;
  const lcs = new Uint16Array((n + 1) * width);
  for (let i = n - 1; i >= 0; i--) {
    for (let j = m - 1; j >= 0; j--) {
      lcs[i * width + j] =
        words[i].key === ref[j]
          ? lcs[(i + 1) * width + j + 1] + 1
          : Math.max(lcs[(i + 1) * width + j], lcs[i * width + j + 1]);
    }
  }
  const changed = new Set<number>();
  let i = 0;
  let j = 0;
  while (i < n) {
    if (j < m && words[i].key === ref[j]) {
      i++;
      j++;
    } else if (j < m && lcs[i * width + j + 1] >= lcs[(i + 1) * width + j]) {
      j++;
    } else {
      changed.add(words[i].index);
      i++;
    }
  }
  return tokens.map((t, index) => ({text: t, changed: changed.has(index)}));
}
