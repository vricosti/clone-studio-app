/** `custom`: generated code in the sandbox, confined to a fixed box (see `sandbox.ts`). */
import type {CustomNode} from '../protocol';
import {LIMITS, utf8Bytes} from '../sandbox';
import {h, num, show, str} from './dom';
import type {Block, BlockContext} from './types';

export function custom(node: CustomNode, ctx: BlockContext): Block<CustomNode> {
  const tooBig = h('p', {class: 'b-text tone-muted size-sm'}, '…');
  const el = h('div', {class: 'b-custom'}, tooBig);
  let frame: HTMLIFrameElement | null = null;
  let html: string | null = null;

  const update = (n: CustomNode) => {
    const p = n.props ?? {html: ''};
    const height = Math.max(LIMITS.minHeight, Math.min(LIMITS.maxHeight, num(p.height, LIMITS.defaultHeight)));
    el.style.height = `${height}px`;
    const next = str(p.html);
    const ok = utf8Bytes(next) <= LIMITS.htmlBytes;
    show(tooBig, !ok);
    if (!ok) {
      if (frame) {
        ctx.sandbox.forget(frame);
        frame.remove();
        frame = null;
      }
      html = null;
      return;
    }
    if (next === html) return;
    html = next;
    if (!frame) {
      frame = ctx.sandbox.create(n.id, next);
      frame.title = 'custom';
      el.append(frame);
    } else ctx.sandbox.reload(frame, next);
  };
  update(node);
  return {
    el,
    update,
    destroy() {
      if (frame) ctx.sandbox.forget(frame);
    },
  };
}
