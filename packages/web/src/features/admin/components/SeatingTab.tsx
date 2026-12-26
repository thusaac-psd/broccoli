import { useTranslation } from '@broccoli/web-sdk/i18n';
import {
  Button,
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
  SearchInput,
} from '@broccoli/web-sdk/ui';
import { cn } from '@broccoli/web-sdk/utils';
import { ChevronDown, Download, Printer, Upload } from 'lucide-react';
import { type ReactNode, useMemo, useState } from 'react';

import { CountStrip } from '@/features/admin/components/CountStrip';
import {
  RoomChartView,
  SeatChartPrint,
  SeatingIssues,
  useRoomName,
} from '@/features/admin/components/SeatChart';
import {
  readSeating,
  type RoomChart,
  type SeatedTeam,
  seatingProblemCount,
  teamMatches,
} from '@/features/admin/seat-plan';

/**
 * The rooms of a seating to pick one from, each with how many teams it
 * holds, and the picked room's chart under them.
 */
export function SeatingRooms({
  teams,
  title,
  actions,
  empty,
  summary = true,
}: {
  teams: readonly SeatedTeam[];
  /** The contest's title, printed on each room's page. */
  title: string;
  /** Controls beside the search and the print button. */
  actions?: ReactNode;
  /** Shown in place of a chart when no team has a room or a seat. */
  empty: ReactNode;
  /** Whether the counts and what is wrong lead the charts. */
  summary?: boolean;
}) {
  const { t } = useTranslation();
  const roomName = useRoomName();
  const seating = useMemo(() => readSeating(teams), [teams]);
  const [picked, setPicked] = useState<string | null | undefined>(undefined);
  const [query, setQuery] = useState('');
  const [printing, setPrinting] = useState<readonly RoomChart[] | null>(null);

  const placed =
    seating.rooms.some((room) => room.room !== null) || seating.seated > 0;
  const room = seating.rooms.find((r) => r.room === picked) ?? seating.rooms[0];
  const problems = seatingProblemCount(seating);
  /** How many of a room's teams a search finds. */
  const matches = (r: RoomChart, text: string) =>
    r.rows
      .flatMap((row) => row.cells.flatMap((cell) => cell.teams))
      .concat(r.unseated)
      .filter((team) => teamMatches(team, text)).length;
  const searching = query.trim() !== '';

  /** Searches every room, and opens the first with a match when the open one
      has none. A room picked afterwards stays open. */
  const search = (text: string) => {
    setQuery(text);
    if (!room || matches(room, text) > 0) return;
    const first = seating.rooms.find((r) => matches(r, text) > 0);
    if (first) setPicked(first.room);
  };

  return (
    <div className="space-y-3">
      {summary && (
        <CountStrip
          cells={[
            { label: t('admin.seating.teams'), value: seating.total },
            {
              label: t('admin.seating.seated'),
              value: seating.seated,
            },
            {
              label: t('admin.seating.rooms'),
              value: seating.rooms.filter((r) => r.room !== null).length,
            },
            {
              label: t('admin.seating.problems'),
              value: problems,
              warn: problems > 0,
            },
          ]}
        />
      )}
      {summary && <SeatingIssues seating={seating} />}
      {!placed || !room ? (
        empty
      ) : (
        <>
          <div className="flex flex-wrap items-center gap-2">
            <div
              role="tablist"
              aria-label={t('admin.seating.rooms')}
              className="flex min-w-0 flex-wrap gap-1"
            >
              {seating.rooms.map((r) => (
                <button
                  key={r.room ?? ''}
                  type="button"
                  role="tab"
                  aria-selected={r === room}
                  onClick={() => setPicked(r.room)}
                  className={cn(
                    'inline-flex h-8 items-center gap-1.5 rounded-md border px-2.5 text-sm transition-colors',
                    r === room
                      ? 'border-primary bg-primary/10 font-semibold text-foreground'
                      : 'text-muted-foreground hover:bg-muted',
                    searching && matches(r, query) === 0 && 'opacity-50',
                  )}
                >
                  <span className="max-w-40 truncate">{roomName(r.room)}</span>
                  <span className="tabular-nums text-xs">
                    {searching ? `${matches(r, query)}/${r.teams}` : r.teams}
                  </span>
                </button>
              ))}
            </div>
            <div className="ml-auto flex flex-wrap items-center gap-2">
              <SearchInput
                type="search"
                value={query}
                onChange={search}
                placeholder={t('admin.seating.find')}
                className="w-52"
              />
              {actions}
              <DropdownMenu>
                <DropdownMenuTrigger asChild>
                  <Button variant="outline" size="sm">
                    <Printer className="mr-1.5 h-4 w-4" />
                    {t('admin.seating.print')}
                    <ChevronDown className="ml-1 h-4 w-4" />
                  </Button>
                </DropdownMenuTrigger>
                <DropdownMenuContent align="end">
                  <DropdownMenuItem onSelect={() => setPrinting([room])}>
                    {t('admin.seating.printRoom', {
                      room: roomName(room.room),
                    })}
                  </DropdownMenuItem>
                  <DropdownMenuItem
                    onSelect={() =>
                      // A room whose seats are not numbered yet still needs
                      // its list on the door; teams with no room have none.
                      setPrinting(
                        seating.rooms.filter(
                          (r) => r.room !== null || r.seated > 0,
                        ),
                      )
                    }
                  >
                    {t('admin.seating.printAll')}
                  </DropdownMenuItem>
                </DropdownMenuContent>
              </DropdownMenu>
            </div>
          </div>
          <div role="tabpanel" aria-label={roomName(room.room)}>
            <RoomChartView chart={room} query={query} />
          </div>
        </>
      )}
      {printing && (
        <SeatChartPrint
          title={title}
          rooms={printing}
          onDone={() => setPrinting(null)}
        />
      )}
    </div>
  );
}

/** A contest's seating: its rooms as charts, what is wrong with it, and the
    ways to change or print it. */
export function SeatingTab({
  title,
  teams,
  onImport,
  onDownload,
}: {
  title: string;
  teams: readonly SeatedTeam[];
  onImport: () => void;
  /** Saves the seat plan as a CSV the import reads back. */
  onDownload: () => void;
}) {
  const { t } = useTranslation();
  return (
    <SeatingRooms
      teams={teams}
      title={title}
      actions={
        <Button variant="outline" size="sm" onClick={onDownload}>
          <Download className="mr-1.5 h-4 w-4" />
          {t('admin.seating.download')}
        </Button>
      }
      empty={
        <div className="flex flex-col items-start gap-3 rounded-md border border-dashed px-4 py-6 text-sm">
          <p className="text-muted-foreground">{t('admin.seating.empty')}</p>
          <Button size="sm" onClick={onImport}>
            <Upload className="mr-1.5 h-4 w-4" />
            {t('admin.participants.action.importTeams')}
          </Button>
        </div>
      }
    />
  );
}
