import {useId} from 'react';
import type {LanguageId} from '../lib/api';
import {LANGUAGES} from '../lib/scripts';
import {languageName} from '../i18n';

/**
 * The voice languages as one drop-down: the name in the UI language, and the
 * native name beside it when it differs. Nothing is selected until a
 * language is chosen, so a placeholder stands in for `null`.
 */
export function LanguagePicker({
  legend,
  hint,
  value,
  onChange,
}: {
  legend: string;
  hint?: string;
  value: LanguageId | null;
  onChange: (id: LanguageId) => void;
}) {
  const id = useId();
  return (
    <div className="field language-field">
      <label htmlFor={id} className="field-label">
        {legend}
      </label>
      <select
        id={id}
        className="select-narrow"
        value={value ?? ''}
        aria-describedby={hint ? `${id}-hint` : undefined}
        onChange={(e) => {
          const next = LANGUAGES.find((l) => l.id === e.target.value);
          if (next) onChange(next.id);
        }}>
        {value === null && <option value="" disabled />}
        {LANGUAGES.map((l) => {
          const name = languageName(l.id) ?? l.nativeName;
          const native =
            name.toLocaleLowerCase() !== l.nativeName.toLocaleLowerCase() ? l.nativeName : null;
          return (
            <option key={l.id} value={l.id}>
              {native ? `${name} · ${native}` : name}
            </option>
          );
        })}
      </select>
      {hint && (
        <p id={`${id}-hint`} className="field-hint">
          {hint}
        </p>
      )}
    </div>
  );
}
