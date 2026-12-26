import { useServerNow } from '@broccoli/web-sdk/api';
import type { ContestSummary } from '@broccoli/web-sdk/contest';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Badge, Input, PaginatedList, Timestamp } from '@broccoli/web-sdk/ui';
import { Search } from 'lucide-react';
import { useEffect, useState } from 'react';
import { Link } from 'react-router';

import { getContestStatus, viewerPhase } from '@/features/contest/utils/status';

const SEARCH_DELAY_MS = 300;

export function ContestSelector({
  contests,
  pagination,
  onPageChange,
  search,
  onSearchChange,
  loading,
}: {
  contests: ContestSummary[];
  pagination: {
    page: number;
    per_page: number;
    total: number;
    total_pages: number;
  };
  onPageChange: (page: number) => void;
  search: string;
  onSearchChange: (search: string) => void;
  loading: boolean;
}) {
  const { t } = useTranslation();
  // The badges follow the clock between fetches, as the contest page does.
  const now = useServerNow(10_000);
  const [draft, setDraft] = useState(search);
  // The box follows a search it did not ask for (Back, the logo's link to
  // the whole list) instead of putting its own text back into the URL.
  const [asked, setAsked] = useState(search);
  const [followed, setFollowed] = useState(search);
  if (followed !== search) {
    setFollowed(search);
    if (search !== asked) {
      setAsked(search);
      setDraft(search);
    }
  }

  // Searches once typing pauses, not on every key.
  useEffect(() => {
    const next = draft.trim();
    if (next === search) return;
    const timer = setTimeout(() => {
      setAsked(next);
      onSearchChange(next);
    }, SEARCH_DELAY_MS);
    return () => clearTimeout(timer);
  }, [draft, search, onSearchChange]);

  return (
    <div className="space-y-3">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <h2 className="text-lg font-semibold">{t('homepage.selectContest')}</h2>
        <div className="relative w-full sm:w-64">
          <Search className="pointer-events-none absolute left-2.5 top-1/2 h-4 w-4 -translate-y-1/2 text-muted-foreground" />
          <Input
            type="search"
            value={draft}
            onChange={(event) => setDraft(event.target.value)}
            placeholder={t('contests.searchPlaceholder')}
            aria-label={t('contests.searchPlaceholder')}
            className="pl-8"
          />
        </div>
      </div>
      {contests.length === 0 ? (
        <p className="py-6 text-center text-sm text-muted-foreground">
          {t('table.noResults')}
        </p>
      ) : (
        <PaginatedList
          items={contests}
          pagination={pagination}
          onPageChange={onPageChange}
          loading={loading}
        >
          {(rows) => (
            <ul className="divide-y rounded-md border">
              {rows.map((contest) => {
                // The badge agrees with the window beside it: the viewer's
                // own when they start late.
                const { label, variant } = getContestStatus(
                  { ...contest, phase: viewerPhase(contest, now) },
                  t,
                );
                return (
                  <li key={contest.id}>
                    <Link
                      to={`/contests/${contest.id}`}
                      className="flex flex-wrap items-center gap-x-3 gap-y-0.5 px-3 py-2 text-sm transition-colors hover:bg-muted/50"
                    >
                      <span className="min-w-0 flex-1 basis-full truncate font-medium sm:basis-0">
                        {contest.title}
                      </span>
                      {/* The viewer's own window when they take part (a
                          late start, pauses), else the end a pause moved:
                          what the contest page shows. */}
                      <span className="min-w-0 text-xs text-muted-foreground tabular-nums">
                        <Timestamp
                          value={
                            contest.my_window?.starts_at ?? contest.start_time
                          }
                        />{' '}
                        –{' '}
                        <Timestamp
                          value={
                            contest.my_window?.ends_at ??
                            contest.timeline.ends_at
                          }
                        />
                      </span>
                      <Badge variant={variant} className="shrink-0">
                        {label}
                      </Badge>
                    </Link>
                  </li>
                );
              })}
            </ul>
          )}
        </PaginatedList>
      )}
    </div>
  );
}
