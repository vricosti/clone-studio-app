import type {TooLarge} from './api';
import {formatBytes} from './format';
import {strings} from '../i18n';

const t = strings.setup;

/** The tag shown on a model that does not fit this computer. */
export const tooLargeShort = (): string => t.sttTooLargeShort;

/** The size warning of every model list, in full; null when the model fits. */
export const tooLargeLine = (tl: TooLarge | null | undefined): string | null => {
  if (!tl) return null;
  const size = (b: number) => formatBytes(b, 1);
  if (tl.availableBytes !== null && tl.totalBytes !== null) {
    return t.sttTooLarge(size(tl.needBytes), size(tl.availableBytes), size(tl.totalBytes));
  }
  if (tl.totalBytes !== null) return t.sttTooLargeTotal(size(tl.needBytes), size(tl.totalBytes));
  return t.sttTooLargeShort;
};
