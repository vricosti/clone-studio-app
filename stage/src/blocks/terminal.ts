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
import type {TerminalNode, TerminalRun} from '../protocol';
import {h, setAttr, setText, strs} from './dom';
import type {Block} from './types';

/**
 * The terminal's own colours, the same in the light and the dark theme: a
 * program draws for a dark terminal, and its 24-bit colours are used as
 * given, so the background they are read on must not change with the
 * theme. The sixteen named colours are the page's choice: each is legible
 * on `BG` (a contrast of 4.5 or more, "black" included, which a real
 * terminal would draw invisible). `styles.css` reads `BG` and `FG` through
 * the two custom properties set on the block.
 */
const BG = '#14161b';
const FG = '#d7dae0';
const PALETTE = [
  '#8a909c', '#f0717b', '#8fcf7a', '#e2c275', '#6fb0f5', '#d08ae6', '#5fcfd6', '#cfd3da',
  '#a4abb6', '#ff8f96', '#a9e391', '#f2d68a', '#92c6ff', '#e3a8f5', '#86e3e8', '#ffffff',
];
/**
 * A row's height in `em` where the `lh` unit is not known. Rows take the
 * font's own line height (`line-height: normal` in `styles.css`): that is
 * the height block and box-drawing characters are designed to fill, so a
 * logo made of them has no gap between its rows.
 */
const LINE = 1.2;
const ROWS = 40;
const COLS = 160;
/** The least contrast a run's text keeps with its background. */
const LEGIBLE = 4.5;

type Rgb = [number, number, number];

const rgbOf = (hex: string): Rgb => [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16)) as Rgb;
const hexOf = (c: Rgb) => `#${c.map((v) => Math.round(v).toString(16).padStart(2, '0')).join('')}`;
const mix = (a: Rgb, b: Rgb, t: number): Rgb => a.map((v, i) => v + (b[i] - v) * t) as Rgb;

