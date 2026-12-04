/**
 * The line shown when something heard is not acted on (`ignored` message):
 * the reason in the page's language, a count for repeats, the detail only
 * in the settings' tuning mode. Never the words that were heard.
 */
import {t} from './i18n';
import type {IgnoredMsg} from './protocol';

/** How long an "ignored" line stays. */
export const IGNORED_MS = 3500;
/** How long a line offering an action stays (time to read it and click). */
export const IGNORED_OFFER_MS = 10000;

/** The action a line offers, worded in the page's language, or `null`. */
export function ignoredAction(m: IgnoredMsg): {label: string; nonce: string} | null {
  if (m.offer?.action !== 'voice-filter-off') return null;
  return {label: t().ignored.filterOff, nonce: m.offer.nonce};
}

/** The line for an `ignored` message in the page's language; `null` for an unknown reason. */
export function ignoredText(m: IgnoredMsg): string | null {
  const w = t().ignored;
  const name = m.name ?? '';
  let text: string;
  switch (m.reason) {
    case 'not-recognised':
      text = `${w['not-recognised']} · ${w.hint(name)}`;
      break;
    case 'asleep':
      text = w.asleep(name);
      break;
    case 'other-voice':
    case 'own-voice':
    case 'clip-echo':
    case 'no-words':
    case 'blocked':
    case 'busy':
    case 'not-handled':
      text = w[m.reason];
      break;
    default:
      return null;
  }
  if (m.count > 1) text += ` (×${m.count})`;
  if (m.detail) text += ` · ${m.detail}`;
  return text;
}
