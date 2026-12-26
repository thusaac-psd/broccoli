import { useTranslation } from '@broccoli/web-sdk/i18n';
import { QueryView } from '@broccoli/web-sdk/ui';
import { useParams } from 'react-router';

import { useIcpcContestInfo } from './hooks/useIcpcContestInfo';

/** The contest format's proper name, shown as is in every language. */
const FORMAT_NAME = 'ICPC';

export function IcpcContestInfo() {
  const { contestId } = useParams();
  const cId = contestId ? Number(contestId) : undefined;
  const query = useIcpcContestInfo(cId);
  const { t } = useTranslation();

  // One line of the rules a contestant cannot see elsewhere; the ranking
  // order itself is what ICPC means and needs no sentence.
  return (
    <QueryView
      query={query}
      loading={null}
      failure={t('icpc.contestInfo.loadFailed')}
    >
      {(contestInfo) => (
        <p className="mb-3 flex flex-wrap items-center gap-x-2 gap-y-1 text-xs text-muted-foreground">
          <span className="font-semibold text-foreground">{FORMAT_NAME}</span>
          <span aria-hidden>·</span>
          <span>
            {t('icpc.contestInfo.penaltyPerAttempt', {
              penalty_minutes: contestInfo.penalty_minutes,
            })}
          </span>
          <span aria-hidden>·</span>
          <span>
            {contestInfo.count_compile_error
              ? t('icpc.contestInfo.ceCount')
              : t('icpc.contestInfo.ceNoCount')}
          </span>
          {contestInfo.freeze_minutes > 0 && (
            <>
              <span aria-hidden>·</span>
              <span>
                {t('icpc.contestInfo.freeze', {
                  minutes: contestInfo.freeze_minutes,
                })}
              </span>
            </>
          )}
          {contestInfo.show_test_details && (
            <>
              <span aria-hidden>·</span>
              <span>{t('icpc.contestInfo.testDetailsVisible')}</span>
            </>
          )}
        </p>
      )}
    </QueryView>
  );
}
