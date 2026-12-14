import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Input } from '@broccoli/web-sdk/ui';
import { cn } from '@broccoli/web-sdk/utils';
import { Loader2, Search } from 'lucide-react';
import { useId, useState } from 'react';

import { useParticipantSearch } from '../hooks';
import type { ActivityUser } from './parts';

/**
 * A search box over the contest's participants, by username or display
 * name: the first thing an appeal needs is the person who made it. Arrow keys
 * move through the matches and Enter opens one.
 */
export function ParticipantSearch({
  contestId,
  onSelect,
  placeholder,
  excludeId,
  autoFocus,
  className,
}: {
  contestId: number;
  onSelect: (person: ActivityUser) => void;
  placeholder: string;
  excludeId?: number;
  autoFocus?: boolean;
  className?: string;
}) {
  const { t } = useTranslation();
  const [text, setText] = useState('');
  const [open, setOpen] = useState(false);
  const [highlight, setHighlight] = useState(0);
  const listId = useId();
  const { search, settled } = useParticipantSearch(contestId, text);
  const matches = (search.data ?? []).filter((p) => p.id !== excludeId);
  const showList = open && text.trim().length > 0;

  const choose = (person: ActivityUser) => {
    onSelect(person);
    setText('');
    setOpen(false);
  };

  return (
    <div className={cn('relative', className)}>
      <Search
        className="pointer-events-none absolute left-3 top-1/2 size-4 -translate-y-1/2 text-muted-foreground"
        aria-hidden
      />
      <Input
        role="combobox"
        aria-expanded={showList}
        aria-controls={listId}
        aria-autocomplete="list"
        aria-activedescendant={
          showList && matches.length > 0
            ? `${listId}-${Math.min(highlight, matches.length - 1)}`
            : undefined
        }
        aria-label={placeholder}
        autoFocus={autoFocus}
        value={text}
        placeholder={placeholder}
        className="h-8 pl-9 pr-9"
        onChange={(e) => {
          setText(e.target.value);
          setOpen(true);
          setHighlight(0);
        }}
        onFocus={() => setOpen(true)}
        onBlur={() => setTimeout(() => setOpen(false), 120)}
        onKeyDown={(e) => {
          if (!showList || matches.length === 0) return;
          if (e.key === 'ArrowDown') {
            e.preventDefault();
            setHighlight((h) => (h + 1) % matches.length);
          } else if (e.key === 'ArrowUp') {
            e.preventDefault();
            setHighlight((h) => (h - 1 + matches.length) % matches.length);
          } else if (e.key === 'Enter') {
            e.preventDefault();
            // Only a match for what is typed now, never the last search's.
            if (settled)
              choose(matches[Math.min(highlight, matches.length - 1)]);
          } else if (e.key === 'Escape') {
            setOpen(false);
          }
        }}
      />
      {search.isFetching && (
        <Loader2
          className="absolute right-3 top-1/2 size-4 -translate-y-1/2 animate-spin text-muted-foreground"
          aria-hidden
        />
      )}
      {showList && (
        <ul
          id={listId}
          role="listbox"
          className="absolute z-20 mt-1 max-h-72 w-full overflow-y-auto rounded-md border bg-popover p-1 text-popover-foreground shadow-md"
        >
          {search.isError ? (
            <li className="px-3 py-2 text-sm text-destructive">
              {t('integrity.search.failed')}
            </li>
          ) : matches.length === 0 && !search.isFetching ? (
            <li className="px-3 py-2 text-sm text-muted-foreground">
              {t('integrity.search.none')}
            </li>
          ) : (
            matches.map((person, i) => (
              <li
                key={person.id}
                id={`${listId}-${i}`}
                role="option"
                aria-selected={i === highlight}
                className={cn(
                  'flex cursor-pointer items-baseline gap-2 rounded-sm px-3 py-2 text-sm',
                  i === highlight && 'bg-accent text-accent-foreground',
                )}
                onMouseDown={(e) => {
                  e.preventDefault();
                  choose(person);
                }}
                onMouseEnter={() => setHighlight(i)}
              >
                <span className="min-w-0 truncate font-medium">
                  {person.display_name || person.username}
                </span>
                <span className="truncate text-xs text-muted-foreground">
                  @{person.username}
                </span>
              </li>
            ))
          )}
        </ul>
      )}
    </div>
  );
}
