import { useAuth } from '@broccoli/web-sdk/auth';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { CONTEST_MANAGE } from '@broccoli/web-sdk/permissions';
import { Button, QueryView } from '@broccoli/web-sdk/ui';
import { useQuery } from '@tanstack/react-query';
import { ScanSearch } from 'lucide-react';
import { Link } from 'react-router';

import { keys, useSimilarityApi } from './api';
import { similarityPath } from './lib/links';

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

  // One line under the integrity tabs: the pairs live on their own paged
  // page, which the link opens.
  return (
    <section className="flex flex-wrap items-center gap-x-3 gap-y-1 rounded-lg border px-4 py-2.5">
      <ScanSearch className="h-4 w-4 shrink-0 text-primary" />
      <h2 className="text-sm font-semibold">{t('dolos.integrity.title')}</h2>
      <div className="min-w-0 grow basis-60 text-sm text-muted-foreground">
        <QueryView query={overview} failure={t('dolos.page.loadFailed')}>
          {(o) => {
            const checked = o.problems.filter((p) => p.has_results);
            const toReview = checked.reduce(
              (n, p) => n + p.flagged_unreviewed,
              0,
            );
            const confirmed = checked.reduce((n, p) => n + p.confirmed, 0);
            return (
              <span>
                {checked.length === 0
                  ? t('dolos.integrity.notChecked')
                  : t('dolos.integrity.summary', {
                      checked: checked.length,
                      total: o.problems.length,
                      toReview,
                      confirmed,
                    })}
              </span>
            );
          }}
        </QueryView>
      </div>
      <Link
        to={similarityPath(contestId, { tab: 'matches' })}
        className="text-xs text-primary hover:underline"
      >
        {t('dolos.tab.matches')}
      </Link>
      <Button asChild variant="outline" size="sm" className="h-7 text-xs">
        <Link to={similarityPath(contestId)}>{t('dolos.integrity.open')}</Link>
      </Button>
    </section>
  );
}
