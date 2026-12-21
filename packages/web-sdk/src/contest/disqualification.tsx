import { type FormEvent, useId, useState } from 'react';

import { API_LIMITS } from '@/api/limits';
import { useErrorMessage } from '@/api/use-error-message';
import {
  type ParticipantDisqualification,
  useCanDisqualify,
  useParticipantDisqualification,
  useSetDisqualification,
} from '@/contest/use-disqualification';
import { formatDateTime, useTranslation } from '@/i18n';
import { Badge } from '@/ui/badge';
import { Button } from '@/ui/button';
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/ui/dialog';
import { Label } from '@/ui/label';
import { Textarea } from '@/ui/textarea';

/**
 * A "DQ" badge for a disqualified contestant, with why, when and by whom in
 * its tooltip.
 */
export function DisqualifiedBadge({
  disqualification,
  className,
}: {
  disqualification: ParticipantDisqualification;
  className?: string;
}) {
  const { t, locale } = useTranslation();
  const detail = t('contest.disqualification.detail', {
    reason: disqualification.reason,
    when: formatDateTime(disqualification.disqualified_at, locale),
    by:
      disqualification.disqualified_by ??
      t('contest.disqualification.unknownActor'),
  });
  return (
    <Badge variant="destructive" className={className} title={detail}>
      <span aria-hidden>{t('contest.disqualification.short')}</span>
      <span className="sr-only">{detail}</span>
    </Badge>
  );
}

/**
 * The organizer's control for one contestant: "Disqualify" while they are
 * not, the badge and "Reinstate" while they are. Each asks for a reason,
 * which the host logs with who made the change and when. Renders nothing for
 * a viewer without `contest:manage`.
 *
 * Any page can place it: the host's contestant review page does, and so can
 * a plugin's page about a contestant.
 */
export function DisqualifyButton({
  contestId,
  userId,
  name,
  size = 'sm',
  defaultReason = '',
}: {
  contestId: number;
  userId: number;
  /** The contestant's name, as the dialog asks about them. */
  name: string;
  size?: 'sm' | 'default';
  /** A reason to start the dialog with, such as what the page found. */
  defaultReason?: string;
}) {
  const { t } = useTranslation();
  const allowed = useCanDisqualify();
  const status = useParticipantDisqualification(contestId, userId);
  const [open, setOpen] = useState(false);
  if (!allowed || !status.data) return null;
  const current = status.data.disqualification ?? null;
  return (
    <span className="inline-flex items-center gap-2">
      {current && <DisqualifiedBadge disqualification={current} />}
      <Button
        type="button"
        variant={current ? 'outline' : 'destructive'}
        size={size}
        onClick={() => setOpen(true)}
      >
        {current
          ? t('contest.disqualification.reinstate')
          : t('contest.disqualification.disqualify')}
      </Button>
      <DisqualifyDialog
        // A new dialog each time it opens, with the reason it starts with.
        key={String(open)}
        open={open}
        onOpenChange={setOpen}
        contestId={contestId}
        userId={userId}
        name={name}
        current={current}
        defaultReason={current ? '' : defaultReason}
      />
    </span>
  );
}

function DisqualifyDialog({
  open,
  onOpenChange,
  contestId,
  userId,
  name,
  current,
  defaultReason,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  contestId: number;
  userId: number;
  name: string;
  current: ParticipantDisqualification | null;
  defaultReason: string;
}) {
  const { t, locale } = useTranslation();
  const errorMessage = useErrorMessage();
  const reasonId = useId();
  const [reason, setReason] = useState(defaultReason);
  const change = useSetDisqualification(contestId);
  const disqualify = current === null;
  const trimmed = reason.trim();

  const onSubmit = (event: FormEvent) => {
    event.preventDefault();
    if (!trimmed) return;
    change.mutate(
      { userIds: [userId], disqualified: disqualify, reason: trimmed },
      { onSuccess: () => onOpenChange(false) },
    );
  };

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="sm:max-w-md">
        <form onSubmit={onSubmit} className="space-y-4">
          <DialogHeader>
            <DialogTitle>
              {disqualify
                ? t('contest.disqualification.disqualifyTitle', { name })
                : t('contest.disqualification.reinstateTitle', { name })}
            </DialogTitle>
            <DialogDescription>
              {disqualify
                ? t('contest.disqualification.disqualifyHelp')
                : t('contest.disqualification.reinstateHelp', {
                    reason: current.reason,
                    when: formatDateTime(current.disqualified_at, locale),
                    by:
                      current.disqualified_by ??
                      t('contest.disqualification.unknownActor'),
                  })}
            </DialogDescription>
          </DialogHeader>
          <div className="space-y-2">
            <Label htmlFor={reasonId}>
              {t('contest.disqualification.reason')}
            </Label>
            <Textarea
              id={reasonId}
              value={reason}
              onChange={(e) => setReason(e.target.value)}
              maxLength={API_LIMITS.disqualificationReasonMaxChars}
              rows={3}
              required
              autoFocus
            />
          </div>
          {change.isError && (
            <p role="alert" className="text-sm text-destructive">
              {errorMessage(change.error, t('contest.disqualification.failed'))}
            </p>
          )}
          <DialogFooter>
            <Button
              type="button"
              variant="outline"
              onClick={() => onOpenChange(false)}
            >
              {t('common.cancel')}
            </Button>
            <Button
              type="submit"
              variant={disqualify ? 'destructive' : 'default'}
              disabled={!trimmed || change.isPending}
            >
              {disqualify
                ? t('contest.disqualification.disqualify')
                : t('contest.disqualification.reinstate')}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}
