import { useTranslation } from '@broccoli/web-sdk/i18n';
import { useConfirmDialog } from '@broccoli/web-sdk/ui';
import { useCallback, useRef } from 'react';

/**
 * Guards a form in a dialog or behind a tab: the form says whether it holds
 * unsaved edits (`setUnsaved`), and what would drop them goes through
 * `leave(action)`, which runs `action` at once when nothing is unsaved and
 * asks first otherwise. The caller renders `prompt` once. A page's own form
 * uses `useLeaveGuard`.
 */
export function useUnsavedGuard() {
  const { t } = useTranslation();
  const unsaved = useRef(false);
  const [confirm, prompt] = useConfirmDialog();

  const setUnsaved = useCallback((value: boolean) => {
    unsaved.current = value;
  }, []);
  const leave = (action: () => void) => {
    if (!unsaved.current) {
      action();
      return;
    }
    confirm({
      title: t('admin.editor.unsaved.title'),
      description: t('admin.editor.unsaved.changes'),
      confirmLabel: t('admin.editor.unsaved.leave'),
      destructive: true,
      onConfirm: () => {
        unsaved.current = false;
        action();
      },
    });
  };
  return { setUnsaved, leave, prompt };
}
