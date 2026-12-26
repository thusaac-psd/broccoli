import { errorKindKey } from '@broccoli/web-sdk/api';
import { useAuth } from '@broccoli/web-sdk/auth';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { CONTEST_MANAGE } from '@broccoli/web-sdk/permissions';
import { EmptyState, SignInPrompt } from '@broccoli/web-sdk/ui';
import type { ReactNode } from 'react';

/**
 * A studio page for the people who run the contest. A tablet that scanned the
 * console's address is not signed in yet, so it is asked to sign in and comes
 * back here; an account that may not run the contest is told so, and offered
 * none of the page's controls.
 */
export function StaffOnly({ children }: { children: ReactNode }) {
  const { t } = useTranslation();
  const { user, isLoading, unreachable } = useAuth();
  if (user?.permissions.includes(CONTEST_MANAGE)) return children;
  if (user) {
    return (
      <EmptyState className="m-4">{t(errorKindKey('forbidden'))}</EmptyState>
    );
  }
  if (isLoading || unreachable) {
    return (
      <EmptyState className="m-4">{t('studio.console.connecting')}</EmptyState>
    );
  }
  return <SignInPrompt />;
}
