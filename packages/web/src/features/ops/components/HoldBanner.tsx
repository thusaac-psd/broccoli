import { errorKind, useApiClient } from '@broccoli/web-sdk/api';
import { useAuth } from '@broccoli/web-sdk/auth';
import { useFormat, useTranslation } from '@broccoli/web-sdk/i18n';
import { useAnnounceChange } from '@broccoli/web-sdk/live';
import {
  SUBMISSION_REJUDGE,
  SUBMISSION_VIEW_ALL,
  SYSTEM_VIEW,
} from '@broccoli/web-sdk/permissions';
import { Button, useConfirmDialog } from '@broccoli/web-sdk/ui';
import { PauseCircle } from 'lucide-react';
import { Link } from 'react-router';
import { toast } from 'sonner';

import type { JudgingHold } from '@/features/system/types';

import { queueHref } from '../ops-links';

/**
 * The judging holds in force, impossible to miss and to forget: shown on
 * every admin page, each with who placed it, why, since when, what it keeps
 * waiting, and the way to release it.
 */
export function HoldBanners({
  holds,
  showOpsLink,
}: {
  holds: readonly JudgingHold[];
  showOpsLink: boolean;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  const { user } = useAuth();
  const apiClient = useApiClient();
  const announceChange = useAnnounceChange();
  const [confirm, confirmDialog] = useConfirmDialog();
  const canRelease = !!user?.permissions.includes(SUBMISSION_REJUDGE);
  // Both links open the operations page.
  const canSeeOps = !!user?.permissions.includes(SYSTEM_VIEW);
  const canSeeQueue =
    canSeeOps && !!user?.permissions.includes(SUBMISSION_VIEW_ALL);

  if (holds.length === 0) return null;

  const title = (hold: JudgingHold) =>
    hold.problem_id == null
      ? t('ops.hold.banner.everything')
      : t('ops.hold.banner.problem', {
          problem: hold.problem_title ?? `#${hold.problem_id}`,
        });

  const release = (hold: JudgingHold) =>
    confirm({
      title: t('ops.hold.release.title'),
      description: t('ops.hold.release.description', { count: hold.waiting }),
      confirmLabel: t('ops.hold.release'),
      failureMessage: t('ops.hold.release.failed'),
      onConfirm: async () => {
        const { error } = await apiClient.DELETE('/admin/system/holds/{id}', {
          params: { path: { id: hold.id } },
        });
        // Already released by someone else: what they wanted is done.
        if (error && errorKind(error) !== 'notFound') throw error;
        await announceChange('holds');
        toast.success(t('ops.hold.released'));
      },
    });

  return (
    <div
      role="region"
      aria-label={t('ops.hold.held')}
      className="rounded-lg border border-amber-500/50 bg-amber-50 text-amber-950 dark:bg-amber-950/40 dark:text-amber-100"
    >
      {confirmDialog}
      {/* Many holds scroll in place, so a page under them still shows its
          own content. */}
      <ul className="max-h-44 divide-y divide-amber-500/30 overflow-y-auto">
        {holds.map((hold) => (
          <li
            key={hold.id}
            className="flex flex-wrap items-center gap-x-3 gap-y-1.5 px-4 py-2.5"
          >
            <PauseCircle
              className="h-4 w-4 shrink-0 text-amber-600 dark:text-amber-400"
              aria-hidden
            />
            <div className="min-w-0 flex-1">
              <p className="text-sm">
                <span className="font-semibold">{title(hold)}</span>
                <span className="mx-1.5 opacity-50">·</span>
                <span className="break-words">{hold.reason}</span>
              </p>
              <p className="text-xs opacity-80">
                {t('ops.hold.banner.meta', {
                  who: hold.held_by ?? t('ops.hold.banner.someone'),
                  time: format.relative(hold.held_at),
                  count: hold.waiting,
                })}
              </p>
            </div>
            <div className="flex shrink-0 gap-2">
              {canSeeQueue && hold.waiting > 0 && (
                <Button variant="ghost" size="sm" asChild>
                  <Link to={queueHref({ problem: hold.problem_id })}>
                    {t('ops.hold.viewWaiting')}
                  </Link>
                </Button>
              )}
              {showOpsLink &&
                canSeeOps &&
                !(canSeeQueue && hold.waiting > 0) && (
                  <Button variant="ghost" size="sm" asChild>
                    <Link to="/admin/system">{t('ops.hold.openOps')}</Link>
                  </Button>
                )}
              {canRelease && (
                <Button
                  size="sm"
                  aria-label={t('ops.hold.releaseFor', { what: title(hold) })}
                  onClick={() => release(hold)}
                >
                  {t('ops.hold.release')}
                </Button>
              )}
            </div>
          </li>
        ))}
      </ul>
    </div>
  );
}
