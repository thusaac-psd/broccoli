import { useApiClient } from '@broccoli/web-sdk/api';
import { useAuth } from '@broccoli/web-sdk/auth';
import {
  loadedData,
  pollInterval,
  useQueryState,
} from '@broccoli/web-sdk/hooks';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { SYSTEM_ADMIN } from '@broccoli/web-sdk/permissions';
import {
  Button,
  EmptyState,
  QueryView,
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '@broccoli/web-sdk/ui';
import { useQuery } from '@tanstack/react-query';
import { ChevronDown, Lock, Pause, Play, ScrollText } from 'lucide-react';
import {
  memo,
  type RefObject,
  useEffect,
  useMemo,
  useRef,
  useState,
} from 'react';
import { useSearchParams } from 'react-router';

import { WorkerPicker } from '@/features/system/components/WorkerPicker';
import type {
  LogLevel,
  NodeLogLine,
  ServerReadiness,
} from '@/features/system/types';

import { type LogNode, logNodeParam, parseLogNode } from '../log-node';
import { highlightLog, type LogTokenKind, searchPattern } from '../log-syntax';
import { useDebounced } from '../use-debounced';
import { SearchBox } from './OpsFilters';

/** Lines one read shows at first: the latest that match. */
const LIMIT = 500;
/** Lines a node holds at most, all of which a reader can ask for. */
const ALL = 2000;

const LEVELS = ['all', 'info', 'warn', 'error'] as const;
type LevelFilter = (typeof LEVELS)[number];
const LEVEL_LABEL = {
  all: 'ops.logs.level.all',
  info: 'ops.logs.level.info',
  warn: 'ops.logs.level.warn',
  error: 'ops.logs.level.error',
} as const;

/** How a line of each level stands out from the lines around it. */
const LEVEL_LINE: Record<LogLevel, string> = {
  trace: 'text-muted-foreground',
  debug: 'text-muted-foreground',
  info: '',
  warn: 'bg-amber-500/10',
  error: 'bg-destructive/10',
};

/** The colour of a line's own level word. */
const LEVEL_WORD: Record<LogLevel, string> = {
  trace: 'text-muted-foreground',
  debug: 'text-muted-foreground',
  info: 'text-emerald-700 dark:text-emerald-400',
  warn: 'font-semibold text-amber-700 dark:text-amber-300',
  error: 'font-semibold text-destructive',
};

const TOKEN_TEXT: Record<Exclude<LogTokenKind, 'level'>, string> = {
  time: 'text-muted-foreground',
  span: 'text-fuchsia-700 dark:text-fuchsia-300',
  key: 'text-sky-700 dark:text-sky-300',
  string: 'text-emerald-700 dark:text-emerald-300',
  number: 'text-violet-700 dark:text-violet-300',
  literal: 'text-orange-700 dark:text-orange-300',
};

const MATCH = 'rounded-sm bg-yellow-300/70 dark:bg-yellow-500/40';

/**
 * The recent log of one server or worker, read from its memory when asked:
 * what `docker compose logs` shows on the machine, without a shell on it.
 * Each node keeps only its latest lines, so this is for what just happened.
 */
export function LogsPanel({ servers }: { servers: ServerReadiness[] }) {
  const { t } = useTranslation();
  const { user } = useAuth();
  if (!user?.permissions.includes(SYSTEM_ADMIN)) {
    return (
      <EmptyState icon={<Lock className="mx-auto mb-2 h-6 w-6" aria-hidden />}>
        {t('ops.logs.noPermission')}
      </EmptyState>
    );
  }
  return <Logs servers={servers} />;
}

function Logs({ servers }: { servers: ServerReadiness[] }) {
  const { t } = useTranslation();
  const [params, setParams] = useSearchParams();
  const node = parseLogNode(params.get('node'));
  const [level, setLevel] = useState<LevelFilter>('all');
  const [search, setSearch] = useState('');
  const [following, setFollowing] = useState(true);
  const q = useDebounced(search.trim());

  const choices = servers.map((s) => ({
    value: logNodeParam({ role: 'server', id: s.server_id }),
    label: t('ops.logs.server', { id: s.server_id }),
  }));
  // The picker hands back a server choice's value as given, but a worker
  // as its bare id, which still has to be named a worker's node.
  const pick = (value: string) => {
    const next = new URLSearchParams(params);
    next.set(
      'node',
      choices.some((c) => c.value === value)
        ? value
        : logNodeParam({ role: 'worker', id: value }),
    );
    setParams(next, { replace: true, preventScrollReset: true });
  };

  return (
    <div className="space-y-3">
      <div className="flex flex-wrap items-center gap-3">
        <WorkerPicker
          choices={choices}
          onPick={pick}
          trigger={
            <Button variant="outline" size="sm" className="max-w-xs gap-1.5">
              <span className="truncate font-mono text-xs">
                {node
                  ? t(
                      node.role === 'server'
                        ? 'ops.logs.server'
                        : 'ops.logs.worker',
                      { id: node.id },
                    )
                  : t('ops.logs.pick')}
              </span>
              <ChevronDown className="h-3.5 w-3.5 shrink-0" aria-hidden />
            </Button>
          }
        />
        <Select value={level} onValueChange={(v) => setLevel(v as LevelFilter)}>
          <SelectTrigger
            className="w-auto min-w-32"
            aria-label={t('ops.logs.level.label')}
          >
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            {LEVELS.map((l) => (
              <SelectItem key={l} value={l}>
                {t(LEVEL_LABEL[l])}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
        <SearchBox
          value={search}
          onChange={setSearch}
          label={t('ops.logs.search')}
        />
        {node && (
          <Button
            variant="ghost"
            size="sm"
            onClick={() => setFollowing(!following)}
            aria-pressed={following}
          >
            {following ? (
              <Pause className="mr-1.5 h-4 w-4" aria-hidden />
            ) : (
              <Play className="mr-1.5 h-4 w-4" aria-hidden />
            )}
            {following ? t('ops.logs.pause') : t('ops.logs.follow')}
          </Button>
        )}
      </div>
      {node ? (
        <NodeLog node={node} level={level} q={q} following={following} />
      ) : (
        <EmptyState
          icon={<ScrollText className="mx-auto mb-2 h-6 w-6" aria-hidden />}
        >
          {t('ops.logs.empty')}
        </EmptyState>
      )}
    </div>
  );
}

function NodeLog({
  node,
  level,
  q,
  following,
}: {
  node: LogNode;
  level: LevelFilter;
  q: string;
  following: boolean;
}) {
  const { t } = useTranslation();
  const apiClient = useApiClient();
  const [limit, setLimit] = useState(LIMIT);
  const query = useQuery({
    queryKey: ['ops', 'logs', { node, level, q, limit }],
    // Only while someone reads along: the node answers from memory, and
    // nothing is asked of it once the reader pauses.
    refetchInterval: pollInterval(() => (following ? 5_000 : false)),
    placeholderData: (previous) => previous,
    queryFn: async () => {
      const { data, error } = await apiClient.GET('/admin/system/logs', {
        params: {
          query: {
            role: node.role,
            node: node.id,
            level: level === 'all' ? undefined : level,
            q: q || undefined,
            limit,
          },
        },
      });
      if (error) throw error;
      // The filter the lines answer, so a reader waiting on a new search
      // sees the marks of the one the shown lines matched.
      return { ...data, q, filter: `${level}\n${q}` };
    },
  });
  const loaded = loadedData(useQueryState(query));

  return (
    <QueryView
      query={query}
      isEmpty={(data) => data.answered && data.lines.length === 0}
      empty={<EmptyState>{t('ops.logs.noLines')}</EmptyState>}
    >
      {(data) =>
        data.answered ? (
          <div className="space-y-1.5">
            <LogLines
              // A new filter is a new list: it opens at its latest lines,
              // coloured from there.
              key={data.filter}
              lines={data.lines}
              q={data.q}
              following={following}
            />
            {loaded?.truncated && (
              <p className="flex flex-wrap items-center gap-2 text-xs text-muted-foreground">
                {t('ops.logs.truncated', { count: data.lines.length })}
                {limit < ALL && (
                  <Button
                    variant="link"
                    size="sm"
                    className="h-auto p-0 text-xs"
                    onClick={() => setLimit(ALL)}
                  >
                    {t('ops.logs.showAll')}
                  </Button>
                )}
              </p>
            )}
          </div>
        ) : (
          <EmptyState>{t('ops.logs.noAnswer')}</EmptyState>
        )
      }
    </QueryView>
  );
}

/** The lines in a scroll pane that stays at the bottom while it was there,
 * so following reads like a terminal and scrolling up holds still. */
function LogLines({
  lines,
  q,
  following,
}: {
  lines: NodeLogLine[];
  q: string;
  following: boolean;
}) {
  const { t } = useTranslation();
  const pane = useRef<HTMLDivElement>(null);
  const atBottom = useRef(true);
  const latest = lines.at(-1)?.seq;
  const pattern = useMemo(() => searchPattern(q), [q]);
  // The pane opens at its latest lines, and stays there while following.
  const opened = useRef(false);
  useEffect(() => {
    const el = pane.current;
    if (el && (!opened.current || (following && atBottom.current)))
      el.scrollTop = el.scrollHeight;
    opened.current = true;
  }, [latest, following]);

  return (
    <div
      ref={pane}
      role="log"
      aria-label={t('ops.logs.title')}
      tabIndex={0}
      onScroll={(e) => {
        const el = e.currentTarget;
        atBottom.current =
          el.scrollHeight - el.scrollTop - el.clientHeight < 24;
      }}
      className="h-[65vh] overflow-auto rounded-lg border bg-muted/30 p-2 font-mono text-xs leading-5"
    >
      {chunks(lines).map((chunk) => (
        <LogChunk
          key={chunk.key}
          lines={chunk.lines}
          pattern={pattern}
          pane={pane}
        />
      ))}
    </div>
  );
}

/** Lines a chunk holds: what is coloured at once when it scrolls near. */
const CHUNK = 100;

/** `lines` in chunks by sequence number, so a chunk keeps its key and its
 * lines while a follower's poll adds lines at the end and drops them at the
 * start. */
function chunks(lines: NodeLogLine[]) {
  const out: { key: number; lines: NodeLogLine[] }[] = [];
  for (const line of lines) {
    const key = Math.floor(line.seq / CHUNK);
    const last = out.at(-1);
    if (last?.key === key) last.lines.push(line);
    else out.push({ key, lines: [line] });
  }
  return out;
}

/** A chunk of lines, coloured once it comes within a screen of the pane's
 * view and plain text before: a log of 2000 lines is tens of thousands of
 * coloured runs, and building them all at once stalls the page. Colour
 * changes no line's height, so the pane does not jump when it arrives. */
const LogChunk = memo(
  function LogChunk({
    lines,
    pattern,
    pane,
  }: {
    lines: NodeLogLine[];
    pattern: RegExp | null;
    pane: RefObject<HTMLDivElement | null>;
  }) {
    const ref = useRef<HTMLDivElement>(null);
    const [near, setNear] = useState(false);
    useEffect(() => {
      const el = ref.current;
      if (near || !el) return;
      const observer = new IntersectionObserver(
        (entries) => {
          if (entries.some((e) => e.isIntersecting)) setNear(true);
        },
        { root: pane.current, rootMargin: '100% 0px' },
      );
      observer.observe(el);
      return () => observer.disconnect();
    }, [near, pane]);
    return (
      <div ref={ref}>
        {lines.map((line) =>
          near ? (
            <LogLine key={line.seq} line={line} pattern={pattern} />
          ) : (
            <div key={line.seq} className={lineClass(line.level)}>
              {line.text}
            </div>
          ),
        )}
      </div>
    );
  },
  (a, b) =>
    a.pattern === b.pattern &&
    a.pane === b.pane &&
    a.lines.length === b.lines.length &&
    a.lines.every((line, i) => line.seq === b.lines[i].seq),
);

function lineClass(level: LogLevel) {
  return `whitespace-pre-wrap break-all rounded-sm px-1 ${LEVEL_LINE[level]}`;
}

/** One line, coloured and with the search marked. A line never changes once
 * logged, so a poll that brings new lines leaves the shown ones as they are. */
const LogLine = memo(function LogLine({
  line,
  pattern,
}: {
  line: NodeLogLine;
  pattern: RegExp | null;
}) {
  const segments = useMemo(
    () => highlightLog(line.text, pattern),
    [line.text, pattern],
  );
  return (
    <div className={lineClass(line.level)}>
      {segments.map((s) => {
        const colour = s.kind
          ? s.kind === 'level'
            ? LEVEL_WORD[line.level]
            : TOKEN_TEXT[s.kind]
          : '';
        if (s.match)
          return (
            <mark
              key={s.start}
              className={`${MATCH} ${colour || 'text-foreground'}`}
            >
              {s.text}
            </mark>
          );
        // Plain text stays a text node: a line is mostly spans already, and
        // the log holds up to 2000 lines.
        return colour ? (
          <span key={s.start} className={colour}>
            {s.text}
          </span>
        ) : (
          s.text
        );
      })}
    </div>
  );
});
