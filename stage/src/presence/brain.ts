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

import {iconMark, iconShape} from '../blocks/icons';
import type {Mark} from '../blocks/marks';
import type {BrainBadge} from '../protocol';

/** Drawn when the host names no icon, or one this page does not know. */
const FALLBACK = 'brain';

/**
 * The brain in use, as the presence shows it. The mark itself is drawn by
 * the presence in its own canvas (`PresenceView`), a provider's mark in its
 * own colours, a neutral icon in the form's colour. This holds the words:
 * one muted line under the figure with the user's choice, the model and
 * its effort level (never the provider: the mark says it), and the label
 * that is part of the presence button's accessible name and its tooltip
 * (the provider, the model, the effort).
 */
export class BrainView {
  readonly el = document.createElement('span');
  readonly label = document.createElement('span');
  /** A provider's own mark, in its colours; null for a neutral icon or no brain. */
  mark: Mark | null = null;
  /** A neutral icon's shape in the 24×24 grid; null with a mark or no brain. */
  shape: {d: string; filled: boolean} | null = null;

  constructor() {
    this.el.className = 'presence-brain';
    this.el.setAttribute('aria-hidden', 'true');
    this.label.className = 'visually-hidden';
    this.set(null);
  }

  set(brain: BrainBadge | null) {
    // Part of the presence button's accessible name, never a live region.
    this.label.textContent = brain ? [brain.name, brain.model, brain.effort].filter(Boolean).join(' · ') : '';
    this.el.replaceChildren();
    const line: [string, string | undefined][] = brain ? [['model', brain.model], ['effort', brain.effort]] : [];
    for (const [kind, value] of line) {
      if (!value) continue;
      const text = document.createElement('span');
      text.className = `presence-brain-${kind}`;
      text.textContent = value;
      text.dir = 'auto';
      this.el.append(text);
    }
    this.el.hidden = !this.el.childElementCount;
    // The server alone maps a provider to its icon (`cs_server::brains::icon`).
    this.mark = brain ? iconMark(brain.icon) : null;
    this.shape = brain && !this.mark ? (iconShape(brain.icon) ?? iconShape(FALLBACK)) : null;
  }

  /** The provider, the model and the effort, for the tooltip; empty without a brain. */
  get words(): string {
    return this.label.textContent ?? '';
  }
}
