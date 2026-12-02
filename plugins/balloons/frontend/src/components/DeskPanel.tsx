import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Button, EmptyState, useConfirmDialog } from '@broccoli/web-sdk/ui';
import { cn } from '@broccoli/web-sdk/utils';
import { Check, Inbox, RotateCcw, Undo2 } from 'lucide-react';

import { itemOf } from '../lib/board';
import type { Balloon, Board, Item, Move, Problem } from '../types';
import { BalloonDot } from './BalloonChip';
import { Capped } from './ShowMore';
import { minutesSince } from './TeamCard';

/** Minutes a runner may hold a balloon before the desk is told. */
const STALE_CLAIM_MINUTES = 10;
/** One runner's balloons shown before "Show more". */
const RUNNER_STEP = 5;
/** Recent deliveries shown before "Show more". */
const DELIVERED_STEP = 10;

interface Props {
  board: Board;
  problems: Map<number, Problem>;
  now: number;
  busy: boolean;
  move: (
    kind: Move,
    items: Item[],
    options?: { force?: boolean },
  ) => Promise<void>;
}

/**
 * The balloon desk's view: who is out with which balloons and for how long,
 * and what was just handed over, so a stuck claim or a wrong tap is fixed
 * from here.
 */
export function DeskPanel({ board, problems, now, busy, move }: Props) {
  const { t } = useTranslation();
  const [confirm, confirmDialog] = useConfirmDialog();

  const out = board.active.filter((b) => b.state === 'claimed');
  const runners = new Map<string, { name: string; balloons: Balloon[] }>();
  for (const balloon of out) {
    const key = String(balloon.runner_id ?? '');
    const entry = runners.get(key) ?? {
      name: balloon.runner_name ?? '',
      balloons: [],
    };
    entry.balloons.push(balloon);
    runners.set(key, entry);
  }
  const groups = [...runners.entries()]
    .map(([id, entry]) => ({
      id,
      ...entry,
      oldest: Math.min(...entry.balloons.map((b) => b.claimed_at ?? now)),
    }))
    .sort((a, b) => a.oldest - b.oldest);

  const row = (balloon: Balloon, actions: React.ReactNode, meta: string) => {
    const team = board.teams[String(balloon.user_id)];
    const problem = problems.get(balloon.problem_id);
    return (
      <li
        key={`${balloon.user_id}-${balloon.problem_id}`}
        className="flex flex-wrap items-center gap-3 px-3 py-2.5"
      >
        {problem && <BalloonDot problem={problem} />}
        <div className="min-w-0 flex-1">
          <p className="truncate text-sm">
            <span className="font-semibold tabular-nums">
              {team?.seat ?? t('balloons.card.noSeat')}
            </span>
            {team?.room && (
              <span className="ml-1.5 text-muted-foreground">{team.room}</span>
            )}
            <span className="ml-2">{team?.display_name}</span>
          </p>
          <p className="text-xs text-muted-foreground">{meta}</p>
        </div>
        <div className="flex gap-1.5">{actions}</div>
      </li>
    );
  };

  return (
    <div className="flex flex-col gap-6">
      <section aria-labelledby="balloons-out" className="flex flex-col gap-3">
        <h2 id="balloons-out" className="text-sm font-semibold">
          {t('balloons.desk.out', { count: out.length })}
        </h2>
        {groups.length === 0 ? (
          <EmptyState icon={<Inbox className="h-8 w-8" />}>
            {t('balloons.desk.outEmpty')}
          </EmptyState>
        ) : (
          groups.map((group) => {
            const minutes = minutesSince(group.oldest, now);
            const stale = minutes >= STALE_CLAIM_MINUTES;
            const mine = group.id === String(board.me);
            return (
              <div key={group.id} className="rounded-xl border bg-card">
                <div
                  className={cn(
                    'flex items-center justify-between gap-2 border-b px-3 py-2 text-sm',
                    stale && 'bg-amber-50 dark:bg-amber-950/30',
                  )}
                >
                  <span className="font-medium">
                    {mine ? t('balloons.desk.you') : group.name}
                  </span>
                  <span
                    className={cn(
                      'text-xs tabular-nums text-muted-foreground',
                      stale && 'font-medium text-amber-800 dark:text-amber-300',
                    )}
                  >
                    {t(
                      stale ? 'balloons.desk.outLong' : 'balloons.desk.outFor',
                      {
                        minutes: String(minutes),
                      },
                    )}
                  </span>
                </div>
                <Capped items={group.balloons} step={RUNNER_STEP}>
                  {(visible) => (
                    <ul className="divide-y">
                      {visible.map((balloon) =>
                        row(
                          balloon,
                          <>
                            <Button
                              size="sm"
                              variant="ghost"
                              disabled={busy}
                              aria-label={t('balloons.action.putBack')}
                              title={t('balloons.action.putBack')}
                              onClick={() =>
                                mine
                                  ? void move('release', [itemOf(balloon)])
                                  : confirm({
                                      title: t('balloons.desk.putBackTitle', {
                                        runner: group.name,
                                      }),
                                      description: t(
                                        'balloons.desk.putBackDescription',
                                      ),
                                      confirmLabel: t(
                                        'balloons.action.putBack',
                                      ),
                                      onConfirm: () =>
                                        move('release', [itemOf(balloon)]),
                                    })
                              }
                            >
                              <RotateCcw className="h-4 w-4" aria-hidden />
                            </Button>
                            <Button
                              size="sm"
                              variant="ghost"
                              disabled={busy}
                              aria-label={t('balloons.action.markDelivered')}
                              title={t('balloons.action.markDelivered')}
                              onClick={() =>
                                mine
                                  ? void move('deliver', [itemOf(balloon)])
                                  : confirm({
                                      title: t('balloons.desk.deliverTitle', {
                                        runner: group.name,
                                      }),
                                      description: t(
                                        'balloons.desk.deliverDescription',
                                      ),
                                      confirmLabel: t(
                                        'balloons.action.markDelivered',
                                      ),
                                      onConfirm: () =>
                                        move('deliver', [itemOf(balloon)], {
                                          force: true,
                                        }),
                                    })
                              }
                            >
                              <Check className="h-4 w-4" aria-hidden />
                            </Button>
                          </>,
                          t('balloons.desk.takenAgo', {
                            minutes: String(
                              minutesSince(balloon.claimed_at, now),
                            ),
                          }),
                        ),
                      )}
                    </ul>
                  )}
                </Capped>
              </div>
            );
          })
        )}
      </section>

      <section
        aria-labelledby="balloons-delivered"
        className="flex flex-col gap-3"
      >
        <h2 id="balloons-delivered" className="text-sm font-semibold">
          {t('balloons.desk.delivered', {
            count: board.delivered_count,
          })}
        </h2>
        {board.recent_delivered.length === 0 ? (
          <EmptyState icon={<Check className="h-8 w-8" />}>
            {t('balloons.desk.deliveredEmpty')}
          </EmptyState>
        ) : (
          <div className="rounded-xl border bg-card">
            <Capped items={board.recent_delivered} step={DELIVERED_STEP}>
              {(visible) => (
                <ul className="divide-y">
                  {visible.map((balloon) =>
                    row(
                      balloon,
                      <Button
                        size="sm"
                        variant="ghost"
                        disabled={busy}
                        onClick={() =>
                          void move('undeliver', [itemOf(balloon)])
                        }
                      >
                        <Undo2 className="mr-1 h-4 w-4" aria-hidden />
                        {t('balloons.action.undo')}
                      </Button>,
                      t('balloons.desk.deliveredBy', {
                        runner: balloon.runner_name ?? '',
                        minutes: String(
                          minutesSince(balloon.delivered_at, now),
                        ),
                      }),
                    ),
                  )}
                </ul>
              )}
            </Capped>
          </div>
        )}
      </section>
      {confirmDialog}
    </div>
  );
}
