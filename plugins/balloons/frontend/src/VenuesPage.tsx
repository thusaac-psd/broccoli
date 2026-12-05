import { useTranslation } from '@broccoli/web-sdk/i18n';
import { PageLayout, QueryView } from '@broccoli/web-sdk/ui';
import { useQuery } from '@tanstack/react-query';
import { Balloon, ChevronRight } from 'lucide-react';
import { Link } from 'react-router';

import { useVenuesApi, venueKeys } from './lib/api';
import { balloonsPath } from './lib/contest-route';

/**
 * The contests open now that use balloons. A runner is not registered in
 * the contests they work, so the contest list leaves a private one out:
 * this page is their way in.
 */
export function VenuesPage() {
  const { t } = useTranslation();
  const api = useVenuesApi();
  const query = useQuery({ queryKey: venueKeys.all, queryFn: api.list });
  return (
    <PageLayout
      pageId="balloons-venues"
      title={t('balloons.venues.title')}
      contentClassName="mx-auto flex w-full max-w-4xl flex-col gap-3"
    >
      <QueryView
        query={query}
        failure={t('balloons.venues.loadFailed')}
        isEmpty={(r) => r.data.length === 0}
        empty={
          <div className="rounded-lg border border-dashed px-6 py-10 text-center">
            <p className="text-sm font-medium">{t('balloons.venues.empty')}</p>
            <p className="mt-1 text-sm text-muted-foreground">
              {t('balloons.venues.emptyHint')}
            </p>
          </div>
        }
      >
        {(r) => (
          <ul className="divide-y rounded-md border">
            {r.data.map((c) => (
              <li key={c.id}>
                <Link
                  to={balloonsPath(c.id)}
                  className="flex items-center gap-3 px-4 py-3 hover:bg-muted/50"
                >
                  <Balloon className="h-4 w-4 shrink-0 text-muted-foreground" />
                  <span className="min-w-0 flex-1 truncate">{c.title}</span>
                  <ChevronRight className="h-4 w-4 shrink-0 text-muted-foreground" />
                </Link>
              </li>
            ))}
          </ul>
        )}
      </QueryView>
    </PageLayout>
  );
}
