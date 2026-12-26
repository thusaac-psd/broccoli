import { useTranslation } from '@broccoli/web-sdk/i18n';
import { cn } from '@broccoli/web-sdk/utils';
import { useCallback, useMemo } from 'react';
import { Link } from 'react-router';

import { scoreText } from '../cells.ts';
import type { BoardFeed } from '../feed/types.ts';
import { contextOf } from './context.ts';
import type { Reason, Suggestion, SuggestionsState } from './suggestions.ts';

/**
 * A reason as a plain sentence in the reader's language, naming each team
 * as the public board does. A team the board does not list (it left the
 * board since) is named by its number.
 */
export function useReasonText(
  board: BoardFeed | null,
): (reason: Reason) => string {
  const { t } = useTranslation();
  const names = useMemo(
    () => new Map(board?.rows.map((row) => [row.user_id, row.display_name])),
    [board],
  );
  return useCallback(
    (reason: Reason) => {
      const name = (team: number) => names.get(team) ?? `#${team}`;
      switch (reason.key) {
        case 'first-solve':
          return t('studio.suggestions.reason.firstSolve', {
            team: name(reason.team),
            problem: reason.problem,
          });
        case 'new-leader':
          return t('studio.suggestions.reason.newLeader', {
            team: name(reason.team),
          });
        case 'overtake':
          return reason.tied
            ? t('studio.suggestions.reason.drawsLevel', {
                team: name(reason.team),
                place: reason.place,
              })
            : t('studio.suggestions.reason.overtake', {
                team: name(reason.team),
                place: reason.place,
                from: reason.from,
              });
        case 'solve-after-misses':
          return t('studio.suggestions.reason.solveAfterMisses', {
            team: name(reason.team),
            problem: reason.problem,
            misses: reason.misses,
          });
        case 'top-ten':
          return t('studio.suggestions.reason.topTen', {
            team: name(reason.team),
            place: reason.place,
          });
        case 'solve':
          // Four or more misses make the solve worth telling with them.
          return reason.misses >= 4
            ? t('studio.suggestions.reason.solveAfterMisses', {
                team: name(reason.team),
                problem: reason.problem,
                misses: reason.misses,
              })
            : t('studio.suggestions.reason.solve', {
                team: name(reason.team),
                problem: reason.problem,
              });
        case 'freeze-soon':
          return t('studio.suggestions.reason.freezeSoon', {
            minutes: reason.minutes,
          });
        case 'about-to-pass':
          return t('studio.suggestions.reason.aboutToPass', {
            team: name(reason.team),
            problem: reason.problem,
            other: name(reason.passes),
          });
        case 'waiting':
          return t('studio.suggestions.reason.waiting', {
            team: name(reason.team),
            problem: reason.problem,
          });
        case 'many-tries':
          return t('studio.suggestions.reason.manyTries', {
            team: name(reason.team),
            problem: reason.problem,
            tries: reason.tries,
          });
        case 'working':
          return t('studio.suggestions.reason.working', {
            team: name(reason.team),
            problem: reason.problem,
          });
        default:
          return reason satisfies never;
      }
    },
    [names, t],
  );
}

/**
 * A suggestion's facts in one line, in the reader's language: its team's
 * place and the gap to the team above, how its problem goes for everyone.
 */
export function useSuggestionDetail(
  board: BoardFeed | null,
): (suggestion: Suggestion) => string {
  const { t } = useTranslation();
  return useCallback(
    (suggestion: Suggestion) => {
      const context = contextOf(suggestion, board);
      const parts: string[] = [];
      if (context.rank !== undefined) {
        parts.push(
          t('studio.suggestions.context.rank', { rank: context.rank }),
        );
      }
      if (context.above) {
        const { name, gap } = context.above;
        parts.push(
          gap.by === 'points'
            ? t('studio.suggestions.context.pointsBehind', {
                count: scoreText(gap.count),
                team: name,
              })
            : gap.by === 'problems'
              ? t('studio.suggestions.context.problemsBehind', {
                  count: gap.count,
                  team: name,
                })
              : t('studio.suggestions.context.minutesBehind', {
                  count: gap.count,
                  team: name,
                }),
        );
      }
      if (context.problem) {
        const { scored, ...problem } = context.problem;
        parts.push(
          scored
            ? t('studio.suggestions.context.problemScored', problem)
            : t('studio.suggestions.context.problem', problem),
        );
      }
      return parts.join(' · ');
    },
    [board, t],
  );
}

const ROW = 'flex w-full items-center gap-2 px-3 py-2 text-left text-sm';

