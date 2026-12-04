import type {ReactNode} from 'react';
import {Spinner} from './Icon';
import {Modal} from './Modal';
import {Notice} from './Notice';
import {strings} from '../i18n';

/**
 * A yes/no question. The safe choice is focused first, so Enter or Escape
 * never confirms by accident.
 */
export function ConfirmModal({
  title,
  children,
  confirmLabel,
  cancelLabel = strings.common.cancel,
  danger = false,
  working = false,
  error = null,
  onConfirm,
  onCancel,
}: {
  title: string;
  children: ReactNode;
  confirmLabel: string;
  cancelLabel?: string;
  danger?: boolean;
  working?: boolean;
  error?: string | null;
  onConfirm: () => void;
  onCancel: () => void;
}) {
  return (
    <Modal
      title={title}
      onClose={() => {
        if (!working) onCancel();
      }}
      actions={
        <>
          <button
            type="button"
            className="button"
            onClick={onCancel}
            disabled={working}
            autoFocus>
            {cancelLabel}
          </button>
          <button
            type="button"
            className={danger ? 'button button-danger' : 'button button-primary'}
            onClick={onConfirm}
            disabled={working}>
            {working && <Spinner size={16} />}
            {confirmLabel}
          </button>
        </>
      }>
      <p>{children}</p>
      {error && (
        <Notice tone="error" title={strings.common.errorTitle}>
          {error}
        </Notice>
      )}
    </Modal>
  );
}
