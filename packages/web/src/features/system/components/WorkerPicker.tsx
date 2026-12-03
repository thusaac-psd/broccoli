import { useApiClient } from '@broccoli/web-sdk/api';
import { useDebouncedValue } from '@broccoli/web-sdk/hooks';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import {
  Input,
  Popover,
  PopoverContent,
  PopoverTrigger,
} from '@broccoli/web-sdk/ui';
import { keepPreviousData, useQuery } from '@tanstack/react-query';
import { Search } from 'lucide-react';
import { type ReactNode, useState } from 'react';

import { fetchWorkers } from '@/features/system/api/fetch-system-lists';

/** Workers a search shows at once; a longer match is narrowed by typing. */
const MATCHES = 20;

export interface PickerChoice {
  value: string;
  label: string;
}

/**
 * A popover that finds a live worker by id, host, IP or version on the
 * server and picks it. `choices` are offered above the workers, e.g. "keep
 * the routing". Workers in `exclude` are not offered.
 */
export function WorkerPicker({
  trigger,
  onPick,
  choices = [],
  exclude = [],
  disabled,
}: {
  trigger: ReactNode;
  onPick: (value: string) => void;
  choices?: PickerChoice[];
  exclude?: readonly string[];
  disabled?: boolean;
}) {
  const { t } = useTranslation();
  const apiClient = useApiClient();
  const [open, setOpen] = useState(false);
  const [search, setSearch] = useState('');
  const query = useDebouncedValue(search.trim(), 300);
  const workers = useQuery({
    queryKey: ['system', 'workers', 'picker', query],
    queryFn: () =>
      fetchWorkers(apiClient, {
        page: 1,
        per_page: MATCHES,
        search: query || undefined,
      }),
    enabled: open,
    placeholderData: keepPreviousData,
  });
  const offered = (workers.data?.data ?? []).filter(
    (w) => !exclude.includes(w.id),
  );
  const more = (workers.data?.pagination.total ?? 0) > MATCHES;

  function pick(value: string) {
    onPick(value);
    setOpen(false);
    setSearch('');
  }

  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverTrigger asChild disabled={disabled}>
        {trigger}
      </PopoverTrigger>
      <PopoverContent align="start" className="w-72 p-0">
        {choices.length > 0 && (
          <div className="border-b p-1">
            {choices.map((choice) => (
              <button
                key={choice.value}
                type="button"
                onClick={() => pick(choice.value)}
                className="block w-full rounded-sm px-2 py-1.5 text-left text-xs hover:bg-muted"
              >
                {choice.label}
              </button>
            ))}
          </div>
        )}
        <div className="relative border-b p-2">
          <Search className="pointer-events-none absolute left-4 top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-muted-foreground" />
          <Input
            type="search"
            value={search}
            onChange={(event) => setSearch(event.target.value)}
            placeholder={t('system.workers.search')}
            aria-label={t('system.workers.search')}
            className="h-8 pl-7 text-xs"
          />
        </div>
        <div className="max-h-64 overflow-y-auto p-1">
          {workers.isError ? (
            <p className="px-2 py-3 text-xs text-destructive">
              {t('submissionDetail.workersUnavailable')}
            </p>
          ) : workers.isPending ? (
            <p className="px-2 py-3 text-xs text-muted-foreground">
              {t('common.loading')}
            </p>
          ) : offered.length === 0 ? (
            <p className="px-2 py-3 text-xs text-muted-foreground">
              {t('system.workers.noMatch')}
            </p>
          ) : (
            offered.map((w) => (
              <button
                key={w.id}
                type="button"
                onClick={() => pick(w.id)}
                className="block w-full rounded-sm px-2 py-1.5 text-left hover:bg-muted"
              >
                <div className="truncate font-mono text-xs font-medium">
                  {w.id}
                </div>
                {w.hostname && (
                  <div className="truncate text-[11px] text-muted-foreground">
                    {w.hostname}
                  </div>
                )}
              </button>
            ))
          )}
          {more && (
            <p className="px-2 py-1.5 text-[11px] text-muted-foreground">
              {t('system.workers.narrow')}
            </p>
          )}
        </div>
      </PopoverContent>
    </Popover>
  );
}
