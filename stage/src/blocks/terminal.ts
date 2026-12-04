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

import type {TerminalNode} from '../protocol';
import {h, setAttr, setText, strs} from './dom';
import type {Block} from './types';

export function terminal(node: TerminalNode): Block<TerminalNode> {
  const screen = h('span', {class: 'b-terminal-screen'});
  const caret = h('span', {class: 'b-terminal-cursor', 'aria-hidden': 'true', hidden: true});
  const pre = h('pre', {class: 'b-terminal-pre'}, screen);
  const el = h('div', {class: 'b-terminal', role: 'region', 'aria-live': 'off'}, pre);
  const rows: HTMLElement[] = [];
  screen.append(caret);
  const update = (n: TerminalNode) => {
    setAttr(el, 'aria-label', n.props?.label);
    const lines = strs(n.props?.lines);
    while (rows.length > lines.length) rows.pop()?.remove();
    lines.forEach((line, i) => {
      if (!rows[i]) {
        rows[i] = h('span', {class: 'b-terminal-row'});
        screen.insertBefore(rows[i], caret);
      }
      // Text nodes keep program output inert, including HTML and escape sequences.
      setText(rows[i], line + (i < lines.length - 1 ? '\n' : ''));
    });
    const cursor = n.props?.cursor;
    const visible = !!cursor && Number.isInteger(cursor.row) && Number.isInteger(cursor.col) &&
      cursor.row >= 0 && cursor.row < 40 && cursor.col >= 0 && cursor.col < 160;
    caret.hidden = !visible;
    setAttr(caret, 'style', visible ? `top: ${cursor.row * 1.5}em; left: ${cursor.col}ch` : null);
    // Trimmed blank rows can still contain the cursor.
    setAttr(screen, 'style', `min-height: ${Math.max(8, visible ? cursor.row + 1 : 0) * 1.5}em; min-width: ${visible ? cursor.col + 1 : 0}ch`);
  };
  update(node);
  return {el, update};
}
