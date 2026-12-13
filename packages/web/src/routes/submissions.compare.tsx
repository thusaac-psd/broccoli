import { useTranslation } from '@broccoli/web-sdk/i18n';

import { PageLayout } from '@/components/PageLayout';
import { SubmissionCompareView } from '@/features/submission/components/SubmissionCompareView';
import { pageTitle, type RouteHandle } from '@/lib/route-title';

export const handle: RouteHandle = pageTitle('submissionCompare.title');

export default function StandaloneSubmissionCompare() {
  const { t } = useTranslation();
  return (
    <PageLayout
      pageId="submission-compare"
      title={t('submissionCompare.title')}
    >
      <SubmissionCompareView />
    </PageLayout>
  );
}
