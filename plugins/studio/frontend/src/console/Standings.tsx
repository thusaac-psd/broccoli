import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Input } from '@broccoli/web-sdk/ui';
import { cn } from '@broccoli/web-sdk/utils';
import { LayoutList } from 'lucide-react';
import { type RefObject, useId, useMemo, useState } from 'react';

import { boardCell, type CellLook } from '../cells.ts';
import type { BoardFeed, BoardRow } from '../feed/types.ts';
import { findTeams } from './model.ts';

/** How a cell looks on the console: a tint, never the broadcast's fill. */
const CELL: Record<CellLook['kind'], string> = {
  first: 'bg-emerald-600 text-white',
  ok: 'bg-emerald-500/15 text-emerald-700 dark:text-emerald-300',
  part: 'bg-amber-500/15 text-amber-700 dark:text-amber-300',
  no: 'bg-red-500/10 text-red-600 dark:text-red-400',
  wait: 'bg-sky-500/15 text-sky-700 dark:text-sky-300',
};

interface Props {
  /** The public board: what a broadcast key reads. */
  board: BoardFeed | null;
  /** The team in preview and on air, marked on their rows. */
  inPreview: number | null;
  onAir: number | null;
  filterRef: RefObject<HTMLInputElement | null>;
  /** A team's row: its card to preview. */
  onTeam: (row: BoardRow) => void;
  /** The board, paged to show this team. */
  onBoardAround: (row: BoardRow) => void;
  /** A problem's column: its stats to preview. */
  onProblem: (label: string) => void;
}

/**
 * The whole public board, where the director picks what to show: a team's
 * row puts its card in preview, a problem's heading its stats. A filter
 * narrows it to the teams a name, school, username or member matches.
 */
export function Standings({
  board,
  inPreview,
  onAir,
  filterRef,
  onTeam,
  onBoardAround,
  onProblem,
}: Props) {
  const { t } = useTranslation();
  const [query, setQuery] = useState('');
  const id = useId();
  const all = board?.rows;
  const rows = useMemo(() => {
    if (!all) return [];
    return query.trim() ? findTeams(all, query, all.length) : all;
  }, [all, query]);
  const problems = board?.problems ?? [];

  return (
    <section
      className="flex min-h-0 flex-col overflow-hidden rounded-md border"
      aria-labelledby={id}
    >
      <div className="flex items-center gap-3 border-b px-3 py-1.5">
        <h2 id={id} className="text-sm font-semibold">
          {t('studio.console.standings.title')}
        </h2>
        <div className="relative ml-auto w-64 max-w-full">
          <Input
            ref={filterRef}
            value={query}
            aria-label={t('studio.console.standings.filter')}
            placeholder={t('studio.console.standings.filterHint')}
            className="h-7 pr-7 text-sm"
            onChange={(event) => setQuery(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === 'Enter' && rows[0]) {
                onTeam(rows[0]);
                setQuery('');
                event.currentTarget.blur();
              }
              if (event.key === 'Escape') {
                setQuery('');
                event.currentTarget.blur();
              }
            }}
          />
          <kbd className="pointer-events-none absolute right-2 top-1/2 -translate-y-1/2 rounded border px-1 font-mono text-2xs text-muted-foreground">
            /
          </kbd>
        </div>
      </div>
      <div className="min-h-0 flex-1 overflow-auto">
        <table
          className="w-full border-separate border-spacing-0 text-sm"
          data-testid="standings"
        >
          <thead className="sticky top-0 z-10 bg-background text-xs text-muted-foreground">
            <tr>
              <th className="w-10 border-b px-2 py-1 text-right font-normal">
                {t('studio.console.standings.rank')}
              </th>
              <th className="border-b px-2 py-1 text-left font-normal">
                {t('studio.console.standings.team')}
              </th>
              <th className="w-10 border-b px-1 py-1 text-right font-normal">
                {t('studio.console.standings.solved')}
              </th>
              <th className="w-14 border-b px-2 py-1 text-right font-normal">
                {t('studio.console.standings.time')}
              </th>
              {problems.map((problem) => (
                <th key={problem.id} className="w-9 border-b p-0.5">
                  <button
                    type="button"
                    className="w-full rounded px-1 py-0.5 font-mono text-xs text-foreground hover:bg-accent"
                    aria-label={t('studio.console.standings.problemStats', {
                      problem: problem.label,
                    })}
                    title={t('studio.console.standings.problemStats', {
                      problem: problem.label,
                    })}
                    onClick={() => onProblem(problem.label)}
                  >
                    {problem.label}
                  </button>
                </th>
              ))}
              <th className="w-8 border-b" />
            </tr>
          </thead>
          <tbody>
            {rows.map((row) => (
              <tr
                key={row.user_id}
                data-team={row.user_id}
                aria-current={row.user_id === onAir ? 'true' : undefined}
                className={cn(
                  'group cursor-pointer hover:bg-accent/60',
                  row.user_id === inPreview && 'bg-emerald-500/10',
                  row.user_id === onAir && 'bg-red-500/10',
                )}
                title={t('studio.console.standings.rowHint')}
                onClick={() => onTeam(row)}
              >
                <td className="border-b px-2 py-1 text-right tabular-nums text-muted-foreground">
                  {row.rank ?? '–'}
                </td>
                <td className="max-w-0 border-b px-2 py-1">
                  <button
                    type="button"
                    className="flex w-full min-w-0 items-baseline gap-2 text-left"
                    aria-label={t('studio.console.standings.teamCard', {
                      team: row.display_name,
                    })}
                    onClick={(event) => {
                      event.stopPropagation();
                      onTeam(row);
                    }}
                  >
                    <span className="truncate">{row.display_name}</span>
                    {row.organization ? (
                      <span className="truncate text-xs text-muted-foreground">
                        {row.organization}
                      </span>
                    ) : null}
                  </button>
                </td>
                <td className="border-b px-1 py-1 text-right tabular-nums">
                  {row.score ?? row.solved ?? 0}
                </td>
                <td className="border-b px-2 py-1 text-right tabular-nums text-muted-foreground">
                  {row.penalty_minutes ?? ''}
                </td>
                {row.cells.map((cell, index) => {
                  const look = boardCell(cell);
                  return (
                    <td
                      key={problems[index]?.id ?? index}
                      className="border-b p-0.5"
                    >
                      {look ? (
                        <span
                          className={cn(
                            'block rounded-sm py-0.5 text-center text-xs tabular-nums',
                            CELL[look.kind],
                          )}
                        >
                          {look.sign}
                        </span>
                      ) : null}
                    </td>
                  );
                })}
                <td className="border-b p-0.5 text-right">
                  <button
                    type="button"
                    className="rounded p-1 text-muted-foreground opacity-40 hover:bg-accent hover:text-foreground group-hover:opacity-100 focus-visible:opacity-100"
                    aria-label={t('studio.console.standings.boardAround', {
                      team: row.display_name,
                    })}
                    title={t('studio.console.standings.boardAround', {
                      team: row.display_name,
                    })}
                    onClick={(event) => {
                      event.stopPropagation();
                      onBoardAround(row);
                    }}
                  >
                    <LayoutList className="size-3.5" />
                  </button>
                </td>
              </tr>
            ))}
          </tbody>
        </table>
        {board && rows.length === 0 ? (
          <p className="px-3 py-2 text-sm text-muted-foreground">
            {query.trim()
              ? t('studio.console.standings.noMatch')
              : t('studio.console.standings.empty')}
          </p>
        ) : null}
      </div>
    </section>
  );
}
