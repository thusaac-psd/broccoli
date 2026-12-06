import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Button } from '@broccoli/web-sdk/ui';
import { ArrowLeft, SearchX } from 'lucide-react';
import { Link } from 'react-router';

/**
 * A whole page for a record that does not exist, or that the viewer may not
 * see: what is missing, and the way back to the list it would be in.
 */
export function NotFoundState({
  title,
  description,
  backTo,
  backLabel,
}: {
  title: string;
  description: string;
  backTo: string;
  backLabel: string;
}) {
  const { t } = useTranslation();
  return (
    <div
      role="alert"
      className="flex min-h-[60vh] flex-1 flex-col items-center justify-center gap-4 px-6 text-center"
    >
      <SearchX className="size-10 text-muted-foreground" aria-hidden />
      <div className="grid max-w-md gap-1.5">
        <h1 className="text-xl font-semibold tracking-tight">{title}</h1>
        <p className="text-sm text-muted-foreground">{description}</p>
      </div>
      <div className="flex flex-wrap justify-center gap-2">
        <Button asChild>
          <Link to={backTo}>
            <ArrowLeft className="mr-2 h-4 w-4" />
            {backLabel}
          </Link>
        </Button>
        <Button variant="outline" onClick={() => window.history.back()}>
          {t('error.action.back')}
        </Button>
      </div>
    </div>
  );
}
