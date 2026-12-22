import { API_LIMITS, useApiClient } from '@broccoli/web-sdk/api';
import type { Contest } from '@broccoli/web-sdk/contest';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { useAnnounceChange } from '@broccoli/web-sdk/live';
import { Button, Input, toast, useConfirmDialog } from '@broccoli/web-sdk/ui';
import { useQueryClient } from '@tanstack/react-query';
import { Pause, Play } from 'lucide-react';
import { useRef } from 'react';

import { contestQueryKey } from '@/features/contest/hooks/use-contest-info';

/**
 * Pause or resume a running contest: one button that says which, behind a
 * confirmation. Shown only while the contest runs.
 */
export function ContestPauseControl({ contest }: { contest: Contest }) {
  const { t } = useTranslation();
  const apiClient = useApiClient();
  const queryClient = useQueryClient();
  const announceChange = useAnnounceChange();
  const [confirm, confirmDialog] = useConfirmDialog();
  const reason = useRef<HTMLInputElement>(null);

  if (contest.phase !== 'running') return null;
  const paused = !!contest.timeline.paused_since;

  const done = (next: Contest) => {
    queryClient.setQueryData(contestQueryKey(contest.id), next);
    void announceChange('contests', { contest: contest.id });
  };

  const ask = () =>
    paused
      ? confirm({
          title: t('contest.resume.confirm'),
          confirmLabel: t('contest.resume.action'),
          onConfirm: async () => {
            const { data, error } = await apiClient.POST(
              '/contests/{id}/resume',
              { params: { path: { id: contest.id } } },
            );
            if (error) throw error;
            done(data);
            toast.success(t('contest.resume.done'));
          },
        })
      : confirm({
          title: t('contest.pause.confirm'),
          description: (
            <Input
              ref={reason}
              aria-label={t('contest.pause.reason')}
              placeholder={t('contest.pause.reason')}
              maxLength={API_LIMITS.pauseReasonMaxChars}
              className="mt-2"
            />
          ),
          confirmLabel: t('contest.pause.action'),
          destructive: true,
          onConfirm: async () => {
            const { data, error } = await apiClient.POST(
              '/contests/{id}/pause',
              {
                params: { path: { id: contest.id } },
                body: { reason: reason.current?.value ?? '' },
              },
            );
            if (error) throw error;
            done(data);
            toast.success(t('contest.pause.done'));
          },
        });

  return (
    <>
      <Button
        variant={paused ? 'default' : 'ghost'}
        size="sm"
        className="w-full justify-start gap-2 h-8 text-xs"
        onClick={ask}
      >
        {paused ? (
          <Play className="h-3.5 w-3.5" />
        ) : (
          <Pause className="h-3.5 w-3.5" />
        )}
        {paused ? t('contest.resume.action') : t('contest.pause.action')}
      </Button>
      {confirmDialog}
    </>
  );
}
