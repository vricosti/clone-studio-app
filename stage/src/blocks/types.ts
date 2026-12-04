/**
 * What a block renderer is and what it may use. A block owns one element
 * and updates it in place: the renderer calls `update` with the node's new
 * version (only when the node changed) and never recreates a block whose
 * id and type are unchanged, so focus and typed text survive patches.
 */
import type {StageAudio} from '../presence/feed';
import type {EventName, StageNode} from '../protocol';
import type {SandboxHost} from '../sandbox';

export interface BlockContext {
  /** The user acted on node `id`. */
  emit(id: string, name: EventName, value?: unknown): void;
  audio: StageAudio;
  sandbox: SandboxHost;
  /** A pasted image the host serves (`image` blocks); absent in checks. */
  pasteImage?(id: string): Promise<Blob | null>;
}

export interface Block<N extends StageNode = StageNode> {
  readonly el: HTMLElement;
  /** Where the node's children go; absent = the block takes no children. */
  readonly slot?: HTMLElement;
  update(node: N): void;
  destroy?(): void;
  /** Escape pressed inside or on this block: true when it handled it. */
  escape?(): boolean;
}

export type BlockFactory<N extends StageNode = StageNode> = (node: N, ctx: BlockContext) => Block<N>;
