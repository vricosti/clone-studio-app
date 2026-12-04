import {useEffect, useId, useRef, useState} from 'react';
import {
  cancelSttComparison,
  compareSttModels,
  endsPlayback,
  onPlaybackEnded,
  onRecordingEnded,
  onSttCompareProgress,
  playClip,
  startRecording,
  stopPlayback,
  stopRecording,
  type ClipInfo,
  type LanguageId,
  type SttComparison,
  type SttModelId,
  type SttModelInfo,
} from '../../lib/api';
import {ordered} from '../../lib/current';
import {diffWords} from '../../lib/diff';
import {
  errorMessage,
  formatDuration,
  formatRatio,
  formatSecs,
  formatTenths,
} from '../../lib/format';
import {useBackendEvent, useElapsed, useReportBusy, type BusyReason} from '../../lib/hooks';
import {LANGUAGES} from '../../lib/scripts';
import {Icon, Spinner} from '../../components/Icon';
import {LevelMeter} from '../../components/LevelMeter';
import {Notice} from '../../components/Notice';
import {locale, strings} from '../../i18n';
import {voiceLanguageName} from '../VoicesScreen';
import {sttModelName} from './SttModels';

const t = strings.models;

/** Long enough for a few sentences; the backend keeps all of a dictation. */
const MAX_SECS = 30;

type Rec = 'idle' | 'starting' | 'recording' | 'stopping';

interface Take {
  durationSecs: number;
  /** `dictationEpoch` when it was recorded: Generate shares the slot. */
  epoch: number;
}

interface Row {
  modelId: SttModelId;
  status: 'waiting' | 'running' | 'done' | 'cancelled';
  result: SttComparison | null;
}

interface Run {
  language: LanguageId;
  /** From the take, until the first row brings the backend's figure. */
  audioSecs: number;
  rows: Row[];
  phase: 'running' | 'cancelling' | 'done' | 'stopped';
  error: string | null;
}

/** As in "New voice": the UI language when it is a voice language. */
const defaultLanguage = (): LanguageId | null =>
  LANGUAGES.some((l) => l.id === locale) ? locale : null;

function ResultRow({
  row,
  name,
  forcesLanguage,
  language,
  reference,
  fastest,
  isActive,
  canUse,
  selecting,
  onUse,
}: {
  row: Row;
  name: string;
  /** False: the model picked the language itself (see `SttModelInfo`). */
  forcesLanguage: boolean;
  language: LanguageId;
  /** The text to highlight differences against; null for none. */
  reference: string | null;
  fastest: boolean;
  isActive: boolean;
  canUse: boolean;
  selecting: boolean;
  onUse: () => void;
}) {
  const r = row.result;
  const ok = row.status === 'done' && r !== null && r.error === null;
  const text = r?.text ?? '';
  const segments = ok && text && reference !== null ? diffWords(text, reference) : null;

  let body;
  if (row.status === 'waiting' || row.status === 'cancelled') {
    body = (
      <p className="result-status muted small">
        {row.status === 'waiting' ? t.waiting : t.cancelled}
      </p>
    );
  } else if (row.status === 'running') {
    body = (
      <p className="result-status progress-line small">
        <Spinner size={14} />
        <span>{t.running}</span>
      </p>
    );
  } else if (r?.error) {
    body = <p className="result-error">{r.error}</p>;
  } else if (!text) {
    body = <p className="result-status muted small">{t.nothingRecognised}</p>;
  } else {
    body = (
      <p className="result-text" lang={language}>
        {segments
          ? segments.map((s, i) =>
              s.changed ? (
                <mark key={i} className="diff-word">
                  {s.text}
                </mark>
              ) : (
                s.text
              ),
            )
          : text}
      </p>
    );
  }

  return (
    <li className={fastest ? 'result is-fastest' : 'result'}>
      <div className="result-head">
        <span className="result-name">{name}</span>
        <span className="tags">
          {fastest && <span className="tag tag-accent">{t.fastest}</span>}
          {isActive && <span className="tag">{t.inUse}</span>}
          {!forcesLanguage && (
            <span className="tag" title={t.detectsLanguage}>
              {t.detectsLanguageTag}
            </span>
          )}
          {row.status === 'done' && r?.error && (
            <span className="tag tag-danger">{t.failed}</span>
          )}
        </span>
        <span className="spacer" />
        {ok && !isActive && (
          <button
            type="button"
            className="button button-small"
            onClick={onUse}
            disabled={!canUse || selecting}
            aria-label={`${t.useThis}: ${name}`}>
            {selecting && <Spinner size={14} />}
            {t.useThis}
          </button>
        )}
      </div>
      {body}
      {row.status === 'done' && r && (r.transcribeSecs !== null || r.loadSecs !== null) && (
        <p className="result-meta muted small tabular">
          {r.transcribeSecs !== null &&
            t.speed(
              formatSecs(r.transcribeSecs),
              formatTenths(r.audioSecs),
              formatRatio(r.audioSecs / Math.max(r.transcribeSecs, 0.001)),
            )}
          {r.transcribeSecs !== null && r.loadSecs !== null && ' · '}
          {r.loadSecs !== null && t.load(formatSecs(r.loadSecs))}
        </p>
      )}
    </li>
  );
}

