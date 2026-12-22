import { useDebouncedValue } from '@broccoli/web-sdk/hooks';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import {
  comparePath,
  getStatusLabel,
  getVerdictLabel,
} from '@broccoli/web-sdk/submission';
import {
  Button,
  FilterDropdown,
  Input,
  PaginatedList,
  QueryView,
  Timestamp,
} from '@broccoli/web-sdk/ui';
import { useQuery } from '@tanstack/react-query';
import { ListChecks } from 'lucide-react';
import { useState } from 'react';
import { Link } from 'react-router';

import { keys, useSimilarityApi } from '../api';
import { elapsedTime, percent, personName } from '../lib/format';
import { submissionPath } from '../lib/links';
import type { Attempt, Overview, Paged, Passage } from '../types';
import { AiFlagsChip } from './AiFlagsChip';
import { AnalysisDialog } from './AnalysisDialog';
import { ReferenceCompareDialog } from './ReferenceMatches';

type View = 'history' | 'common';
type Row = Attempt | Passage;

export function AnalysisPanel({
  contestId,
  view,
  overview,
  initialProblem,
  initialUser,
  active,
}: {
  contestId: number;
  view: View;
  overview: Overview;
  initialProblem?: number;
  initialUser?: number;
  active: boolean;
}) {
  const { t } = useTranslation();

  const api = useSimilarityApi(contestId);

  const [problemId, setProblem] = useState(initialProblem);
  const [userId, setUser] = useState(initialUser);
  const [baseline, setBaseline] = useState<Attempt | null>(null);
  const [search, setSearch] = useState('');
  const needle = useDebouncedValue(search, 250);
  const [page, setPage] = useState(1);
  const [passage, inspect] = useState<Passage | null>(null);
  const [matchId, setMatchId] = useState<number | null>(null);
  const query = useQuery<Paged<Row>>({
    enabled: active,
    queryKey: [
      ...keys.all(contestId),
      'list',
      view,
      problemId,
      userId,
      needle,
      page,
    ],
    queryFn: () =>
      (view === 'history' ? api.history : api.common)(
        { problemId, userId },
        { page, per_page: 25, search: needle },
      ),
  });
  function render(row: Row) {
    const who =
      'username' in row ? personName(row.username, row.display_name) : '';
    const problem = (
      <span
        title={row.title}
        className="shrink-0 rounded border bg-muted px-1.5 py-0.5 font-mono text-xs font-semibold"
      >
        {row.label}
      </span>
    );
    if ('attempt' in row) {
      const anchor =
        baseline &&
        baseline.user_id === row.user_id &&
        baseline.problem_id === row.problem_id &&
        baseline.id !== row.id
          ? baseline
          : null;
      const previous = anchor?.id ?? row.previous_id;
      const href =
        previous == null
          ? submissionPath(contestId, row.id)
          : anchor && anchor.attempt > row.attempt
            ? comparePath(row.id, previous, contestId)
            : comparePath(previous, row.id, contestId);
      return (
        <>
          {problem}
          <div className="min-w-0 grow basis-52 max-sm:basis-3/4">
            <div className="flex items-center gap-2">
              <span className="truncate font-medium">{who}</span>
              <Link
                className="shrink-0 text-xs text-primary hover:underline"
                to={submissionPath(contestId, row.id)}
              >
                {t('dolos.analysis.attempt', { n: row.attempt })}
              </Link>
            </div>
            <div className="flex flex-wrap items-center gap-x-1 text-xs text-muted-foreground">
              <span className="tabular-nums">
                {elapsedTime(row.elapsed_ms)}
              </span>{' '}
              · <Timestamp value={row.created_at} /> · {row.language} ·{' '}
              <span className="whitespace-nowrap">
                {t('dolos.analysis.bytes', { count: row.bytes })}
              </span>
            </div>
          </div>
          <span className="tabular-nums">
            {row.verdict
              ? getVerdictLabel(row.verdict, t)
              : getStatusLabel(row.status, t)}
            {row.score != null && ' · ' + row.score}
          </span>
          <div className="ml-auto flex flex-wrap items-center gap-1">
            <AiFlagsChip
              contestId={contestId}
              userId={row.user_id}
              problemId={row.problem_id}
              kinds={row.ai_flags}
            />
            {row.match_id != null && row.match_similarity != null && (
              <Button
                size="sm"
                variant="outline"
                onClick={() => setMatchId(row.match_id)}
              >
                {t('dolos.analysis.aiMatch', {
                  percent: percent(row.match_similarity),
                })}
              </Button>
            )}
            <Button
              size="sm"
              variant={baseline?.id === row.id ? 'secondary' : 'ghost'}
              aria-pressed={baseline?.id === row.id}
              onClick={() => setBaseline(baseline?.id === row.id ? null : row)}
            >
              {t(
                baseline?.id === row.id
                  ? 'dolos.analysis.unpin'
                  : 'dolos.analysis.pin',
              )}
            </Button>
            <Button asChild size="sm" variant="outline">
              <Link to={href}>
                {anchor
                  ? t('dolos.analysis.compareWith', { n: anchor.attempt })
                  : previous
                    ? t('dolos.analysis.previous')
                    : t('dolos.analysis.open')}
              </Link>
            </Button>
          </div>
        </>
      );
    }
    return (
      <>
        {problem}
        <div className="min-w-0 grow basis-52 max-sm:basis-3/4">
          <div className="truncate font-medium">{row.title}</div>
          <div className="text-xs text-muted-foreground">
            {row.language} ·{' '}
            {t('dolos.analysis.lines', {
              start: row.first_line,
              end: row.last_line,
            })}
          </div>
        </div>
        <span>{t('dolos.analysis.holders', { count: row.holders })}</span>
        <Button
          size="sm"
          className="ml-auto"
          variant="outline"
          onClick={() => inspect(row)}
        >
          {t('dolos.analysis.open')}
        </Button>
      </>
    );
  }
  const placeholder = t(`dolos.analysis.${view}Search`);
  return (
    <div className="space-y-3">
      <div className="flex flex-wrap items-center gap-2">
        <Input
          value={search}
          aria-label={placeholder}
          placeholder={placeholder}
          className="h-9 min-w-44 flex-1 sm:max-w-sm"
          onChange={(e) => {
            setSearch(e.target.value);
            setPage(1);
          }}
        />
        <FilterDropdown
          icon={<ListChecks className="h-4 w-4" />}
          value={problemId == null ? 'all' : String(problemId)}
          options={[
            { value: 'all', label: t('dolos.filter.allProblems') },
            ...overview.problems.map((p) => ({
              value: String(p.problem_id),
              label: p.label + ' · ' + p.title,
            })),
          ]}
          className="w-auto max-w-72"
          onChange={(v) => {
            setProblem(v === 'all' ? undefined : Number(v));
            setBaseline(null);
            setPage(1);
          }}
        />
        {userId != null && (
          <Button
            size="sm"
            variant="outline"
            onClick={() => {
              setUser(undefined);
              setPage(1);
              setBaseline(null);
            }}
          >
            {t('dolos.analysis.allUsers')}
          </Button>
        )}
      </div>
      <QueryView query={query} failure={t('dolos.page.loadFailed')}>
        {(result) => (
          <PaginatedList
            items={result.data}
            pagination={result.pagination}
            loading={query.isFetching}
            onPageChange={setPage}
          >
            {(items) =>
              items.length === 0 ? (
                <p className="rounded-md border p-6 text-center text-sm text-muted-foreground">
                  {t(`dolos.analysis.${view}Empty`)}
                </p>
              ) : (
                <ul className="divide-y rounded-lg border">
                  {items.map((row) => (
                    <li
                      key={row.id}
                      className="flex flex-wrap items-center gap-x-4 gap-y-2 px-3 py-2 text-sm"
                    >
                      {render(row)}
                    </li>
                  ))}
                </ul>
              )
            }
          </PaginatedList>
        )}
      </QueryView>
      {matchId != null && (
        <ReferenceCompareDialog
          contestId={contestId}
          matchId={matchId}
          flagThreshold={overview.reference_flag_threshold}
          onClose={() => setMatchId(null)}
        />
      )}
      {passage && (
        <AnalysisDialog
          contestId={contestId}
          passage={passage}
          onClose={() => inspect(null)}
        />
      )}
    </div>
  );
}
