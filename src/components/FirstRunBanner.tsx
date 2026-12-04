import {useEffect, useState} from 'react';
import {getLaunchMode, type LaunchMode} from '../lib/api';
import {strings} from '../i18n';
import {Icon} from './Icon';

/**
 * `--first-run`: a permanent line saying the app runs on test data, so the
 * simulated installation is never taken for the real one.
 */
export function FirstRunBanner() {
  const [mode, setMode] = useState<LaunchMode | null>(null);
  useEffect(() => {
    let current = true;
    getLaunchMode()
      .then((m) => {
        if (current) setMode(m);
      })
      .catch((e) => console.error('getLaunchMode failed', e));
    return () => {
      current = false;
    };
  }, []);
  if (!mode?.firstRun) return null;
  return (
    <div className="first-run-banner" role="status" title={mode.dataDir ?? undefined}>
      <Icon name="alert" size={14} />
      <strong>{strings.app.firstRunBanner}</strong>
      <span className="muted">{strings.app.firstRunHint}</span>
    </div>
  );
}
