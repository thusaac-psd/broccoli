import {
  type IdempotentResult,
  useApiClient,
  useErrorMessage,
} from '@broccoli/web-sdk/api';
import { useAuth, viewerCacheKey } from '@broccoli/web-sdk/auth';
import { unsettledMessageKey, useQueryState } from '@broccoli/web-sdk/hooks';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { useLiveQuery } from '@broccoli/web-sdk/live';
import {
  CONTEST_MANAGE,
  isStaff,
  SUBMISSION_REJUDGE,
} from '@broccoli/web-sdk/permissions';
import { useProblemPresentation } from '@broccoli/web-sdk/problem';
import { getVerdictBadge } from '@broccoli/web-sdk/submission';
import {
  Badge,
  Button,
  QueryErrorState,
  RefreshFailedNotice,
  Sheet,
  SheetContent,
  SheetDescription,
  SheetHeader,
  SheetTitle,
  Skeleton,
  Timestamp,
} from '@broccoli/web-sdk/ui';
import { cn } from '@broccoli/web-sdk/utils';
import { useQueryClient } from '@tanstack/react-query';
import {
  AlertTriangle,
  CheckCircle2,
  Circle,
  ExternalLink,
  Hourglass,
  Play,
  RotateCcw,
  Trophy,
} from 'lucide-react';
import { type ReactNode, useState } from 'react';
import { Link } from 'react-router';

import { useBracketApi } from './hooks/useBracketApi';
import {
  type ProblemInfo,
  useContestProblems,
  usePlayerSubmissions,
} from './hooks/useContestData';
import { problemPath, submissionPath } from './lib/links';
import { playerLabel } from './lib/player';
import { matchNameKey } from './lib/rounds';
import { gameLabel, sideOf } from './lib/stage';
import { adjudicationMessage } from './lib/summary';
import { OrderingPanel } from './OrderingPanel';
import { ConfirmButton, StatusPill, useGameClock, useStartsIn } from './parts';
import type { GameView, MatchView } from './types';

interface MatchSheetProps {
  contestId: number;
  matchId: number | null;
  onClose: () => void;
  container?: HTMLElement | null;
  presentation?: boolean;
}

export function MatchSheet({
  contestId,
  matchId,
  onClose,
  container,
  presentation = false,
}: MatchSheetProps) {
  const { t } = useTranslation();
  return (
    <Sheet open={matchId !== null} onOpenChange={(open) => !open && onClose()}>
      <SheetContent
        container={container}
        size="2xl"
        className="w-full overflow-y-auto p-0 sm:w-3/4"
      >
        {/* Always present, even while the match loads: a dialog without a
            title is unnamed for screen readers (Radix warns about it). */}
        <SheetTitle className="sr-only">
          {t('codelink-bracket.my.details')}
        </SheetTitle>
        {matchId !== null && (
          <MatchDetail
            contestId={contestId}
            matchId={matchId}
            presentation={presentation}
          />
        )}
      </SheetContent>
    </Sheet>
  );
}

