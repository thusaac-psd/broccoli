import { useTranslation } from '@broccoli/web-sdk/i18n';
import { cn } from '@broccoli/web-sdk/utils';
import { Link, useLocation } from 'react-router';

/** The studio's staff pages, by what follows `/contests/{id}/studio`. */
const PAGES = [
  ['', 'studio.console.title'],
  ['/setup', 'studio.setup.title'],
  ['/slates', 'studio.slates.title'],
  ['/screens', 'studio.venue.screensTitle'],
] as const;

/** Plain links between the studio's pages, the one shown now marked. */
export function StudioLinks({ contestId }: { contestId: number }) {
  const { t } = useTranslation();
  const { pathname } = useLocation();
  return (
    <nav
      aria-label={t('studio.console.nav')}
      className="flex flex-wrap items-center gap-x-4 gap-y-1 text-sm"
    >
      {PAGES.map(([path, title]) => {
        const here = pathname === `/contests/${contestId}/studio${path}`;
        return (
          <Link
            key={path}
            to={`/contests/${contestId}/studio${path}`}
            aria-current={here ? 'page' : undefined}
            className={cn(
              'whitespace-nowrap',
              here
                ? 'font-medium text-foreground'
                : 'text-muted-foreground hover:text-foreground hover:underline',
            )}
          >
            {t(title)}
          </Link>
        );
      })}
    </nav>
  );
}
