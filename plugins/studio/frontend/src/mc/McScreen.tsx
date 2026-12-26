import { useServerNow } from '@broccoli/web-sdk/api';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { screenKey, screenParams } from '@broccoli/web-sdk/screen';
import { Button, Input } from '@broccoli/web-sdk/ui';
import { cn } from '@broccoli/web-sdk/utils';
import { useId, useMemo, useState } from 'react';
import { useLocation } from 'react-router';

import { boardCell, runLook, scoreText } from '../cells.ts';
import { stageLine } from '../ceremony.ts';
import { type ClockView, contestClock, formatClock } from '../clock.ts';
import { findTeams, runsOf } from '../console/model.ts';
import { shotDetail } from '../console/shot-detail.ts';
import { notUpdatingFor } from '../feed/stale.ts';
import type { Seats } from '../feed/team-search.ts';
import type { BoardFeed, BoardRow, RunFeed, Shot } from '../feed/types.ts';
import {
  dataAgeMs,
  type Pictures,
  type TeamRuns,
  useScreenFeed,
} from '../feed/use-screen-feed.ts';
import { useTeamRuns } from '../feed/use-team-runs.ts';
import { useHeartbeat } from '../heartbeat.ts';
import { resolveShot } from '../shot.ts';
import { shotName } from '../ShotFrame.tsx';
import { placeOf } from '../standing.ts';
import {
  SuggestionList,
  useReasonText,
  useSuggestionDetail,
} from '../suggestions/SuggestionList.tsx';
import { suggestionsState } from '../suggestions/suggestions.ts';
import { useIssueReports } from '../use-issue-reports.ts';
import { useWakeLock } from '../wake-lock.ts';
import {
  type ProblemCrib,
  problemCribs,
  pronunciations,
  rowOf,
  sameSubject,
  type Subject,
  subjectOf,
  subjectOfSuggestion,
  subjectOnAir,
} from './model.ts';

const TABS = ['teams', 'problems', 'suggestions'] as const;
type Tab = (typeof TABS)[number];

/** Runs of a team the crib lists: the latest, enough to talk about. */
const TEAM_RUNS = 6;

/**
 * The MC's page, on a tablet at the desk: what is on air and what is next,
 * and a crib for every team (how to say its name, school, members, how it
 * stands) and every problem (its idea, the setter's note, who solved it
 * first). It follows what is on air until the MC opens something else.
 * Opened with a desk key at `/screen/contests/{id}/mc#key=bk_…`: it reads
 * the public board as the overlays do, so the MC never says a frozen result,
 * and the desk's notes, which no overlay key reads. It says when it has
 * stopped updating, so the MC never reads an old rank as news.
 */
