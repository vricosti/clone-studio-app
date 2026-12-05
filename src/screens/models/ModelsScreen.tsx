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

import {useEffect, useId, useLayoutEffect, useRef, useState} from 'react';
import {
  cancelModelInstall,
  getCleaningCapability,
  getSpeakerModel,
  installIsolationModel,
  installSpeakerModel,
  listBrains,
  listIsolationModels,
  listLlmModels,
  listSttModels,
  onLlmModelProgress,
  onCleanerProgress,
  onModelProgress,
  selectSttModel,
  setDefaultTtsModel,
  type BrainLine,
  type CleaningCapability,
  type IsolationModelInfo,
  type LlmModelInfo,
  type ModelId,
  type ModelInfo,
  type SttModelId,
  type SpeakerModelInfo,
  type SttModelInfo,
  type Voice,
} from '../../lib/api';
import {errorMessage} from '../../lib/format';
import {assistantPreset, currentModelId} from '../../lib/models';
import {useBackendEvent} from '../../lib/hooks';
import {BrainIcon} from '../../components/BrainIcon';
import {Icon} from '../../components/Icon';
import type {ModelsSection} from '../../components/Rail';
import {isInstalling, useInstallationStatus} from '../../components/InstallationProgress';
import {Notice} from '../../components/Notice';
import {Screen} from '../../components/Screen';
import {strings} from '../../i18n';
import {pickModel, useModelInstall, type ModelInstall} from '../newVoice/ModelPicker';
import {useCleanerInstall} from '../newVoice/useCleanerInstall';
import {CleanerModels} from './CleanerModels';
import {IsolationModels, SpeakerModel} from './SeparationModels';
import {SttModels} from './SttModels';
import {TtsModels} from './TtsModels';
import {useSlotInstall} from './useSlotInstall';
import {useSttInstall} from './useSttInstall';

const t = strings.models;

/** Progress events with no news for this long: that download is over. */
const FOREIGN_STALE_MS = 5000;

const runs = (i: {phase: string} | null) => i !== null && i.phase !== 'error';

/** The title of each category: the rail's own words. */
const SECTION_TITLES: Record<ModelsSection, string> = {
  tts: strings.nav.modelsTts,
  stt: strings.nav.modelsStt,
  brain: strings.nav.modelsBrain,
};

/**
 * The Models destination, one category at a time (the rail's entries under
 * it): speech synthesis (the voice models with the one "New voice" proposes,
 * and what prepares a recording to clone), speech recognition (the
 * speech-to-text model in use and the others, and the model that recognises
 * who speaks), and the brain
 * (what the assistant can think with). Model lists are shared with the rest of the
 * app through the parent, so an install here shows in "New voice" and back.
 */
