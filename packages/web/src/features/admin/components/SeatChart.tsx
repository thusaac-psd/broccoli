import { useFormat, useTranslation } from '@broccoli/web-sdk/i18n';
import { ShowMoreList } from '@broccoli/web-sdk/ui';
import { cn } from '@broccoli/web-sdk/utils';
import { TriangleAlert } from 'lucide-react';
import { type CSSProperties, useEffect } from 'react';
import { createPortal } from 'react-dom';

import {
  type ChartCell,
  type RoomChart,
  type SeatedTeam,
  type Seating,
  teamLabel,
} from '@/features/admin/seat-plan';

/** Whether `team` is one a search for `query` (lower case) finds. */
function teamMatches(team: SeatedTeam, query: string) {
  return [
    team.username,
    team.display_name,
    team.short_name,
    team.organization,
    team.seat,
    team.machine,
  ].some((text) => text?.toLowerCase().includes(query));
}

/** A team's full identity, for a seat's tooltip. */
function teamTitle(team: SeatedTeam) {
  return (
    [
      team.display_name,
      team.username,
      team.organization,
      team.machine,
      ...(team.members ?? []),
    ]
      .filter(Boolean)
      // A tooltip's lines, not a list for reading.

      .join('\n')
  );
}

function Seat({
  cell,
  query,
  print,
}: {
  cell: ChartCell;
  /** The search, lower case; a seat it does not find is dimmed. */
  query: string;
  print: boolean;
}) {
  const { t } = useTranslation();
  if (cell.seat === null) {
    return (
      <div
        aria-hidden
        className={cn(
          'rounded-md border border-dashed',
          print ? 'border-neutral-300' : 'border-border/70',
        )}
      />
    );
  }
  const clash = cell.teams.length > 1;
  const found = query !== '' && cell.teams.some((t) => teamMatches(t, query));
  return (
    <div
      title={cell.teams.map(teamTitle).join('\n\n')}
      data-seat={cell.seat}
      className={cn(
        'min-w-0 rounded-md border px-1.5 py-1 text-left leading-tight',
        print
          ? 'border-neutral-500'
          : clash
            ? 'border-destructive/60 bg-destructive/10'
            : 'bg-card',
        !print && query !== '' && !found && 'opacity-35',
        !print && found && 'ring-2 ring-primary',
      )}
    >
      <div
        className={cn(
          'flex items-center gap-1 font-mono text-xs',
          print ? 'font-semibold text-black' : 'text-muted-foreground',
        )}
      >
        <span className="truncate">{cell.seat}</span>
        {clash && !print && (
          <span className="ml-auto shrink-0 font-sans font-semibold text-destructive">
            {t('admin.seating.teamsOnSeat', { count: cell.teams.length })}
          </span>
        )}
      </div>
      {cell.teams.map((team) => (
        <div key={team.username} className="min-w-0">
          <div
            className={cn(
              'text-sm font-medium',
              // Two teams on a seat take a line each, so the row stays low.
              clash ? 'truncate' : 'line-clamp-2 break-words',
              print && 'text-xs text-black',
            )}
          >
            {teamLabel(team)}
          </div>
          {print && team.organization && (
            <div className="truncate text-[10px] text-neutral-600">
              {team.organization}
            </div>
          )}
        </div>
      ))}
    </div>
  );
}

/** A row's name at its start, as wide as the longest in the room. */
function RowLabel({ label, print }: { label: string; print: boolean }) {
  return (
    <div
      className={cn(
        'flex items-center justify-center px-1 font-mono text-sm font-semibold',
        print ? 'text-black' : 'sticky left-0 z-10 bg-background',
      )}
    >
      {label}
    </div>
  );
}

/**
 * One room as its rows of seats. Rows that share their numbering are one
 * grid, so seat 5 of each row lines up as in the room and the chart scrolls
 * sideways on a narrow screen; otherwise each row wraps.
 */
