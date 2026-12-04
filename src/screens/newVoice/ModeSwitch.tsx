import {createContext, useContext, useId, useState} from 'react';
import {ConfirmModal} from '../../components/ConfirmModal';
import {strings} from '../../i18n';
import type {Mode} from './types';

const t = strings.newVoice;

/**
 * Whether ready-made voices can be offered (OmniVoice installed): provided
 * by the flow, read by every step's mode switch.
 */
export const DesignAvailable = createContext(false);

const modes = (
  needsTranscript: boolean,
): {mode: Mode; name: string; hint: string}[] => [
  {mode: 'script', name: t.modeScript, hint: t.modeScriptHint},
  // Without a transcript nothing writes the free speech down.
  {mode: 'free', name: t.modeFree, hint: needsTranscript ? t.modeFreeHint : t.modeFreeHintNoText},
  {mode: 'video', name: t.modeVideo, hint: t.modeVideoHint},
  {mode: 'file', name: t.modeFile, hint: t.modeFileHint},
  {mode: 'designed', name: t.modeDesigned, hint: t.modeDesignedHint},
];

/**
 * How the reference is provided. Switching while a take exists asks first,
 * because the take is discarded; `onChange` runs once that is confirmed.
 */
export function ModeSwitch({
  mode,
  hasTake,
  needsTranscript,
  disabled,
  onChange,
}: {
  mode: Mode;
  hasTake: boolean;
  /** The voice's model uses the text of the take. */
  needsTranscript: boolean;
  disabled: boolean;
  onChange: (mode: Mode) => void;
}) {
  const [pending, setPending] = useState<Mode | null>(null);
  const name = useId();
  const designAvailable = useContext(DesignAvailable);

  const choose = (next: Mode) => {
    if (next === mode) return;
    if (hasTake) setPending(next);
    else onChange(next);
  };

  return (
    <>
      <fieldset className="mode-switch" disabled={disabled}>
        <legend className="visually-hidden">{t.modeLabel}</legend>
        {modes(needsTranscript).map((m) => {
          const off = m.mode === 'designed' && !designAvailable;
          return (
            <label key={m.mode} className="mode-option">
              <input
                type="radio"
                name={name}
                value={m.mode}
                checked={mode === m.mode}
                disabled={off}
                onChange={() => choose(m.mode)}
              />
              <span className="mode-name">{m.name}</span>
              <span className="mode-hint">{off ? t.modeDesignedOff : m.hint}</span>
            </label>
          );
        })}
      </fieldset>
      {pending && (
        <ConfirmModal
          title={t.modeChangeTitle}
          confirmLabel={t.modeChangeConfirm}
          danger
          onConfirm={() => {
            onChange(pending);
            setPending(null);
          }}
          onCancel={() => setPending(null)}>
          {t.modeChangeBody}
        </ConfirmModal>
      )}
    </>
  );
}
