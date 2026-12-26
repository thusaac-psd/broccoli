import { useFormat, useTranslation } from '@broccoli/web-sdk/i18n';
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
  ShowMoreList,
} from '@broccoli/web-sdk/ui';
import { cn } from '@broccoli/web-sdk/utils';
import { TriangleAlert } from 'lucide-react';
import { type ReactNode, useEffect } from 'react';
import { createPortal } from 'react-dom';

import {
  type ChartCell,
  type ChartRow,
  columnBlocks,
  type RoomChart,
  type SeatedTeam,
  type Seating,
  seatSlots,
  teamLabel,
  teamMatches,
} from '@/features/admin/seat-plan';

/**
 * The most columns a printed row holds: more, and a seat on a landscape A4
 * page is too narrow to read a team's name in.
 */
const PRINT_COLUMNS_MAX = 12;

/** Who a team is, a line for each thing known of it. */
function TeamDetails({ team }: { team: SeatedTeam }) {
  const { t } = useTranslation();
  const format = useFormat();
  const lines = [
    [t('auth.username'), team.username],
    [t('admin.participants.organization'), team.organization],
    [t('admin.participants.shortName'), team.short_name],
    [
      t('admin.participants.members'),
      team.members?.length ? format.list(team.members) : null,
    ],
    [t('admin.participants.machine'), team.machine],
  ].filter((line): line is [string, string] => !!line[1]);
  return (
    <div className="space-y-1.5">
      <p className="break-words font-semibold">{team.display_name}</p>
      <dl className="grid grid-cols-[auto_1fr] gap-x-3 gap-y-0.5">
        {lines.map(([label, value]) => (
          <div key={label} className="contents">
            <dt className="text-muted-foreground">{label}</dt>
            <dd className="min-w-0 break-words">{value}</dd>
          </div>
        ))}
      </dl>
    </div>
  );
}

/** A button of the chart that opens who `teams` are, named by `place`. */
function TeamsPopover({
  place,
  teams,
  children,
}: {
  /** Where they sit, as the popover's heading. */
  place: string;
  teams: readonly SeatedTeam[];
  /** The button itself. */
  children: ReactNode;
}) {
  return (
    <Popover>
      <PopoverTrigger asChild>{children}</PopoverTrigger>
      <PopoverContent
        aria-label={place}
        className="max-h-80 w-80 max-w-[calc(100vw-2rem)] space-y-3 overflow-y-auto p-3 text-sm"
      >
        <p className="text-xs text-muted-foreground">{place}</p>
        {teams.map((team) => (
          <TeamDetails key={team.username} team={team} />
        ))}
      </PopoverContent>
    </Popover>
  );
}

const SEAT_FOCUS =
  'transition-colors hover:bg-muted focus-visible:outline-hidden focus-visible:ring-2 focus-visible:ring-ring data-[state=open]:bg-muted';

