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
 * The stage's one presence: a canvas run by the app's `PresenceEngine`
 * (`./engine/`, moved from the React app, whose presence the stage replaced), fed by
 * `StageAudio`. There is a single instance; the renderer moves its element
 * to where the scene wants it (the whole page, a `presence` node, or the
 * corner), so the animation never restarts when the scene changes.
 *
 * The protocol has twelve states, the engine seven visual ones plus a work
 * kind and a danger tint. What the engine draws the same (the four working
 * kinds differ only in speed there; blocked is idle in red) gets a small
 * mark here, so that every state reads without text.
 */
import {PresenceEngine} from './engine/engine';
import {
  TAU,
  clamp01,
  css,
  presenceOf,
  setAlpha,
  toneOf,
  type Ctx2D,
  type Frame,
  type VisualState,
  type WorkKind,
} from './engine/visual';
import type {BrainBadge, PresenceState, PresenceStyleId} from '../protocol';
import {BrainView} from './brain';
import {markDocument} from '../blocks/marks';
import type {StageAudio} from './feed';

export interface VisualOf {
  state: VisualState;
  work: WorkKind | null;
  alert: boolean;
}

/** Protocol state to what the engine shows. Pure (checked under Node). */
export function visualOf(s: PresenceState): VisualOf {
  switch (s) {
    case 'waiting':
      return {state: 'armed', work: null, alert: false};
    case 'hearing':
      return {state: 'listening', work: null, alert: false};
    case 'transcribing':
    case 'thinking':
    case 'tool':
    case 'loading':
      return {state: 'working', work: s, alert: false};
    case 'speaking':
      return {state: 'speaking', work: null, alert: false};
    case 'sleeping':
      return {state: 'sleeping', work: null, alert: false};
    case 'paused':
    // Someone else's voice was ignored: the form dims for a moment, as when
    // paused (no text: the user's rule).
    case 'ignored':
      return {state: 'paused', work: null, alert: false};
    case 'blocked':
      return {state: 'idle', work: null, alert: true};
    default:
      return {state: 'idle', work: null, alert: false};
  }
}

/** Marks drawn by the stage, fractions of the smaller side. */
const MARKS = {
  /** Loading: dots lighting up one after the other around the form. */
  loadDots: 12,
  loadRadius: 0.36,
  loadDot: 0.009,
  loadSecs: 2.4,
  /** Transcribing: lines being written under the form. */
  lineY: 0.33,
  lineGap: 0.032,
  lineWidths: [0.2, 0.15, 0.1],
  lineSecs: 1.6,
  /** Tool: two satellites turning fast outside the form. */
  toolRadius: 0.37,
  toolDot: 0.013,
  toolSecs: 1.3,
  /** Blocked: an exclamation sign under the form. */
  blockY: 0.33,
  blockLen: 0.05,
};

/**
 * The brain in use: its icon drawn by the presence itself, so that it is
 * part of the figure and not a badge laid over it. A provider's mark keeps
 * its own colours (its one-colour parts in the text colour); a neutral icon
 * takes the form's colour. Fractions of the smaller side.
 */
const BRAIN = {
  /** No mark under this side (CSS px): the corner, a small `presence` node. */
  minSide: 120,
  /** At the centre: a third of the ring's diameter (0.4), inside its bars at their longest and the orb's disc. */
  size: 0.13,
  /** Above the form, for the styles that draw across the centre. */
  topSize: 0.075,
  topY: -0.42,
  /** The icons' grid and stroke (`blocks/icons.ts`). */
  grid: 24,
  stroke: 1.8,
  alpha: 0.9,
};

/** Where a style leaves room for the mark. */
const brainPlace = (style: PresenceStyleId): 'centre' | 'cut' | 'top' =>
  style === 'ring' ? 'centre' : style === 'orb' ? 'cut' : 'top';

type MarkKind = 'loading' | 'transcribing' | 'tool' | 'blocked';
const MARK_KINDS: MarkKind[] = ['loading', 'transcribing', 'tool', 'blocked'];

class Marks {
  private w: Record<MarkKind, number> = {loading: 0, transcribing: 0, tool: 0, blocked: 0};
  target: MarkKind | null = null;
  /** The brain's icon, when one is shown: a neutral shape, or a mark's image. */
  brain: {path: Path2D; filled: boolean} | {image: HTMLImageElement} | null = null;
  style: PresenceStyleId = 'ring';
  private brainW = 0;
  /** How much of the centre the brain's mark takes (the engine's `hollow`). */
  hollow = 0;

