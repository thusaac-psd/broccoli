import { useTranslation } from '@broccoli/web-sdk/i18n';
import { AttentionItem } from '@broccoli/web-sdk/ui';
import { Balloon } from 'lucide-react';
import { Link } from 'react-router';

import { useBalloonSummary } from './hooks/use-balloon-summary';
import { balloonsPath } from './lib/contest-route';

/** The balloons to hand out, among what needs attention in the contest. */
export function BalloonsWaiting({ contestId }: { contestId?: number }) {
  const { t } = useTranslation();
  const { data } = useBalloonSummary(contestId);
  if (contestId === undefined || !data?.enabled || data.waiting === 0) {
    return null;
  }
  return (
    <AttentionItem
      icon={Balloon}
      label={t('balloons.attention', { count: data.waiting })}
    >
      <Link to={balloonsPath(contestId)} />
    </AttentionItem>
  );
}