/**
 * The director's suggestions, best first; a pick hands one to `onPick`.
 * When none are running, or they stopped updating, it says so in one line
 * instead of a list. On the director's console (`setupHref` given) each
 * row shows the number key that puts it in preview and the shot it
 * readies, and the notes link to setup; on the MC's tablet each row shows
 * `detail` instead.
 */
export function SuggestionList({
  state,
  board,
  setupHref,
  onPick,
  shotName,
  pickLabel,
  detail,
  opens,
}: {
  state: SuggestionsState | null;
  board: BoardFeed | null;
  /** The broadcast setup page, where the suggestions are set up; null
      where the reader cannot set them up. */
  setupHref: string | null;
  onPick: (suggestion: Suggestion) => void;
  /** Names the shot a pick readies, so a pick never surprises. */
  shotName?: (suggestion: Suggestion) => string;
  /** Says what a pick of the suggestion reading `line` does. */
  pickLabel?: (line: string) => string;
  /** A second line of facts under each suggestion. */
  detail?: (suggestion: Suggestion) => string;
  /** Whether a pick of it does anything; the rest only read. */
  opens?: (suggestion: Suggestion) => boolean;
}) {
  const { t } = useTranslation();
  const text = useReasonText(board);
  const label = t('studio.suggestions.title');
  const desk = setupHref === null;
  const setUp = desk ? null : (
    <Link to={setupHref} className="underline">
      {t('studio.suggestions.setUp')}
    </Link>
  );
  // Seconds for the first minute, then about how many minutes.
  const stoppedText = (sinceMs: number) =>
    sinceMs < 60_000
      ? t('studio.suggestions.stopped', { seconds: Math.round(sinceMs / 1000) })
      : t('studio.suggestions.stoppedMinutes', {
          minutes: Math.round(sinceMs / 60_000),
        });
  if (state === null) return null;
  if (state.state === 'never') {
    return (
      <p
        className="rounded-md border px-3 py-2 text-sm text-muted-foreground"
        role="status"
        data-testid="suggestions-off"
      >
        {desk
          ? t('studio.suggestions.notRunningDesk')
          : t('studio.suggestions.notRunning')}{' '}
        {setUp}
      </p>
    );
  }
  if (state.state === 'stopped') {
    return (
      <p
        className="rounded-md bg-amber-500/15 px-3 py-2 text-sm text-amber-800 dark:text-amber-300"
        role="status"
        data-testid="suggestions-stopped"
      >
        {stoppedText(state.sinceMs)} {setUp}
      </p>
    );
  }
  if (state.list.length === 0) {
    return (
      <p className="rounded-md border px-3 py-2 text-sm text-muted-foreground">
        {t('studio.suggestions.none')}
      </p>
    );
  }
  return (
    <ul
      className="divide-y overflow-y-auto rounded-md border"
      aria-label={label}
      data-testid="suggestions"
    >
      {state.list.map((suggestion, index) => {
        const line = text(suggestion.reason);
        // A story that would interrupt reads a little stronger; the order
        // says the rest.
        const high = suggestion.stakes === 'high';
        const row = (
          <>
            {desk ? null : (
              <kbd className="shrink-0 rounded border px-1 font-mono text-xs text-muted-foreground">
                {index + 1}
              </kbd>
            )}
            {detail ? (
              <span className="flex min-w-0 flex-1 flex-col">
                <span className={cn('line-clamp-2', high && 'font-medium')}>
                  {line}
                </span>
                <span className="line-clamp-2 text-xs text-muted-foreground">
                  {detail(suggestion)}
                </span>
              </span>
            ) : (
              <span
                className={cn(
                  'line-clamp-2 min-w-0 flex-1',
                  high && 'font-medium',
                )}
              >
                {line}
              </span>
            )}
            {shotName ? (
              <span className="shrink-0 text-xs text-muted-foreground">
                {shotName(suggestion)}
              </span>
            ) : null}
          </>
        );
        return (
          <li
            key={suggestion.id}
            data-stakes={suggestion.stakes}
            data-reason={suggestion.reason.key}
          >
            {opens && !opens(suggestion) ? (
              <div className={ROW}>{row}</div>
            ) : (
              <button
                type="button"
                aria-label={
                  pickLabel
                    ? pickLabel(line)
                    : t('studio.suggestions.toPreview', { what: line })
                }
                onClick={() => onPick(suggestion)}
                className={cn(ROW, 'hover:bg-accent/60')}
              >
                {row}
              </button>
            )}
          </li>
        );
      })}
    </ul>
  );
}
