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
 * Input, form and the settings section. A field shows the value the
 * server sends: the DOM value is replaced only when the prop itself
 * changes (a value said aloud fills the field at once, over what was typed
 * before), never in the middle of a keystroke burst.
 */
import {t} from '../i18n';
import type {
  FormField,
  FormNode,
  InputNode,
  InputOption,
  InputProps,
  InputValue,
  SettingEntry,
  SettingOption,
  SettingsNode,
} from '../protocol';
import {Keyed, arr, domId, h, num, oneOf, setAttr, setText, show, str, strs} from './dom';
import type {Block, BlockContext} from './types';

const optionsOf = (v: unknown): InputOption[] =>
  arr<InputOption>(v)
    .filter((o) => typeof o?.id === 'string')
    .map((o) => ({id: o.id, label: str(o.label, o.id), disabled: !!o.disabled}));

/** A server value waits this long after the user's last keystroke. */
const TYPING_MS = 600;

/** One control of any kind. `onCommit` fires when the user settles a value. */
export class Field {
  readonly el: HTMLElement;
  private label = h('label', {class: 'b-field-label', id: domId('label')});
  private controlId = domId('control');
  private help = h('span', {class: 'b-field-help', id: domId('help')});
  private control!: HTMLInputElement | HTMLSelectElement | HTMLButtonElement;
  private output = h('output', {class: 'b-field-output'});
  private kind: InputProps['kind'] | null = null;
  private lastProp: unknown = Symbol('none');
  private lastOptions = '';
  private toggleOn = false;
  private row = h('span', {class: 'b-field-row'});
  /** When the user last typed in the control. */
  private lastKey = -Infinity;
  /** The Paste button of a text field that has one. */
  private pasteBtn: HTMLButtonElement | null = null;
  /** What the Paste button does (set by the form that holds the field). */
  onPaste?: () => void;

  constructor(
    props: InputProps,
    private onCommit: (v: InputValue) => void,
    private onInput?: () => void,
  ) {
    this.el = h('div', {class: 'b-field'}, this.label, this.row, this.help);
    this.update(props);
  }

  get value(): InputValue {
    const c = this.control;
    switch (this.kind) {
      case 'number':
      case 'slider': {
        const n = Number((c as HTMLInputElement).value);
        return Number.isFinite(n) ? n : 0;
      }
      case 'toggle':
        return this.toggleOn;
      default:
        return (c as HTMLInputElement | HTMLSelectElement).value;
    }
  }

  focus() {
    this.control.focus();
  }

  /** Puts `v` in a text field as if typed: the server's value does not
   *  replace it (its prop did not change); nothing is submitted. */
  fill(v: string) {
    const c = this.control;
    if (!(c instanceof HTMLInputElement) || c.type !== 'text') return;
    c.value = v;
    this.lastKey = performance.now();
    c.focus();
    c.dispatchEvent(new Event('input', {bubbles: true}));
  }

  /** Shows, relabels or removes the Paste button (text fields only). */
  private paintPaste(label: string | undefined) {
    const want = this.kind === 'text' && !!label;
    if (!want) {
      this.pasteBtn?.remove();
      this.pasteBtn = null;
      return;
    }
    if (!this.pasteBtn || this.pasteBtn.parentElement !== this.row) {
      const b = h('button', {type: 'button', class: 'btn btn-paste'});
      b.addEventListener('click', () => this.onPaste?.());
      this.pasteBtn = b;
      this.row.append(b);
    }
    setText(this.pasteBtn, label ?? '');
  }

  private build(kind: InputProps['kind']) {
    this.kind = kind;
    this.row.replaceChildren();
    this.lastProp = Symbol('none');
    this.lastOptions = '';
    if (kind === 'toggle') {
      const b = h('button', {type: 'button', role: 'switch', class: 'b-switch'}, h('span', {class: 'b-switch-knob'}));
      b.addEventListener('click', () => {
        this.toggleOn = !this.toggleOn;
        this.paintToggle();
        this.onCommit(this.toggleOn);
      });
      this.control = b;
      this.el.classList.add('b-field-toggle');
      this.row.append(b);
      this.link();
      return;
    }
    if (kind === 'select') {
      const s = h('select', {class: 'b-select'});
      s.addEventListener('change', () => this.onCommit(this.value));
      this.control = s;
      this.row.append(s);
      this.link();
      return;
    }
    const i = h('input', {class: kind === 'slider' ? 'b-slider' : 'b-input'});
    i.type = kind === 'slider' ? 'range' : kind === 'number' ? 'number' : 'text';
    if (kind === 'number') i.inputMode = 'decimal';
    i.addEventListener('change', () => this.onCommit(this.value));
    i.addEventListener('input', () => {
      this.lastKey = performance.now();
      if (kind === 'slider') setText(this.output, String(this.value));
      this.onInput?.();
    });
    this.control = i;
    this.row.append(i);
    if (kind === 'slider') this.row.append(this.output);
    this.link();
  }

