import { useAuth } from '@broccoli/web-sdk/auth';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { QueryLoading, SignInPrompt } from '@broccoli/web-sdk/ui';

/**
 * What a page shows a viewer who may not see it. While the session is being
 * restored nobody is known yet, so it waits; a guest is asked to sign in (and
 * comes back here); only a signed-in user is told they lack permission.
 */
export function Unauthorized() {
  const { t } = useTranslation();
  const { user, isLoading } = useAuth();
  if (isLoading) return <QueryLoading className="p-6" />;
  if (!user) return <SignInPrompt />;
  return (
    <p role="alert" className="p-6 text-sm text-muted-foreground">
      {t('admin.unauthorized')}
    </p>
  );
}