export function McScreen() {
  const { t } = useTranslation();
  const { pathname } = useLocation();
  const contestId = Number(/\/contests\/(\d+)\//.exec(pathname)?.[1]);
  const params = useMemo(() => screenParams(), []);
  const key = screenKey(params);
  const feed = useScreenFeed(contestId, key, {
    withCrib: true,
    withNext: true,
    withSuggestions: true,
  });
  const now = useServerNow(1000);
  useWakeLock();
  // When the page opened, for reads never answered: the page renders every
  // second with the clock, so the age below stays current.
  const [openedAt] = useState(() => performance.now());
  const stale = notUpdatingFor(
    [feed.show, feed.board],
    feed.live === 'live',
    performance.now(),
    openedAt,
  );

  const program = feed.show.data?.program;
  const preview = feed.show.data?.preview;
  const onAir = subjectOnAir(program, feed.ceremony.data);
  const onStage =
    program?.scene === 'ceremony' && feed.ceremony.data
      ? stageLine(feed.ceremony.data)
      : null;
  // A replay on air: the MC says what it shows, the story it replays.
  const aired = feed.show.data?.aired;
  const replaying =
    program?.scene === 'replay' && aired && program.params.team === aired.team
      ? aired
      : null;
  const why = useReasonText(feed.board.data);
  const next = subjectOf(preview);
  const [chosen, setChosen] = useState<Subject>(null);
  const [follow, setFollow] = useState(true);
  const [tab, setTab] = useState<Tab>('teams');
  const shown = follow ? (onAir ?? next ?? chosen) : chosen;

  const source = params.get('source')?.trim() || 'mc';
  useHeartbeat({
    contestId,
    key,
    kind: 'mc',
    source,
    showing: program ? shotName(resolveShot(program, { scene: 'blank' })) : '',
    showVersion: feed.show.data?.version ?? null,
    dataAgeMs: () => dataAgeMs(feed, performance.now()),
  });
  useIssueReports({ contestId, key, source, feed });

  const board = feed.board.data;
  const crib = feed.crib.data;
  const problems = useMemo(() => problemCribs(board, crib), [board, crib]);
  const says = useMemo(() => pronunciations(crib), [crib]);
  const contest = feed.contest.data;
  const clock = contest
    ? contestClock(contest, now, board?.holds_from_seconds)
    : null;

  // Counted on the page's own timer from its last good read: a key hears
  // no change of the list, so the page reads it at a steady pace, and a
  // list that stops arriving shows as stopped even while reads fail.
  const suggestions = suggestionsState(
    feed.suggestions.data,
    feed.suggestions.okAt ?? 0,
    performance.now(),
  );
  const suggestionDetail = useSuggestionDetail(board);
  const places = feed.slates.floor;
  const seats = useMemo<Seats>(
    () => new Map(places?.map((place) => [place.user_id, place])),
    [places],
  );

  const open = (subject: Subject) => {
    setChosen(subject);
    setFollow(false);
  };

  if (!key) {
    return (
      <div className="dark flex min-h-screen items-center justify-center bg-background p-6 text-foreground">
        <p className="max-w-md text-center text-muted-foreground">
          {t('studio.mc.noKey')}
        </p>
      </div>
    );
  }

  return (
    <div
      className="dark flex h-screen flex-col bg-background text-foreground"
      data-testid="mc"
    >
      <header className="flex items-stretch gap-px border-b bg-border max-sm:flex-col">
        <ShotCell
          label={t('studio.mc.onAir')}
          shot={program}
          board={board}
          tone="air"
        />
        <ShotCell
          label={t('studio.mc.next')}
          shot={preview}
          board={board}
          tone="next"
          onOpen={next ? () => open(next) : undefined}
        />
        <ClockCell clock={clock} heldBack={board?.held_back ?? false} />
      </header>
      {replaying ? (
        <p
          data-testid="mc-replay"
          className="border-b bg-muted/40 px-4 py-2 text-base"
        >
          <span className="text-muted-foreground">{t('studio.mc.replay')}</span>{' '}
          <span className="font-semibold">{why(replaying.why)}</span>
        </p>
      ) : null}
      {onStage ? (
        <p
          data-testid="mc-stage"
          className="border-b bg-muted/40 px-4 py-2 text-base"
        >
          <span className="text-muted-foreground">{t('studio.mc.stage')}</span>{' '}
          <span className="font-semibold">{onStage.row.display_name}</span>
          {' · '}
          {onStage.kind === 'placed'
            ? t('studio.screen.ceremony.placed', { rank: onStage.rank })
            : onStage.kind === 'awarded'
              ? t(onStage.labelKey)
              : t(`studio.screen.ceremony.${onStage.kind}`, {
                  label: onStage.label,
                })}
        </p>
      ) : null}
      {stale !== null ? (
        <p
          role="alert"
          data-testid="mc-stale"
          className="border-b border-amber-500/60 bg-amber-500/15 px-4 py-2 text-sm font-medium text-amber-200"
        >
          {t('studio.mc.stale', { seconds: Math.floor(stale / 1000) })}
        </p>
      ) : null}
      <div className="grid min-h-0 flex-1 grid-rows-[minmax(0,2fr)_minmax(0,3fr)] lg:grid-cols-[minmax(0,2fr)_minmax(0,3fr)] lg:grid-rows-1">
        <section className="flex min-h-0 flex-col border-b lg:border-r lg:border-b-0">
          <div
            role="tablist"
            aria-label={t('studio.mc.lists')}
            className="flex gap-1 border-b p-2"
          >
            {TABS.map((name) => (
              <button
                key={name}
                type="button"
                role="tab"
                aria-selected={tab === name}
                onClick={() => setTab(name)}
                className={cn(
                  'rounded-md px-3 py-1.5 text-sm',
                  tab === name
                    ? 'bg-accent font-semibold'
                    : 'text-muted-foreground hover:bg-accent/60',
                )}
              >
                {t(`studio.mc.${name}`)}
              </button>
            ))}
          </div>
          {tab === 'suggestions' ? (
            <div className="min-h-0 flex-1 overflow-y-auto p-2">
              <SuggestionList
                state={suggestions}
                board={board}
                setupHref={null}
                pickLabel={(what) => t('studio.mc.openSuggestion', { what })}
                onPick={(suggestion) => {
                  const subject = subjectOfSuggestion(suggestion);
                  if (subject) open(subject);
                }}
                detail={suggestionDetail}
                opens={(suggestion) => subjectOfSuggestion(suggestion) !== null}
              />
            </div>
          ) : tab === 'teams' ? (
            <TeamList
              rows={board?.rows ?? []}
              standingsHidden={board?.full === false}
              says={says}
              seats={seats}
              shown={shown}
              onAir={onAir}
              next={next}
              onOpen={(userId) => open({ kind: 'team', userId })}
            />
          ) : (
            <ProblemList
              problems={problems}
              shown={shown}
              onAir={onAir}
              next={next}
              onOpen={(label) => open({ kind: 'problem', label })}
            />
          )}
        </section>
        <section className="min-h-0 overflow-y-auto p-4 lg:p-6">
          <div className="mb-3 flex min-h-8 items-center gap-2">
            {shown && sameSubject(shown, onAir) ? (
              <Tag tone="air">{t('studio.mc.onAir')}</Tag>
            ) : shown && sameSubject(shown, next) ? (
              <Tag tone="next">{t('studio.mc.next')}</Tag>
            ) : null}
            {!follow ? (
              <Button
                type="button"
                variant="outline"
                size="sm"
                className="ml-auto"
                onClick={() => setFollow(true)}
              >
                {t('studio.mc.follow')}
              </Button>
            ) : null}
          </div>
          {shown?.kind === 'team' ? (
            <TeamCrib
              board={board}
              row={rowOf(board, shown.userId)}
              runs={feed.runs.data}
              teamRuns={feed.teamRuns}
              pronunciation={says.get(shown.userId)}
              pictures={feed.pictures}
            />
          ) : shown?.kind === 'problem' ? (
            <ProblemCribView
              problem={problems.find((p) => p.label === shown.label)}
              before={clock?.state === 'before'}
            />
          ) : (
            <p className="text-muted-foreground">{t('studio.mc.pick')}</p>
          )}
        </section>
      </div>
    </div>
  );
}

function Tag({
  tone,
  children,
}: {
  tone: 'air' | 'next';
  children: React.ReactNode;
}) {
  return (
    <span
      className={cn(
        'shrink-0 whitespace-nowrap rounded-sm px-1.5 py-0.5 text-xs font-semibold',
        tone === 'air' ? 'bg-red-600 text-white' : 'bg-emerald-600 text-white',
      )}
    >
      {children}
    </span>
  );
}

/** The mark of a team or problem on air or up next, in a list. */
function SubjectTag({
  subject,
  onAir,
  next,
}: {
  subject: Subject;
  onAir: Subject;
  next: Subject;
}) {
  const { t } = useTranslation();
  if (sameSubject(subject, onAir)) {
    return <Tag tone="air">{t('studio.mc.onAir')}</Tag>;
  }
  if (sameSubject(subject, next)) {
    return <Tag tone="next">{t('studio.mc.next')}</Tag>;
  }
  return null;
}

/** What is on air or next: its scene, and the team or problem it shows.
    Pressed, it opens that in the crib. */
function ShotCell({
  label,
  shot,
  board,
  tone,
  onOpen,
}: {
  label: string;
  shot: Shot | undefined;
  board: BoardFeed | null;
  tone: 'air' | 'next';
  onOpen?: () => void;
}) {
  const { t } = useTranslation();
  const scene = shot?.scene;
  const known = scene && /^[a-z-]+$/.test(scene);
  const detail = shot ? shotDetail(shot, board) : null;
  const Cell = onOpen ? 'button' : 'div';
  return (
    <Cell
      type={onOpen ? 'button' : undefined}
      onClick={onOpen}
      className={cn(
        'flex min-w-0 flex-1 items-center gap-2 bg-background px-4 py-2 text-left',
        onOpen && 'hover:bg-accent',
      )}
      data-cell={tone}
    >
      <Tag tone={tone}>{label}</Tag>
      <span className="truncate text-lg font-semibold">
        {known
          ? t(`studio.console.scenes.${scene}`, { defaultValue: scene })
          : '–'}
        {detail ? ` · ${detail}` : ''}
      </span>
    </Cell>
  );
}

function ClockCell({
  clock,
  heldBack,
}: {
  clock: ClockView | null;
  heldBack: boolean;
}) {
  const { t } = useTranslation();
  return (
    <div className="flex items-center gap-3 bg-background px-4 py-2 tabular-nums">
      <span className="text-sm text-muted-foreground">
        {clock?.state === 'paused'
          ? t('studio.screen.bar.paused')
          : clock?.state === 'before'
            ? t('studio.screen.bar.toStart')
            : t('studio.screen.bar.left')}
      </span>
      <span className="text-lg font-semibold">
        {clock === null
          ? '–'
          : clock.state === 'ended'
            ? t('studio.screen.bar.ended')
            : formatClock(clock.leftMs)}
      </span>
      {heldBack ? (
        <span className="rounded-sm bg-blue-600 px-1.5 py-0.5 text-xs font-semibold text-white">
          {t('studio.screen.bar.held')}
        </span>
      ) : null}
    </div>
  );
}

function TeamList({
  rows,
  says,
  seats,
  shown,
  onAir,
  next,
  onOpen,
  standingsHidden,
}: {
  rows: BoardRow[];
  says: Map<number, string>;
  seats: Seats;
  shown: Subject;
  onAir: Subject;
  next: Subject;
  onOpen: (userId: number) => void;
  /** The contest keeps its standings from the public, so none is listed. */
  standingsHidden: boolean;
}) {
  const { t } = useTranslation();
  const [query, setQuery] = useState('');
  const id = useId();
  const listed = query.trim()
    ? findTeams(rows, query, rows.length, seats)
    : rows;
  return (
    <>
      <div className="border-b p-2">
        <Input
          id={id}
          value={query}
          aria-label={t('studio.mc.search')}
          placeholder={t('studio.console.field.teamHint')}
          onChange={(event) => setQuery(event.target.value)}
        />
      </div>
      {standingsHidden && rows.length === 0 ? (
        <p className="p-3 text-sm text-muted-foreground">
          {t('studio.mc.standingsHidden')}
        </p>
      ) : null}
      <ul
        className="min-h-0 flex-1 divide-y overflow-y-auto"
        aria-label={t('studio.mc.teams')}
      >
        {listed.map((row) => {
          const subject: Subject = { kind: 'team', userId: row.user_id };
          return (
            <li key={row.user_id}>
              <button
                type="button"
                aria-current={sameSubject(subject, shown) || undefined}
                onClick={() => onOpen(row.user_id)}
                className={cn(
                  'flex w-full items-center gap-3 px-3 py-2 text-left hover:bg-accent/60',
                  sameSubject(subject, shown) && 'bg-accent',
                )}
              >
                <span className="w-8 shrink-0 text-right tabular-nums text-muted-foreground">
                  {placeOf(row) ?? '–'}
                </span>
                <span className="min-w-0 flex-1">
                  <span className="block truncate font-medium">
                    {row.display_name}
                  </span>
                  <span className="block truncate text-xs text-muted-foreground">
                    {[row.organization, says.get(row.user_id)]
                      .filter(Boolean)
                      .join(' · ')}
                  </span>
                </span>
                <SubjectTag subject={subject} onAir={onAir} next={next} />
              </button>
            </li>
          );
        })}
      </ul>
    </>
  );
}

function ProblemList({
  problems,
  shown,
  onAir,
  next,
  onOpen,
}: {
  problems: ProblemCrib[];
  shown: Subject;
  onAir: Subject;
  next: Subject;
  onOpen: (label: string) => void;
}) {
  const { t } = useTranslation();
  return (
    <ul
      className="min-h-0 flex-1 divide-y overflow-y-auto"
      aria-label={t('studio.mc.problems')}
    >
      {problems.map((problem) => {
        const subject: Subject = { kind: 'problem', label: problem.label };
        return (
          <li key={problem.id}>
            <button
              type="button"
              aria-current={sameSubject(subject, shown) || undefined}
              onClick={() => onOpen(problem.label)}
              className={cn(
                'flex w-full items-center gap-3 px-3 py-2 text-left hover:bg-accent/60',
                sameSubject(subject, shown) && 'bg-accent',
              )}
            >
              <span className="w-8 shrink-0 text-center font-semibold">
                {problem.label}
              </span>
              <span className="min-w-0 flex-1">
                <span className="block truncate font-medium">
                  {problem.title ?? problem.idea}
                </span>
                {problem.title && problem.idea ? (
                  <span className="block truncate text-xs text-muted-foreground">
                    {problem.idea}
                  </span>
                ) : null}
              </span>
              {problem.counted ? (
                <span className="shrink-0 text-sm tabular-nums text-muted-foreground">
                  {t('studio.mc.solvedOf', {
                    solved: problem.solved,
                    tried: problem.tried,
                  })}
                </span>
              ) : null}
              <SubjectTag subject={subject} onAir={onAir} next={next} />
            </button>
          </li>
        );
      })}
    </ul>
  );
}

function TeamCrib({
  board,
  row,
  runs,
  teamRuns,
  pronunciation,
  pictures,
}: {
  board: BoardFeed | null;
  row: BoardRow | undefined;
  /** The contest's latest runs, which stand in until the team's own are
      read. */
  runs: RunFeed | null;
  teamRuns: TeamRuns;
  pronunciation: string | undefined;
  pictures: Pictures;
}) {
  const { t } = useTranslation();
  const own = useTeamRuns(teamRuns, row?.user_id ?? 0, !row);
  if (!board || !row) {
    return <p className="text-muted-foreground">{t('studio.mc.noTeam')}</p>;
  }
  const logo = pictures(row.logo_hash);
  const photo = pictures(row.photo_hash);
  const history = own ?? runs;
  const recent = runsOf(history, row.user_id).slice(0, TEAM_RUNS);
  return (
    <article className="flex flex-col gap-4" data-testid="mc-team">
      <div className="flex gap-4">
        {logo ? (
          <img
            src={logo}
            alt=""
            className="h-16 w-16 shrink-0 rounded bg-white object-contain p-1"
          />
        ) : null}
        <div className="min-w-0">
          <h2 className="text-3xl font-semibold leading-tight">
            {row.display_name}
          </h2>
          {pronunciation ? (
            <p className="text-2xl text-amber-300" data-testid="mc-says">
              {pronunciation}
            </p>
          ) : null}
          <p className="text-lg text-muted-foreground">
            {[row.organization, row.short_name].filter(Boolean).join(' · ')}
          </p>
        </div>
      </div>
      {row.members && row.members.length > 0 ? (
        <p className="text-xl">{row.members.join(' · ')}</p>
      ) : null}
      <dl className="flex flex-wrap gap-px overflow-hidden rounded-md border bg-border">
        <Stat
          label={t('studio.screen.board.rank')}
          value={placeOf(row) ?? '–'}
        />
        {row.score !== undefined ? (
          <Stat
            label={t('studio.screen.board.score')}
            value={scoreText(row.score)}
          />
        ) : (
          <>
            <Stat
              label={t('studio.screen.board.solved')}
              value={row.solved ?? 0}
            />
            <Stat
              label={t('studio.screen.board.penalty')}
              value={row.penalty_minutes ?? 0}
            />
          </>
        )}
        {board.held_back ? (
          <Stat
            label={t('studio.console.status.freeze')}
            value={t('studio.screen.board.held')}
          />
        ) : null}
      </dl>
      <div className="flex flex-wrap gap-1.5">
        {board.problems.map((problem, j) => {
          const cell = row.cells[j];
          const look = cell ? boardCell(cell) : null;
          return (
            <div
              key={problem.id}
              className="flex w-12 flex-col items-center gap-0.5"
            >
              <span className="text-xs text-muted-foreground">
                {problem.label}
              </span>
              <span
                className={cn(
                  'flex h-8 w-full items-center justify-center rounded-sm text-sm font-semibold',
                  look?.kind === 'first' && 'bg-emerald-100 text-emerald-900',
                  look?.kind === 'ok' && 'bg-emerald-700 text-white',
                  look?.kind === 'no' && 'bg-red-700 text-white',
                  look?.kind === 'wait' && 'bg-blue-600 text-white',
                  look?.kind === 'part' && 'bg-muted',
                  !look && 'bg-muted/50',
                )}
              >
                {look?.sign ?? ''}
              </span>
            </div>
          );
        })}
      </div>
      {recent.length > 0 ? (
        <div className="flex flex-col gap-1">
          <h3 className="text-sm font-semibold">
            {t('studio.screen.team.runs')}
          </h3>
          <ul className="divide-y rounded-md border">
            {recent.map((run) => {
              const look = runLook(run, history?.held_back ?? false);
              return (
                <li key={run.id} className="flex items-center gap-3 px-3 py-2">
                  <span className="w-6 font-semibold">{run.label}</span>
                  <span className="flex-1">
                    {look.score !== undefined
                      ? t('studio.screen.run.scored', { score: look.score })
                      : t(`studio.screen.run.${look.says}`)}
                  </span>
                  <span className="text-sm tabular-nums text-muted-foreground">
                    {t('studio.screen.team.minute', {
                      minute: Math.floor(run.contest_seconds / 60),
                    })}
                  </span>
                </li>
              );
            })}
          </ul>
        </div>
      ) : null}
      {photo ? (
        <img src={photo} alt="" className="w-full max-w-xl rounded-md" />
      ) : null}
    </article>
  );
}

function ProblemCribView({
  problem,
  before,
}: {
  problem: ProblemCrib | undefined;
  /** Before the start the server keeps titles and notes back from the
      desk: none is shown, and none is missing. */
  before: boolean;
}) {
  const { t } = useTranslation();
  if (!problem) {
    return <p className="text-muted-foreground">{t('studio.mc.noProblem')}</p>;
  }
  return (
    <article className="flex flex-col gap-4" data-testid="mc-problem">
      <h2 className="text-3xl font-semibold leading-tight">
        {problem.label}
        {problem.title ? ` · ${problem.title}` : ''}
      </h2>
      {problem.idea ? (
        <p className="text-2xl text-amber-300">{problem.idea}</p>
      ) : (
        <p className="text-muted-foreground">
          {t(before ? 'studio.mc.notesAtStart' : 'studio.mc.noIdea')}
        </p>
      )}
      {problem.note ? (
        <p className="whitespace-pre-wrap text-lg">{problem.note}</p>
      ) : null}
      {problem.counted ? (
        <dl className="flex flex-wrap gap-px overflow-hidden rounded-md border bg-border">
          <Stat
            label={t('studio.screen.stats.solved')}
            value={problem.solved}
          />
          <Stat label={t('studio.screen.stats.tried')} value={problem.tried} />
          <Stat
            label={t('studio.screen.stats.first')}
            value={
              problem.first
                ? problem.first.minute !== undefined
                  ? `${problem.first.row.display_name} · ${t('studio.screen.team.minute', { minute: problem.first.minute })}`
                  : problem.first.row.display_name
                : '–'
            }
          />
        </dl>
      ) : null}
    </article>
  );
}

function Stat({ label, value }: { label: string; value: React.ReactNode }) {
  return (
    <div className="min-w-24 flex-1 bg-background px-3 py-2">
      <dt className="text-xs text-muted-foreground">{label}</dt>
      <dd className="text-xl font-semibold tabular-nums">{value}</dd>
    </div>
  );
}