function MatchDetail({
  contestId,
  matchId,
  presentation,
}: {
  contestId: number;
  matchId: number;
  presentation: boolean;
}) {
  const { t } = useTranslation();
  const errorMessage = useErrorMessage();
  const api = useBracketApi();
  const apiClient = useApiClient();
  const auth = useAuth();
  const queryClient = useQueryClient();
  const { byId: problems } = useContestProblems(contestId);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const query = useLiveQuery<MatchView>({
    queryKey: [
      'codelink-bracket-match',
      contestId,
      matchId,
      viewerCacheKey(auth.user),
    ],
    queryFn: () => api.getMatch(contestId, matchId),
    pace: (match) => (match?.state === 'decided' ? false : 3_000),
    live: {
      pollOnly:
        'a match moves with its own clock (ordering deadline, game time), which no event tells',
    },
  });
  const state = useQueryState(query);
  const match = query.data;

  const permissions = auth.user?.permissions ?? [];
  const staff = isStaff(permissions);
  const canManage = permissions.includes(CONTEST_MANAGE);
  const canRejudge = permissions.includes(SUBMISSION_REJUDGE);
  const orderingLeft = useStartsIn(match?.ordering_deadline_ms ?? null);

  if (state.status === 'error') {
    return (
      <QueryErrorState
        state={state}
        failure={t('codelink-bracket.match.loadFailed')}
        className="p-6"
      />
    );
  }
  if (!match) {
    return (
      <div className="space-y-4 p-6">
        <Skeleton className="h-6 w-48" />
        <Skeleton className="h-24 w-full" />
        <Skeleton className="h-40 w-full" />
      </div>
    );
  }

  const nameA = playerLabel(match.player_a_name, match.player_a);
  const nameB = playerLabel(match.player_b_name, match.player_b);
  const side = sideOf(match, auth.user?.id ?? null);

  const run = async (
    action: () => Promise<IdempotentResult<unknown> | void>,
    failKey: string,
  ) => {
    setError(null);
    setBusy(true);
    try {
      const result = await action();
      // It may or may not have happened: the refetch below shows which.
      if (result && !result.settled) {
        setError(t(unsettledMessageKey(result.outcome)));
      }
    } catch (err) {
      setError(errorMessage(err, t(failKey)));
    } finally {
      await Promise.all([
        queryClient.invalidateQueries({
          queryKey: ['codelink-bracket-match', contestId, matchId],
        }),
        queryClient.invalidateQueries({
          queryKey: ['codelink-bracket-bracket', contestId],
        }),
      ]);
      setBusy(false);
    }
  };

  return (
    <div className="flex flex-col">
      <SheetHeader className="border-b border-border px-6 pb-4 pt-6 text-left">
        <h2 className="text-lg font-semibold">{t(matchNameKey(match))}</h2>
        <p className="text-sm text-muted-foreground">
          {match.kind === 'elimination' && (
            <>{t('codelink-bracket.match.number', { n: match.pos + 1 })} · </>
          )}
          {t('codelink-bracket.match.format', {
            bestOf: match.group_a.length,
            winsToAdvance: match.wins_to_advance,
          })}
        </p>
        <SheetDescription asChild>
          <div className="pt-3">
            <Scoreline match={match} nameA={nameA} nameB={nameB} />
          </div>
        </SheetDescription>
      </SheetHeader>

      <div className="space-y-6 px-6 py-5">
        {state.status === 'data' && state.refreshError != null && (
          <RefreshFailedNotice retry={state.retry} />
        )}
        <AttentionBanner
          match={match}
          contestId={contestId}
          staff={staff}
          canRejudge={canRejudge}
          busy={busy}
          onRejudge={(id) =>
            run(
              () => rejudgeWith(apiClient, id),
              'codelink-bracket.error.rejudge',
            )
          }
        />

        {match.state === 'ordering' && side !== null && (
          <Section title={t('codelink-bracket.section.yourRanking')}>
            <OrderingPanel
              contestId={contestId}
              opponentGroup={side === 'a' ? match.group_b : match.group_a}
              submittedOrder={side === 'a' ? match.order_b : match.order_a}
              problems={problems}
              submitting={busy}
              disabled={orderingLeft === 'now'}
              onSubmit={(order) =>
                run(
                  () => api.submitOrder(contestId, matchId, order),
                  'codelink-bracket.error.submitOrder',
                )
              }
            />
          </Section>
        )}

        {match.state === 'ordering' && (
          <Section title={t('codelink-bracket.section.rankings')}>
            <div className="grid grid-cols-2 gap-3">
              <RankingStatus name={nameA} done={match.order_b !== null} />
              <RankingStatus name={nameB} done={match.order_a !== null} />
            </div>
            {match.state === 'ordering' && <StartNote match={match} />}
          </Section>
        )}

        {(match.games.length > 0 ||
          match.order_a !== null ||
          match.order_b !== null) && (
          <Section title={t('codelink-bracket.section.games')}>
            <GamesTable
              match={match}
              contestId={contestId}
              problems={problems}
              nameA={nameA}
              nameB={nameB}
            />
          </Section>
        )}

        {staff && !presentation && (
          <Section title={t('codelink-bracket.section.submissions')}>
            <div className="grid grid-cols-1 gap-3 md:grid-cols-2">
              <SubmissionFeed
                contestId={contestId}
                userId={match.player_a}
                name={nameA}
                problems={problems}
              />
              <SubmissionFeed
                contestId={contestId}
                userId={match.player_b}
                name={nameB}
                problems={problems}
              />
            </div>
          </Section>
        )}

        {canManage && !presentation && (
          <StaffControls
            match={match}
            nameA={nameA}
            nameB={nameB}
            busy={busy}
            onStart={() =>
              run(
                () => api.startMatch(contestId, matchId),
                'codelink-bracket.error.start',
              )
            }
            onDecide={(winner) =>
              run(
                () => api.forceDecide(contestId, matchId, winner),
                'codelink-bracket.error.forceDecide',
              )
            }
          />
        )}

        {error && (
          <p role="alert" className="text-sm text-destructive">
            {error}
          </p>
        )}
      </div>
    </div>
  );
}

