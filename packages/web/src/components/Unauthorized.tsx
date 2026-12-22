import { useAuth } from '@broccoli/web-sdk/auth';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Button, QueryLoading, SignInPrompt } from '@broccoli/web-sdk/ui';
import { Link } from 'react-router';

/**
 * What a page shows a viewer who may not see it. While the session is being
 * restored nobody is known yet, so it waits; a guest is asked to sign in (and
 * comes back here); only a signed-in user is told they lack permission, with
 * the way to the contests they can open.
 */
export function Unauthorized() {
  const { t } = useTranslation();
  const { user, isLoading } = useAuth();
  if (isLoading) return <QueryLoading className="p-6" />;
  if (!user) return <SignInPrompt />;
  return (
    <div
      role="alert"
      className="flex flex-col items-start gap-3 p-6 text-sm text-muted-foreground"
    >
      <p>{t('admin.unauthorized')}</p>
      <Button asChild variant="outline" size="sm">
        <Link to="/">{t('sidebar.selector')}</Link>
      </Button>
    </div>
  );
}
