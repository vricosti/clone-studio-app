import type {Settings} from '../lib/api';
import {AudioSettings} from '../components/AudioSettings';
import {Screen} from '../components/Screen';
import {strings} from '../i18n';

const t = strings.audio;

export function AudioCheckScreen({
  settings,
  onSaved,
  onDone,
}: {
  settings: Settings;
  onSaved: () => void;
  onDone: () => void;
}) {
  return (
    <Screen
      title={t.title}
      lead={t.lead}
      actions={
        <>
          <span className="spacer" />
          <button
            type="button"
            className="button button-primary"
            onClick={onDone}
            autoFocus>
            {t.continue}
          </button>
        </>
      }>
      <AudioSettings settings={settings} onSaved={onSaved} />
    </Screen>
  );
}