async function rejudgeWith(
  client: ReturnType<typeof useApiClient>,
  submissionId: number,
) {
  const { error } = await client.POST('/submissions/{id}/rejudge', {
    params: { path: { id: submissionId } },
    body: { apply_immediately: true },
  });
  if (error) throw error;
}

function Section({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section className="space-y-2.5">
      <h3 className="text-sm font-medium">{title}</h3>
      {children}
    </section>
  );
}

function Scoreline({
  match,
  nameA,
  nameB,
}: {
  match: MatchView;
  nameA: string;
  nameB: string;
}) {
  const clock = useGameClock(match);
  const player = (name: string, id: number, align: 'left' | 'right') => (
    <div
      className={cn(
        'flex min-w-0 flex-1 items-center gap-2',
        align === 'right' && 'flex-row-reverse text-right',
      )}
    >
      {match.winner === id && (
        <Trophy className="h-4 w-4 shrink-0 text-amber-500" />
      )}
      <span
        className={cn(
          'truncate text-lg font-semibold text-foreground',
          match.winner !== null &&
            match.winner !== id &&
            'text-muted-foreground',
        )}
      >
        {name}
      </span>
    </div>
  );
  return (
    <div className="space-y-3">
      <div className="flex items-center gap-4">
        {player(nameA, match.player_a, 'left')}
        <div className="flex shrink-0 items-baseline gap-2 font-mono text-3xl font-bold tabular-nums text-foreground">
          <span>{match.score_a}</span>
          <span className="text-lg text-muted-foreground">:</span>
          <span>{match.score_b}</span>
        </div>
        {player(nameB, match.player_b, 'right')}
      </div>
      <div className="flex items-center justify-center gap-3">
        <StatusPill state={match.state} />
        {clock && (
          <span
            className={cn(
              'font-mono text-sm tabular-nums',
              clock.overdue
                ? 'text-amber-700 dark:text-amber-300'
                : 'text-foreground',
            )}
          >
            {clock.text}
          </span>
        )}
      </div>
    </div>
  );
}