/** WCAG relative luminance. */
function luminance(c: Rgb): number {
  const [r, g, b] = c.map((v) => {
    const s = v / 255;
    return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

function contrast(a: Rgb, b: Rgb): number {
  const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x);
  return (hi + 0.05) / (lo + 0.05);
}

/**
 * A colour of a run as an RGB value: one of the sixteen (a whole number
 * from 0 to 15) or `#rrggbb`. Anything else is no colour: no text of the
 * scene ever becomes CSS.
 */
function colour(v: unknown): Rgb | null {
  if (typeof v === 'number') return Number.isInteger(v) && v >= 0 && v < 16 ? rgbOf(PALETTE[v]) : null;
  return typeof v === 'string' && /^#[0-9a-fA-F]{6}$/.test(v) ? rgbOf(v) : null;
}

/** `fg` moved towards white or black until it can be read on `bg`. */
function legible(fg: Rgb, bg: Rgb): Rgb {
  if (contrast(fg, bg) >= LEGIBLE) return fg;
  const white: Rgb = [255, 255, 255];
  const black: Rgb = [0, 0, 0];
  const to = contrast(white, bg) >= contrast(black, bg) ? white : black;
  for (let t = 0.125; t < 1; t += 0.125) {
    const c = mix(fg, to, t);
    if (contrast(c, bg) >= LEGIBLE) return c;
  }
  return to;
}

/** The runs of a row that can be drawn: whole lengths inside the row. */
function runsOf(v: unknown): TerminalRun[] {
  if (!Array.isArray(v)) return [];
  const out: TerminalRun[] = [];
  let left = COLS;
  for (const r of v.slice(0, COLS) as TerminalRun[]) {
    if (typeof r !== 'object' || r === null || !Number.isInteger(r.len) || r.len < 1 || r.len > left) break;
    left -= r.len;
    out.push(r);
  }
  return out;
}

/** The full block: a cell wholly in the foreground colour. */
const BLOCK = '\u2588';

/**
 * A span for `text` drawn as `run` says; its colours are values computed
 * here. `solid`: the text is full blocks only, drawn as cells filled with
 * the foreground colour rather than as glyphs, whose edges would leave
 * hairlines between the cells of a logo.
 */
function span(text: string, run: TerminalRun, solid = false): HTMLElement {
  let fg = colour(run.fg);
  let bg = colour(run.bg);
  if (run.inverse === true) [fg, bg] = [bg ?? rgbOf(BG), fg ?? rgbOf(FG)];
  const el = h('span', {class: 'b-terminal-run'}, text);
  if (solid) {
    let fill = fg ?? rgbOf(FG);
    if (run.dim === true) fill = mix(fill, bg ?? rgbOf(BG), 0.4);
    el.style.color = el.style.backgroundColor = hexOf(fill);
    return el;
  }
  if (run.bold === true) el.classList.add('is-bold');
  if (run.italic === true) el.classList.add('is-italic');
  if (run.underline === true) el.classList.add('is-underline');
  const dim = run.dim === true;
  if (fg || bg || dim) {
    const back = bg ?? rgbOf(BG);
    let front = fg ?? rgbOf(FG);
    if (dim) front = mix(front, back, 0.4);
    el.style.color = hexOf(legible(front, back));
    if (bg) el.style.backgroundColor = hexOf(bg);
  }
  return el;
}

export function terminal(node: TerminalNode): Block<TerminalNode> {
  const screen = h('span', {class: 'b-terminal-screen'});
  const caret = h('span', {class: 'b-terminal-cursor', 'aria-hidden': 'true', hidden: true});
  const pre = h('pre', {class: 'b-terminal-pre'}, screen);
  const el = h('div', {class: 'b-terminal', role: 'region', 'aria-live': 'off'}, pre);
  el.style.setProperty('--terminal-bg', BG);
  el.style.setProperty('--terminal-fg', FG);
  const rows: HTMLElement[] = [];
  /** What each row was drawn from: an unchanged row is left alone. */
  const drawn: string[] = [];
  screen.append(caret);
  const update = (n: TerminalNode) => {
    setAttr(el, 'aria-label', n.props?.label);
    const lines = strs(n.props?.lines).slice(0, ROWS);
    const styles: unknown[] = Array.isArray(n.props?.styles) ? n.props.styles : [];
    while (rows.length > lines.length) {
      rows.pop()?.remove();
      drawn.pop();
    }
    lines.forEach((line, i) => {
      if (!rows[i]) {
        rows[i] = h('span', {class: 'b-terminal-row'});
        screen.insertBefore(rows[i], caret);
      }
      const end = i < lines.length - 1 ? '\n' : '';
      const runs = runsOf(styles[i]);
      if (!runs.length) {
        // Text nodes keep program output inert, including HTML and escape sequences.
        // A row that had runs is rewritten whole: the same text may have lost its colours.
        if (drawn[i]) rows[i].textContent = line + end;
        else setText(rows[i], line + end);
        drawn[i] = '';
        return;
      }
      const key = JSON.stringify([line, end, runs]);
      if (drawn[i] === key) return;
      drawn[i] = key;
      // Counted in characters, as the host counts them, not in UTF-16 units.
      const chars = Array.from(line);
      const parts: (HTMLElement | string)[] = [];
      let at = 0;
      for (const run of runs) {
        if (at >= chars.length) break;
        // Full blocks apart from the rest of the run (see `span`).
        let piece = '';
        const flush = () => {
          if (piece) parts.push(span(piece, run, piece[0] === BLOCK));
          piece = '';
        };
        for (const c of chars.slice(at, at + run.len)) {
          if (piece && (c === BLOCK) !== (piece[0] === BLOCK)) flush();
          piece += c;
        }
        flush();
        at += run.len;
      }
      rows[i].replaceChildren(...parts, chars.slice(at).join('') + end);
    });
    const cursor = n.props?.cursor;
    const visible = !!cursor && Number.isInteger(cursor.row) && Number.isInteger(cursor.col) &&
      cursor.row >= 0 && cursor.row < ROWS && cursor.col >= 0 && cursor.col < COLS;
    caret.hidden = !visible;
    // In rows (`lh`), after the same in `em` for an engine without the unit.
    const tall = (rows: number, prop: string) => `${prop}: ${rows * LINE}em; ${prop}: ${rows}lh`;
    setAttr(caret, 'style', visible ? `${tall(cursor.row, 'top')}; left: ${cursor.col}ch` : null);
    // Trimmed blank rows can still contain the cursor.
    setAttr(screen, 'style', `${tall(Math.max(8, visible ? cursor.row + 1 : 0), 'min-height')}; min-width: ${visible ? cursor.col + 1 : 0}ch`);
  };
  update(node);
  return {el, update};
}
