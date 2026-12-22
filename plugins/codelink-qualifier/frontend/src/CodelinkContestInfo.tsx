import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Badge, Button, RefreshFailedNotice } from '@broccoli/web-sdk/ui';

import { useCodelinkApi, useCodelinkQuery } from './useCodelinkQuery';

/** Product name shown on the rules card; a brand, so it is not translated. */
const BRAND_NAME = 'Codelink';

export function CodelinkContestInfo({ contestId }: { contestId?: number }) {
  const { t } = useTranslation();
  const api = useCodelinkApi();
  const { data, isError, isPending, refetch } = useCodelinkQuery(
    contestId,
    ['codelink-qualifier-info', contestId],
    api.getContestInfo,
  );
  if (!contestId) return null;
  if (isPending)
    return (
      <p className="mb-4 text-sm text-muted-foreground">
        {t('codelink-qualifier.loading')}
      </p>
    );
  if (!data) {
    return (
      <div role="alert" className="mb-4 rounded-lg border border-border p-4">
        <p>{t('codelink-qualifier.loadError')}</p>
        <Button
          className="mt-2"
          variant="outline"
          onClick={() => void refetch()}
        >
          {t('codelink-qualifier.refresh')}
        </Button>
      </div>
    );
  }
  return (
    <section className="mb-4 rounded-lg border border-border bg-card p-4 text-left">
      <div className="mb-2 flex items-center gap-2">
        <Badge>{BRAND_NAME}</Badge>
        <h2 className="font-semibold">{t('codelink-qualifier.rules.title')}</h2>
      </div>
      <p className="text-sm text-muted-foreground">
        {t('codelink-qualifier.rules.description', {
          problem_count: data.problem_count,
          slots_per_problem: data.slots_per_problem,
          solves_to_qualify: data.solves_to_qualify,
          advancement_slots: data.advancement_slots,
        })}
      </p>
      {isError && (
        <RefreshFailedNotice retry={() => void refetch()} className="mt-2" />
      )}
      <p className="mt-2 text-sm text-muted-foreground">
        {t('codelink-qualifier.rules.order')}
      </p>
    </section>
  );
}
