import { useFormat, useTranslation } from '@broccoli/web-sdk/i18n';
import { getVerdictBadge } from '@broccoli/web-sdk/submission';
import {
  Badge,
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
  QueryView,
} from '@broccoli/web-sdk/ui';
import { cn, getUserDisplayName } from '@broccoli/web-sdk/utils';
import { useQuery } from '@tanstack/react-query';
import { Link } from 'react-router';

import { useIcpcApi } from './hooks/useIcpcApi';
import type { Attempt, StandingsEntry } from './types';

/** A team's members, one per line, or a note that none are listed. */
function MemberList({ members }: { members: readonly string[] | undefined }) {
  const { t } = useTranslation();
  if (!members || members.length === 0) {
    return (
      <p className="text-sm text-muted-foreground">
        {t('icpc.team.noMembers')}
      </p>
    );
  }
  return (
    <ul className="flex flex-wrap gap-1.5">
      {members.map((name, i) => (
        <li
          // Two members may share a name.
          key={`${i}-${name}`}
          className="rounded-md border border-border bg-muted/50 px-2 py-0.5 text-sm"
        >
          {name}
        </li>
      ))}
    </ul>
  );
}

function Stat({ label, value }: { label: string; value: string | number }) {
  return (
    <div className="flex flex-col items-center rounded-md border border-border px-3 py-2">
      <span className="font-mono text-lg font-semibold tabular-nums">
        {value}
      </span>
      <span className="text-xs text-muted-foreground">{label}</span>
    </div>
  );
}

/**
 * A team as a board row knows it: its name, its account, its school, the
 * people it stands for, and its place. Opened from the team's name on the board.
 */
export function TeamDialog({
  entry,
  onClose,
}: {
  entry: StandingsEntry | null;
  onClose: () => void;
}) {
  const { t } = useTranslation();
  return (
    <Dialog open={entry !== null} onOpenChange={(open) => !open && onClose()}>
      <DialogContent className="sm:max-w-md">
        {entry && (
          <>
            <DialogHeader>
              <DialogTitle className="break-words">
                {getUserDisplayName(entry)}
              </DialogTitle>
              <DialogDescription className="break-words">
                <span className="font-mono">{entry.username}</span>
                {entry.organization && ` · ${entry.organization}`}
              </DialogDescription>
            </DialogHeader>
            <section className="space-y-2">
              <h3 className="text-sm font-medium">{t('icpc.team.members')}</h3>
              <MemberList members={entry.members} />
            </section>
            {entry.disqualified && (
              <p
                role="status"
                className="rounded-md border border-destructive/40 bg-destructive/10 px-3 py-2 text-sm text-foreground"
              >
                {entry.disqualified_reason
                  ? t('icpc.scoreboard.disqualified.withReason', {
                      reason: entry.disqualified_reason,
                    })
                  : t('icpc.scoreboard.disqualified.label')}
              </p>
            )}
            <div className="grid grid-cols-3 gap-2">
              <Stat
                label={t('icpc.team.rank')}
                value={
                  entry.disqualified
                    ? t('icpc.scoreboard.disqualified.short')
                    : (entry.rank ?? '—')
                }
              />
              <Stat label={t('icpc.team.solved')} value={entry.solved} />
              <Stat label={t('icpc.team.penalty')} value={entry.penalty} />
            </div>
          </>
        )}
      </DialogContent>
    </Dialog>
  );
}

/** The cell a board opens the tries of: a team and a problem's label. */
export interface OpenCell {
  entry: StandingsEntry;
  label: string;
}

function AttemptRow({
  attempt,
  contestId,
}: {
  attempt: Attempt;
  contestId: number;
}) {
  const i18n = useTranslation();
  const { t } = i18n;
  const badge =
    attempt.result === 'pending' || !attempt.verdict
      ? { label: t('icpc.attempts.pending'), variant: 'outline' as const }
      : getVerdictBadge(
          {
            status:
              attempt.verdict === 'CompileError'
                ? 'CompilationError'
                : attempt.verdict === 'SystemError'
                  ? 'SystemError'
                  : 'Judged',
            verdict: attempt.verdict,
          },
          i18n,
        );
  return (
    <li className="flex items-center gap-3 py-1.5">
      <span className="min-w-14 shrink-0 whitespace-nowrap text-right font-mono text-sm tabular-nums text-muted-foreground">
        {t('icpc.attempts.minute', { minute: attempt.minute })}
      </span>
      <Badge
        variant={badge.variant}
        className={cn(
          attempt.result === 'pending' &&
            'border-amber-500/50 text-amber-800 dark:text-amber-400',
        )}
      >
        {badge.label}
      </Badge>
      {attempt.result !== 'pending' && !attempt.counts && (
        <span className="text-xs text-muted-foreground">
          {t('icpc.attempts.notCounted')}
        </span>
      )}
      {attempt.submission_id != null && (
        <Link
          to={`/contests/${contestId}/submissions/${attempt.submission_id}`}
          className="ml-auto font-mono text-xs text-primary hover:underline"
          aria-label={t('icpc.attempts.openSubmission', {
            id: attempt.submission_id,
          })}
        >
          #{attempt.submission_id}
        </Link>
      )}
    </li>
  );
}

/**
 * Every try one team made on one problem, as this viewer's board shows them:
 * on a frozen board a try made in the freeze stays pending. Opened from a
 * cell, for organizers and the external ranklist only (`tries_shown`).
 */
export function AttemptsDialog({
  contestId,
  cell,
  onClose,
}: {
  contestId: number;
  cell: OpenCell | null;
  onClose: () => void;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  const api = useIcpcApi();
  const query = useQuery({
    queryKey: ['icpc-attempts', contestId, cell?.entry.user_id, cell?.label],
    enabled: cell !== null,
    queryFn: () => api.getAttempts(contestId, cell!.entry.user_id, cell!.label),
  });
  return (
    <Dialog open={cell !== null} onOpenChange={(open) => !open && onClose()}>
      <DialogContent className="sm:max-w-md">
        {cell && (
          <>
            <DialogHeader>
              <DialogTitle className="break-words">
                {t('icpc.attempts.title', {
                  team: getUserDisplayName(cell.entry),
                  label: cell.label,
                })}
              </DialogTitle>
              {cell.entry.members && cell.entry.members.length > 0 && (
                <DialogDescription>
                  {format.list(cell.entry.members)}
                </DialogDescription>
              )}
            </DialogHeader>
            <QueryView
              query={query}
              loading={
                <p className="py-4 text-center text-sm text-muted-foreground">
                  {t('icpc.attempts.loading')}
                </p>
              }
              failure={t('icpc.attempts.loadError')}
            >
              {(data) => (
                <div className="space-y-2">
                  {data.frozen && (
                    <p className="text-sm text-muted-foreground">
                      {t('icpc.attempts.frozenHint')}
                    </p>
                  )}
                  {data.attempts.length === 0 ? (
                    <p className="py-4 text-center text-sm text-muted-foreground">
                      {t('icpc.attempts.empty')}
                    </p>
                  ) : (
                    <ol
                      className="max-h-[60vh] divide-y divide-border overflow-y-auto"
                      aria-label={t('icpc.attempts.list')}
                    >
                      {data.attempts.map((attempt, i) => (
                        <AttemptRow
                          // Tries without a submission id are told apart by order.
                          key={attempt.submission_id ?? i}
                          attempt={attempt}
                          contestId={contestId}
                        />
                      ))}
                    </ol>
                  )}
                </div>
              )}
            </QueryView>
          </>
        )}
      </DialogContent>
    </Dialog>
  );
}
