import { useAuth } from '@broccoli/web-sdk/auth';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { CONTEST_MANAGE } from '@broccoli/web-sdk/permissions';
import type { IntegrityTimelineLinks } from '@broccoli/web-sdk/slot';
import { PaginatedList, QueryView, WithTooltip } from '@broccoli/web-sdk/ui';
import { cn } from '@broccoli/web-sdk/utils';
import { keepPreviousData, useQuery } from '@tanstack/react-query';
import { Columns2, LocateFixed, ScanSearch } from 'lucide-react';
import { useState } from 'react';
import { Link } from 'react-router';

import { keys, useSimilarityApi } from './api';
import { CompareDialog } from './components/CompareDialog';
import { PairReview } from './components/ReviewPill';
import { SimilarityBar } from './components/SimilarityBar';
import { flagThreshold, percent, personName } from './lib/format';
import { similarityPath } from './lib/links';
import { ownSide, partnerOf } from './lib/partner';
import type { Overview, Pair } from './types';

/** Pairs per page in the narrow side panel. */
const PER_PAGE = 5;
const links = ['history', 'matches', 'habits'] as const;

/**
 * The similar pairs that involve one contestant, on their integrity
 * timeline, five at a time, most similar first. With `withUserId`, the pairs
 * of the two contestants are pinned on top. Pointing at a pair marks its
 * submissions on the timeline, and each pair can show its own there.
 */
export function SimilarityContestantPanel({
  contestId,
  userId,
  withUserId,
  timeline,
}: {
  contestId?: number;
  userId?: number;
  withUserId?: number | null;
  timeline?: IntegrityTimelineLinks;
}) {
  const { user } = useAuth();
  if (!contestId || !userId || !user?.permissions.includes(CONTEST_MANAGE))
    return null;
  return (
    <Panel
      contestId={contestId}
      userId={userId}
      withUserId={withUserId ?? undefined}
      timeline={timeline}
    />
  );
}

/** Previous and next over the pairs the panel lists, as the dialog takes them. */
export function stepThrough(
  listed: Pair[],
  open: number | null,
  setOpen: (id: number) => void,
): { onPrev?: () => void; onNext?: () => void } {
  const at = listed.findIndex((p) => p.id === open);
  return {
    onPrev: at > 0 ? () => setOpen(listed[at - 1].id) : undefined,
    onNext:
      at >= 0 && at < listed.length - 1
        ? () => setOpen(listed[at + 1].id)
        : undefined,
  };
}