/**
 * The testing tool: one take, recorded here into the dictation slot, run
 * through several installed models in turn. Results arrive row by row and
 * stay until the next run; the take stays too, so it can be compared again
 * after installing another model.
 */
export function CompareSection({
  models,
  active,
  dictationEpoch,
  selecting,
  onUse,
  onBusy,
  onComparing,
}: {
  models: SttModelInfo[];
  /** False while the destination is hidden: no playback. */
  active: boolean;
  /** Bumped by every dictation in Generate, which overwrites the slot. */
  dictationEpoch: number;
  /** The model being selected, if any. */
  selecting: SttModelId | null;
  onUse: (id: SttModelId) => void;
  onBusy: (reason: BusyReason | null) => void;
  /** A comparison starts or ends: models must not be removed meanwhile. */
  onComparing: (comparing: boolean) => void;
}) {
  const [rec, setRecState] = useState<Rec>('idle');
  const [take, setTake] = useState<Take | null>(null);
  const [playing, setPlaying] = useState(false);
  const [language, setLanguage] = useState<LanguageId | null>(defaultLanguage);
  /** Unticked rather than ticked, so a model installed later is ticked. */
  const [unticked, setUnticked] = useState<Set<SttModelId>>(() => new Set());
  const [run, setRun] = useState<Run | null>(null);
  const [error, setError] = useState<string | null>(null);

  const recRef = useRef<Rec>('idle');
  const playingRef = useRef(false);
  /** The playback started here: only its end stops the button. */
  const playbackRef = useRef<number | null>(null);
  const running = useRef(false);
  const cancelling = useRef(false);
  const epochRef = useRef(dictationEpoch);
  useEffect(() => {
    epochRef.current = dictationEpoch;
  }, [dictationEpoch]);
  const id = useId();

  const setRec = (r: Rec) => {
    recRef.current = r;
    setRecState(r);
  };

  const comparing = run !== null && (run.phase === 'running' || run.phase === 'cancelling');
  const recording = rec !== 'idle';
  useReportBusy(recording ? 'recording' : comparing ? 'comparing' : null, onBusy);

  const comparingRef = useRef(onComparing);
  useEffect(() => {
    comparingRef.current = onComparing;
  });
  useEffect(() => {
    comparingRef.current(comparing);
  }, [comparing]);

  const elapsed = useElapsed(rec === 'recording');
  const takeLost = take !== null && take.epoch !== dictationEpoch;
  const usableTake = take !== null && !takeLost ? take : null;

  const keepTake = (info: ClipInfo) => {
    setTake({durationSecs: info.durationSecs, epoch: epochRef.current});
    setRec('idle');
  };

  useBackendEvent(onRecordingEnded, (info) => {
    if (recRef.current === 'recording' || recRef.current === 'stopping') keepTake(info);
  });

  useBackendEvent(onPlaybackEnded, (e) => {
    if (!endsPlayback(e, playbackRef.current)) return;
    playingRef.current = false;
    setPlaying(false);
  });

  useBackendEvent(onSttCompareProgress, (p) => {
    if (!running.current) return;
    setRun((prev) => {
      if (!prev || prev.rows[p.index]?.modelId !== p.modelId) return prev;
      const rows = [...prev.rows];
      rows[p.index] =
        p.status === 'done' && p.result
          ? {modelId: p.modelId, status: 'done', result: p.result}
          : {...rows[p.index], status: 'running'};
      return {...prev, rows, audioSecs: p.result?.audioSecs ?? prev.audioSecs};
    });
  });

  // Hidden behind another destination: stop listening back.
  useEffect(() => {
    if (!active && playingRef.current) stopPlayback().catch(() => {});
  }, [active]);

  useEffect(
    () => () => {
      const r = recRef.current;
      if (r === 'recording' || r === 'starting') stopRecording().catch(() => {});
      if (playingRef.current) stopPlayback().catch(() => {});
      if (running.current) cancelSttComparison().catch(() => {});
    },
    [],
  );

  const record = async () => {
    setError(null);
    setRec('starting');
    try {
      if (playingRef.current) await stopPlayback();
      await startRecording('dictation', MAX_SECS);
      setRec('recording');
    } catch (e) {
      setError(errorMessage(e));
      setRec('idle');
    }
  };

  const stop = async () => {
    setRec('stopping');
    try {
      const info = await stopRecording();
      if (recRef.current === 'stopping') keepTake(info);
    } catch (e) {
      // The 30 s cap may have ended it a moment earlier; that take is fine.
      if (recRef.current === 'stopping') {
        setError(errorMessage(e));
        setRec('idle');
      }
    }
  };

  const togglePlay = () => {
    setError(null);
    if (playing) {
      stopPlayback().catch((e) => setError(errorMessage(e)));
      return;
    }
    playClip('dictation')
      .then((id) => {
        playbackRef.current = id;
        playingRef.current = true;
        setPlaying(true);
      })
      .catch((e) => setError(errorMessage(e)));
  };

  // The active model first (`current.ts`): its text is the one compared.
  const installed = ordered(
    models.filter((m) => m.installed),
    [['in-use', (m) => m.active]],
  );
  const ids = installed.filter((m) => !unticked.has(m.id)).map((m) => m.id);
  const missing = !usableTake ? t.needTake : !language ? t.needLanguage : ids.length === 0 ? t.needModel : null;

  const compare = () => {
    if (missing !== null || !language || !usableTake || running.current) return;
    setError(null);
    if (playingRef.current) stopPlayback().catch(() => {});
    running.current = true;
    cancelling.current = false;
    setRun({
      language,
      audioSecs: usableTake.durationSecs,
      rows: ids.map((modelId) => ({modelId, status: 'waiting', result: null})),
      phase: 'running',
      error: null,
    });
    compareSttModels('dictation', language, ids)
      .then((results) => {
        setRun(
          (prev) =>
            prev && {
              ...prev,
              rows: results.map((r) => ({modelId: r.modelId, status: 'done', result: r})),
              audioSecs: results[0]?.audioSecs ?? prev.audioSecs,
              phase: 'done',
            },
        );
      })
      .catch((e) => {
        const cancelled = e === 'cancelled' || cancelling.current;
        setRun(
          (prev) =>
            prev && {
              ...prev,
              phase: 'stopped',
              error: cancelled ? null : errorMessage(e),
              rows: prev.rows.map((r) => (r.status === 'done' ? r : {...r, status: 'cancelled'})),
            },
        );
      })
      .finally(() => {
        running.current = false;
      });
  };

  const cancel = () => {
    cancelling.current = true;
    setRun((prev) => prev && {...prev, phase: 'cancelling'});
    cancelSttComparison().catch((e) => setError(errorMessage(e)));
  };

  const toggle = (modelId: SttModelId, on: boolean) =>
    setUnticked((prev) => {
      const next = new Set(prev);
      if (on) next.delete(modelId);
      else next.add(modelId);
      return next;
    });

  // ------------------------------------------------------------ results

  const activeModel = models.find((m) => m.active) ?? null;
  const done = run?.rows.filter((r) => r.status === 'done' && r.result?.error === null) ?? [];
  const reference =
    done.find((r) => r.modelId === activeModel?.id)?.result?.text?.trim() || null;
  const timed = done.filter((r) => r.result?.transcribeSecs !== null);
  const fastestId =
    timed.length >= 2
      ? timed.reduce((a, b) => (b.result!.transcribeSecs! < a.result!.transcribeSecs! ? b : a))
          .modelId
      : null;
  const current = run?.rows.findIndex((r) => r.status === 'running') ?? -1;

  const recordButton = recording ? (
    <button
      type="button"
      className="button button-primary button-record is-recording"
      onClick={() => void stop()}
      disabled={rec !== 'recording'}>
      <Icon name="stop" />
      {strings.newVoice.stop}
    </button>
  ) : (
    <button
      type="button"
      className={usableTake ? 'button button-record' : 'button button-primary button-record'}
      onClick={() => void record()}
      disabled={comparing || !active}>
      <Icon name={usableTake ? 'refresh' : 'record'} />
      {usableTake ? strings.newVoice.recordAgain : t.takeRecord}
    </button>
  );

  return (
    <section className="models-section" aria-labelledby={`${id}-title`}>
      <h2 id={`${id}-title`} className="section-title">
        {t.compareTitle}
      </h2>
      <p className="section-lead muted">{t.compareLead}</p>

      <div className="recorder">
        <div className="recorder-row">
          {recordButton}
          <div className="recorder-status" aria-live="polite">
            {recording && (
              <>
                <span className="rec-dot" aria-hidden="true" />
                <span className="tabular">
                  {strings.newVoice.elapsed(formatDuration(elapsed), formatDuration(MAX_SECS))}
                </span>
                <LevelMeter compact />
              </>
            )}
            {!recording && usableTake && (
              <>
                <span className="tabular">{t.takeLength(formatDuration(usableTake.durationSecs))}</span>
                <button
                  type="button"
                  className="button button-small"
                  onClick={togglePlay}
                  disabled={comparing}>
                  <Icon name={playing ? 'stop' : 'play'} size={14} />
                  {playing ? strings.newVoice.stopListening : strings.newVoice.listen}
                </button>
              </>
            )}
            {!recording && !usableTake && <span className="muted small">{t.takeHint}</span>}
          </div>
        </div>
        {takeLost && !recording && <Notice tone="info">{t.takeLost}</Notice>}

        <div className="compare-options">
          <div className="field compare-language">
            <label htmlFor={`${id}-language`}>{t.languageLabel}</label>
            <select
              id={`${id}-language`}
              value={language ?? ''}
              onChange={(e) => setLanguage(e.target.value || null)}
              disabled={comparing}>
              {language === null && <option value="">{t.languageChoose}</option>}
              {LANGUAGES.map((l) => (
                <option key={l.id} value={l.id}>
                  {voiceLanguageName(l.id)}
                </option>
              ))}
            </select>
          </div>
          <fieldset className="compare-models" disabled={comparing}>
            <legend className="field-label">{t.modelsLabel}</legend>
            {installed.length === 0 ? (
              <p className="field-hint">{t.modelsNone}</p>
            ) : (
              <div className="compare-checks">
                {installed.map((m) => (
                  <label key={m.id} className="checkbox compare-check">
                    <input
                      type="checkbox"
                      checked={!unticked.has(m.id)}
                      onChange={(e) => toggle(m.id, e.target.checked)}
                    />
                    <span>
                      {m.name}
                      {m.active && <span className="muted"> · {t.inUse}</span>}
                    </span>
                  </label>
                ))}
              </div>
            )}
          </fieldset>
        </div>

        <div className="recorder-row">
          {comparing ? (
            <button
              type="button"
              className="button"
              onClick={cancel}
              disabled={run?.phase === 'cancelling'}>
              {run?.phase === 'cancelling' ? t.cancelling : strings.common.cancel}
            </button>
          ) : (
            <button
              type="button"
              className="button button-primary"
              onClick={compare}
              disabled={missing !== null || recording}
              aria-describedby={missing !== null ? `${id}-missing` : undefined}>
              {t.run(ids.length)}
            </button>
          )}
          <div className="recorder-status" aria-live="polite">
            {comparing && current >= 0 && run && (
              <span className="progress-line">
                <Spinner size={16} />
                <span>
                  {t.progress(
                    current + 1,
                    run.rows.length,
                    sttModelName(models, run.rows[current].modelId),
                  )}
                </span>
              </span>
            )}
            {!comparing && missing !== null && !recording && (
              <span id={`${id}-missing`} className="muted small">
                {missing}
              </span>
            )}
          </div>
        </div>
      </div>

      {error && (
        <Notice tone="error" title={strings.common.errorTitle}>
          {error}
        </Notice>
      )}
      {run?.error && (
        <Notice tone="error" title={t.compareError}>
          {run.error}
        </Notice>
      )}

      {run && (
        <div className="results" aria-busy={comparing}>
          <div className="results-head">
            <h3 className="results-title">{t.resultsTitle}</h3>
            <span className="muted small">
              {t.resultsOf(formatTenths(run.audioSecs), voiceLanguageName(run.language))}
            </span>
          </div>
          {reference !== null && done.length >= 2 && activeModel && (
            <p className="muted small results-hint">
              {t.diffHint(activeModel.name)}
            </p>
          )}
          <ol className="result-list">
            {run.rows.map((row) => {
              const info = models.find((m) => m.id === row.modelId);
              return (
                <ResultRow
                  key={row.modelId}
                  row={row}
                  name={info?.name ?? row.modelId}
                  forcesLanguage={info?.forcesLanguage ?? true}
                  language={run.language}
                  reference={row.modelId === activeModel?.id ? null : reference}
                  fastest={row.modelId === fastestId}
                  isActive={row.modelId === activeModel?.id}
                  canUse={info?.installed === true && !comparing && selecting === null}
                  selecting={selecting === row.modelId}
                  onUse={() => onUse(row.modelId)}
                />
              );
            })}
          </ol>
        </div>
      )}
    </section>
  );
}
