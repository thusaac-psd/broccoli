import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Button, Input, Pager } from '@broccoli/web-sdk/ui';
import { cn } from '@broccoli/web-sdk/utils';
import { LayoutList } from 'lucide-react';
import {
  memo,
  type ReactNode,
  type RefObject,
  useEffect,
  useId,
  useMemo,
  useRef,
} from 'react';

import { boardCell, type CellLook, scoreText } from '../cells.ts';
import { BOARD_ROWS } from '../cells.ts';
import type { Seats } from '../feed/team-search.ts';
import type { BoardFeed, BoardRow } from '../feed/types.ts';
import { boardWindow } from '../scenes/Board.tsx';
import { isScored, placeOf } from '../standing.ts';
import { scrollWithin } from './FeedWall.tsx';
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
  /** The board scene in preview, whose rows are marked and paged here. */
  boardView: { page: number; around?: number } | null;
  /** Another page of the board scene in preview. */
  onBoardPage: (page: number) => void;
  /** The search the standings share with the feed wall. */
  query: string;
  /** Where each team sits, so a seat finds its team. */
  seats: Seats;
  onQuery: (query: string) => void;
  /** The feed wall is beside the standings: a team picked there is
      scrolled to here. */
  beside?: boolean;
  /** Shown in place of the title: the switch to the feed wall. */
  heading?: ReactNode;
}

/**
 * The whole public board, where the director picks what to show: a team's
 * row puts its card in preview, a problem's heading its stats. A filter
 * narrows it to the teams a name, school, username, member or seat matches.
 */
