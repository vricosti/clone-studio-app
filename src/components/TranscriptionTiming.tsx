import type {SttModelInfo, Transcription} from '../lib/api';
import {formatSecs} from '../lib/format';
import {strings} from '../i18n';

/** The words of the timing line, for a tooltip or a line of its own. */
export const timingText = (heard: Transcription, models: SttModelInfo[]) =>
  strings.models.timing(
    formatSecs(heard.transcribeSecs),
    models.find((m) => m.id === heard.modelId)?.name ?? heard.modelId,
    heard.loadSecs === null ? null : formatSecs(heard.loadSecs),
  );

/**
 * "Transcribed in 0.8 s by Whisper …": a quiet line after a transcription,
 * so the speed of the model in use is visible where it matters.
 */
export function TranscriptionTiming({
  heard,
  models,
  className = 'timing muted small',
}: {
  heard: Transcription;
  models: SttModelInfo[];
  className?: string;
}) {
  const text = timingText(heard, models);
  return (
    <span className={className} title={text}>
      {text}
    </span>
  );
}