function AttentionBanner({
  match,
  contestId,
  staff,
  canRejudge,
  busy,
  onRejudge,
}: {
  match: MatchView;
  contestId: number;
  staff: boolean;
  canRejudge: boolean;
  busy: boolean;
  onRejudge: (submissionId: number) => void;
}) {
  const { t } = useTranslation();
  const id = staff ? match.awaiting_submission_id : null;
  if (
    match.state !== 'awaiting_judge' &&
    match.state !== 'needs_adjudication'
  ) {
    return null;
  }
  const severe = match.state === 'needs_adjudication';
  const adjudication = adjudicationMessage(match);
  const message =
    match.state === 'awaiting_judge'
      ? t('codelink-bracket.match.awaitingJudge')
      : staff
        ? t(adjudication.key, adjudication.params)
        : t('codelink-bracket.match.staffDeciding');
  return (
    <div
      role="status"
      className={cn(
        'flex gap-3 rounded-lg border p-4 text-sm',
        severe
          ? 'border-red-500/30 bg-red-500/5 text-red-800 dark:text-red-200'
          : 'border-amber-500/30 bg-amber-500/5 text-amber-900 dark:text-amber-200',
      )}
    >
      {severe ? (
        <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0" />
      ) : (
        <Hourglass className="mt-0.5 h-4 w-4 shrink-0" />
      )}
      <div className="flex-1 space-y-3">
        <p>{message}</p>
        {id !== null && (
          <div className="flex flex-wrap gap-2">
            <Button asChild size="sm" variant="outline">
              <Link to={submissionPath(contestId, id)}>
                <ExternalLink className="mr-1.5 h-3.5 w-3.5" />
                {t('codelink-bracket.match.openSubmission', { id })}
              </Link>
            </Button>
            {canRejudge && (
              <ConfirmButton
                size="sm"
                variant="outline"
                disabled={busy}
                title={t('codelink-bracket.confirm.rejudgeTitle', { id })}
                description={t('codelink-bracket.confirm.rejudgeDescription')}
                confirmLabel={t('codelink-bracket.match.rejudge', { id })}
                onConfirm={() => onRejudge(id)}
              >
                <RotateCcw className="mr-1.5 h-3.5 w-3.5" />
                {t('codelink-bracket.match.rejudge', { id })}
              </ConfirmButton>
            )}
          </div>
        )}
      </div>
    </div>
  );
}

/** Why a ranked-or-ranking match has not started, and when it will. */
function StartNote({ match }: { match: MatchView }) {
  const { t } = useTranslation();
  const startsIn = useStartsIn(match.starts_at_ms);
  const orderingLeft = useStartsIn(match.ordering_deadline_ms);
  if (match.stage_start_at_ms != null) {
    return (
      <p className="text-sm text-muted-foreground">
        {t('codelink-bracket.ordering.remaining', {
          time: orderingLeft === 'now' ? '0:00' : (orderingLeft ?? '…'),
        })}
      </p>
    );
  }
  return (
    <p className="text-sm text-muted-foreground">
      {startsIn === null
        ? t('codelink-bracket.start.whenRanked')
        : startsIn === 'now'
          ? t('codelink-bracket.card.starting')
          : t('codelink-bracket.start.inTime', { time: startsIn })}
    </p>
  );
}

function RankingStatus({ name, done }: { name: string; done: boolean }) {
  const { t } = useTranslation();
  return (
    <div className="flex items-center gap-2 rounded-lg border border-border px-3 py-2 text-sm">
      {done ? (
        <CheckCircle2 className="h-4 w-4 shrink-0 text-emerald-600" />
      ) : (
        <Circle className="h-4 w-4 shrink-0 text-muted-foreground" />
      )}
      <span className="truncate font-medium">{name}</span>
      <span className="ml-auto shrink-0 whitespace-nowrap text-xs text-muted-foreground">
        {done
          ? t('codelink-bracket.ranking.done')
          : t('codelink-bracket.ranking.waiting')}
      </span>
    </div>
  );
}

function ProblemLink({
  contestId,
  problemId,
  problems,
}: {
  contestId: number;
  problemId: number | null;
  problems: ReadonlyMap<number, ProblemInfo>;
}) {
  const { user } = useAuth();
  const { hideLabels } = useProblemPresentation(contestId, user?.id);
  if (problemId === null) {
    return <span className="text-muted-foreground">—</span>;
  }
  const p = problems.get(problemId);
  // A problem missing from the viewer's own list is one they may not open.
  if (!p)
    return (
      <span className="font-mono text-muted-foreground">#{problemId}</span>
    );
  return (
    <Link
      to={problemPath(contestId, problemId)}
      className="font-mono font-medium text-primary hover:underline"
      title={p.title}
    >
      {hideLabels ? p.title : p.label}
    </Link>
  );
}