  /** The label names the control (a click on it focuses or flips it). */
  private link() {
    this.el.classList.toggle('b-field-toggle', this.kind === 'toggle');
    this.control.id = this.controlId;
    this.label.htmlFor = this.controlId;
  }

  private paintToggle() {
    setAttr(this.control, 'aria-checked', this.toggleOn ? 'true' : 'false');
    this.control.classList.toggle('is-on', this.toggleOn);
  }

  update(p: InputProps) {
    const kind = oneOf(p.kind, ['text', 'number', 'select', 'toggle', 'slider'] as const, 'text');
    if (kind !== this.kind) this.build(kind);
    setText(this.label, str(p.label));
    setText(this.help, str(p.help));
    show(this.help, !!p.help);
    setAttr(this.control, 'aria-describedby', p.help ? this.help.id : null);
    const c = this.control;
    if (c instanceof HTMLInputElement) {
      setAttr(c, 'placeholder', p.placeholder ?? null);
      if (kind === 'number' || kind === 'slider') {
        setAttr(c, 'min', p.min ?? null);
        setAttr(c, 'max', p.max ?? null);
        setAttr(c, 'step', p.step ?? (kind === 'slider' ? 'any' : null));
      }
    }
    if (c instanceof HTMLSelectElement) {
      const opts = optionsOf(p.options);
      const sig = JSON.stringify(opts);
      if (sig !== this.lastOptions) {
        this.lastOptions = sig;
        const keep = c.value;
        c.replaceChildren(...opts.map((o) => h('option', {value: o.id, disabled: o.disabled}, o.label)));
        c.value = keep;
        this.lastProp = Symbol('none');
      }
    }
    // Only a changed prop moves the value. The latest wins: a value the
    // server sends now (one the user just said) replaces what was typed
    // before it, but never a keystroke of the last moment.
    const typing = document.activeElement === c && kind !== 'toggle' && performance.now() - this.lastKey < TYPING_MS;
    if (p.value !== this.lastProp && !typing) {
      this.lastProp = p.value;
      if (kind === 'toggle') {
        this.toggleOn = p.value === true;
      } else if (p.value !== undefined) {
        (c as HTMLInputElement).value = String(p.value);
      } else if (kind === 'slider') {
        (c as HTMLInputElement).value = String(num(p.min, 0));
      }
    }
    if (kind === 'toggle') this.paintToggle();
    if (kind === 'slider') setText(this.output, String(this.value));
    this.paintPaste(typeof p.pasteLabel === 'string' ? p.pasteLabel : undefined);
  }
}

/** The clipboard's first non-empty line, trimmed, short enough for a
 *  field (the host applies the same rule to its own read). */
const MAX_PASTED_CHARS = 2000;
function pastedLine(text: string): string | null {
  const line = text
    .split(/\r?\n/)
    .map((l) => l.trim())
    .find((l) => l.length > 0);
  return line && [...line].length <= MAX_PASTED_CHARS ? line : null;
}

/**
 * A Paste button's click: the page's clipboard API first (a user gesture;
 * a browser may ask, WebKit may show its own Paste bubble), else the host
 * reads the clipboard and fills the field. The text only fills the field.
 */
async function pasteInto(field: Field, askHost: () => void) {
  try {
    const read = navigator.clipboard?.readText;
    if (!read) throw new Error('no clipboard API');
    const v = pastedLine(await navigator.clipboard.readText());
    if (v) {
      field.fill(v);
      return;
    }
  } catch {
    // Refused or unavailable here (a frame without the permission):
    // the host reads it.
  }
  askHost();
}

// ------------------------------------------------------------ input

export function input(node: InputNode, ctx: BlockContext): Block<InputNode> {
  let current = node;
  const field = new Field(node.props ?? {kind: 'text', label: ''}, (v) => ctx.emit(current.id, 'change', v));
  const el = h('div', {class: 'b-input-block'}, field.el);
  return {
    el,
    update(n) {
      current = n;
      field.update(n.props ?? {kind: 'text', label: ''});
    },
  };
}