  private drawBrain(ctx: Ctx2D, f: Frame, S: number) {
    const goal = this.brain && S >= BRAIN.minSide ? 1 : 0;
    this.brainW = f.reduced ? goal : this.brainW + (goal - this.brainW) * (1 - Math.exp(-f.dt / 0.12));
    if (Math.abs(goal - this.brainW) < 0.003) this.brainW = goal;
    const place = brainPlace(this.style);
    // The pause sign is drawn at the centre: the mark leaves it the place.
    const shown = this.brainW * (place === 'top' ? 1 : 1 - f.weights.paused);
    this.hollow = place === 'centre' ? this.brainW : 0;
    if (!this.brain || shown < 0.01) return;
    const size = S * (place === 'top' ? BRAIN.topSize : BRAIN.size);
    const k = size / BRAIN.grid;
    ctx.save();
    ctx.translate(f.w / 2 - size / 2, f.h / 2 + (place === 'top' ? S * BRAIN.topY : 0) - size / 2);
    ctx.scale(k, k);
    const image = 'image' in this.brain ? this.brain.image : null;
    if (place === 'cut') {
      // Inside a filled disc whose colour a mark's own could vanish in:
      // the icon is cut out of it, so the page shows through.
      ctx.globalCompositeOperation = 'destination-out';
      ctx.strokeStyle = ctx.fillStyle = '#000';
      setAlpha(ctx, f, shown);
    } else if (image) {
      // A mark's colours as they are: not added to what is under them (the
      // glow of a dark theme), not tinted by the state.
      ctx.globalCompositeOperation = 'source-over';
      setAlpha(ctx, f, shown * (1 - 0.6 * f.weights.sleeping));
    } else setAlpha(ctx, f, shown * BRAIN.alpha * presenceOf(f));
    if (image) {
      // Not decoded yet, or refused: nothing this frame.
      if (image.complete && image.naturalWidth > 0) ctx.drawImage(image, 0, 0, BRAIN.grid, BRAIN.grid);
    } else if ('path' in this.brain && this.brain.filled) ctx.fill(this.brain.path, 'evenodd');
    else if ('path' in this.brain) {
      ctx.lineWidth = BRAIN.stroke;
      ctx.lineJoin = 'round';
      ctx.stroke(this.brain.path);
    }
    ctx.restore();
  }

  draw = (ctx: Ctx2D, f: Frame) => {
    for (const k of MARK_KINDS) {
      const goal = this.target === k ? 1 : 0;
      this.w[k] += (goal - this.w[k]) * (1 - Math.exp(-f.dt / 0.12));
      if (Math.abs(goal - this.w[k]) < 0.003) this.w[k] = goal;
    }
    const S = Math.min(f.w, f.h);
    const cx = f.w / 2;
    const cy = f.h / 2;
    const tone = toneOf(f);
    ctx.strokeStyle = css(tone);
    ctx.fillStyle = css(tone);
    ctx.lineCap = 'round';
    const M = MARKS;
    this.drawBrain(ctx, f, S);

    if (this.w.loading > 0.01) {
      const n = M.loadDots;
      const lit = f.reduced ? n * 0.5 : ((f.spin / M.loadSecs) % 1) * (n + 2);
      for (let i = 0; i < n; i++) {
        const a = -Math.PI / 2 + (TAU * i) / n;
        const on = clamp01(lit - i);
        setAlpha(ctx, f, this.w.loading * (0.18 + 0.7 * on));
        ctx.beginPath();
        ctx.arc(cx + Math.cos(a) * S * M.loadRadius, cy + Math.sin(a) * S * M.loadRadius, Math.max(1.2, S * M.loadDot), 0, TAU);
        ctx.fill();
      }
    }

    if (this.w.transcribing > 0.01) {
      ctx.lineWidth = Math.max(1.2, S * 0.008);
      const p = f.reduced ? 1 : (f.spin / M.lineSecs) % 1.25;
      M.lineWidths.forEach((lw, i) => {
        const grow = clamp01(p * M.lineWidths.length - i);
        const len = S * lw;
        const x0 = cx - (S * M.lineWidths[0]) / 2;
        const y = cy + S * (M.lineY + i * M.lineGap);
        setAlpha(ctx, f, this.w.transcribing * (0.25 + 0.6 * grow));
        ctx.beginPath();
        ctx.moveTo(x0, y);
        ctx.lineTo(x0 + Math.max(1, len * grow), y);
        ctx.stroke();
      });
    }

    if (this.w.tool > 0.01) {
      const a0 = f.reduced ? 0.6 : (TAU * f.spin) / M.toolSecs;
      for (let k = 0; k < 2; k++) {
        for (let tail = 0; tail < 5; tail++) {
          const a = a0 + k * Math.PI - tail * 0.11;
          setAlpha(ctx, f, this.w.tool * (0.85 - tail * 0.16));
          ctx.beginPath();
          ctx.arc(
            cx + Math.cos(a) * S * M.toolRadius,
            cy + Math.sin(a) * S * M.toolRadius,
            Math.max(1.2, S * M.toolDot * (1 - tail * 0.15)),
            0,
            TAU,
          );
          ctx.fill();
        }
      }
    }

    if (this.w.blocked > 0.01) {
      const y = cy + S * M.blockY;
      ctx.lineWidth = Math.max(1.5, S * 0.012);
      setAlpha(ctx, f, this.w.blocked * 0.9);
      ctx.beginPath();
      ctx.moveTo(cx, y - S * M.blockLen);
      ctx.lineTo(cx, y);
      ctx.stroke();
      ctx.beginPath();
      ctx.arc(cx, y + S * 0.03, Math.max(1.2, S * 0.008), 0, TAU);
      ctx.fill();
    }
  };
}

