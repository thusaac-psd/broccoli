import { useTranslation } from '@broccoli/web-sdk/i18n';
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogTitle,
  NavPagesContext,
  useNavPages,
} from '@broccoli/web-sdk/ui';
import { cn } from '@broccoli/web-sdk/utils';
import { Loader2, Search } from 'lucide-react';
import { useEffect, useId, useState } from 'react';
import { useNavigate } from 'react-router';

import { SidebarPages } from '@/components/Sidebar';
import type { SearchRecord } from '@/features/search/hooks/use-search-records';
import {
  type SearchGroup,
  useStaffSearch,
} from '@/features/search/hooks/use-staff-search';
import { opensSearch } from '@/features/search/shortcut';
import type { MessageKey } from '@/lib/i18n/catalog';

const GROUP_LABEL: Record<SearchGroup['id'], MessageKey> = {
  contestPages: 'search.group.contestPages',
  pages: 'search.group.pages',
  problems: 'search.group.problems',
  contestants: 'search.group.contestants',
  contests: 'search.group.contests',
  otherProblems: 'search.group.otherProblems',
  library: 'search.group.library',
  users: 'search.group.users',
  questions: 'search.group.questions',
  actions: 'search.group.actions',
  settings: 'search.group.settings',
  plugins: 'search.group.plugins',
  submissions: 'search.group.submissions',
};

/** Jumps to anything the staff member may open, by name. */
export function StaffSearch({
  open,
  onOpenChange,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
}) {
  const { t } = useTranslation();
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (!opensSearch(event)) return;
      event.preventDefault();
      onOpenChange(true);
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [onOpenChange]);

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="gap-0 p-0 sm:max-w-xl">
        <DialogTitle className="sr-only">{t('search.open')}</DialogTitle>
        <DialogDescription className="sr-only">
          {t('search.description')}
        </DialogDescription>
        <SearchPanel onClose={() => onOpenChange(false)} />
      </DialogContent>
    </Dialog>
  );
}

function SearchPanel({ onClose }: { onClose: () => void }) {
  const { t } = useTranslation();
  const navigate = useNavigate();
  const listId = useId();
  const { pages, collect } = useNavPages();
  const [text, setText] = useState('');
  const { groups, seesSeats, pending, failed, truncated } = useStaffSearch(
    text,
    pages,
  );
  // The picked result, by key: results that arrive later never move it.
  const [picked, setPicked] = useState<string | null>(null);
  // Enter was pressed before what is typed was searched.
  const [opening, setOpening] = useState(false);

  const prompt = seesSeats
    ? t('search.placeholder')
    : t('search.placeholderSite');
  const results = groups.flatMap((g) => g.results);
  const found = results.findIndex((r) => r.key === picked);
  const active = found === -1 ? 0 : found;
  const current = results.at(active);
  const optionId = (key: string) => `${listId}-${key}`;

  const go = (result: SearchRecord) => {
    onClose();
    navigate(result.to);
  };

  useEffect(() => {
    if (!opening || pending) return;
    setOpening(false);
    if (current) go(current);
    // eslint-disable-next-line react-hooks/exhaustive-deps -- once, when the answer is in
  }, [opening, pending]);

  useEffect(() => {
    if (current) {
      document
        .getElementById(optionId(current.key))
        ?.scrollIntoView({ block: 'nearest' });
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps -- when another result is picked
  }, [current?.key]);

  const onKeyDown = (event: React.KeyboardEvent<HTMLInputElement>) => {
    // Enter ends a word typed through an input method; it opens nothing.
    if (event.nativeEvent.isComposing) return;
    if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
      event.preventDefault();
      const step = event.key === 'ArrowDown' ? 1 : -1;
      const next = Math.min(Math.max(active + step, 0), results.length - 1);
      setPicked(results[next]?.key ?? null);
    } else if (event.key === 'Enter') {
      event.preventDefault();
      if (pending) setOpening(true);
      else if (current) go(current);
    }
  };

  return (
    <>
      <div hidden>
        <NavPagesContext value={collect}>
          <SidebarPages />
        </NavPagesContext>
      </div>
      <div className="relative border-b">
        <Search className="pointer-events-none absolute left-4 top-1/2 size-4 -translate-y-1/2 text-muted-foreground" />
        <input
          role="combobox"
          aria-label={prompt}
          aria-expanded
          aria-controls={listId}
          aria-autocomplete="list"
          aria-activedescendant={current ? optionId(current.key) : undefined}
          placeholder={prompt}
          value={text}
          onChange={(e) => {
            setText(e.target.value);
            setPicked(null);
            setOpening(false);
          }}
          onKeyDown={onKeyDown}
          className="h-13 w-full bg-transparent pl-11 pr-12 text-base outline-none placeholder:text-muted-foreground sm:text-sm"
          autoFocus
        />
      </div>
      <div
        id={listId}
        role="listbox"
        aria-label={t('search.results')}
        aria-busy={pending}
        className="h-96 overflow-y-auto p-2 max-sm:h-[calc(100dvh-7rem)]"
      >
        {groups.map((group) => (
          <div
            key={group.id}
            role="group"
            aria-label={group.title ?? t(GROUP_LABEL[group.id])}
          >
            <div
              aria-hidden
              className="px-2 pb-1 pt-2 text-xs font-medium text-muted-foreground"
            >
              {group.title ?? t(GROUP_LABEL[group.id])}
            </div>
            {group.results.map((result) => (
              <Option
                key={result.key}
                id={optionId(result.key)}
                result={result}
                active={result === current}
                onHover={() => setPicked(result.key)}
                onPick={() => go(result)}
              />
            ))}
          </div>
        ))}
        {truncated && text.trim() !== '' && (
          <p className="px-2 py-3 text-xs text-muted-foreground">
            {t('search.truncated')}
          </p>
        )}
        {pending ? (
          <p
            role="status"
            className="flex items-center gap-2 px-2 py-3 text-sm text-muted-foreground"
          >
            <Loader2 className="size-4 animate-spin" />
            {t('search.searching')}
          </p>
        ) : failed ? (
          <p role="alert" className="px-2 py-3 text-sm text-destructive">
            {t('search.failed')}
          </p>
        ) : (
          results.length === 0 && (
            <p
              role="status"
              className="px-2 py-10 text-center text-sm text-muted-foreground"
            >
              {t('search.none')}
            </p>
          )
        )}
      </div>
    </>
  );
}

function Option({
  id,
  result,
  active,
  onHover,
  onPick,
}: {
  id: string;
  result: SearchRecord;
  active: boolean;
  onHover: () => void;
  onPick: () => void;
}) {
  const Icon = result.icon;
  return (
    <div
      id={id}
      role="option"
      aria-selected={active}
      onMouseMove={active ? undefined : onHover}
      onMouseDown={(e) => e.preventDefault()}
      onClick={onPick}
      className={cn(
        'flex cursor-pointer items-center gap-3 rounded-md px-2 py-2 text-sm',
        active && 'bg-accent text-accent-foreground',
      )}
    >
      <Icon className="size-4 shrink-0 text-muted-foreground" />
      <span className="min-w-0 flex-1 truncate">{result.label}</span>
      {result.detail && (
        <span className="max-w-[45%] shrink-0 truncate text-xs text-muted-foreground">
          {result.detail}
        </span>
      )}
    </div>
  );
}
