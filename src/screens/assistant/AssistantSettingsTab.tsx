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

import {useEffect, useId, useState} from 'react';
import {unloadLlm, type LlmProviderKind} from '../../lib/api';
import {approxSize, errorMessage, formatBytes} from '../../lib/format';
import {Icon, Spinner} from '../../components/Icon';
import {Notice} from '../../components/Notice';
import {strings} from '../../i18n';
import {useSettings} from '../settings/SettingsContext';
import {SettingsSectionView, type CustomRenderer} from '../settings/SettingsForm';
import {optionLabel, reasonText} from '../settings/settingText';
import {providerName} from './brain';
import {CliStatusLine, PrivacyBlock} from './BrainSetup';
import {LLAMA_RUNTIME_BYTES, LlmModels, type LlmInstallState} from './LlmModels';
import type {Brain} from './useBrain';
import {voicesPerLanguage} from './VoicesPerLanguage';

const t = strings.brain;
const HOSTED: LlmProviderKind[] = ['anthropic', 'openai', 'google', 'custom', 'claude-cli', 'codex-cli', 'agy-cli'];
/**
 * Sections of the settings document drawn by other screens. Every other
 * section is drawn here, in the document's order, so a section the backend
 * adds can never be silently left out (as "My voice" and "Web access" were).
 */
const RENDERED_ELSEWHERE = new Set([
  'audio', // the rail's settings dialog (AudioSettings)
  'models', // Models screen and New voice (cleaning)
  'localApi', // Assistant, Access for agents
  'interface', // the rail's settings dialog (LanguageChooser)
]);

/** Settings drawn as one block: the voice of each language. */
const FAMILIES = [voicesPerLanguage];

/**
 * The Assistant's Settings tab, drawn from the backend's settings document
 * by the generic renderer. A few controls stay bespoke, as custom renderers
 * keyed by setting: the local model list (download progress, cancel,
 * resume, remove, memory facts), each hosted provider's privacy notice
 * (its full text, as information: nothing to accept), and one family drawn
 * as a block (the voice per language, `VoicesPerLanguage`).
 */