export function ModelsScreen({
  active,
  section,
  models,
  sttModels,
  lastModelId,
  voices,
  assistantVoiceId,
  onModelsChanged,
  reloadModels,
  onSttModelsChanged,
  onSettingsChanged,
  onOpenAssistantSettings,
}: {
  /** False while the destination is hidden. */
  active: boolean;
  /** The category shown. */
  section: ModelsSection;
  models: ModelInfo[];
  sttModels: SttModelInfo[];
  /** `settings.lastModelId`. */
  lastModelId: ModelId | null;
  /** The voices and the assistant's: its model is listed first. */
  voices: Voice[];
  assistantVoiceId: string | null;
  onModelsChanged: (models: ModelInfo[]) => void;
  reloadModels: () => Promise<void>;
  onSttModelsChanged: (models: SttModelInfo[]) => void;
  /** The default voice model changed: reload the settings. */
  onSettingsChanged: () => Promise<unknown>;
  /** The assistant's language models are managed in its own settings. */
  onOpenAssistantSettings: () => void;
}) {
  const [loadError, setLoadError] = useState<string | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const [selecting, setSelecting] = useState<SttModelId | null>(null);
  const [savingDefault, setSavingDefault] = useState<ModelId | null>(null);
  const [llmModels, setLlmModels] = useState<LlmModelInfo[] | null>(null);
  /** Null while asked, or when the list could not be read. */
  const [brains, setBrains] = useState<BrainLine[] | null>(null);
  /** A voice model download started elsewhere ("New voice"), seen by its events. */
  const [foreign, setForeign] = useState<ModelInstall | null>(null);
  const foreignTimer = useRef<number | null>(null);
  const id = useId();

  const tts = useModelInstall((list) => onModelsChanged(list));
  const stt = useSttInstall(onSttModelsChanged);
  const [cleaning, setCleaning] = useState<CleaningCapability | null>(null);
  const cleaner = useCleanerInstall(setCleaning);
  /** Undefined while asked; null: no speaker model in this build. */
  const [speaker, setSpeaker] = useState<SpeakerModelInfo | null | undefined>(undefined);
  const speakerInstall = useSlotInstall(() => installSpeakerModel(), setSpeaker);
  const [isolation, setIsolation] = useState<IsolationModelInfo[] | null>(null);
  const isolationInstall = useSlotInstall(installIsolationModel, setIsolation);
  /** The shared slot, whoever started the install (the stage included). */
  const slot = useInstallationStatus().status;

  const ttsInstall = useRef(tts.install);
  useLayoutEffect(() => {
    ttsInstall.current = tts.install;
  });

  useBackendEvent(onModelProgress, (p) => {
    const own = ttsInstall.current;
    if (own && own.model === p.model && runs(own)) return;
    setForeign((prev) => ({
      model: p.model,
      // A cancel asked from here stays shown until the events stop.
      phase: prev?.model === p.model ? prev.phase : 'running',
      downloaded: p.downloadedBytes ?? (prev?.model === p.model ? prev.downloaded : null),
      total: p.totalBytes ?? (prev?.model === p.model ? prev.total : null),
      error: null,
    }));
    if (foreignTimer.current !== null) window.clearTimeout(foreignTimer.current);
    foreignTimer.current = window.setTimeout(() => setForeign(null), FOREIGN_STALE_MS);
  });
  /** A cleaner download started in "New voice": the slot is taken. */
  const [cleanerElsewhere, setCleanerElsewhere] = useState(false);
  const cleanerTimer = useRef<number | null>(null);
  const cleanerOwn = useRef(cleaner.install);
  useLayoutEffect(() => {
    cleanerOwn.current = cleaner.install;
  });
  useBackendEvent(onCleanerProgress, () => {
    if (runs(cleanerOwn.current)) return;
    setCleanerElsewhere(true);
    if (cleanerTimer.current !== null) window.clearTimeout(cleanerTimer.current);
    cleanerTimer.current = window.setTimeout(() => setCleanerElsewhere(false), FOREIGN_STALE_MS);
  });
  /** The assistant's setup is downloading a language model: the slot is taken. */
  const [llmInstalling, setLlmInstalling] = useState(false);
  const llmTimer = useRef<number | null>(null);
  useBackendEvent(onLlmModelProgress, () => {
    setLlmInstalling(true);
    if (llmTimer.current !== null) window.clearTimeout(llmTimer.current);
    llmTimer.current = window.setTimeout(() => setLlmInstalling(false), FOREIGN_STALE_MS);
  });

  useEffect(
    () => () => {
      if (foreignTimer.current !== null) window.clearTimeout(foreignTimer.current);
      if (llmTimer.current !== null) window.clearTimeout(llmTimer.current);
      if (cleanerTimer.current !== null) window.clearTimeout(cleanerTimer.current);
    },
    [],
  );

  // Measured again on each visit: a model may have been installed elsewhere.
  useEffect(() => {
    if (!active) return;
    let cancelled = false;
    // Informative only: its own failure leaves the line out.
    listLlmModels()
      .then((list) => {
        if (!cancelled) setLlmModels(list);
      })
      .catch((e) => console.error('listLlmModels failed', e));
    listBrains()
      .then((list) => {
        if (!cancelled) setBrains(list);
      })
      .catch((e) => console.error('listBrains failed', e));
    getCleaningCapability()
      .then((c) => {
        if (!cancelled) setCleaning(c);
      })
      .catch((e) => console.error('getCleaningCapability failed', e));
    getSpeakerModel()
      .then((m) => {
        if (!cancelled) setSpeaker(m);
      })
      .catch((e) => console.error('getSpeakerModel failed', e));
    listIsolationModels()
      .then((list) => {
        if (!cancelled) setIsolation(list);
      })
      .catch((e) => console.error('listIsolationModels failed', e));
    Promise.all([listSttModels(), reloadModels()])
      .then(([sttList]) => {
        if (cancelled) return;
        setLoadError(null);
        onSttModelsChanged(sttList);
      })
      .catch((e) => {
        if (!cancelled) setLoadError(errorMessage(e));
      });
    return () => {
      cancelled = true;
    };
  }, [active, reloadModels, onSttModelsChanged]);

  const foreignShown =
    foreign && models.some((m) => m.id === foreign.model && !m.installed) ? foreign : null;
  const installBusy =
    runs(tts.install) ||
    runs(stt.install) ||
    runs(cleaner.install) ||
    foreignShown !== null ||
    llmInstalling ||
    cleanerElsewhere;
  /** For the sections whose progress only the shared slot reports. */
  const slotBusy =
    installBusy ||
    runs(speakerInstall.install) ||
    runs(isolationInstall.install) ||
    (slot !== null && isInstalling(slot));

  const startTts = (modelId: ModelId, languages?: string[]) => {
    setActionError(null);
    tts.start(modelId, languages);
  };
  const startStt = (modelId: SttModelId) => {
    setActionError(null);
    stt.start(modelId);
  };

  const use = (modelId: SttModelId) => {
    if (selecting !== null) return;
    setActionError(null);
    setSelecting(modelId);
    selectSttModel(modelId)
      .then(onSttModelsChanged)
      .catch((e) => setActionError(errorMessage(e)))
      .finally(() => setSelecting(null));
  };

  const chooseDefault = (modelId: ModelId) => {
    setActionError(null);
    setSavingDefault(modelId);
    setDefaultTtsModel(modelId)
      .then(onSettingsChanged)
      .catch((e) => setActionError(`${t.defaultError} ${errorMessage(e)}`))
      .finally(() => setSavingDefault(null));
  };

  return (
    <Screen title={`${t.title} · ${SECTION_TITLES[section]}`} lead={t.lead}>
      <div className="models-ask" role="note">
        <Icon name="assistant" size={18} />
        <span>{t.askAssistant}</span>
      </div>
      {loadError && (
        <Notice tone="error" title={t.listError}>
          {loadError}
        </Notice>
      )}
      {actionError && (
        <Notice tone="error" title={t.actionError}>
          {actionError}
        </Notice>
      )}

      <section className="models-section" aria-labelledby={`${id}-stt`} hidden={section !== 'stt'}>
        <h2 id={`${id}-stt`} className="section-title">
          {t.sttTitle}
        </h2>
        <p className="section-lead muted">{t.sttLead}</p>
        <SttModels
          models={sttModels}
          install={stt.install}
          installBusy={installBusy}
          selecting={selecting}
          onInstall={startStt}
          onCancelInstall={stt.cancel}
          onUse={use}
          onChanged={onSttModelsChanged}
        />
      </section>

      <section className="models-section" aria-labelledby={`${id}-tts`} hidden={section !== 'tts'}>
        <h2 id={`${id}-tts`} className="section-title">
          {t.ttsTitle}
        </h2>
        <p className="section-lead muted">{t.ttsLead}</p>
        <TtsModels
          models={models}
          currentId={currentModelId(voices, assistantVoiceId, lastModelId) as ModelId | null}
          assistantPreset={assistantPreset(voices, assistantVoiceId)}
          defaultId={pickModel(models, null, lastModelId)}
          saving={savingDefault}
          install={tts.install ?? foreignShown}
          installBusy={installBusy}
          onInstall={startTts}
          onCancelInstall={
            tts.install
              ? tts.cancel
              : () => {
                  setForeign((prev) => prev && {...prev, phase: 'cancelling'});
                  cancelModelInstall().catch((e) => setActionError(errorMessage(e)));
                }
          }
          onDefault={chooseDefault}
          onChanged={onModelsChanged}
        />
      </section>

      {section === 'tts' && cleaning && cleaning.cleaners.length > 0 && (
        <section className="models-section" aria-labelledby={`${id}-clean`}>
          <h2 id={`${id}-clean`} className="section-title">
            {t.cleanTitle}
          </h2>
          <p className="section-lead muted">{t.cleanLead}</p>
          <CleanerModels
            capability={cleaning}
            install={cleaner.install}
            installBusy={installBusy}
            onInstall={(cleanerId) => {
              setActionError(null);
              void cleaner.start(cleanerId);
            }}
            onCancelInstall={cleaner.cancel}
            onChanged={setCleaning}
          />
        </section>
      )}

      {section === 'tts' && isolation && isolation.length > 0 && (
        <section className="models-section" aria-labelledby={`${id}-isolation`}>
          <h2 id={`${id}-isolation`} className="section-title">
            {t.isolationTitle}
          </h2>
          <p className="section-lead muted">{t.isolationLead}</p>
          <IsolationModels
            models={isolation}
            install={isolationInstall.install}
            installBusy={slotBusy}
            onInstall={(modelId) => {
              setActionError(null);
              isolationInstall.start(modelId);
            }}
            onCancelInstall={isolationInstall.cancel}
            onChanged={setIsolation}
          />
        </section>
      )}

      {section === 'stt' && speaker && (
        <section className="models-section" aria-labelledby={`${id}-speaker`}>
          <h2 id={`${id}-speaker`} className="section-title">
            {t.speakerTitle}
          </h2>
          <p className="section-lead muted">{t.speakerLead}</p>
          <SpeakerModel
            model={speaker}
            install={speakerInstall.install}
            installBusy={slotBusy}
            onInstall={(modelId) => {
              setActionError(null);
              speakerInstall.start(modelId);
            }}
            onCancelInstall={speakerInstall.cancel}
            onChanged={setSpeaker}
          />
        </section>
      )}

      <section className="models-section" aria-labelledby={`${id}-brains`} hidden={section !== 'brain'}>
        <h2 id={`${id}-brains`} className="section-title">
          {t.brainsTitle}
        </h2>
        <p className="section-lead muted">{t.brainsLead}</p>
        {brains &&
          (brains.length === 0 ? (
            <p>{t.brainsNone}</p>
          ) : (
            <ul className="brain-lines">
              {brains.map((b) => (
                <li key={b.provider} className="brain-line" data-state={b.state}>
                  <BrainIcon name={b.icon} />
                  <span className="brain-line-name">{b.name}</span>
                  {b.model && b.models.length === 0 && <span className="brain-line-model muted">{b.model}</span>}
                  <span className="tag">{t.brainState[b.state]}</span>
                  {b.models.length > 0 && (
                    <ul className="brain-line-models">
                      {b.models.map((m) => (
                        <li key={m.name} className="brain-line-sub" data-current={m.current || undefined}>
                          <span>{m.name}</span>
                          {m.effort && (
                            <span className="tag brain-line-effort">
                              {(strings.brain.effortLevels as Record<string, string>)[m.effort] ?? m.effort}
                            </span>
                          )}
                          {m.current && <span className="tag">{t.brainState['in-use']}</span>}
                        </li>
                      ))}
                    </ul>
                  )}
                </li>
              ))}
            </ul>
          ))}
      </section>

      <section className="models-section" aria-labelledby={`${id}-llm`} hidden={section !== 'brain'}>
        <h2 id={`${id}-llm`} className="section-title">
          {t.llmTitle}
        </h2>
        <p className="section-lead muted">{t.llmLead}</p>
        {llmModels && (
          <p>
            {llmModels.some((m) => m.installed)
              ? t.llmInstalled(
                  llmModels
                    .filter((m) => m.installed)
                    .map((m) => (m.selected ? t.llmInUse(m.name) : m.name))
                    .join(', '),
                )
              : t.llmNone}
          </p>
        )}
        <div>
          <button type="button" className="button" onClick={onOpenAssistantSettings}>
            <Icon name="assistant" size={16} />
            {t.llmManage}
          </button>
        </div>
      </section>
    </Screen>
  );
}
