import type {ReactNode} from 'react';
import {Icon} from './Icon';

type Tone = 'error' | 'warning' | 'info' | 'success';

/** Inline message. Errors and warnings are announced to screen readers. */
export function Notice({
  tone,
  title,
  children,
  action,
}: {
  tone: Tone;
  title?: string;
  children?: ReactNode;
  action?: ReactNode;
}) {
  const urgent = tone === 'error' || tone === 'warning';
  return (
    <div className={`notice notice-${tone}`} role={urgent ? 'alert' : 'status'}>
      <span className="notice-icon">
        <Icon name={tone === 'success' ? 'check' : 'alert'} size={16} />
      </span>
      <div className="notice-body">
        {title && <strong>{title}</strong>}
        {children && <div>{children}</div>}
      </div>
      {action && <div className="notice-action">{action}</div>}
    </div>
  );
}
