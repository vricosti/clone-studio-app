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
  answerDevTaskPermission,
  cancelDevTask,
  chooseProjectRepository,
  listDevTasks,
  listProjects,
  onDevTasksChanged,
  onProjectsChanged,
  removeProject,
  replyDevTask,
  resumeProject,
  settleDevTask,
  startDevTask,
  type DevTaskSummary,
  type LlmProviderKind,
  type Project,
  type ProjectList,
  type SettleAction,
  type WorktreePolicy,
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

const KNOWN: LlmProviderKind[] = [
  'local',
  'anthropic',
  'openai',
  'google',
  'custom',
  'claude-cli',
  'codex-cli',
  'agy-cli',
];
const CODING_PROVIDERS: LlmProviderKind[] = ['claude-cli', 'codex-cli', 'agy-cli'];

const brainLabel = (provider: string, model: string | null) => {
  const name = (KNOWN as string[]).includes(provider)
    ? providerName(provider as LlmProviderKind)
    : provider;
  return model ? `${name} · ${model}` : name;
};

/**
 * Projects and Dev Tasks Inbox: resume or remove projects, attach any local Git
 * repository via the native folder picker, launch asynchronous coding workers in
 * isolated Git worktrees, and supervise approvals, replies, and merges.
 */
export function ProjectsScreen({active, onResumed}: {active: boolean; onResumed: () => void}) {
  const [data, setData] = useState<ProjectList | null>(null);
  const [tasks, setTasks] = useState<DevTaskSummary[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [removing, setRemoving] = useState<Project | null>(null);
  const [removeError, setRemoveError] = useState<string | null>(null);
  const [launchingFor, setLaunchingFor] = useState<string | null>(null);
  const [goalDraft, setGoalDraft] = useState('');
  const [providerDraft, setProviderDraft] = useState<string>('claude-cli');
  const [policyDraft, setPolicyDraft] = useState<WorktreePolicy>('supervised');
  const [replyDrafts, setReplyDrafts] = useState<Record<string, string>>({});
  const [settling, setSettling] = useState<{task: DevTaskSummary; action: SettleAction} | null>(null);
  const [settleError, setSettleError] = useState<string | null>(null);
  const requestId = useRef(0);

  const load = useCallback(() => {
    const id = ++requestId.current;
    Promise.all([listProjects(), listDevTasks()])
      .then(([proj, devTasks]) => {
        if (id === requestId.current) {
          setData(proj);
          setTasks(devTasks);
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
  useBackendEvent(onDevTasksChanged, load);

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

  const attachRepo = (p: Project) => {
    setBusy(`repo:${p.id}`);
    setError(null);
    chooseProjectRepository(p.id)
      .then(() => load())
      .catch((e) => setError(errorMessage(e)))
      .finally(() => setBusy(null));
  };

  const launchTask = (p: Project) => {
    const goal = goalDraft.trim();
    if (!goal) return;
    setBusy(`launch:${p.id}`);
    setError(null);
    startDevTask({
      projectId: p.id,
      title: goal.slice(0, 48),
      goal,
      provider: providerDraft,
      policy: policyDraft,
      notifyChannels: ['telegram', 'discord'],
    })
      .then(() => {
        setGoalDraft('');
        setLaunchingFor(null);
        load();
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

  const confirmSettle = () => {
    if (!settling) return;
    setBusy(`settle:${settling.task.id}`);
    setSettleError(null);
    settleDevTask(settling.task.id, settling.action)
      .then(() => {
        setSettling(null);
        load();
      })
      .catch((e) => setSettleError(errorMessage(e)))
      .finally(() => setBusy(null));
  };

  const sendReply = (taskId: string) => {
    const text = (replyDrafts[taskId] ?? '').trim();
    if (!text) return;
    setBusy(`reply:${taskId}`);
    setError(null);
    replyDevTask(taskId, text)
      .then(() => {
        setReplyDrafts((prev) => ({...prev, [taskId]: ''}));
        load();
      })
      .catch((e) => setError(errorMessage(e)))
      .finally(() => setBusy(null));
  };

  const answerPerm = (taskId: string, requestIdVal: string, decision: 'allow-once' | 'deny') => {
    setBusy(`perm:${taskId}`);
    setError(null);
    answerDevTaskPermission(taskId, requestIdVal, decision)
      .then(() => load())
      .catch((e) => setError(errorMessage(e)))
      .finally(() => setBusy(null));
  };

  const cancelTask = (taskId: string) => {
    setBusy(`cancel:${taskId}`);
    setError(null);
    cancelDevTask(taskId)
      .then(() => load())
      .catch((e) => setError(errorMessage(e)))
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
            const launching = launchingFor === p.id;
            return (
              <li key={p.id} className="artifact-item" aria-current={current ? 'true' : undefined}>
                <div className="artifact-main">
                  <div className="artifact-name">
                    {p.title}
                    {current && (
                      <>
                        {' '}
                        <span className="tag">{t.current}</span>
                      </>
                    )}
                  </div>
                  {p.goal && <div className="artifact-path">{p.goal}</div>}
                  <div className="artifact-path muted">
                    {t.brain(brainLabel(p.provider, p.model))} · {t.lastUsed(formatRelativeTime(p.lastUsedAt))}
                  </div>
                  {p.folder ? (
                    <div className="artifact-path muted">{t.repoAttached(p.folder)}</div>
                  ) : (
                    <div className="artifact-path muted">{t.noCode}</div>
                  )}
                  {launching && (
                    <div className="row-actions" style={{marginTop: '0.6rem', flexWrap: 'wrap', gap: '0.5rem'}}>
                      <input
                        type="text"
                        className="input"
                        style={{flex: '1 1 240px'}}
                        value={goalDraft}
                        placeholder={t.taskGoalPlaceholder}
                        onChange={(e) => setGoalDraft(e.target.value)}
                        onKeyDown={(e) => {
                          if (e.key === 'Enter') launchTask(p);
                        }}
                      />
                      <select
                        className="input"
                        value={providerDraft}
                        onChange={(e) => setProviderDraft(e.target.value)}>
                        {CODING_PROVIDERS.map((prov) => (
                          <option key={prov} value={prov}>
                            {providerName(prov)}
                          </option>
                        ))}
                      </select>
                      <select
                        className="input"
                        value={policyDraft}
                        onChange={(e) => setPolicyDraft(e.target.value as WorktreePolicy)}>
                        <option value="supervised">supervised</option>
                        <option value="worktree-auto">worktree-auto</option>
                      </select>
                      <button
                        type="button"
                        className="button button-primary"
                        disabled={busy !== null || !goalDraft.trim()}
                        onClick={() => launchTask(p)}>
                        {busy === `launch:${p.id}` ? <Spinner size={16} /> : <Icon name="play" />}
                        {t.launchTask}
                      </button>
                      <button
                        type="button"
                        className="button button-ghost"
                        onClick={() => setLaunchingFor(null)}>
                        {t.cancelTask}
                      </button>
                    </div>
                  )}
                </div>
                <div className="row-actions">
                  <button
                    type="button"
                    className="button button-ghost"
                    disabled={busy !== null}
                    onClick={() => attachRepo(p)}>
                    {busy === `repo:${p.id}` ? <Spinner size={16} /> : <Icon name="folder" />}
                    {t.chooseRepo}
                  </button>
                  {p.folder && (
                    <button
                      type="button"
                      className="button"
                      disabled={busy !== null}
                      onClick={() => {
                        setLaunchingFor(launching ? null : p.id);
                        setProviderDraft(
                          (CODING_PROVIDERS as string[]).includes(p.provider)
                            ? p.provider
                            : 'claude-cli',
                        );
                      }}>
                      <Icon name="plus" />
                      {t.startTask}
                    </button>
                  )}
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

      <section style={{marginTop: '1.5rem'}}>
        <h2 style={{marginBottom: '0.75rem'}}>{t.tasksTitle}</h2>
        {tasks.length === 0 ? (
          <div className="artifact-path muted">{t.tasksEmpty}</div>
        ) : (
          <ul className="voice-list">
            {tasks.map((task) => {
              const st = task.status;
              const isActive =
                st.state === 'queued' || st.state === 'running' || st.state === 'needsInput';
              return (
                <li key={task.id} className="artifact-item">
                  <div className="artifact-main">
                    <div className="artifact-name">
                      {task.title}{' '}
                      <span className="tag">{st.state}</span>
                    </div>
                    <div className="artifact-path muted">
                      {brainLabel(task.provider, task.model)}
                      {task.branch ? ` · ${task.branch}` : ''} · {formatRelativeTime(task.updatedAt)}
                    </div>
                    {st.state === 'running' && (
                      <div className="artifact-path muted">{st.phase}</div>
                    )}
                    {st.state === 'needsInput' && (
                      <div className="artifact-path">{st.summary}</div>
                    )}
                    {st.state === 'done' && (
                      <>
                        {st.summary && <div className="artifact-path">{st.summary}</div>}
                        {st.report && (
                          <div className="artifact-path muted">
                            {t.diffStats(
                              st.report.commits.length,
                              st.report.filesChanged.length,
                              st.report.insertions,
                              st.report.deletions,
                            )}
                          </div>
                        )}
                      </>
                    )}
                    {st.state === 'failed' && (
                      <div className="artifact-path">{st.reason}</div>
                    )}
                    {(st.state === 'needsInput' || st.state === 'done') && (
                      <div className="row-actions" style={{marginTop: '0.5rem', gap: '0.5rem'}}>
                        <input
                          type="text"
                          className="input"
                          style={{flex: '1 1 220px'}}
                          value={replyDrafts[task.id] ?? ''}
                          placeholder={t.replyPlaceholder}
                          onChange={(e) =>
                            setReplyDrafts((prev) => ({...prev, [task.id]: e.target.value}))
                          }
                          onKeyDown={(e) => {
                            if (e.key === 'Enter') sendReply(task.id);
                          }}
                        />
                        <button
                          type="button"
                          className="button"
                          disabled={busy !== null || !(replyDrafts[task.id] ?? '').trim()}
                          onClick={() => sendReply(task.id)}>
                          {t.sendReply}
                        </button>
                      </div>
                    )}
                  </div>
                  <div className="row-actions" style={{flexWrap: 'wrap'}}>
                    {st.state === 'needsInput' && st.kind.kind === 'permission' && (
                      <>
                        <button
                          type="button"
                          className="button button-primary"
                          disabled={busy !== null}
                          onClick={() => answerPerm(task.id, st.requestId, 'allow-once')}>
                          <Icon name="check" />
                          {t.allowOnce}
                        </button>
                        <button
                          type="button"
                          className="button button-ghost"
                          disabled={busy !== null}
                          onClick={() => answerPerm(task.id, st.requestId, 'deny')}>
                          <Icon name="close" />
                          {t.deny}
                        </button>
                      </>
                    )}
                    {isActive && (
                      <button
                        type="button"
                        className="button button-ghost"
                        disabled={busy !== null}
                        onClick={() => cancelTask(task.id)}>
                        <Icon name="stop" />
                        {t.cancelTask}
                      </button>
                    )}
                    {(st.state === 'done' || st.state === 'failed') && (
                      <>
                        {st.state === 'done' && (
                          <button
                            type="button"
                            className="button button-primary"
                            disabled={busy !== null}
                            onClick={() => {
                              setSettleError(null);
                              setSettling({task, action: 'merge'});
                            }}>
                            <Icon name="check" />
                            {t.merge}
                          </button>
                        )}
                        <button
                          type="button"
                          className="button button-ghost"
                          disabled={busy !== null}
                          onClick={() => {
                            setSettleError(null);
                            settleDevTask(task.id, 'keep-branch')
                              .then(() => load())
                              .catch((e) => setError(errorMessage(e)));
                          }}>
                          {t.keepBranch}
                        </button>
                        <button
                          type="button"
                          className="button button-ghost"
                          disabled={busy !== null}
                          onClick={() => {
                            setSettleError(null);
                            setSettling({task, action: 'discard'});
                          }}>
                          <Icon name="trash" />
                          {t.discard}
                        </button>
                      </>
                    )}
                  </div>
                </li>
              );
            })}
          </ul>
        )}
      </section>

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
      {settling && (
        <ConfirmModal
          title={t.settleConfirmTitle(settling.task.title)}
          confirmLabel={settling.action === 'merge' ? t.merge : t.discard}
          danger={settling.action === 'discard'}
          working={busy === `settle:${settling.task.id}`}
          error={settleError}
          onConfirm={confirmSettle}
          onCancel={() => setSettling(null)}>
          {settling.action === 'merge' ? t.settleMergeBody : t.settleDiscardBody}
        </ConfirmModal>
      )}
    </Screen>
  );
}
