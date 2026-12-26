import { useAuth } from '@broccoli/web-sdk/auth';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { CONTEST_MANAGE } from '@broccoli/web-sdk/permissions';
import { useMatches } from 'react-router';

import { useUnseenNoticeTotal } from '@/features/clarification/notice-store';
import { activeAlertCount } from '@/features/ops/browser-store';
import type { RouteHandle } from '@/lib/route-title';

const noTitle = () => undefined;

function RouteTitle({
  useTitle,
  count,
}: {
  useTitle: () => string | undefined;
  count: number;
}) {
  const { t } = useTranslation();
  const page = useTitle();
  const app = t('app.name');
  const title = page ? t('app.pageTitle', { page, app }) : app;
  return <title>{count > 0 ? `(${count}) ${title}` : title}</title>;
}

/**
 * Keeps the document title on the name of the page shown, after `count` when
 * something waits.
 */
export function DocumentTitle({ count = 0 }: { count?: number }) {
  const match = [...useMatches()]
    .reverse()
    .find((m) => typeof m.handle === 'object' && m.handle !== null);
  // Keyed by route, so a different page's `useTitle` is a new component and
  // the hooks it calls never change between renders.
  return (
    <RouteTitle
      key={match?.id}
      count={count}
      useTitle={(match?.handle as RouteHandle | undefined)?.useTitle ?? noTitle}
    />
  );
}

/**
 * The title of a page with a session, counting what waits for its reader, as
 * seen from another tab or program: staff their alerts (`OpsWatch`), which
 * include the questions waiting, everyone else the notices of the contest
 * they are in.
 */
export function CountedDocumentTitle() {
  const { user } = useAuth();
  const alerts = activeAlertCount.use();
  const notices = useUnseenNoticeTotal();
  const isStaff = !!user?.permissions.includes(CONTEST_MANAGE);
  return <DocumentTitle count={isStaff ? alerts : alerts + notices} />;
}