export const Standings = memo(function Standings({
  board,
  inPreview,
  onAir,
  filterRef,
  onTeam,
  onBoardAround,
  onProblem,
  boardView,
  onBoardPage,
  query,
  seats,
  onQuery: setQuery,
  beside = false,
  heading,
}: Props) {
  const { t } = useTranslation();
  const id = useId();
  const all = board?.rows;
  const rows = useMemo(() => {
    if (!all) return [];
    return query.trim() ? findTeams(all, query, all.length, seats) : all;
  }, [all, query, seats]);
  const problems = board?.problems ?? [];
  const scored = board ? isScored(board) : false;
  const shown = boardView && all ? boardWindow(all, boardView) : null;
  const onBoard = new Set(shown?.rows.map((row) => row.user_id));
  const pages = Math.max(1, Math.ceil((all?.length ?? 0) / BOARD_ROWS));
  const page = shown ? Math.floor(shown.from / BOARD_ROWS) : 0;
  const listRef = useRef<HTMLDivElement>(null);
  const middleShown =
    shown?.rows[Math.floor((shown.rows.length - 1) / 2)]?.user_id;
  // Paging the board brings its rows into view here, so the marked rows are
  // the ones the director sees. Only a new page scrolls: a rank change
  // inside the page does not.
  const from = shown?.from;
  useEffect(() => {
    if (from === undefined || middleShown === undefined) return;
    listRef.current
      ?.querySelector(`[data-team="${middleShown}"]`)
      ?.scrollIntoView({ block: 'center' });
  }, [from]);
  // Beside the wall, the team picked there comes into view here.
  useEffect(() => {
    if (!beside || inPreview === null) return;
    const list = listRef.current;
    const row = list?.querySelector<HTMLElement>(`[data-team="${inPreview}"]`);
    if (list && row) scrollWithin(list, row);
  }, [beside, inPreview]);

  return (
    <section
      className="flex min-h-0 flex-col overflow-hidden rounded-md border"
      aria-labelledby={id}
    >
      <div className="flex flex-wrap items-center gap-x-3 gap-y-1.5 border-b px-3 py-1.5">
        <h2 id={id} className={heading ? 'sr-only' : 'text-sm font-semibold'}>
          {t('studio.console.standings.title')}
        </h2>
        {heading}
        <div className="relative ml-auto w-64 max-w-full">
          <Input
            ref={filterRef}
            value={query}
            aria-label={t('studio.console.standings.filter')}
            placeholder={t('studio.console.standings.filterHint')}
            className="h-7 pr-7 text-sm"
            onChange={(event) => setQuery(event.target.value)}
            onKeyDown={(event) => {
              // Enter and Esc end an input method's composing, not the search.
              if (event.nativeEvent.isComposing) return;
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
          <kbd className="pointer-events-none absolute right-2 top-1/2 -translate-y-1/2 rounded border px-1 font-mono text-xs text-muted-foreground">
            /
          </kbd>
        </div>
      </div>
      <div ref={listRef} className="min-h-0 flex-1 overflow-auto">
        <table
          className="w-full border-separate border-spacing-0 text-sm"
          data-testid="standings"
        >
          <thead className="sticky top-0 z-10 bg-background text-xs text-muted-foreground">
            <tr>
              <th className="w-10 border-b px-2 py-1 text-right font-normal">
                {t('studio.console.standings.rank')}
              </th>
              <th className="min-w-56 border-b px-2 py-1 text-left font-normal">
                {t('studio.console.standings.team')}
              </th>
              {scored ? (
                <th className="w-14 border-b px-2 py-1 text-right font-normal">
                  {t('studio.console.standings.score')}
                </th>
              ) : (
                <>
                  <th className="w-10 border-b px-1 py-1 text-right font-normal">
                    {t('studio.console.standings.solved')}
                  </th>
                  <th className="w-14 border-b px-2 py-1 text-right font-normal">
                    {t('studio.console.standings.time')}
                  </th>
                </>
              )}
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
                  (row.user_id === inPreview || onBoard.has(row.user_id)) &&
                    'bg-emerald-500/10',
                  row.user_id === onAir && 'bg-red-500/10',
                )}
                title={t('studio.console.standings.rowHint')}
                onClick={() => onTeam(row)}
              >
                <td className="border-b px-2 py-1 text-right tabular-nums text-muted-foreground">
                  {placeOf(row) ?? '–'}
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
                    {/* The name keeps its room; the school takes what is left. */}
                    <span className="max-w-full shrink-0 truncate">
                      {row.display_name}
                    </span>
                    {row.organization ? (
                      <span className="truncate text-xs text-muted-foreground">
                        {row.organization}
                      </span>
                    ) : null}
                  </button>
                </td>
                {scored ? (
                  <td className="border-b px-2 py-1 text-right tabular-nums">
                    {scoreText(row.score ?? 0)}
                  </td>
                ) : (
                  <>
                    <td className="border-b px-1 py-1 text-right tabular-nums">
                      {row.solved ?? 0}
                    </td>
                    <td className="border-b px-2 py-1 text-right tabular-nums text-muted-foreground">
                      {row.penalty_minutes ?? ''}
                    </td>
                  </>
                )}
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
                  <Button
                    variant="ghost"
                    size="icon"
                    className="size-6 text-muted-foreground opacity-40 hover:text-foreground group-hover:opacity-100 focus-visible:opacity-100 [&_svg]:size-3.5"
                    aria-label={t('studio.console.standings.boardAround', {
                      team: row.display_name,
                    })}
                    onClick={(event) => {
                      event.stopPropagation();
                      onBoardAround(row);
                    }}
                  >
                    <LayoutList />
                  </Button>
                </td>
              </tr>
            ))}
          </tbody>
        </table>
        {board && rows.length === 0 ? (
          <p className="px-3 py-2 text-sm text-muted-foreground">
            {query.trim()
              ? t('studio.console.standings.noMatch')
              : board.full
                ? t('studio.console.standings.empty')
                : t('studio.console.standings.private')}
          </p>
        ) : null}
      </div>
      {shown && all ? (
        <Pager
          className="border-t"
          summary={t('studio.console.standings.boardRows', {
            from: Math.min(shown.from + 1, all.length),
            to: shown.from + shown.rows.length,
            total: all.length,
          })}
          page={page + 1}
          pageCount={pages}
          canPrevious={shown.from > 0}
          canNext={shown.from + BOARD_ROWS < all.length}
          onFirst={() => onBoardPage(0)}
          onPrevious={() => onBoardPage(Math.max(0, page - 1))}
          onNext={() => onBoardPage(page + 1)}
          onLast={() => onBoardPage(pages - 1)}
        />
      ) : null}
    </section>
  );
});