function GamesTable({
  match,
  contestId,
  problems,
  nameA,
  nameB,
}: {
  match: MatchView;
  contestId: number;
  problems: ReadonlyMap<number, ProblemInfo>;
  nameA: string;
  nameB: string;
}) {
  const { t } = useTranslation();
  const gameName = (g: GameView) => t(...gameLabel(match, g.index));
  // Regular games that have not opened yet, from the orders -- masked for
  // players exactly like the orders themselves, so staff see what is coming
  // and players see nothing new.
  const upcoming: GameView[] =
    match.state === 'decided' || match.state === 'needs_adjudication'
      ? []
      : Array.from({ length: match.group_a.length }, (_, index) => index)
          .filter((index) => !match.games.some((g) => g.index === index))
          .map((index) => ({
            index,
            tiebreak: false,
            problem_a: match.order_a?.[index] ?? null,
            problem_b: match.order_b?.[index] ?? null,
            opened_at_ms: 0,
            deadline_ms: 0,
            base_deadline_ms: 0,
            extra_time_used_ms: 0,
            winner: null,
            decided: false,
          }));
  const rows = [...match.games, ...upcoming];
  const isUpcoming = (g: GameView) => upcoming.includes(g);
  const result = (g: GameView, player: number) => {
    if (isUpcoming(g)) {
      return (
        <Badge variant="secondary" className="font-normal">
          {t('codelink-bracket.game.upcoming')}
        </Badge>
      );
    }
    if (!g.decided && match.state === 'awaiting_judge') {
      return (
        <Badge
          variant="outline"
          className="font-normal text-amber-700 dark:text-amber-300"
        >
          {t('codelink-bracket.game.judging')}
        </Badge>
      );
    }
    if (!g.decided && match.state === 'needs_adjudication') {
      return (
        <Badge
          variant="outline"
          className="font-normal text-red-700 dark:text-red-300"
        >
          {t('codelink-bracket.game.halted')}
        </Badge>
      );
    }
    if (!g.decided) {
      return (
        <Badge variant="outline" className="gap-1 font-normal">
          <Play className="h-3 w-3" />
          {t('codelink-bracket.game.live')}
        </Badge>
      );
    }
    if (g.winner === null) {
      return (
        <Badge variant="secondary" className="font-normal">
          {t('codelink-bracket.game.noWinner')}
        </Badge>
      );
    }
    return (
      <Badge variant={g.winner === player ? 'accepted' : 'wronganswer'}>
        {t(
          g.winner === player
            ? 'codelink-bracket.game.won'
            : 'codelink-bracket.game.lost',
        )}
      </Badge>
    );
  };
  return (
    <div className="overflow-hidden rounded-lg border border-border">
      <table className="w-full text-sm">
        <thead className="bg-muted/50 text-xs text-muted-foreground">
          <tr>
            <th className="px-3 py-2 text-left font-medium">
              {t('codelink-bracket.game.column')}
            </th>
            <th className="px-3 py-2 text-left font-medium">{nameA}</th>
            <th className="px-3 py-2 text-left font-medium">{nameB}</th>
          </tr>
        </thead>
        <tbody>
          {rows.map((g) => (
            <tr key={g.index} className="border-t border-border">
              <td className="px-3 py-2 text-muted-foreground">{gameName(g)}</td>
              <td className="px-3 py-3">
                <div className="flex flex-col items-start gap-1.5">
                  {result(g, match.player_a)}
                  <ProblemLink
                    contestId={contestId}
                    problemId={g.problem_a}
                    problems={problems}
                  />
                </div>
              </td>
              <td className="px-3 py-3">
                <div className="flex flex-col items-start gap-1.5">
                  {result(g, match.player_b)}
                  <ProblemLink
                    contestId={contestId}
                    problemId={g.problem_b}
                    problems={problems}
                  />
                </div>
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

/** A submission's outcome, named in the UI language as the host names it. */
function OutcomeBadge({
  submission,
}: {
  submission: Parameters<typeof getVerdictBadge>[0];
}) {
  const { t, lookup } = useTranslation();
  const { label, variant } = getVerdictBadge(submission, { t, lookup });
  return (
    <Badge variant={variant} className="text-xs">
      {label}
    </Badge>
  );
}

function SubmissionFeed({
  contestId,
  userId,
  name,
  problems,
}: {
  contestId: number;
  userId: number;
  name: string;
  problems: ReadonlyMap<number, ProblemInfo>;
}) {
  const { t } = useTranslation();
  const { data, isLoading, isError } = usePlayerSubmissions(
    contestId,
    userId,
    true,
  );
  return (
    <div className="rounded-lg border border-border">
      <div className="border-b border-border px-3 py-2 text-sm font-medium">
        {name}
      </div>
      <div className="p-1.5">
        {isLoading && (
          <p className="px-2 py-3 text-sm text-muted-foreground">
            {t('codelink-bracket.feed.loading')}
          </p>
        )}
        {isError && (
          <p className="px-2 py-3 text-sm text-destructive">
            {t('codelink-bracket.feed.loadError')}
          </p>
        )}
        {data && data.length === 0 && (
          <p className="px-2 py-3 text-sm text-muted-foreground">
            {t('codelink-bracket.feed.empty')}
          </p>
        )}
        {data && data.length > 0 && (
          <ul>
            {data.map((s) => (
              <li key={s.id}>
                <Link
                  to={submissionPath(contestId, s.id)}
                  className="flex items-center gap-2 rounded-md px-2 py-1.5 text-sm hover:bg-accent"
                >
                  <span className="w-12 shrink-0 font-mono font-medium">
                    {problems.get(s.problem_id)?.label ?? `#${s.problem_id}`}
                  </span>
                  <OutcomeBadge submission={s} />
                  <span className="ml-auto font-mono text-xs tabular-nums text-muted-foreground">
                    <Timestamp value={s.created_at} format="time" />
                  </span>
                  <span className="font-mono text-xs text-muted-foreground">
                    #{s.id}
                  </span>
                </Link>
              </li>
            ))}
          </ul>
        )}
      </div>
    </div>
  );
}

function StaffControls({
  match,
  nameA,
  nameB,
  busy,
  onStart,
  onDecide,
}: {
  match: MatchView;
  nameA: string;
  nameB: string;
  busy: boolean;
  onStart: () => void;
  onDecide: (winner: number | null) => void;
}) {
  const { t } = useTranslation();
  const live =
    match.state === 'in_progress' ||
    match.state === 'tiebreak' ||
    match.state === 'awaiting_judge';
  if (match.state === 'decided') return null;
  const award = (winner: number, name: string) => (
    <ConfirmButton
      size="sm"
      variant={match.state === 'needs_adjudication' ? 'default' : 'outline'}
      disabled={busy}
      title={t('codelink-bracket.staff.awardTitle', { name })}
      description={t('codelink-bracket.staff.awardDescription', { name })}
      confirmLabel={t('codelink-bracket.staff.awardTo', { name })}
      onConfirm={() => onDecide(winner)}
    >
      <Trophy className="mr-1.5 h-3.5 w-3.5" />
      {t('codelink-bracket.staff.awardTo', { name })}
    </ConfirmButton>
  );
  return (
    <Section title={t('codelink-bracket.staff.title')}>
      <div className="flex flex-wrap gap-2 rounded-lg border border-dashed border-border p-3">
        {match.state === 'ordering' && match.stage_start_at_ms == null && (
          <ConfirmButton
            size="sm"
            variant="outline"
            disabled={busy}
            title={t('codelink-bracket.confirm.startTitle', {
              a: nameA,
              b: nameB,
            })}
            description={t('codelink-bracket.confirm.startDescription')}
            confirmLabel={t('codelink-bracket.staff.start')}
            onConfirm={onStart}
          >
            <Play className="mr-1.5 h-3.5 w-3.5" />
            {busy
              ? t('codelink-bracket.staff.starting')
              : t('codelink-bracket.staff.start')}
          </ConfirmButton>
        )}
        {/* Expiry re-runs the normal decision, which never reopens an
            escalated match -- only an explicit award does. */}
        {live && (
          <ConfirmButton
            size="sm"
            variant="outline"
            disabled={busy}
            title={t('codelink-bracket.confirm.expiryTitle')}
            description={t('codelink-bracket.confirm.expiryDescription')}
            confirmLabel={t('codelink-bracket.staff.forceExpiry')}
            onConfirm={() => onDecide(null)}
          >
            {t('codelink-bracket.staff.forceExpiry')}
          </ConfirmButton>
        )}
        {award(match.player_a, nameA)}
        {award(match.player_b, nameB)}
      </div>
    </Section>
  );
}
