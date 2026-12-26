import { useTranslation } from '@broccoli/web-sdk/i18n';
import {
  Button,
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@broccoli/web-sdk/ui';
import {
  type ReactNode,
  useCallback,
  useEffect,
  useRef,
  useState,
} from 'react';
import { useBlocker } from 'react-router';

/** Asks whether to leave something behind that would be lost. */
function LeaveDialog({
  open,
  title,
  description,
  stay,
  onStay,
  onLeave,
}: {
  open: boolean;
  title?: string;
  description: string;
  /** The label of staying, "Keep editing" by default. */
  stay?: string;
  onStay: () => void;
  onLeave: () => void;
}) {
  const { t } = useTranslation();
  return (
    <Dialog open={open} onOpenChange={(next) => !next && onStay()}>
      <DialogContent className="max-w-md" fullScreenOnPhone={false}>
        <DialogHeader>
          <DialogTitle>{title ?? t('admin.editor.unsaved.title')}</DialogTitle>
          <DialogDescription>{description}</DialogDescription>
        </DialogHeader>
        <DialogFooter>
          <Button variant="outline" onClick={onStay}>
            {stay ?? t('admin.editor.unsaved.stay')}
          </Button>
          <Button variant="destructive" onClick={onLeave}>
            {t('admin.editor.unsaved.leave')}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

/**
 * Asks before the page or the tab is left while `atRisk` answers true. It is
 * asked at the moment of leaving, so what a handler just finished counts.
 * Returns the dialog, which the caller renders once. The router keeps one
 * blocker at a time: a page uses this once.
 */
export function useLeavePagePrompt(
  atRisk: () => boolean,
  text: { title?: string; description: string; stay?: string },
): ReactNode {
  const latest = useRef(atRisk);
  useEffect(() => {
    latest.current = atRisk;
  });
  const blocker = useBlocker(
    ({ currentLocation, nextLocation }) =>
      latest.current() &&
      (currentLocation.pathname !== nextLocation.pathname ||
        currentLocation.search !== nextLocation.search),
  );
  useEffect(() => {
    const warn = (event: BeforeUnloadEvent) => {
      if (latest.current()) event.preventDefault();
    };
    window.addEventListener('beforeunload', warn);
    return () => window.removeEventListener('beforeunload', warn);
  }, []);
  return (
    <LeaveDialog
      open={blocker.state === 'blocked'}
      {...text}
      onStay={() => blocker.reset?.()}
      onLeave={() => blocker.proceed?.()}
    />
  );
}

/**
 * Guards a form in a dialog or behind a tab: the form says whether it holds
 * unsaved edits (`setUnsaved`), and what would drop them goes through
 * `leave(action)`, which runs `action` at once when nothing is unsaved and
 * asks first otherwise. The caller renders `prompt` once.
 */
export function useUnsavedGuard() {
  const { t } = useTranslation();
  const unsaved = useRef(false);
  const [asking, setAsking] = useState<{ action: () => void } | null>(null);

  const setUnsaved = useCallback((value: boolean) => {
    unsaved.current = value;
  }, []);
  const leave = useCallback((action: () => void) => {
    if (unsaved.current) setAsking({ action });
    else action();
  }, []);

  const prompt = (
    <LeaveDialog
      open={asking !== null}
      description={t('admin.editor.unsaved.changes')}
      onStay={() => setAsking(null)}
      onLeave={() => {
        unsaved.current = false;
        setAsking(null);
        asking?.action();
      }}
    />
  );
  return { setUnsaved, leave, prompt };
}
