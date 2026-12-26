import { useErrorMessage } from '@broccoli/web-sdk/api';
import { registerPath, safeReturnPath, useAuth } from '@broccoli/web-sdk/auth';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import {
  Button,
  Card,
  CardContent,
  CardFooter,
  CardHeader,
  CardTitle,
  Input,
  Label,
} from '@broccoli/web-sdk/ui';
import { type FormEvent, useEffect, useRef, useState } from 'react';
import { Link, useNavigate, useSearchParams } from 'react-router';

import { useRegistrationOpen } from '@/features/auth/hooks/use-registration-status';
import {
  signInRetryDelay,
  signInRetryNotice,
} from '@/features/auth/utils/sign-in-retry';

export default function LoginForm() {
  const { t } = useTranslation();
  const errorMessage = useErrorMessage();
  const { user, login, logout } = useAuth();
  const navigate = useNavigate();
  const [searchParams] = useSearchParams();
  const next = safeReturnPath(searchParams.get('next'));
  const registrationOpen = useRegistrationOpen();

  const [username, setUsername] = useState('');
  const [password, setPassword] = useState('');
  const [error, setError] = useState('');
  const [isSubmitting, setIsSubmitting] = useState(false);
  // A sign-in the server is too busy to check is tried again on its own
  // while the form is on screen.
  const mounted = useRef(true);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    setError('');
    setIsSubmitting(true);

    try {
      for (let failures = 1; ; failures += 1) {
        try {
          await login({ username, password });
          break;
        } catch (err) {
          const delay = signInRetryDelay(err, failures);
          if (delay === null || !mounted.current) throw err;
          setError(t(signInRetryNotice(err)));
          await new Promise((resolve) => setTimeout(resolve, delay));
          if (!mounted.current) return;
        }
      }
      // Still submitting until the page is gone: the account that just
      // signed in is not asked whether to continue. Back never returns to
      // the form.
      navigate(next, { replace: true });
    } catch (err) {
      if (mounted.current) {
        setError(errorMessage(err, t('auth.invalidCredentials')));
        setIsSubmitting(false);
      }
    }
  };

  if (user && !isSubmitting) {
    return (
      <Card className="w-full max-w-md">
        <CardHeader>
          <CardTitle className="text-2xl">{t('auth.loginTitle')}</CardTitle>
        </CardHeader>
        <CardContent>
          <p className="break-words text-sm">
            {t('auth.signedInAs', { name: user.display_name || user.username })}
          </p>
        </CardContent>
        <CardFooter className="gap-2">
          <Button asChild className="flex-1">
            <Link to={next} replace>
              {t('auth.continue')}
            </Link>
          </Button>
          <Button
            variant="outline"
            className="flex-1"
            onClick={() => void logout()}
          >
            {t('auth.switchAccount')}
          </Button>
        </CardFooter>
      </Card>
    );
  }

  return (
    <Card className="w-full max-w-md">
      <CardHeader>
        <CardTitle className="text-2xl">{t('auth.loginTitle')}</CardTitle>
      </CardHeader>
      <form onSubmit={handleSubmit}>
        <CardContent className="space-y-4">
          {error && (
            <p role="alert" className="text-sm text-destructive">
              {error}
            </p>
          )}
          <div className="space-y-2">
            <Label htmlFor="username">{t('auth.username')}</Label>
            <Input
              id="username"
              autoComplete="username"
              value={username}
              onChange={(e) => setUsername(e.target.value)}
              required
            />
          </div>
          <div className="space-y-2">
            <Label htmlFor="password">{t('auth.password')}</Label>
            <Input
              id="password"
              type="password"
              autoComplete="current-password"
              value={password}
              onChange={(e) => setPassword(e.target.value)}
              required
            />
          </div>
        </CardContent>
        <CardFooter className="flex-col gap-4">
          <Button type="submit" className="w-full" disabled={isSubmitting}>
            {t('auth.login')}
          </Button>
          {registrationOpen && (
            <p className="text-sm text-muted-foreground">
              {t('auth.noAccount')}{' '}
              <Link to={registerPath(next)} className="text-primary underline">
                {t('auth.register')}
              </Link>
            </p>
          )}
        </CardFooter>
      </form>
    </Card>
  );
}
