import {icon} from '../blocks/icons';
import type {BrainBadge} from '../protocol';

/** These describe providers without reproducing their trademark artwork. */
export function brainIcon(provider: string): string {
  switch (provider) {
    case 'local': return 'chip';
    case 'anthropic':
    case 'claude-cli': return 'sparkle';
    case 'openai':
    case 'codex-cli': return 'dialogue';
    case 'google':
    case 'agy-cli': return 'gemini';
    case 'grok-cli': return 'bolt';
    default: return 'endpoint';
  }
}

export class BrainView {
  readonly el = document.createElement('span');
  readonly label = document.createElement('span');

  constructor() {
    this.el.className = 'presence-brain';
    this.el.setAttribute('aria-hidden', 'true');
    this.label.className = 'visually-hidden';
    this.set(null);
  }

  set(brain: BrainBadge | null) {
    this.el.replaceChildren();
    this.el.hidden = !brain;
    // Part of the presence button's accessible name, never a live region.
    this.label.textContent = brain ? [brain.name, brain.model].filter(Boolean).join(' · ') : '';
    if (!brain) return;
    const mark = icon(brainIcon(brain.provider), 24);
    if (mark) this.el.append(mark);
    for (const [kind, value] of [['name', brain.name], ['model', brain.model]]) {
      if (!value) continue;
      const text = document.createElement('span');
      text.className = `presence-brain-${kind}`;
      text.textContent = value;
      text.dir = 'auto';
      this.el.append(text);
    }
  }
}
