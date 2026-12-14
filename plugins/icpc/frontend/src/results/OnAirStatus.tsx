import { useTranslation } from '@broccoli/web-sdk/i18n';
import { cn } from '@broccoli/web-sdk/utils';

import { appliedOn, type OnAir } from './on-air';

/**
 * How the stream stands with the presenter's presses: in step, catching
 * up, or held by another presenter, with the way to take it over. `quiet`
 * shows nothing while all is well, for a screen the audience sees.
 */
export function OnAirStatus({
  onAir,
  steps,
  quiet = false,
  onTakeOver,
}: {
  onAir: OnAir;
  steps: number;
  quiet?: boolean;
  onTakeOver: () => void;
}) {
  const { t } = useTranslation();
  const fine = onAir.kind === 'synced' || onAir.kind === 'sending';
  if (quiet && fine) return null;
  const landed =
    onAir.kind === 'taken' || onAir.landed === null
      ? null
      : appliedOn(onAir.landed, steps);
  const text =
    onAir.kind === 'taken'
      ? t('icpc.results.onAir.taken')
      : onAir.kind === 'retrying'
        ? landed === null
          ? t('icpc.results.onAir.retryingNone')
          : t('icpc.results.onAir.retrying', { step: landed, total: steps })
        : t('icpc.results.onAir.synced');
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
          fine ? 'bg-emerald-400' : 'bg-amber-400',
        )}
        aria-hidden="true"
      />
      <span>{text}</span>
      {onAir.kind === 'taken' && (
        <button
          type="button"
          onClick={onTakeOver}
          className="rounded-md px-2.5 py-1 text-sm font-medium text-sky-300 hover:bg-white/10"
        >
          {t('icpc.results.onAir.takeOver')}
        </button>
      )}
    </div>
  );
}
