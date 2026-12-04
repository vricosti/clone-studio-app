/****************************************************************************
**
** Copyright (C) 2026 Vince Ricosti
** Contact: https://github.com/vricosti/clone-studio-app
**
** This file is part of Clone Studio.
**
** $CS_BEGIN_LICENSE:AGPL$
** Commercial License Usage
** Licensees holding a valid commercial Clone Studio license may use this
** file in accordance with the commercial license agreement provided with
** the Software or, alternatively, in accordance with the terms contained
** in a written agreement between you and the copyright holder. For
** licensing terms and conditions see the file COMMERCIAL.md.
**
** GNU Affero General Public License Usage
** Alternatively, this file may be used under the terms of the GNU Affero
** General Public License version 3 as published by the Free Software
** Foundation and appearing in the file LICENSE included in the packaging
** of this file. Please review the following information to ensure the
** GNU Affero General Public License version 3 requirements will be met:
** https://www.gnu.org/licenses/agpl-3.0.html.
**
** SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-CloneStudio-Commercial
** $CS_END_LICENSE$
**
****************************************************************************/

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