// ------------------------------------------------------------ form

export function form(node: FormNode, ctx: BlockContext): Block<FormNode> {
  const fieldsEl = h('div', {class: 'b-form-fields'});
  const submit = h('button', {type: 'submit', class: 'btn tone-primary'});
  const el = h('form', {class: 'b-form', novalidate: true}, fieldsEl, h('div', {class: 'b-form-buttons'}, submit));
  let current = node;
  const fields = new Map<string, Field>();
  /** The `focus` already acted on (the first render's counts as seen). */
  let lastFocus = num(node.props?.focus, 0);

  type Holder = HTMLDivElement & {field: Field};
  const keyed = new Keyed<FormField, Holder>(
    fieldsEl,
    (f) => {
      const holder = h('div', {class: 'b-form-field'}) as Holder;
      holder.field = new Field(f, () => {});
      const key = f.id;
      holder.field.onPaste = () => void pasteInto(holder.field, () => ctx.emit(current.id, 'press', {paste: key}));
      holder.append(holder.field.el);
      fields.set(f.id, holder.field);
      return holder;
    },
    (holder, f) => {
      holder.field.update(f);
      fields.set(f.id, holder.field);
    },
  );

  el.addEventListener('submit', (e) => {
    e.preventDefault();
    const value: Record<string, InputValue> = {};
    for (const f of arr<FormField>(current.props?.fields)) {
      const field = fields.get(f.id);
      if (field) value[f.id] = field.value;
    }
    ctx.emit(current.id, 'submit', value);
  });

  const update = (n: FormNode) => {
    current = n;
    const p = n.props ?? {fields: [], submitLabel: ''};
    const list = arr<FormField>(p.fields);
    keyed.sync(list, (f) => str(f.id));
    const ids = new Set(list.map((f) => f.id));
    for (const id of [...fields.keys()]) if (!ids.has(id)) fields.delete(id);
    setText(submit, str(p.submitLabel, 'OK'));
    const first = fieldsEl.querySelector('input, select, button');
    fieldsEl.querySelectorAll('[data-autofocus]').forEach((x) => x.removeAttribute('data-autofocus'));
    first?.setAttribute('data-autofocus', '');
    // A new `focus` (the host asks the user to type again): the first
    // field, its text selected so that typing replaces it.
    const want = num(p.focus, 0);
    if (want !== lastFocus) {
      lastFocus = want;
      if (want > 0 && first instanceof HTMLElement) {
        first.focus();
        if (first instanceof HTMLInputElement && first.type === 'text') first.select?.();
      }
    }
  };
  update(node);
  return {el, update};
}

// ------------------------------------------------------------ settings

/**
 * When the catalogue gives `settings` events, a change will send `change`
 * with `{key, value}` and an action `press` with `{key}`. Version 1 gives it
 * none (the server would drop them), so the section is shown read-only:
 * values as the controls would show them, disabled.
 */
const SETTINGS_EDITABLE = false;

/**
 * A section of the backend's settings document, rendered generically.
 * Secrets show only whether one is set and the masked hint.
 */
