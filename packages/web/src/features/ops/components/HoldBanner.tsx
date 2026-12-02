import { errorKind, useApiClient } from '@broccoli/web-sdk/api';
import { useAuth } from '@broccoli/web-sdk/auth';
import { useFormat, useTranslation } from '@broccoli/web-sdk/i18n';
import { SUBMISSION_REJUDGE } from '@broccoli/web-sdk/permissions';
import { Button, useConfirmDialog } from '@broccoli/web-sdk/ui';
import { useQueryClient } from '@tanstack/react-query';
import { PauseCircle } from 'lucide-react';
import { useState } from 'react';
import { Link } from 'react-router';
import { toast } from 'sonner';

import { systemOverviewKey } from '@/features/system/hooks/useSystemOverview';
import type { JudgingHold } from '@/features/system/types';

/** Holds shown before the rest fold away, so a page under many holds still
 * shows its own content. */
const FOLDED = 2;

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
  const queryClient = useQueryClient();
  const [confirm, confirmDialog] = useConfirmDialog();
  const canRelease = !!user?.permissions.includes(SUBMISSION_REJUDGE);

  const [expanded, setExpanded] = useState(false);
  if (holds.length === 0) return null;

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
        await queryClient.invalidateQueries({ queryKey: systemOverviewKey });
        toast.success(t('ops.hold.released'));
      },
    });

  return (
    <div
      className="flex flex-col gap-2"
      role="region"
      aria-label={t('ops.hold.held')}
    >
      {confirmDialog}
      {(expanded ? holds : holds.slice(0, FOLDED)).map((hold) => (
        <div
          key={hold.id}
          role="status"
          className="flex flex-wrap items-center gap-x-4 gap-y-2 rounded-lg border border-amber-500/50 bg-amber-50 px-4 py-3 text-amber-950 dark:bg-amber-950/40 dark:text-amber-100"
        >
          <PauseCircle
            className="h-5 w-5 shrink-0 text-amber-600 dark:text-amber-400"
            aria-hidden
          />
          <div className="min-w-0 flex-1">
            <p className="font-semibold">
              {hold.problem_id == null
                ? t('ops.hold.banner.everything')
                : t('ops.hold.banner.problem', {
                    problem: hold.problem_title ?? `#${hold.problem_id}`,
                  })}
            </p>
            <p className="mt-0.5 text-sm break-words">{hold.reason}</p>
            <p className="mt-0.5 text-xs opacity-80">
              {t('ops.hold.banner.meta', {
                who: hold.held_by ?? t('ops.hold.banner.someone'),
                time: format.relative(hold.held_at),
                count: hold.waiting,
              })}
            </p>
          </div>
          <div className="flex w-full shrink-0 gap-2 pl-9 sm:w-auto sm:pl-0">
            {showOpsLink && (
              <Button variant="ghost" size="sm" asChild>
                <Link to="/admin/system">{t('ops.hold.openOps')}</Link>
              </Button>
            )}
            {canRelease && (
              <Button size="sm" onClick={() => release(hold)}>
                {t('ops.hold.release')}
              </Button>
            )}
          </div>
        </div>
      ))}
      {holds.length > FOLDED && (
        <Button
          variant="ghost"
          size="sm"
          className="self-start text-amber-800 dark:text-amber-300"
          aria-expanded={expanded}
          onClick={() => setExpanded(!expanded)}
        >
          {expanded
            ? t('ops.hold.banner.fewer')
            : t('ops.hold.banner.more', { count: holds.length - FOLDED })}
        </Button>
      )}
    </div>
  );
}