export function AssistantSettingsTab({
  brain,
  install,
  setupTarget,
  focusSection,
}: {
  brain: Brain;
  install: LlmInstallState;
  setupTarget?: LlmProviderKind | null;
  /** A section to bring into view (the Hugging Face token, from the stage). */
  focusSection?: {id: string; n: number} | null;
}) {
  const {doc, error, reload} = useSettings();
  // Once the section is drawn: scrolled to, its first field focused.
  useEffect(() => {
    if (!focusSection || !doc) return;
    const el = document.querySelector<HTMLElement>(`[data-section="${CSS.escape(focusSection.id)}"]`);
    if (!el) return;
    el.scrollIntoView({block: 'start', behavior: 'smooth'});
    el.querySelector<HTMLElement>('input, button')?.focus({preventScroll: true});
  }, [focusSection, doc]);
  const [unloading, setUnloading] = useState(false);
  const [unloadError, setUnloadError] = useState<string | null>(null);
  const [configuring, setConfiguring] = useState<LlmProviderKind | null>(null);
  const providerId = useId();
  useEffect(() => { if (setupTarget) setConfiguring(setupTarget); }, [setupTarget]);

  if (error && !doc) {
    return (
      <Notice
        tone="error"
        title={strings.settingsUi.loadError}
        action={
          <button type="button" className="button button-small" onClick={reload}>
            {strings.common.retry}
          </button>
        }>
        {error}
      </Notice>
    );
  }
  if (!doc) return <Spinner size={18} />;

  const section = (id: string) => doc.sections.find((s) => s.id === id);
  const {runtime, llmModels} = brain;

  const localModels: CustomRenderer = () => (
    <div className="stack">
      {runtime && !runtime.supported ? (
        <Notice tone="warning" title={t.unsupportedTitle}>
          {t.unsupportedBody}
        </Notice>
      ) : (
        <>
          <div className="brain-note">
            <p>{t.localMemory}</p>
            <p>{t.localSpeed}</p>
          </div>
          <LlmModels models={llmModels} install={install} onChanged={brain.setLlmModels} />
          <p className="muted small">
            {runtime?.installed
              ? t.runtimeInstalled(runtime.build ?? '?', runtime.bytes ? formatBytes(runtime.bytes, 1) : '?')
              : t.runtimeMissing(approxSize(LLAMA_RUNTIME_BYTES))}
            {runtime?.running && (
              <>
                {' '}
                <button
                  type="button"
                  className="button button-small button-ghost"
                  disabled={unloading}
                  onClick={() => {
                    setUnloading(true);
                    setUnloadError(null);
                    unloadLlm()
                      .catch((e) => setUnloadError(errorMessage(e)))
                      .finally(() => {
                        setUnloading(false);
                        void brain.reloadLocal();
                      });
                  }}>
                  {unloading && <Spinner size={14} />}
                  {t.unload}
                </button>
              </>
            )}
          </p>
          {unloadError && <p className="field-error">{unloadError}</p>}
        </>
      )}
    </div>
  );

  const privacy =
    (kind: LlmProviderKind): CustomRenderer =>
    () => {
      const provider = brain.providers?.providers.find((p) => p.kind === kind);
      if (!provider) {
        return brain.loadError ? (
          <Notice tone="error" title={strings.settingsUi.loadError}
            action={<button type="button" className="button button-small" onClick={brain.reload}>{strings.common.retry}</button>}>
            {brain.loadError}
          </Notice>
        ) : <Spinner size={16} />;
      }
      return (
        <>
          {provider.cli && <CliStatusLine status={provider.cli} />}
          <PrivacyBlock provider={provider} />
        </>
      );
    };

  const renderers: Record<string, CustomRenderer> = {
    'assistant.local.model': localModels,
    'assistant.anthropic.privacy': privacy('anthropic'),
    'assistant.openai.privacy': privacy('openai'),
    'assistant.google.privacy': privacy('google'),
    'assistant.custom.privacy': privacy('custom'),
    'assistant.claude-cli.privacy': privacy('claude-cli'),
    'assistant.codex-cli.privacy': privacy('codex-cli'),
    'assistant.agy-cli.privacy': privacy('agy-cli'),
  };

  const brainSection = section('assistant.brain');
  const providerEntry = brainSection?.settings.find((entry) => entry.key === 'assistant.provider');
  const providerSelector = providerEntry?.descriptor;
  const options = providerSelector?.type === 'enum' ? providerSelector.options : [];
  const active = HOSTED.find((kind) => kind === providerEntry?.value) ?? 'local';
  const setup = configuring && configuring !== active ? section(`assistant.${configuring}`) : undefined;
  renderers['assistant.provider'] = (entry, change, disabled) => {
    const choice = options.find((o) => o.value === configuring);
    const activate = async (kind: LlmProviderKind) => {
      if (await change(kind)) setConfiguring(null);
    };
    return (
      <>
        <label className="field-label" htmlFor={providerId}>{t.providerLabel}</label>
        <select id={providerId} className="setting-select" disabled={disabled} value={(setup && configuring) || active}
          onChange={(event) => {
            const kind = event.target.value as LlmProviderKind;
            if (kind === active) setConfiguring(null);
            else if (options.find((o) => o.value === kind)?.disabled) setConfiguring(kind);
            else void activate(kind);
          }}>
          {options.map((o) => (
            <option key={o.value} value={o.value ?? ''} disabled={o.disabled && !HOSTED.some((k) => k === o.value)}>
              {optionLabel(entry, o)}{o.reason && ` — ${reasonText(o.reason)}`}
            </option>
          ))}
        </select>
        {setup && configuring && choice && (
          <div className="stack">
            <p className="muted small">{t.isActive(providerName(active))}</p>
            <SettingsSectionView section={setup} renderers={renderers} headingLevel={3}
              only={!choice.reason ? [`assistant.${configuring}.privacy`] : undefined} />
            <div>
              <button type="button" className="button" disabled={disabled || choice.disabled}
                onClick={() => void activate(configuring)}>{t.use(providerName(configuring))}</button>
            </div>
          </div>
        )}
      </>
    );
  };
  return (
    <>
      {brainSection && <SettingsSectionView section={brainSection} renderers={renderers} />}
      <div className="stack">
        {HOSTED.map((kind) => {
          const s = section(`assistant.${kind}`);
          if (!s || s === setup) return null;
          const reason = options.find((option) => option.value === kind)?.reason;
          return (
            <details key={kind} className="settings-provider" open={active === kind}>
              <summary>
                {providerName(kind)}
                {reason && <span className="muted small">{reasonText(reason)}</span>}
                {active === kind && <Icon name="check" size={14} />}
              </summary>
              <SettingsSectionView section={s} renderers={renderers} headingLevel={3} />
            </details>
          );
        })}
      </div>
      {doc.sections
        .filter((s) => !RENDERED_ELSEWHERE.has(s.id) && !s.id.startsWith('assistant.brain') && !HOSTED.some((k) => s.id === `assistant.${k}`))
        .map((s) => <SettingsSectionView key={s.id} section={s} renderers={renderers} families={FAMILIES} />)}
    </>
  );
}
