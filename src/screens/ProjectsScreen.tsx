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

import {useCallback, useEffect, useRef, useState} from 'react';
import {
  listProjects,
  onProjectsChanged,
  removeProject,
  resumeProject,
  type LlmProviderKind,
  type Project,
  type ProjectList,
} from '../lib/api';
import {errorMessage, formatRelativeTime} from '../lib/format';
import {useBackendEvent} from '../lib/hooks';
import {ConfirmModal} from '../components/ConfirmModal';
import {Icon, Spinner} from '../components/Icon';
import {Notice} from '../components/Notice';
import {Screen} from '../components/Screen';
import {providerName} from './assistant/brain';
import {strings} from '../i18n';

const t = strings.projects;

const KNOWN: LlmProviderKind[] = ['local', 'anthropic', 'openai', 'google', 'custom', 'claude-cli', 'codex-cli', 'agy-cli'];

/** "Codex · gpt-5.5-codex": the brain a project runs with. */
const brainLabel = (p: Project) => {
  const name = (KNOWN as string[]).includes(p.provider) ? providerName(p.provider as LlmProviderKind) : p.provider;
  return p.model ? `${name} · ${p.model}` : name;
};

/**
 * The projects the assistant worked on, most recently used first (the order
 * the backend gives): Resume makes one current and opens the Assistant;
 * Remove asks first. Projects are started by voice on the stage.
 */
export function ProjectsScreen({active, onResumed}: {active: boolean; onResumed: () => void}) {
  const [data, setData] = useState<ProjectList | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [removing, setRemoving] = useState<Project | null>(null);
  const [removeError, setRemoveError] = useState<string | null>(null);
  const requestId = useRef(0);

  const load = useCallback(() => {
    const id = ++requestId.current;
    listProjects()
      .then((d) => {
        if (id === requestId.current) {
          setData(d);
          setError(null);
        }
      })
      .catch((e) => {
        if (id === requestId.current) setError(errorMessage(e));
      });
  }, []);

  useEffect(() => {
    if (active) load();
  }, [active, load]);
  useBackendEvent(onProjectsChanged, load);

  const resume = (p: Project) => {
    setBusy(p.id);
    setError(null);
    resumeProject(p.id)
      .then(() => {
        load();
        onResumed();
      })
      .catch((e) => setError(errorMessage(e)))
      .finally(() => setBusy(null));
  };

  const remove = () => {
    if (!removing) return;
    setBusy(removing.id);
    setRemoveError(null);
    removeProject(removing.id)
      .then(() => {
        setRemoving(null);
        load();
      })
      .catch((e) => setRemoveError(errorMessage(e)))
      .finally(() => setBusy(null));
  };

  return (
    <Screen title={t.title} lead={t.lead}>
      {error && (
        <Notice tone="error" title={t.errorTitle}>
          {error}
        </Notice>
      )}
      {!data ? (
        <div className="artifacts-loading" role="status">
          <Spinner size={24} />
        </div>
      ) : data.projects.length === 0 ? (
        <Notice tone="info" title={t.emptyTitle}>{t.empty}</Notice>
      ) : (
        <ul className="voice-list">
          {data.projects.map((p) => {
            const current = p.id === data.current;
            return (
              <li key={p.id} className="artifact-item" aria-current={current ? 'true' : undefined}>
                <div className="artifact-main">
                  <div className="artifact-name">
                    {p.title}
                    {current && <> <span className="tag">{t.current}</span></>}
                  </div>
                  {p.goal && <div className="artifact-path">{p.goal}</div>}
                  <div className="artifact-path muted">
                    {t.brain(brainLabel(p))} · {t.lastUsed(formatRelativeTime(p.lastUsedAt))}
                  </div>
                  {!p.folder && <div className="artifact-path muted">{t.noCode}</div>}
                </div>
                <div className="row-actions">
                  <button
                    type="button"
                    className="button"
                    disabled={busy !== null}
                    onClick={() => resume(p)}>
                    {busy === p.id ? <Spinner size={16} /> : <Icon name="play" />}
                    {t.resume}
                  </button>
                  <button
                    type="button"
                    className="button button-ghost button-icon"
                    disabled={busy !== null}
                    aria-label={`${t.remove}: ${p.title}`}
                    title={t.remove}
                    onClick={() => {
                      setRemoveError(null);
                      setRemoving(p);
                    }}>
                    <Icon name="trash" />
                  </button>
                </div>
              </li>
            );
          })}
        </ul>
      )}
      {removing && (
        <ConfirmModal
          title={t.removeTitle(removing.title)}
          confirmLabel={t.removeConfirm}
          danger
          working={busy === removing.id}
          error={removeError}
          onConfirm={remove}
          onCancel={() => setRemoving(null)}>
          {t.removeBody}
        </ConfirmModal>
      )}
    </Screen>
  );
}
