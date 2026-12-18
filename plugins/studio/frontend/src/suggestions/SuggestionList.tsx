import { useTranslation } from '@broccoli/web-sdk/i18n';
import { cn } from '@broccoli/web-sdk/utils';
import { useCallback, useMemo } from 'react';
import { Link } from 'react-router';

import type { BoardFeed } from '../feed/types.ts';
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
          return t('studio.suggestions.reason.solve', {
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
 * The director's suggestions, best first, each with the number key that
 * puts it in preview; a pick hands it to `onPick`. When none are running,
 * or they stopped updating, it says so in one line instead of a list.
 */
export function SuggestionList({
  state,
  board,
  setupHref,
  onPick,
  shotName,
}: {
  state: SuggestionsState | null;
  board: BoardFeed | null;
  /** The broadcast setup page, where the suggestions are set up. */
  setupHref: string;
  onPick: (suggestion: Suggestion) => void;
  /** Names the shot a pick readies, so a pick never surprises. */
  shotName: (suggestion: Suggestion) => string;
}) {
  const { t } = useTranslation();
  const text = useReasonText(board);
  const label = t('studio.suggestions.title');
  if (state === null) return null;
  if (state.state === 'never') {
    return (
      <p
        className="rounded-md border px-3 py-2 text-sm text-muted-foreground"
        role="status"
        data-testid="suggestions-off"
      >
        {t('studio.suggestions.notRunning')}{' '}
        <Link to={setupHref} className="text-foreground underline">
          {t('studio.suggestions.setUp')}
        </Link>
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
        {t('studio.suggestions.stopped', {
          seconds: Math.round(state.sinceMs / 1000),
        })}{' '}
        <Link to={setupHref} className="underline">
          {t('studio.suggestions.setUp')}
        </Link>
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
        return (
          <li
            key={suggestion.id}
            data-stakes={suggestion.stakes}
            data-reason={suggestion.reason.key}
          >
            <button
              type="button"
              aria-label={t('studio.suggestions.toPreview', { what: line })}
              onClick={() => onPick(suggestion)}
              className="flex w-full items-center gap-2 px-3 py-2 text-left text-sm hover:bg-accent/60"
            >
              <kbd className="shrink-0 rounded border px-1 font-mono text-xs text-muted-foreground">
                {index + 1}
              </kbd>
              <span
                className={cn(
                  'size-2 shrink-0 rounded-full',
                  suggestion.stakes === 'high'
                    ? 'bg-amber-400'
                    : suggestion.stakes === 'normal'
                      ? 'bg-sky-500'
                      : 'bg-slate-400',
                )}
                aria-hidden
              />
              <span className="line-clamp-2 min-w-0 flex-1">{line}</span>
              <span className="shrink-0 text-xs text-muted-foreground">
                {shotName(suggestion)}
              </span>
            </button>
          </li>
        );
      })}
    </ul>
  );
}
