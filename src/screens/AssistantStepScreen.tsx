/****************************************************************************
**
** Copyright (C) 2026 Vince Ricosti
** Contact: https://github.com/vricosti/clone-studio-app
**
** This file is part of Clone Studio.
**
** $CS_BEGIN_LICENSE:AGPL$
** Commercial License Usage
** Licensees holding a valid commercial Clone Studio license may use this
** file in accordance with the commercial license agreement provided with
** the Software or, alternatively, in accordance with the terms contained
** in a written agreement between you and the copyright holder. For
** licensing terms and conditions see the file COMMERCIAL.md.
**
** GNU Affero General Public License Usage
** Alternatively, this file may be used under the terms of the GNU Affero
** General Public License version 3 as published by the Free Software
** Foundation and appearing in the file LICENSE included in the packaging
** of this file. Please review the following information to ensure the
** GNU Affero General Public License version 3 requirements will be met:
** https://www.gnu.org/licenses/agpl-3.0.html.
**
** SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-CloneStudio-Commercial
** $CS_END_LICENSE$
**
****************************************************************************/

import {useCallback, useRef, useState} from 'react';
import {onBrainChosen, setAssistantDeclined, startAssistantSetup, type Voice} from '../lib/api';
import {errorMessage} from '../lib/format';
import {useBackendEvent} from '../lib/hooks';
import {Spinner} from '../components/Icon';
import {Screen} from '../components/Screen';
import {strings} from '../i18n';
import {StagePanel, StagePresence} from './assistant/StagePanel';
import {useBrain} from './assistant/useBrain';
import type {HandsFree} from './assistant/useHandsFree';

const t = strings.assistantStep;

/** Where the wizard goes once this page is answered. */
export type AssistantStepEnd = 'declined' | 'assistant' | 'settings';

/**
 * The wizard's last page: does the user want the assistant? "No" finishes
 * the wizard with the assistant off (nothing listens, nothing is said; the
 * Assistant destination offers the same choice later). "Yes" shows the
 * brain choice right here: the stage's own `choose_brain` setup in its
 * frame, the one code path that installs a vendor's program (after the
 * trusted confirmation showing the exact command), guides its sign-in and
 * then offers the model, recommended one selected. Its end
 * (`onBrainChosen`) finishes the wizard into the Assistant; a provider that
 * needs a key sends the user to the Assistant's settings
 * (`onShowView`, handled by the app).
 *
 * Last of the wizard, so the voice and the audio devices already work when
 * the setup speaks its first question.
 */
export function AssistantStepScreen({
  voices,
  handsFree,
  onFinish,
}: {
  voices: Voice[];
  handsFree: HandsFree;
  onFinish: (end: AssistantStepEnd) => void;
}) {
  const [choice, setChoice] = useState<'yes' | 'no' | null>(null);
  const [started, setStarted] = useState(false);
  const [finishing, setFinishing] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const brain = useBrain(voices, false);
  const done = useRef(false);

  const finish = (end: AssistantStepEnd) => {
    if (done.current) return;
    done.current = true;
    setFinishing(true);
    setError(null);
    setAssistantDeclined(end === 'declined')
      .catch((e) => console.error('setAssistantDeclined failed', e))
      .finally(() => onFinish(end));
  };

  useBackendEvent(onBrainChosen, () => {
    if (choice === 'yes') finish('assistant');
  });

  const choose = (next: 'yes' | 'no') => {
    setChoice(next);
    if (next === 'yes' && !started) {
      setStarted(true);
      startAssistantSetup().catch((e) => setError(errorMessage(e)));
    }
  };

  const shown = useCallback(() => {}, []);
  const canFinish = choice === 'no' || (choice === 'yes' && brain.ready);
  const compact = choice === 'yes';

  const answers = (
    <fieldset className={compact ? 'mode-switch assistant-step-choice is-compact' : 'mode-switch assistant-step-choice'}>
      <legend className="visually-hidden">{t.label}</legend>
      {(['yes', 'no'] as const).map((k) => (
        <label key={k} className="mode-option">
          <input
            type="radio"
            name="assistant-step"
            value={k}
            checked={choice === k}
            disabled={finishing}
            onChange={() => choose(k)}
          />
          <span className="mode-name">{k === 'yes' ? t.yes : t.no}</span>
          {!compact && <span className="mode-hint">{k === 'yes' ? t.yesHint : t.noHint}</span>}
        </label>
      ))}
    </fieldset>
  );

  return (
    <Screen
      title={t.title}
      // Answered "yes": one line holds the title, the two answers as short
      // buttons and, at its end, the assistant's voice animation (drawn by
      // the stage page itself, outside the stage's frame, which then takes
      // everything under that line).
      beside={
        compact ? (
          <>
            {answers}
            <span className="spacer" />
            {started && <StagePresence className="assistant-step-presence" />}
          </>
        ) : undefined
      }
      lead={compact ? undefined : t.lead}
      actions={
        <>
          {choice === 'yes' && !brain.ready && <span className="muted small">{t.waiting}</span>}
          <span className="spacer" />
          <button
            type="button"
            className="button button-primary"
            disabled={!canFinish || finishing}
            onClick={() => finish(choice === 'no' ? 'declined' : 'assistant')}>
            {/* The setup under way is why "Finish" waits. */}
            {(finishing || (choice === 'yes' && !brain.ready)) && <Spinner />}
            {t.finish}
          </button>
        </>
      }>
      {!compact && answers}
      {error && (
        <p className="field-error" role="alert">
          {error}
        </p>
      )}
      {/* Mounted once "yes" was chosen and kept: the setup's state lives on
          the stage, and the frame stays connected if the user looks at "no". */}
      {started && (
        <div className="assistant-step-stage" hidden={choice !== 'yes'}>
          <StagePanel
            active={choice === 'yes'}
            // No hands-free here: the setup is answered by clicks.
            ready={false}
            handsFree={handsFree}
            // The frame's document takes the keyboard once shown: a step
            // of the setup may hold a terminal the user types in.
            focusRequest={choice === 'yes' ? 1 : 0}
            presence="outside"
            onShown={shown}
            onOpenSettings={() => finish('settings')}
          />
        </div>
      )}
    </Screen>
  );
}
