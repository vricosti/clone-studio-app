import type {HandsFreeStatus} from '../lib/api';
import {Icon, type IconName} from './Icon';
import {strings} from '../i18n';

export type Destination = 'voices' | 'generate' | 'models' | 'assistant' | 'projects' | 'artifacts';

const t = strings.nav;

const ITEMS: {id: Destination; icon: IconName; label: string}[] = [
  {id: 'voices', icon: 'voices', label: t.voices},
  {id: 'generate', icon: 'wave', label: t.generate},
  {id: 'models', icon: 'models', label: t.models},
  {id: 'assistant', icon: 'assistant', label: t.assistant},
  {id: 'projects', icon: 'projects', label: t.projects},
  {id: 'artifacts', icon: 'artifacts', label: t.artifacts},
];

function RailButton({
  icon,
  label,
  current,
  badge,
  live,
  onClick,
}: {
  icon: IconName;
  label: string;
  current?: boolean;
  /** Something waits for the user there: a count and its description. */
  badge?: {count: number; label: string};
  /** The microphone is open there (or paused): a dot and its description. */
  live?: {paused: boolean; label: string};
  onClick: () => void;
}) {
  // The label is hidden visually in narrow windows but stays the accessible
  // name; the tooltip shows it to pointer users there.
  const extra = [badge?.label, live?.label].filter(Boolean).join(', ');
  const name = extra ? `${label} (${extra})` : label;
  return (
    <button
      type="button"
      className={current ? 'rail-item is-current' : 'rail-item'}
      aria-current={current ? 'page' : undefined}
      aria-label={extra ? name : undefined}
      title={name}
      onClick={onClick}>
      <span className="rail-icon">
        <Icon name={icon} size={22} />
        {badge && (
          <span className="rail-badge tabular" aria-hidden="true">
            {badge.count}
          </span>
        )}
        {live && <span className="rail-live" data-paused={live.paused} aria-hidden="true" />}
      </span>
      <span className="rail-label">{label}</span>
    </button>
  );
}

/**
 * Persistent left navigation: the destinations in the order of the user's
 * journey (clone a voice, then generate), then the models, the assistant and
 * what is on disk, and audio settings at the bottom.
 */
export function Rail({
  current,
  pendingRequests,
  handsFree,
  onNavigate,
  onAudioSettings,
}: {
  current: Destination;
  /** Clone requests from agents waiting for an answer. */
  pendingRequests: number;
  /** Hands-free conversation: shown on the Assistant entry while not off. */
  handsFree: HandsFreeStatus;
  onNavigate: (d: Destination) => void;
  onAudioSettings: () => void;
}) {
  return (
    <nav className="rail" aria-label={t.label}>
      <div className="rail-brand">
        <span className="brand-mark" aria-hidden="true">
          <Icon name="mic" size={16} />
        </span>
        <span className="rail-label">{strings.app.name}</span>
      </div>
      <ul className="rail-list">
        {ITEMS.map((item) => (
          <li key={item.id}>
            <RailButton
              icon={item.icon}
              label={item.label}
              current={current === item.id}
              badge={
                item.id === 'assistant' && pendingRequests > 0
                  ? {count: pendingRequests, label: t.pendingRequests(pendingRequests)}
                  : undefined
              }
              live={
                item.id === 'assistant' && handsFree.state !== 'off' && handsFree.state !== 'starting'
                  ? {
                      // Asleep, the microphone is still open: the dot says so.
                      paused: handsFree.state === 'paused',
                      label:
                        handsFree.state === 'paused'
                          ? t.handsFreePaused
                          : handsFree.asleep
                            ? strings.settingsUi.railAsleep
                            : t.handsFreeOn,
                    }
                  : undefined
              }
              onClick={() => onNavigate(item.id)}
            />
          </li>
        ))}
      </ul>
      <span className="spacer" />
      <RailButton icon="settings" label={strings.uiLanguage.settingsTitle} onClick={onAudioSettings} />
    </nav>
  );
}