function Panel({
  contestId,
  userId,
  withUserId,
  timeline,
}: {
  contestId: number;
  userId: number;
  withUserId?: number;
  timeline?: IntegrityTimelineLinks;
}) {
  const { t } = useTranslation();
  const api = useSimilarityApi(contestId);
  const [open, setOpen] = useState<number | null>(null);
  const [page, setPage] = useState(1);
  const top = { sort_by: 'similarity', sort_order: 'desc' } as const;
  // The two contestants' own pairs, pinned above the rest whatever their
  // rank.
  const between = useQuery({
    queryKey: keys.between(contestId, userId, withUserId),
    queryFn: () =>
      api.pairs(
        { userId, withUserId },
        { page: 1, per_page: PER_PAGE, ...top },
      ),
    enabled: withUserId != null,
  });
  const references = useQuery({
    queryKey: [...keys.all(contestId), 'top-reference', userId],
    queryFn: () => api.matches({ userId }, { page: 1, per_page: 1 }),
  });
  const pairs = useQuery({
    queryKey: keys.contestant(contestId, userId, page),
    queryFn: async () => {
      const [overview, loaded] = await Promise.all([
        api.overview(),
        api.pairs({ userId }, { page, per_page: PER_PAGE, ...top }),
      ]);
      return { overview, ...loaded };
    },
    placeholderData: keepPreviousData,
  });
  const pinned = (withUserId != null && between.data?.data) || [];
  const pinnedIds = new Set(pinned.map((p) => p.id));

  const row = (pair: Pair, overview: Overview, highlighted: boolean) => {
    const own = ownSide(pair, userId);
    const partner = partnerOf(pair, own.submissionId);
    const other = personName(partner.username, partner.displayName);
    const point = timeline
      ? () =>
          timeline.highlightSubmissions([
            own.submissionId,
            partner.submissionId,
          ])
      : undefined;
    const leave = timeline
      ? () => timeline.highlightSubmissions(null)
      : undefined;
    return (
      <li
        key={pair.id}
        className={cn(
          'px-2 py-1.5',
          highlighted && 'bg-primary/5',
          timeline && 'hover:bg-accent/40',
        )}
        onPointerEnter={point}
        onPointerLeave={leave}
        onFocus={point}
        onBlur={leave}
      >
        <div className="flex min-w-0 items-center gap-2">
          <button
            type="button"
            onClick={() => setOpen(pair.id)}
            className="flex min-w-0 flex-1 items-center gap-2 text-left text-sm hover:text-primary"
            title={t('dolos.pairs.compare')}
          >
            <span className="inline-flex h-5 min-w-5 items-center justify-center rounded border border-border bg-muted px-1 font-mono text-2xs font-semibold">
              {pair.label ?? '?'}
            </span>
            <span className="min-w-0 flex-1 truncate">
              {t('dolos.contestant.with', { name: other })}
            </span>
            <Columns2 className="h-3.5 w-3.5 shrink-0 text-muted-foreground" />
          </button>
          {timeline && own.at && (
            <WithTooltip content={t('dolos.timeline.show')}>
              <button
                type="button"
                onClick={() =>
                  timeline.showSubmission(own.submissionId, own.at!)
                }
                title={t('dolos.timeline.show')}
                aria-label={t('dolos.timeline.show')}
                className="inline-flex size-6 shrink-0 items-center justify-center rounded text-muted-foreground hover:bg-accent hover:text-foreground"
              >
                <LocateFixed className="h-3.5 w-3.5" aria-hidden />
              </button>
            </WithTooltip>
          )}
        </div>
        <div className="mt-1 flex items-center gap-2 pl-7">
          <SimilarityBar
            similarity={pair.similarity}
            flagThreshold={flagThreshold(overview, pair.problem_id)}
          />
          <PairReview pair={pair} />
        </div>
      </li>
    );
  };

  return (
    <section className="space-y-2 rounded-lg border p-3">
      <header className="flex items-center gap-2">
        <ScanSearch className="h-4 w-4 text-primary" />
        <h2 className="text-sm font-semibold">{t('dolos.contestant.title')}</h2>
        <Link
          to={similarityPath(contestId, { userId })}
          className="ml-auto text-xs text-primary hover:underline"
        >
          {t('dolos.contestant.seeAll')}
        </Link>
      </header>
      <div className="flex flex-wrap gap-x-3 gap-y-1 text-xs text-primary">
        {links.map((tab) => (
          <Link
            className="hover:underline"
            key={tab}
            to={similarityPath(contestId, { userId, tab })}
          >
            {t(`dolos.tab.${tab}`)}
          </Link>
        ))}
      </div>
      <QueryView query={references} failure={t('dolos.page.loadFailed')}>
        {({ data }) => {
          const strongest = data[0];
          return strongest ? (
            <Link
              className="block text-sm text-primary hover:underline"
              to={similarityPath(contestId, {
                userId,
                tab: 'matches',
                problemId: strongest.problem_id,
              })}
            >
              {t('dolos.analysis.topMatch', {
                label: strongest.label ?? '',
                percent: percent(strongest.similarity),
              })}
            </Link>
          ) : null;
        }}
      </QueryView>
      <QueryView
        query={pairs}
        failure={t('dolos.pairs.loadFailed')}
        isEmpty={(loaded) => loaded.data.length === 0 && pinned.length === 0}
        empty={
          <p className="text-sm text-muted-foreground">
            {t('dolos.contestant.empty')}
          </p>
        }
      >
        {(loaded) => (
          <>
            {pinned.length > 0 && (
              <ul className="divide-y rounded-md border">
                {pinned.map((pair) => row(pair, loaded.overview, true))}
              </ul>
            )}
            <PaginatedList
              items={loaded.data}
              pagination={loaded.pagination}
              onPageChange={setPage}
              loading={pairs.isFetching}
            >
              {(items) => {
                const rest = items.filter((p) => !pinnedIds.has(p.id));
                return rest.length === 0 ? null : (
                  <ul className="divide-y rounded-md border">
                    {rest.map((pair) => row(pair, loaded.overview, false))}
                  </ul>
                );
              }}
            </PaginatedList>
            <CompareDialog
              contestId={contestId}
              pairId={open}
              flagThreshold={flagThreshold(
                loaded.overview,
                [...pinned, ...loaded.data].find((p) => p.id === open)
                  ?.problem_id,
              )}
              onClose={() => setOpen(null)}
              {...stepThrough(
                [...pinned, ...loaded.data.filter((p) => !pinnedIds.has(p.id))],
                open,
                setOpen,
              )}
            />
          </>
        )}
      </QueryView>
    </section>
  );
}