function Seat({
  cell,
  room,
  query,
  print,
}: {
  cell: ChartCell;
  room: string | null;
  /** The search; a seat it does not find is dimmed. */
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
  const found = cell.teams.some((team) => teamMatches(team, query));
  const content = (
    <>
      <span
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
      </span>
      {cell.teams.map((team) => (
        <span key={team.username} className="block min-w-0">
          <span
            className={cn(
              'text-sm font-medium',
              // Two teams on a seat take a line each, so the row stays low.
              clash ? 'block truncate' : 'line-clamp-2 break-words',
              print && 'text-xs text-black',
            )}
          >
            {teamLabel(team)}
          </span>
          {print && team.organization && (
            <span className="block truncate text-[10px] text-neutral-600">
              {team.organization}
            </span>
          )}
        </span>
      ))}
    </>
  );
  const box =
    'block w-full min-w-0 rounded-md border px-1.5 py-1 text-left leading-tight';
  if (print) {
    return (
      <div data-seat={cell.seat} className={cn(box, 'border-neutral-500')}>
        {content}
      </div>
    );
  }
  return (
    <TeamsPopover
      place={room ? `${room} · ${cell.seat}` : cell.seat}
      teams={cell.teams}
    >
      <button
        type="button"
        data-seat={cell.seat}
        data-found={found || undefined}
        className={cn(
          box,
          // The text starts at the top, so one line reads along a row.
          'flex flex-col justify-start',
          clash ? 'border-destructive/60 bg-destructive/10' : 'bg-card',
          SEAT_FOCUS,
          query.trim() !== '' && !found && 'opacity-35',
          found && 'ring-2 ring-primary',
        )}
      >
        {content}
      </button>
    </TeamsPopover>
  );
}

/** A row's name at its start, as wide as the longest in the room. */
function RowLabel({
  label,
  print,
  gridRow,
}: {
  label: string;
  print: boolean;
  /** Its line in the room's grid, where the room is one. */
  gridRow?: number;
}) {
  return (
    <div
      style={gridRow === undefined ? undefined : { gridRow, gridColumn: 1 }}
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
 * Rows that share their numbering as one grid, from seat `first` to `last`:
 * seat 5 of each row stands in one column. Every cell names its line and
 * column, so a short row ends where its last seat is and the next one starts
 * a line of its own.
 */
function AlignedRows({
  rows,
  columns: { first, last },
  labelled,
  print,
  seat,
}: {
  rows: readonly ChartRow[];
  columns: { first: number; last: number };
  labelled: boolean;
  print: boolean;
  seat: (cell: ChartCell) => ReactNode;
}) {
  const lead = labelled ? 2 : 1;
  const shown = rows.flatMap((row) => {
    const slots = seatSlots(row.cells).filter(
      ([cell]) => cell!.number! >= first && cell!.number! <= last,
    );
    return slots.length > 0 ? [{ label: row.label, slots }] : [];
  });
  return (
    <div
      className={cn('grid gap-1', print && 'break-inside-avoid pr-px')}
      style={{
        gridTemplateColumns: `${labelled ? 'auto ' : ''}repeat(${last - first + 1}, minmax(${print ? '0' : '5.5rem'}, 1fr))`,
      }}
    >
      {shown.map((row, index) => (
        <div key={row.label} className="contents">
          {labelled && (
            <RowLabel label={row.label} print={print} gridRow={index + 1} />
          )}
          {row.slots.map((slot) => {
            const number = slot[0]!.number!;
            return (
              <div
                key={number}
                className="grid min-w-0 gap-1"
                style={{
                  gridRow: index + 1,
                  gridColumn: number - first + lead,
                }}
              >
                {slot.map((cell) => (
                  <div key={cell.seat} className="grid min-w-0">
                    {seat(cell)}
                  </div>
                ))}
              </div>
            );
          })}
        </div>
      ))}
    </div>
  );
}

/**
 * One room as its rows of seats. Rows that share their numbering are one
 * grid, so seat 5 of each row lines up as in the room and the chart scrolls
 * sideways on a narrow screen; on paper a wide one goes on in blocks, each
 * with its rows' names. Otherwise each row wraps.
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
  const roomName = useRoomName();
  const labelled = chart.rows.some((row) => row.label !== '');
  const seat = (cell: ChartCell) => (
    <Seat cell={cell} room={chart.room} query={query} print={print} />
  );
  let rows;
  if (chart.columns) {
    const blocks = print
      ? columnBlocks(chart.columns, PRINT_COLUMNS_MAX)
      : [chart.columns];
    rows = (
      <div className={cn(print ? 'space-y-4' : 'overflow-x-auto p-0.5')}>
        {blocks.map((columns) => (
          <AlignedRows
            key={columns.first}
            rows={chart.rows}
            columns={columns}
            labelled={labelled}
            print={print}
            seat={seat}
          />
        ))}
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
              {row.cells.map((cell) => (
                <div
                  key={cell.seat ?? `gap ${cell.number}`}
                  className="grid min-w-0"
                >
                  {seat(cell)}
                </div>
              ))}
            </div>
          </div>
        ))}
      </div>
    );
  }
  const noSeat = t('admin.seating.noSeat', { count: chart.unseated.length });
  return (
    <div className="space-y-3">
      {chart.rows.length > 0 && rows}
      {chart.unseated.length > 0 &&
        (print ? (
          <p className="text-xs text-black">
            <span className="font-semibold">{noSeat}</span>{' '}
            {format.list(chart.unseated.map(teamLabel))}
          </p>
        ) : (
          <div className="space-y-1.5 text-sm">
            <p className="font-semibold">{noSeat}</p>
            <ul className="flex flex-wrap gap-1">
              {chart.unseated.map((team) => {
                const found = teamMatches(team, query);
                return (
                  <li key={team.username} className="min-w-0">
                    <TeamsPopover place={roomName(chart.room)} teams={[team]}>
                      <button
                        type="button"
                        data-found={found || undefined}
                        className={cn(
                          'max-w-full truncate rounded-md border bg-card px-1.5 py-1 text-left',
                          SEAT_FOCUS,
                          query.trim() !== '' && !found && 'opacity-35',
                          found && 'ring-2 ring-primary',
                        )}
                      >
                        {teamLabel(team)}
                      </button>
                    </TeamsPopover>
                  </li>
                );
              })}
            </ul>
          </div>
        ))}
    </div>
  );
}

/** What a seating gets wrong, in words, one entry for each thing. */
function useSeatingIssueTexts() {
  const { t } = useTranslation();
  const format = useFormat();
  const names = (teams: readonly SeatedTeam[]) =>
    format.list(teams.map((team) => team.username));
  return (seating: Seating) => [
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
}

/**
 * What a change to one seat gets wrong, in a line for each thing, for the
 * editor it is made in: nothing when it is sound.
 */
export function SeatWarning({ seating }: { seating: Seating }) {
  const issues = useSeatingIssueTexts()(seating);
  if (issues.length === 0) return null;
  return (
    <div role="alert" className="text-xs text-amber-800 dark:text-amber-300">
      {issues.map((issue) => (
        <p key={issue.key} className="break-words">
          {issue.text}
        </p>
      ))}
    </div>
  );
}

/** What a seating gets wrong, a line each: nothing when it is sound. */
export function SeatingIssues({ seating }: { seating: Seating }) {
  const { t } = useTranslation();
  const issues = useSeatingIssueTexts()(seating);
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