export function RoomChartView({
  chart,
  query = '',
  print = false,
}: {
  chart: RoomChart;
  query?: string;
  print?: boolean;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  const q = query.trim().toLowerCase();
  const labelled = chart.rows.some((row) => row.label !== '');
  let rows;
  if (chart.columns) {
    const { first, last } = chart.columns;
    const style: CSSProperties = {
      gridTemplateColumns: `${labelled ? 'auto ' : ''}repeat(${last - first + 1}, minmax(${print ? '0' : '5.5rem'}, 1fr))`,
    };
    rows = (
      <div className={cn(!print && 'overflow-x-auto pb-1')}>
        <div className="grid gap-1" style={style}>
          {chart.rows.map((row) => (
            <div key={row.label} role="row" className="contents">
              {labelled && <RowLabel label={row.label} print={print} />}
              {row.cells.map((cell) => (
                <div
                  key={cell.number}
                  className="grid min-w-0"
                  style={{
                    gridColumnStart:
                      (cell.number ?? first) - first + (labelled ? 2 : 1),
                  }}
                >
                  <Seat cell={cell} query={q} print={print} />
                </div>
              ))}
            </div>
          ))}
        </div>
      </div>
    );
  } else {
    rows = (
      <div className="space-y-2">
        {chart.rows.map((row) => (
          <div key={row.label} className="flex gap-1">
            {labelled && <RowLabel label={row.label} print={print} />}
            <div
              className={cn(
                'grid min-w-0 flex-1 gap-1',
                print
                  ? 'grid-cols-[repeat(auto-fill,minmax(7rem,1fr))]'
                  : 'grid-cols-[repeat(auto-fill,minmax(6.5rem,1fr))]',
              )}
            >
              {row.cells.map((cell, index) => (
                <Seat
                  key={cell.seat ?? `gap-${index}`}
                  cell={cell}
                  query={q}
                  print={print}
                />
              ))}
            </div>
          </div>
        ))}
      </div>
    );
  }
  return (
    <div className="space-y-3">
      {chart.rows.length > 0 && rows}
      {chart.unseated.length > 0 && (
        <p className={cn('text-sm', print && 'text-xs text-black')}>
          <span className="font-semibold">
            {t('admin.seating.noSeat', { count: chart.unseated.length })}
          </span>{' '}
          <span className={cn(!print && 'text-muted-foreground')}>
            {format.list(chart.unseated.map(teamLabel))}
          </span>
        </p>
      )}
    </div>
  );
}

/** What a seating gets wrong, a line each: nothing when it is sound. */
export function SeatingIssues({ seating }: { seating: Seating }) {
  const { t } = useTranslation();
  const format = useFormat();
  const names = (teams: readonly SeatedTeam[]) =>
    format.list(teams.map((team) => team.username));
  const issues = [
    ...seating.conflicts.map((c) => ({
      key: `seat ${c.room} ${c.seat}`,
      text: t('admin.seating.issue.seat', {
        // "Hall A · A12", or the seat alone in a contest with no rooms.
        seat: c.room ? `${c.room} · ${c.seat}` : c.seat,
        teams: names(c.teams),
      }),
    })),
    ...seating.machineConflicts.map((c) => ({
      key: `machine ${c.machine}`,
      text: t('admin.seating.issue.machine', {
        machine: c.machine,
        teams: names(c.teams),
      }),
    })),
    ...seating.lookalikeRooms.map((rooms) => ({
      key: `rooms ${rooms[0]}`,
      text: t('admin.seating.issue.rooms', {
        rooms: format.list(rooms.map((room) => `“${room}”`)),
      }),
    })),
  ];
  if (issues.length === 0) return null;
  return (
    <div
      role="alert"
      className="rounded-md border border-amber-500/30 bg-amber-500/10 text-sm text-amber-900 dark:text-amber-200"
    >
      <p className="flex items-center gap-2 px-3 pt-2 font-semibold">
        <TriangleAlert aria-hidden className="h-4 w-4 shrink-0" />
        {t('admin.seating.issues', { count: issues.length })}
      </p>
      <ShowMoreList items={issues} buttonClassName="mx-1 mb-1">
        {(shown) => (
          <ul className="space-y-0.5 px-3 pb-2 pt-1">
            {shown.map((issue) => (
              <li key={issue.key}>{issue.text}</li>
            ))}
          </ul>
        )}
      </ShowMoreList>
    </div>
  );
}

/** A room's name where one is shown: its own, or "No room". */
export function useRoomName() {
  const { t } = useTranslation();
  return (room: string | null) => room ?? t('admin.seating.noRoom');
}

/**
 * Prints `rooms`, a page each, once mounted, and calls `onDone` when the
 * print dialog closes. The sheet is the only thing on the page while it
 * prints (`.print-sheet` in App.css).
 */
export function SeatChartPrint({
  title,
  rooms,
  onDone,
}: {
  /** The contest's title, at the top of every page. */
  title: string;
  rooms: readonly RoomChart[];
  onDone: () => void;
}) {
  const { t } = useTranslation();
  const roomName = useRoomName();
  useEffect(() => {
    const root = document.documentElement;
    root.classList.add('printing-sheet');
    const done = () => onDone();
    window.addEventListener('afterprint', done);
    window.print();
    return () => {
      window.removeEventListener('afterprint', done);
      root.classList.remove('printing-sheet');
    };
    // Printed once, as mounted.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  return createPortal(
    <div className="print-sheet bg-white text-black">
      {/* A room is wider than it is deep. */}
      {/* eslint-disable-next-line i18next/no-literal-string */}
      <style>{'@page { size: landscape; margin: 10mm; }'}</style>
      {rooms.map((chart) => (
        <section
          key={chart.room ?? ''}
          className="break-after-page space-y-3 last:break-after-auto"
        >
          <header className="flex items-baseline justify-between gap-4 border-b border-black pb-1">
            <h1 className="text-2xl font-bold">{roomName(chart.room)}</h1>
            <p className="text-sm">
              {title}
              {' · '}
              {t('admin.seating.teamCount', { count: chart.teams })}
            </p>
          </header>
          <RoomChartView chart={chart} print />
        </section>
      ))}
    </div>,
    document.body,
  );
}
