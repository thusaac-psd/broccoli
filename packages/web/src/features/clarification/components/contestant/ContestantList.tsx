import type { Clarification } from '@broccoli/web-sdk/clarification';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Input, Timestamp } from '@broccoli/web-sdk/ui';
import { cn } from '@broccoli/web-sdk/utils';
import {
  Globe,
  Mail,
  Megaphone,
  MessageCircle,
  Search,
  User,
} from 'lucide-react';
import type { ReactNode } from 'react';

import { useListPage } from '../../hooks/use-list-page';
import { isAskerReply, lastActivity } from '../../queue';
import { ListPager } from '../ListPager';
import { PinnedMark } from '../PinnedMark';
import { type ProblemChoice, ProblemTag } from '../problem-tags';
import { ThreadStatus } from './ContestantThread';

/** How many rows a page of the list holds. */
const PAGE = 50;

/**
 * The threads a contestant can read, one compact row each, so a contest's
 * hundred answers fit on a screen or two: what it is about, its first
 * lines, where it stands, and a dot on what is new since they last looked.
 */
export function ContestantList({
  items,
  selectedId,
  pickedId,
  onSelect,
  fresh,
  problems,
  viewerId,
  search,
  onSearchChange,
  filters,
  listKey,
  empty,
}: {
  items: readonly Clarification[];
  selectedId: number | null;
  /** The thread the reader picked, which the list pages to; none while the first thread opens on its own. */
  pickedId: number | null;
  onSelect: (id: number) => void;
  /** Threads with something the contestant has not opened yet. */
  fresh: ReadonlySet<number>;
  problems: ReadonlyMap<number, ProblemChoice>;
  viewerId: number;
  search: string;
  onSearchChange: (search: string) => void;
  /** The problem filter, beside the search. */
  filters: ReactNode;
  /** Changes with the view, filter and search, to start the list short again. */
  listKey: string;
  /** What to say when the view has nothing. */
  empty: string;
}) {
  const { t } = useTranslation();
  const { page, setPage, start } = useListPage(
    items.length,
    PAGE,
    listKey,
    pickedId,
    items.findIndex((c) => c.id === pickedId),
  );
  return (
    <div className="flex h-full min-h-0 flex-col">
      <div className="flex shrink-0 flex-col gap-2 border-b p-3 sm:flex-row">
        <div className="relative flex-1">
          <Search
            className="pointer-events-none absolute top-2.5 h-4 w-4 text-muted-foreground"
            style={{ insetInlineStart: '0.625rem' }}
          />
          <Input
            type="search"
            aria-label={t('clarification.contestant.search')}
            placeholder={t('clarification.desk.search')}
            value={search}
            onChange={(e) => onSearchChange(e.target.value)}
            className="h-9"
            style={{ paddingInlineStart: '2.25rem' }}
          />
        </div>
        {filters}
      </div>
      {items.length === 0 ? (
        <div className="flex flex-1 flex-col items-center justify-center gap-2 p-8 text-center text-sm text-muted-foreground">
          <MessageCircle className="h-10 w-10 opacity-20" />
          <p>{search ? t('clarification.contestant.noMatch') : empty}</p>
        </div>
      ) : (
        <ul className="min-h-0 flex-1 divide-y overflow-y-auto">
          {items.slice(start, start + PAGE).map((c) => (
            <Row
              key={c.id}
              clarification={c}
              problem={
                c.problem_id != null ? problems.get(c.problem_id) : undefined
              }
              selected={c.id === selectedId}
              fresh={fresh.has(c.id)}
              viewerId={viewerId}
              onSelect={() => onSelect(c.id)}
            />
          ))}
        </ul>
      )}
      <ListPager
        page={page}
        pageSize={PAGE}
        total={items.length}
        onPageChange={setPage}
      />
    </div>
  );
}

function Row({
  clarification: c,
  problem,
  selected,
  fresh,
  viewerId,
  onSelect,
}: {
  clarification: Clarification;
  problem: ProblemChoice | undefined;
  selected: boolean;
  fresh: boolean;
  viewerId: number;
  onSelect: () => void;
}) {
  const { t } = useTranslation();
  const type = c.clarification_type;
  const mine = type === 'question' && c.author_id === viewerId;
  const Icon =
    type === 'announcement'
      ? Megaphone
      : type === 'direct_message'
        ? Mail
        : mine
          ? User
          : Globe;
  const label =
    type === 'announcement'
      ? t('clarification.announcement')
      : type === 'direct_message'
        ? t('clarification.contestant.fromJudges')
        : mine
          ? t('clarification.contestant.yourQuestion')
          : t('clarification.contestant.askedByOther');
  const answer = c.replies.filter((r) => !isAskerReply(c, r)).at(-1);
  return (
    <li
      className={cn(
        'relative transition-colors',
        selected ? 'bg-primary/10' : 'hover:bg-muted/50',
      )}
    >
      {selected && (
        <span className="absolute inset-y-0 left-0 w-0.5 bg-primary" />
      )}
      <button
        type="button"
        onClick={onSelect}
        aria-current={selected || undefined}
        className="flex w-full gap-2.5 px-3 py-2.5 text-left"
      >
        <Icon
          className={cn(
            'mt-0.5 h-4 w-4 shrink-0',
            type === 'announcement'
              ? 'text-blue-600'
              : type === 'direct_message'
                ? 'text-purple-600'
                : 'text-muted-foreground',
          )}
        />
        <span className="min-w-0 flex-1">
          <span className="flex items-center gap-1.5">
            <PinnedMark clarification={c} compact />
            <ProblemTag problem={problem} />
            <span
              className={cn(
                'truncate text-xs text-muted-foreground',
                fresh && 'font-semibold text-foreground',
              )}
            >
              {label}
            </span>
            <span className="ml-auto flex shrink-0 items-center gap-1.5 text-xs text-muted-foreground">
              {fresh && (
                <span
                  className="h-2 w-2 rounded-full bg-primary"
                  role="img"
                  aria-label={t('clarification.contestant.new')}
                />
              )}
              <Timestamp value={lastActivity(c)} format="time" />
            </span>
          </span>
          <span
            className={cn(
              'mt-0.5 line-clamp-2 text-sm',
              fresh && 'font-medium',
            )}
          >
            {c.content}
          </span>
          {(answer || type === 'question') && (
            <span className="mt-1 flex items-center gap-2">
              <ThreadStatus clarification={c} viewerId={viewerId} compact />
              {answer && (
                <span className="truncate text-xs text-muted-foreground">
                  {answer.content}
                </span>
              )}
            </span>
          )}
        </span>
      </button>
    </li>
  );
}
