import { useAuth } from '@broccoli/web-sdk/auth';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { CONTEST_MANAGE } from '@broccoli/web-sdk/permissions';
import { Button, QueryView } from '@broccoli/web-sdk/ui';
import { cn } from '@broccoli/web-sdk/utils';
import { useQuery } from '@tanstack/react-query';
import { Columns2, ScanSearch } from 'lucide-react';
import { useState } from 'react';

import { keys, useSimilarityApi } from './api';
import { CompareDialog } from './components/CompareDialog';
import { ReviewPill } from './components/ReviewPill';
import { SimilarityBar } from './components/SimilarityBar';
import { personName } from './lib/format';
import type { Pair } from './types';

const MAX_PAIRS = 50;

/**
 * The similar pairs that involve one contestant, on their integrity
 * timeline. With `withUserId`, the pair of the two contestants comes first.
 */
export function SimilarityContestantPanel({
  contestId,
  userId,
  withUserId,
}: {
  contestId?: number;
  userId?: number;
  withUserId?: number;
}) {
  const { user } = useAuth();
  if (!contestId || !userId || !user?.permissions.includes(CONTEST_MANAGE))
    return null;
  return (
    <Panel contestId={contestId} userId={userId} withUserId={withUserId} />
  );
}

/** The pairs to list: the two contestants' pairs first. */
export function orderForContestant(pairs: Pair[], withUserId?: number): Pair[] {
  if (withUserId == null) return pairs;
  const involves = (p: Pair) =>
    p.left_user === withUserId || p.right_user === withUserId;
  return [...pairs.filter(involves), ...pairs.filter((p) => !involves(p))];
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
    queryKey: [...keys.all(contestId), 'contestant', userId],
    queryFn: async () => {
      const [overview, page] = await Promise.all([
        api.overview(),
        api.pairs(
          { userId },
          {
            page: 1,
            per_page: MAX_PAIRS,
            sort_by: 'similarity',
            sort_order: 'desc',
          },
        ),
      ]);
      return { flag: overview.flag_threshold, pairs: page.data };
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
        {({ flag, pairs: list }) => (
          <ul className="divide-y rounded-md border">
            {orderForContestant(list, withUserId).map((pair) => {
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
