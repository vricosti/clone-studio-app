import type {ModelSupport} from './api';
import {formatBytes} from './format';
import {strings} from '../i18n';

const t = strings.setup;

/** A graphics backend as it is written. */
const BACKEND_NAMES: Record<string, string> = {metal: 'Metal', vulkan: 'Vulkan', cuda: 'CUDA'};

/**
 * How a voice model would run on this computer, as a tag of every model
 * list: the graphics backend, the processor only, or no runtime here. Null
 * when its catalogue entry does not say.
 */
export const supportTag = (
  s: ModelSupport | null | undefined,
): {label: string; title: string} | null => {
  if (s?.runs === 'gpu' && s.backend) {
    return {label: t.runsOnGpu(BACKEND_NAMES[s.backend] ?? s.backend), title: t.runsOnGpuTitle};
  }
  if (s?.runs === 'cpu') return {label: t.runsOnCpu, title: t.runsOnCpuTitle};
  if (s?.runs === 'no-runtime') return {label: t.noRuntime, title: t.noRuntimeTitle};
  return null;
};

/** What the user must know about it, in full sentences. */
export const supportNotes = (s: ModelSupport | null | undefined): string[] =>
  [
    s?.runs === 'cpu' ? t.runsOnCpuTitle : null,
    s?.runs === 'no-runtime' ? t.noRuntimeTitle : null,
    s?.gpuMemoryShort && s.gpuBytes ? t.gpuMemoryShort(formatBytes(s.gpuBytes, 1)) : null,
  ].filter((x): x is string => !!x);
