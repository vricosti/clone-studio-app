import {useState} from 'react';
import type {ModelInfo, Voice} from '../lib/api';
import {languageName, strings} from '../i18n';
import {Modal} from './Modal';
import {Notice} from './Notice';

const t = strings.voices;

const modelLabel = (models: readonly ModelInfo[], id: string) =>
  models.find((m) => m.id === id)?.name ?? id;

/**
 * What a new voice of a name already there would replace (one line per
 * voice: its model and language), whether one of them is the assistant's
 * voice, and the models that only join the name.
 */
export function ConflictLines({
  conflicts,
  models,
  assistantVoiceId,
  joining = [],
  name,
}: {
  conflicts: readonly Voice[];
  models: readonly ModelInfo[];
  assistantVoiceId: string | null;
  /** Models ticked that do not exist under the name yet. */
  joining?: readonly string[];
  name: string;
}) {
  return (
    <>
      <ul className="conflict-list">
        {conflicts.map((v) => (
          <li key={v.id}>{t.conflictLine(modelLabel(models, v.model), languageName(v.language) ?? v.language)}</li>
        ))}
      </ul>
      {conflicts.some((v) => v.id === assistantVoiceId) && <Notice tone="warning">{t.conflictAssistant}</Notice>}
      {joining.length > 0 && (
        <p className="muted small">{t.conflictJoins(joining.map((m) => modelLabel(models, m)).join(', '), name)}</p>
      )}
    </>
  );
}

/**
 * A new voice's name already exists with some of its models: Overwrite (its
 * box ticked first: a deliberate click, never a default), Keep both under
 * another name, or Cancel. Escape cancels.
 */
export function NameConflictDialog({
  name,
  conflicts,
  models,
  assistantVoiceId,
  joining = [],
  onOverwrite,
  onKeepBoth,
  onCancel,
}: {
  name: string;
  conflicts: readonly Voice[];
  models: readonly ModelInfo[];
  assistantVoiceId: string | null;
  joining?: readonly string[];
  /** The voices replaced, by model id. */
  onOverwrite: (replace: Record<string, string>) => void;
  onKeepBoth: () => void;
  onCancel: () => void;
}) {
  const [sure, setSure] = useState(false);
  return (
    <Modal
      title={t.conflictTitle(name)}
      onClose={onCancel}
      actions={
        <>
          <button type="button" className="button" onClick={onCancel}>
            {strings.common.cancel}
          </button>
          <button type="button" className="button" onClick={onKeepBoth} autoFocus>
            {t.conflictKeepBoth}
          </button>
          <button
            type="button"
            className="button button-danger"
            disabled={!sure}
            onClick={() => onOverwrite(Object.fromEntries(conflicts.map((v) => [v.model, v.id])))}>
            {t.conflictOverwrite}
          </button>
        </>
      }>
      <p>{t.conflictLead(name)}</p>
      <ConflictLines
        conflicts={conflicts}
        models={models}
        assistantVoiceId={assistantVoiceId}
        joining={joining}
        name={name}
      />
      <label className="checkbox">
        <input type="checkbox" checked={sure} onChange={(e) => setSure(e.target.checked)} />
        <span>{t.conflictCheck}</span>
      </label>
    </Modal>
  );
}
