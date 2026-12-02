import { useAuth } from '@broccoli/web-sdk/auth';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { CONTEST_MANAGE } from '@broccoli/web-sdk/permissions';
import { Button, QueryView } from '@broccoli/web-sdk/ui';
import { cn } from '@broccoli/web-sdk/utils';
import { useQuery } from '@tanstack/react-query';
import { Columns2, ScanSearch } from 'lucide-react';
import { useState } from 'react';
import { Link } from 'react-router';

import { keys, useSimilarityApi } from './api';
import { CompareDialog } from './components/CompareDialog';
import { ReviewPill } from './components/ReviewPill';
import { SimilarityBar } from './components/SimilarityBar';
import { personName } from './lib/format';
import { similarityPath } from './lib/links';
import type { Pair } from './types';

const MAX_PAIRS = 50;

/**
 * The similar pairs that involve one contestant, on their integrity
 * timeline, most similar first and capped. With `withUserId`, the pairs of
 * the two contestants come first.
 */
export function SimilarityContestantPanel({
  contestId,
  userId,
  withUserId,
}: {
  contestId?: number;
  userId?: number;
  withUserId?: number | null;
}) {
  const { user } = useAuth();
  if (!contestId || !userId || !user?.permissions.includes(CONTEST_MANAGE))
    return null;
  return (
    <Panel
      contestId={contestId}
      userId={userId}
      withUserId={withUserId ?? undefined}
    />
  );
}

/** The two contestants' pairs first, then the rest without repeats. */
export function mergePairs(between: Pair[], rest: Pair[]): Pair[] {
  const seen = new Set(between.map((p) => p.id));
  return [...between, ...rest.filter((p) => !seen.has(p.id))];
}

function Panel({
  contestId,
  userId,
  withUserId,
}: {
  contestId: number;
  userId: number;
  withUserId?: number;
}) {
  const { t } = useTranslation();
  const api = useSimilarityApi(contestId);
  const [open, setOpen] = useState<number | null>(null);
  const pairs = useQuery({
    queryKey: [...keys.all(contestId), 'contestant', userId, withUserId],
    queryFn: async () => {
      const top = { sort_by: 'similarity', sort_order: 'desc' } as const;
      const [overview, page, between] = await Promise.all([
        api.overview(),
        api.pairs({ userId }, { page: 1, per_page: MAX_PAIRS, ...top }),
        // The two contestants' own pairs, even when they rank below the
        // first page.
        withUserId == null
          ? null
          : api.pairs(
              { userId, withUserId },
              { page: 1, per_page: MAX_PAIRS, ...top },
            ),
      ]);
      return {
        flag: overview.flag_threshold,
        pairs: mergePairs(between?.data ?? [], page.data),
        total: page.pagination.total,
        shown: page.data.length,
      };
    },
  });

  return (
    <section className="space-y-3 rounded-lg border p-4">
      <header className="flex items-center gap-2">
        <ScanSearch className="h-4 w-4 text-primary" />
        <h2 className="text-sm font-semibold">{t('dolos.contestant.title')}</h2>
      </header>
      <QueryView
        query={pairs}
        failure={t('dolos.pairs.loadFailed')}
        isEmpty={(loaded) => loaded.pairs.length === 0}
        empty={
          <p className="text-sm text-muted-foreground">
            {t('dolos.contestant.empty')}
          </p>
        }
      >
        {({ flag, pairs: list, total, shown }) => (
          <div className="space-y-2">
            <ul className="max-h-96 divide-y overflow-y-auto rounded-md border">
              {list.map((pair) => {
                const other =
                  pair.left_user === userId
                    ? personName(pair.right_username, pair.right_display_name)
                    : personName(pair.left_username, pair.left_display_name);
                const highlighted =
                  withUserId != null &&
                  (pair.left_user === withUserId ||
                    pair.right_user === withUserId);
                return (
                  <li
                    key={pair.id}
                    className={cn(
                      'flex flex-wrap items-center gap-3 px-3 py-2',
                      highlighted && 'bg-primary/5',
                    )}
                  >
                    <span className="inline-flex h-6 min-w-6 items-center justify-center rounded-md border border-border bg-muted px-1.5 font-mono text-xs font-semibold">
                      {pair.label ?? '?'}
                    </span>
                    <span className="min-w-0 flex-1 truncate text-sm">
                      {t('dolos.contestant.with', { name: other })}
                    </span>
                    <SimilarityBar
                      similarity={pair.similarity}
                      flagThreshold={flag}
                    />
                    <ReviewPill review={pair.review} />
                    <Button
                      variant="outline"
                      size="sm"
                      className="h-7 gap-1 text-xs"
                      onClick={() => setOpen(pair.id)}
                    >
                      <Columns2 className="h-3.5 w-3.5" />
                      {t('dolos.pairs.compare')}
                    </Button>
                  </li>
                );
              })}
            </ul>
            {total > shown && (
              <p className="flex flex-wrap items-center gap-x-2 text-xs text-muted-foreground">
                {t('dolos.contestant.more', { shown, total })}
                <Link
                  to={similarityPath(contestId, { userId })}
                  className="text-primary hover:underline"
                >
                  {t('dolos.contestant.seeAll')}
                </Link>
              </p>
            )}
          </div>
        )}
      </QueryView>
      <CompareDialog
        contestId={contestId}
        pairId={open}
        flagThreshold={pairs.data?.flag ?? 0}
        onClose={() => setOpen(null)}
      />
    </section>
  );
}
