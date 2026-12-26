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
import { cn } from '@broccoli/web-sdk/utils';

import { appliedOn, type OnAir } from './on-air';
import type { OnAirControls } from './useOnAir';

/**
 * How the stream stands with the presenter's presses: off it, in step,
 * catching up, or held by another presenter, with the control that changes
 * it. `quiet` shows nothing while all is well, for a screen the audience
 * sees.
 */
export function OnAirStatus({
  controls,
  steps,
  quiet = false,
}: {
  controls: OnAirControls;
  steps: number;
  quiet?: boolean;
}) {
  const { t } = useTranslation();
  const { onAir } = controls;
  const fine = onAir.kind === 'synced' || onAir.kind === 'sending';
  const off = onAir.kind === 'off' || onAir.kind === 'leaving';
  if (quiet && (fine || off)) return null;
  const landed = landedStep(onAir, steps);
  const text =
    onAir.kind === 'off'
      ? t('icpc.results.onAir.off')
      : onAir.kind === 'leaving'
        ? t('icpc.results.onAir.leaving')
        : onAir.kind === 'taken'
          ? t('icpc.results.onAir.taken')
          : onAir.kind === 'retrying'
            ? landed === null
              ? t('icpc.results.onAir.retryingNone')
              : t('icpc.results.onAir.retrying', { step: landed, total: steps })
            : onAir.kind === 'sending'
              ? t('icpc.results.onAir.sending')
              : t('icpc.results.onAir.synced');
  // On a screen the audience sees, only taking over is offered: the rest
  // is the setup's and the presenter view's.
  const action =
    onAir.kind === 'taken'
      ? { label: t('icpc.results.onAir.takeOver'), run: controls.takeOver }
      : quiet || onAir.kind === 'leaving'
        ? null
        : onAir.kind === 'off'
          ? { label: t('icpc.results.onAir.goOn'), run: controls.goOnAir }
          : { label: t('icpc.results.onAir.goOff'), run: controls.goOffAir };
  return (
    <div
      className={cn(
        'flex items-center gap-2 text-sm',
        quiet && 'rounded-md bg-zinc-900/90 px-3 py-1.5 ring-1 ring-white/15',
      )}
      role="status"
      aria-live="polite"
      data-on-air={onAir.kind}
    >
      <span
        className={cn(
          'h-2 w-2 shrink-0 rounded-full',
          off ? 'bg-zinc-500' : fine ? 'bg-red-500' : 'bg-amber-400',
        )}
        aria-hidden="true"
      />
      <span>{text}</span>
      {action && (
        // Each action is a control of its own: the focus a click leaves on
        // "Go on air" must not put the presenter's next Space on "Off air".
        <button
          key={action.label}
          type="button"
          onClick={action.run}
          className="rounded-md px-2.5 py-1 text-sm font-medium text-sky-300 hover:bg-white/10"
        >
          {action.label}
        </button>
      )}
    </div>
  );
}

function landedStep(onAir: OnAir, steps: number): number | null {
  if (onAir.kind !== 'retrying' || onAir.landed === null) return null;
  return appliedOn(onAir.landed, steps);
}

/**
 * Asks before going on air past where a ceremony opens: the stream would
 * show every step up to the one shown at once. Going back to the opening
 * is the first choice.
 */
export function GoOnAirDialog({
  open,
  shown,
  total,
  onClose,
  onHere,
  onOpening,
}: {
  open: boolean;
  /** Steps applied at the spot shown now. */
  shown: number;
  total: number;
  onClose: () => void;
  onHere: () => void;
  onOpening: () => void;
}) {
  const { t } = useTranslation();
  return (
    <Dialog open={open} onOpenChange={(next) => !next && onClose()}>
      <DialogContent className="max-w-md" fullScreenOnPhone={false}>
        <DialogHeader>
          <DialogTitle>{t('icpc.results.onAir.confirmTitle')}</DialogTitle>
          <DialogDescription>
            {t('icpc.results.onAir.confirmDetail', { step: shown, total })}
          </DialogDescription>
        </DialogHeader>
        <DialogFooter>
          <Button variant="outline" onClick={onClose}>
            {t('common.cancel')}
          </Button>
          <Button variant="outline" onClick={onHere}>
            {t('icpc.results.onAir.confirmHere', { step: shown })}
          </Button>
          <Button onClick={onOpening} autoFocus>
            {t('icpc.results.onAir.confirmOpening')}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
