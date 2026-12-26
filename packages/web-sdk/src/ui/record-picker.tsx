import {
  keepPreviousData,
  type QueryKey,
  useQuery,
} from '@tanstack/react-query';
import { Check, ChevronDown, Loader2, Search, X } from 'lucide-react';
import { type ReactNode, useEffect, useId, useState } from 'react';

import { useTranslation } from '@/i18n';
import { Button } from '@/ui/button';
import { Popover, PopoverContent, PopoverTrigger } from '@/ui/popover';
import { cn } from '@/utils';

/** One record a picker offers. */
export interface RecordOption {
  value: number | string;
  /** What the record is called: a title, a username. */
  label: string;
  /** What else tells it apart: its id, its label in a contest. */
  detail?: string;
}

/**
 * Picks one record (a problem, a contest, a user) by what people know it
 * by, searching as they type: its name, its label, or its id. `load` answers
 * the records matching a search; `selected` is the picked record as shown on
 * the trigger, which the caller resolves (a filter read from the address
 * holds only an id).
 */
export function RecordPicker({
  label,
  icon,
  placeholder,
  searchPlaceholder,
  queryKey,
  load,
  selected,
  onChange,
  variant = 'field',
  className,
}: {
  /** The picker's accessible name: what it picks. */
  label: string;
  icon?: ReactNode;
  /** Shown while nothing is picked, such as "Any problem". */
  placeholder: string;
  searchPlaceholder?: string;
  /** Distinguishes this picker's searches in the query cache. */
  queryKey: QueryKey;
  load: (search: string) => Promise<RecordOption[]>;
  /** The picked record; `null` for none. */
  selected: RecordOption | null;
  onChange: (option: RecordOption | null) => void;
  /**
   * `field` fills a form row; `filter` sits in a list's filter row, as tall
   * as the other filters and as wide as its label.
   */
  variant?: 'field' | 'filter';
  className?: string;
}) {
  const { t } = useTranslation();
  const [open, setOpen] = useState(false);
  const [search, setSearch] = useState('');
  const [debounced, setDebounced] = useState('');
  const [active, setActive] = useState(0);
  const listId = useId();

  useEffect(() => {
    const timer = setTimeout(() => setDebounced(search.trim()), 200);
    return () => clearTimeout(timer);
  }, [search]);

  const options = useQuery({
    queryKey: [...queryKey, 'picker', debounced],
    queryFn: () => load(debounced),
    enabled: open,
    placeholderData: keepPreviousData,
  });
  const found = options.data ?? [];

  useEffect(() => setActive(0), [debounced]);

  const pick = (option: RecordOption | null) => {
    onChange(option);
    setOpen(false);
    setSearch('');
  };

  const onKeyDown = (event: React.KeyboardEvent<HTMLInputElement>) => {
    if (event.key === 'ArrowDown') {
      event.preventDefault();
      setActive((i) => Math.min(i + 1, found.length - 1));
    } else if (event.key === 'ArrowUp') {
      event.preventDefault();
      setActive((i) => Math.max(i - 1, 0));
    } else if (event.key === 'Enter') {
      event.preventDefault();
      if (found[active]) pick(found[active]);
    }
  };

  const optionId = (i: number) => `${listId}-${i}`;

  return (
    <div
      className={cn(
        'flex items-center',
        variant === 'filter' && 'w-auto max-w-64',
        className,
      )}
    >
      <Popover open={open} onOpenChange={setOpen}>
        <PopoverTrigger asChild>
          <Button
            type="button"
            variant="outline"
            aria-label={
              selected
                ? t('picker.selected', { name: label, value: selected.label })
                : label
            }
            className={cn(
              'min-w-0 flex-1 justify-between gap-2',
              variant === 'filter' ? 'h-8 font-normal' : 'h-9',
              selected && 'rounded-r-none border-r-0',
            )}
          >
            <span className="flex min-w-0 items-center gap-2">
              {icon && <span className="text-muted-foreground">{icon}</span>}
              {selected ? (
                <span className="flex min-w-0 items-baseline gap-1.5">
                  <span className="truncate">{selected.label}</span>
                  {selected.detail && (
                    <span className="shrink-0 text-xs text-muted-foreground">
                      {selected.detail}
                    </span>
                  )}
                </span>
              ) : (
                <span className="truncate text-muted-foreground">
                  {placeholder}
                </span>
              )}
            </span>
            <ChevronDown className="h-4 w-4 shrink-0 text-muted-foreground" />
          </Button>
        </PopoverTrigger>
        <PopoverContent className="w-80 p-0" align="start">
          <div className="relative border-b">
            <Search
              className="pointer-events-none absolute top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-muted-foreground"
              style={{ insetInlineStart: '0.75rem' }}
            />
            <input
              role="combobox"
              aria-label={searchPlaceholder ?? t('picker.search')}
              aria-expanded
              aria-controls={listId}
              aria-autocomplete="list"
              aria-activedescendant={
                found[active] ? optionId(active) : undefined
              }
              placeholder={searchPlaceholder ?? t('picker.search')}
              value={search}
              onChange={(e) => setSearch(e.target.value)}
              onKeyDown={onKeyDown}
              className="h-10 w-full bg-transparent pr-8 text-sm outline-none placeholder:text-muted-foreground"
              style={{ paddingInlineStart: '2.25rem' }}
              autoFocus
            />
            {options.isFetching && (
              <Loader2 className="absolute right-3 top-1/2 h-3.5 w-3.5 -translate-y-1/2 animate-spin text-muted-foreground" />
            )}
          </div>
          <ul
            id={listId}
            role="listbox"
            aria-label={label}
            className="max-h-64 overflow-y-auto p-1"
          >
            {options.isError ? (
              <li
                role="alert"
                className="px-3 py-6 text-center text-sm text-destructive"
              >
                {t('picker.loadFailed')}
              </li>
            ) : options.isPending ? (
              <li className="px-3 py-6 text-center text-sm text-muted-foreground">
                {t('common.loading')}
              </li>
            ) : found.length === 0 ? (
              <li className="px-3 py-6 text-center text-sm text-muted-foreground">
                {t('picker.noMatches')}
              </li>
            ) : (
              found.map((option, i) => {
                const isSelected = selected?.value === option.value;
                return (
                  <li
                    key={option.value}
                    id={optionId(i)}
                    role="option"
                    aria-selected={isSelected}
                    onMouseEnter={() => setActive(i)}
                    onMouseDown={(e) => e.preventDefault()}
                    onClick={() => pick(option)}
                    className={`flex cursor-pointer items-center gap-2 rounded-sm px-2 py-1.5 text-sm ${
                      i === active ? 'bg-accent text-accent-foreground' : ''
                    }`}
                  >
                    <Check
                      className={`h-3.5 w-3.5 shrink-0 ${
                        isSelected ? 'opacity-100' : 'opacity-0'
                      }`}
                    />
                    <span className="min-w-0 flex-1 truncate">
                      {option.label}
                    </span>
                    {option.detail && (
                      <span className="shrink-0 text-xs text-muted-foreground">
                        {option.detail}
                      </span>
                    )}
                  </li>
                );
              })
            )}
          </ul>
        </PopoverContent>
      </Popover>
      {selected && (
        <Button
          type="button"
          variant="outline"
          size="icon"
          aria-label={t('picker.clear', { name: label })}
          className={cn(
            'shrink-0 rounded-l-none',
            variant === 'filter' ? 'h-8 w-8' : 'h-9 w-9',
          )}
          onClick={() => pick(null)}
        >
          <X className="h-3.5 w-3.5" />
        </Button>
      )}
    </div>
  );
}