export function settings(node: SettingsNode, ctx: BlockContext): Block<SettingsNode> {
  const title = h('h2', {class: 'b-settings-title', id: domId('settings')});
  const rows = h('div', {class: 'b-settings-rows'});
  const el = h('section', {class: 'b-settings', 'aria-labelledby': title.id}, title, rows);
  let current = node;
  const send = (key: string, value: unknown) => {
    if (SETTINGS_EDITABLE) ctx.emit(current.id, 'change', {key, value});
  };

  type Row = HTMLDivElement & {sig: string; field?: Field; seg?: HTMLElement; action?: HTMLButtonElement; status?: HTMLElement; reason: HTMLElement; entry: SettingEntry};

  const optLabel = (o: SettingOption) => (o.hint ? `${o.label} (${o.hint})` : o.label);

  const build = (row: Row, e: SettingEntry) => {
    row.replaceChildren();
    row.field = row.seg = row.action = row.status = undefined;
    const d = e.descriptor;
    const lbl = str(e.label, e.key);
    switch (d.type) {
      case 'boolean':
        row.field = new Field({kind: 'toggle', label: lbl, help: e.help ?? undefined}, (v) => send(e.key, v));
        break;
      case 'integer':
      case 'number':
        row.field = new Field(
          {kind: 'slider', label: d.unit ? `${lbl} (${d.unit})` : lbl, min: d.min, max: d.max, step: d.step, help: e.help ?? undefined},
          (v) => send(e.key, d.type === 'integer' ? Math.round(Number(v)) : v),
        );
        break;
      case 'string':
        row.field = new Field({kind: 'text', label: lbl, placeholder: d.placeholder ?? undefined, help: e.help ?? undefined}, (v) =>
          send(e.key, v),
        );
        break;
      case 'string-list':
        row.field = new Field({kind: 'text', label: lbl, help: e.help ?? undefined}, (v) =>
          send(
            e.key,
            String(v)
              .split(',')
              .map((s) => s.trim())
              .filter(Boolean)
              .slice(0, d.maxItems),
          ),
        );
        break;
      case 'enum':
        if (d.style === 'segmented') {
          const group = h('div', {class: 'b-segmented', role: 'group', 'aria-label': lbl});
          row.append(h('span', {class: 'b-field-label'}, lbl), group);
          row.seg = group;
        } else {
          row.field = new Field({kind: 'select', label: lbl, help: e.help ?? undefined}, (v) =>
            send(e.key, v === '\u0000' ? null : v),
          );
        }
        break;
      case 'secret':
        row.status = h('span', {class: 'b-settings-status'});
        row.append(h('span', {class: 'b-field-label'}, lbl), row.status);
        break;
      case 'action':
        row.action = h('button', {type: 'button', class: 'btn tone-secondary'}, lbl);
        row.action.addEventListener('click', () => {
          if (SETTINGS_EDITABLE) ctx.emit(current.id, 'press', {key: row.entry.key});
        });
        row.append(row.action);
        break;
      default:
        break;
    }
    if (row.field) row.append(row.field.el);
    row.append(row.reason);
  };

  const keyed = new Keyed<SettingEntry, Row>(
    rows,
    (e) => {
      const row = h('div', {class: 'b-settings-row'}) as Row;
      row.reason = h('span', {class: 'b-reason'});
      row.sig = '';
      row.entry = e;
      return row;
    },
    (row, e) => {
      row.entry = e;
      const d = e.descriptor ?? {type: 'action'};
      const sig = `${d.type}:${'style' in d ? d.style : ''}`;
      if (sig !== row.sig) {
        row.sig = sig;
        build(row, e);
      }
      const off = !SETTINGS_EDITABLE || !e.writable;
      if (row.field) {
        const base = {label: str(e.label, e.key), help: e.help ?? undefined};
        if (d.type === 'boolean') row.field.update({...base, kind: 'toggle', value: e.value === true});
        else if (d.type === 'integer' || d.type === 'number')
          row.field.update({...base, label: d.unit ? `${base.label} (${d.unit})` : base.label, kind: 'slider', min: d.min, max: d.max, step: d.step, value: num(e.value, d.min)});
        else if (d.type === 'string') row.field.update({...base, kind: 'text', placeholder: d.placeholder ?? undefined, value: str(e.value)});
        else if (d.type === 'string-list') row.field.update({...base, kind: 'text', value: strs(e.value).join(', ')});
        else if (d.type === 'enum')
          row.field.update({
            ...base,
            kind: 'select',
            options: d.options.map((o) => ({id: o.value ?? '\u0000', label: optLabel(o)})),
            value: e.value === null ? '\u0000' : str(e.value),
          });
        row.field.el.querySelectorAll('input, select, button').forEach((c) => {
          (c as HTMLInputElement).disabled = off;
        });
      }
      if (row.seg && d.type === 'enum') {
        row.seg.replaceChildren(
          ...d.options.map((o) => {
            const b = h('button', {type: 'button', class: 'b-seg', 'aria-pressed': o.value === e.value ? 'true' : 'false'}, optLabel(o));
            b.disabled = off || !!o.disabled;
            b.addEventListener('click', () => send(e.key, o.value));
            return b;
          }),
        );
      }
      if (row.status && d.type === 'secret') setText(row.status, d.set ? `${t().secretSet}${d.hint ? ` · ${d.hint}` : ''}` : t().secretUnset);
      if (row.action) row.action.disabled = off;
      const why = !e.writable && e.reason ? str(e.reason.message) : '';
      setText(row.reason, why);
      show(row.reason, !!why);
    },
  );

  const update = (n: SettingsNode) => {
    current = n;
    const doc = n.props?.document;
    setText(title, str(doc?.label));
    show(title, !!doc?.label);
    keyed.sync(arr<SettingEntry>(doc?.settings), (e) => str(e.key));
  };
  update(node);
  return {el, update};
}
