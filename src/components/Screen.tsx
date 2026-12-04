import type {ReactNode} from 'react';

/**
 * Common page frame: heading, lead paragraph, content, and an action bar that
 * stays at the bottom of the window. Secondary actions go first, the primary
 * action last (right-aligned).
 */
export function Screen({
  kicker,
  title,
  lead,
  children,
  actions,
}: {
  /** Short line above the title, such as the step of a flow. */
  kicker?: string;
  title: string;
  lead?: ReactNode;
  children?: ReactNode;
  actions?: ReactNode;
}) {
  return (
    <div className="screen">
      <div className="screen-body">
        {kicker && <p className="kicker">{kicker}</p>}
        <h1>{title}</h1>
        {lead && <p className="lead">{lead}</p>}
        {children}
      </div>
      {actions && (
        <div className="actions">
          <div className="actions-inner">{actions}</div>
        </div>
      )}
    </div>
  );
}