export class PresenceView {
  readonly el: HTMLDivElement;
  private canvas: HTMLCanvasElement;
  private engine: PresenceEngine;
  private marks = new Marks();
  private state: PresenceState = 'idle';
  private active = true;
  private brain = new BrainView();

  constructor(audio: StageAudio, style: PresenceStyleId = 'ring') {
    this.el = document.createElement('div');
    this.el.className = 'presence';
    this.el.dataset.state = 'idle';
    this.canvas = document.createElement('canvas');
    this.canvas.className = 'presence-canvas';
    this.canvas.setAttribute('aria-hidden', 'true');
    this.el.append(this.canvas, this.brain.el, this.brain.label);
    this.marks.style = style;
    this.el.dataset.brainPlace = brainPlace(style);
    this.engine = new PresenceEngine(this.canvas, audio, style, (ctx, f) => {
      this.marks.draw(ctx, f);
      this.engine.hollow = this.marks.hollow;
    });

    const motion = window.matchMedia('(prefers-reduced-motion: reduce)');
    const scheme = window.matchMedia('(prefers-color-scheme: dark)');
    this.engine.setReducedMotion(motion.matches);
    this.engine.setFocused(document.hasFocus());
    motion.addEventListener('change', () => this.engine.setReducedMotion(motion.matches));
    // The theme's colours are read from CSS: after the browser applied them.
    scheme.addEventListener('change', () => this.refreshTheme());
    window.addEventListener('focus', () => this.engine.setFocused(true));
    window.addEventListener('blur', () => this.engine.setFocused(false));
    new ResizeObserver((entries) => {
      const r = entries[entries.length - 1].contentRect;
      this.engine.resize(r.width, r.height);
      // The line sits under the figure, whose marks are fractions of this
      // side; a small figure (the corner, the compact tile) has no room
      // for it: the tooltip and the accessible name say it there.
      this.el.style.setProperty('--presence-side', `${Math.min(r.width, r.height)}px`);
      this.el.dataset.brainLine = Math.min(r.width, r.height) < 240 ? 'hidden' : 'shown';
    }).observe(this.canvas);
    document.addEventListener('visibilitychange', () => this.updateRunning());
    this.updateRunning();
  }

  setState(s: PresenceState) {
    this.state = s;
    this.el.dataset.state = s;
    const v = visualOf(s);
    this.engine.setState(v.state, v.work);
    this.engine.setAlert(v.alert);
    this.marks.target = s === 'blocked' ? 'blocked' : s === 'loading' || s === 'transcribing' || s === 'tool' ? s : null;
  }

  /** Sets the brain in use; returns its words (provider, model, effort) for the tooltip. */
  setBrain(brain: BrainBadge | null): string {
    this.brain.set(brain);
    this.paintBrain();
    return this.brain.words;
  }

  /** The brain's icon for the canvas; again when the theme changes (a mark's one-colour parts). */
  private paintBrain() {
    const {mark, shape} = this.brain;
    // No `Path2D` nor `Image` where there is no canvas to draw on (the Node checks).
    if (mark && typeof Image !== 'undefined') {
      const style = getComputedStyle(this.el);
      const image = new Image();
      image.onload = () => this.engine.wake();
      // A constant of the page with three values filled in: never data.
      image.src = `data:image/svg+xml,${encodeURIComponent(
        markDocument(mark, {
          ink: style.getPropertyValue('--text').trim() || '#888',
          soft: style.getPropertyValue('--mark-soft').trim() || '0.3',
          uid: 'presence',
        }),
      )}`;
      this.marks.brain = {image};
    } else this.marks.brain = shape && typeof Path2D !== 'undefined' ? {path: new Path2D(shape.d), filled: shape.filled} : null;
    this.engine.wake();
  }

  get current() {
    return this.state;
  }

  setStyle(id: PresenceStyleId) {
    this.marks.style = id;
    this.el.dataset.brainPlace = brainPlace(id);
    this.engine.setStyle(id);
  }

  /** The page's theme changed (welcome.theme, or the OS setting). */
  refreshTheme() {
    requestAnimationFrame(() => {
      this.engine.refreshTheme();
      this.paintBrain();
    });
  }

  setActive(on: boolean) {
    this.active = on;
    this.updateRunning();
  }

  private updateRunning() {
    if (this.active && !document.hidden) this.engine.start();
    else this.engine.stop();
  }
}
