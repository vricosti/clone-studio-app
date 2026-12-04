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
 * own colours, a neutral icon in the form's colour. The words are not
 * drawn (the mark already says which brain it is): they are the label that
 * is part of the presence button's accessible name, and its tooltip.
 */
export class BrainView {
  readonly label = document.createElement('span');
  /** A provider's own mark, in its colours; null for a neutral icon or no brain. */
  mark: Mark | null = null;
  /** A neutral icon's shape in the 24×24 grid; null with a mark or no brain. */
  shape: {d: string; filled: boolean} | null = null;

  constructor() {
    this.label.className = 'visually-hidden';
    this.set(null);
  }

  set(brain: BrainBadge | null) {
    // Part of the presence button's accessible name, never a live region.
    this.label.textContent = brain ? [brain.name, brain.model].filter(Boolean).join(' · ') : '';
    // The server alone maps a provider to its icon (`cs_server::brains::icon`).
    this.mark = brain ? iconMark(brain.icon) : null;
    this.shape = brain && !this.mark ? (iconShape(brain.icon) ?? iconShape(FALLBACK)) : null;
  }

  /** The provider and model names, for the tooltip; empty without a brain. */
  get words(): string {
    return this.label.textContent ?? '';
  }
}
