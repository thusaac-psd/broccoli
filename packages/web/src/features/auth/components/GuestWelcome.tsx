import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Button } from '@broccoli/web-sdk/ui';
import { Link } from 'react-router';

import { useRegistrationOpen } from '@/features/auth/hooks/use-registration-status';

export function GuestWelcome() {
  const { t } = useTranslation();
  const registrationOpen = useRegistrationOpen();

  return (
    <div className="flex min-h-[70vh] flex-col items-center justify-center gap-2 px-4 text-center">
      <h1 className="text-2xl font-semibold tracking-tight">
        {t('homepage.welcome')}
      </h1>
      <p className="text-sm text-muted-foreground">
        {t('homepage.welcomeDesc')}
      </p>
      <div className="mt-4 flex justify-center gap-2">
        <Button asChild className="min-w-24">
          <Link to="/login">{t('nav.signIn')}</Link>
        </Button>
        {registrationOpen && (
          <Button variant="outline" asChild>
            <Link to="/register">{t('nav.signUp')}</Link>
          </Button>
        )}
      </div>
    </div>
  );
}
