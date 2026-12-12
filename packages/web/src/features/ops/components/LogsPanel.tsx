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
import { useEffect, useRef, useState } from 'react';
import { useSearchParams } from 'react-router';

import { WorkerPicker } from '@/features/system/components/WorkerPicker';
import type {
  LogLevel,
  NodeLogLine,
  ServerReadiness,
} from '@/features/system/types';

import { type LogNode, logNodeParam, parseLogNode } from '../log-node';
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

const LEVEL_TEXT: Record<LogLevel, string> = {
  trace: 'text-muted-foreground',
  debug: 'text-muted-foreground',
  info: '',
  warn: 'text-amber-700 dark:text-amber-300',
  error: 'text-destructive',
};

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

  const pick = (value: string) => {
    const next = new URLSearchParams(params);
    next.set('node', value);
    setParams(next, { replace: true, preventScrollReset: true });
  };
  const choices = servers.map((s) => ({
    value: logNodeParam({ role: 'server', id: s.server_id }),
    label: t('ops.logs.server', { id: s.server_id }),
  }));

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
      return data;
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
            <LogLines lines={data.lines} following={following} />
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
  following,
}: {
  lines: NodeLogLine[];
  following: boolean;
}) {
  const { t } = useTranslation();
  const pane = useRef<HTMLDivElement>(null);
  const atBottom = useRef(true);
  const latest = lines.at(-1)?.seq;
  useEffect(() => {
    const el = pane.current;
    if (el && following && atBottom.current) el.scrollTop = el.scrollHeight;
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
      {lines.map((line) => (
        <div
          key={line.seq}
          className={`whitespace-pre-wrap break-all ${LEVEL_TEXT[line.level]}`}
        >
          {line.text}
        </div>
      ))}
    </div>
  );
}
