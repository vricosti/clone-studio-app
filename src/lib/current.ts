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

/**
 * Lists: the one in use first, when it is relevant. The same rule as cs-server's `current` module, which the
 * tools, the stage's lists and the settings' selects use: the items holding
 * the first rule's role first, then the second's..., then the others in
 * their own order (a stable sort: applying it again changes nothing).
 *
 * Not applied to stable lists read by position (languages, the default
 * woman/man voices, effort levels) nor to lists with no "in use".
 */

/** What makes an item current (`current::Role` in cs-server). */
export type Role = 'in-use' | 'assistant' | 'default';

export interface Marked<T> {
  item: T;
  /** Every role it holds, the one that placed it first. */
  roles: Role[];
}

export type Rule<T> = [Role, (item: T) => boolean];

export function currentFirst<T>(items: readonly T[], rules: readonly Rule<T>[]): Marked<T>[] {
  return items
    .map((item, i) => {
      const roles = rules.filter(([, holds]) => holds(item)).map(([r]) => r);
      const at = rules.findIndex(([, holds]) => holds(item));
      return {rank: at < 0 ? rules.length : at, i, m: {item, roles}};
    })
    .sort((a, b) => a.rank - b.rank || a.i - b.i)
    .map((x) => x.m);
}

/** {@link currentFirst} without the marks. */
export function ordered<T>(items: readonly T[], rules: readonly Rule<T>[]): T[] {
  return currentFirst(items, rules).map((m) => m.item);
}
