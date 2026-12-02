import { useAuth } from '@broccoli/web-sdk/auth';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { CONTEST_MANAGE } from '@broccoli/web-sdk/permissions';
import { Button, QueryView } from '@broccoli/web-sdk/ui';
import { useQuery } from '@tanstack/react-query';
import { ArrowLeftRight, ScanSearch } from 'lucide-react';
import { Link } from 'react-router';

import { keys, useSimilarityApi } from './api';
import { SimilarityBar } from './components/SimilarityBar';
import { personName } from './lib/format';
import { integrityPairPath, similarityPath } from './lib/links';

const TOP_PAIRS = 5;

/** "Similar code" on a contest's integrity review page. */
export function SimilarityIntegritySection({
  contestId,
}: {
  contestId?: number;
}) {
  const { user } = useAuth();
  if (!contestId || !user?.permissions.includes(CONTEST_MANAGE)) return null;
  return <Section contestId={contestId} />;
}

function Section({ contestId }: { contestId: number }) {
  const { t } = useTranslation();
  const api = useSimilarityApi(contestId);
  const overview = useQuery({
    queryKey: keys.overview(contestId),
    queryFn: () => api.overview(),
  });
  const top = useQuery({
    queryKey: [...keys.all(contestId), 'top-unreviewed'],
    queryFn: async () => {
      const o = await api.overview();
      return api.pairs(
        { review: 'unreviewed', minSimilarity: o.flag_threshold },
        {
          page: 1,
          per_page: TOP_PAIRS,
          sort_by: 'similarity',
          sort_order: 'desc',
        },
      );
    },
  });

  return (
    <section className="space-y-3 rounded-lg border p-4">
      <header className="flex items-center gap-2">
        <ScanSearch className="h-4 w-4 text-primary" />
        <h2 className="text-sm font-semibold">{t('dolos.integrity.title')}</h2>
        <Button
          asChild
          variant="outline"
          size="sm"
          className="ml-auto h-7 text-xs"
        >
          <Link to={similarityPath(contestId)}>
            {t('dolos.integrity.open')}
          </Link>
        </Button>
      </header>
      <QueryView query={overview} failure={t('dolos.page.loadFailed')}>
        {(o) => {
          const checked = o.problems.filter((p) => p.run_status === 'done');
          const toReview = checked.reduce(
            (n, p) => n + p.flagged_unreviewed,
            0,
          );
          const confirmed = checked.reduce((n, p) => n + p.confirmed, 0);
          return (
            <div className="space-y-3">
              <p className="text-sm text-muted-foreground">
                {checked.length === 0
                  ? t('dolos.integrity.notChecked')
                  : t('dolos.integrity.summary', {
                      checked: checked.length,
                      total: o.problems.length,
                      toReview,
                      confirmed,
                    })}
              </p>
              <QueryView query={top} failure={t('dolos.pairs.loadFailed')}>
                {(page) =>
                  page.data.length === 0 ? null : (
                    <ul className="divide-y rounded-md border">
                      {page.data.map((pair) => (
                        <li
                          key={pair.id}
                          className="flex flex-wrap items-center gap-3 px-3 py-2"
                        >
                          <span className="inline-flex h-6 min-w-6 items-center justify-center rounded-md border border-border bg-muted px-1.5 font-mono text-xs font-semibold">
                            {pair.label ?? '?'}
                          </span>
                          <Link
                            to={integrityPairPath(
                              contestId,
                              pair.left_user,
                              pair.right_user,
                            )}
                            className="flex min-w-0 flex-1 items-center gap-1.5 text-sm hover:text-primary"
                          >
                            <span className="truncate">
                              {personName(
                                pair.left_username,
                                pair.left_display_name,
                              )}
                            </span>
                            <ArrowLeftRight className="h-3.5 w-3.5 shrink-0 text-muted-foreground" />
                            <span className="truncate">
                              {personName(
                                pair.right_username,
                                pair.right_display_name,
                              )}
                            </span>
                          </Link>
                          <SimilarityBar
                            similarity={pair.similarity}
                            flagThreshold={o.flag_threshold}
                          />
                        </li>
                      ))}
                    </ul>
                  )
                }
              </QueryView>
            </div>
          );
        }}
      </QueryView>
    </section>
  );
}
