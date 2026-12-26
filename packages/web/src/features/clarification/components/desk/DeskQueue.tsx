import { API_LIMITS, useServerNow } from '@broccoli/web-sdk/api';
import type { Clarification } from '@broccoli/web-sdk/clarification';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import {
  Button,
  Checkbox,
  SearchInput,
  WithTooltip,
} from '@broccoli/web-sdk/ui';
import { cn } from '@broccoli/web-sdk/utils';
import {
  CheckCircle2,
  Globe,
  Hand,
  Inbox,
  Mail,
  Megaphone,
} from 'lucide-react';
import { type ReactNode, useEffect, useRef } from 'react';

import { useListPage } from '../../hooks/use-list-page';
import {
  DESK_VIEWS,
  type DeskView,
  liveClaimant,
  needsAnswer,
  waitingSince,
} from '../../queue';
import { ListPager } from '../ListPager';
import { PinnedMark } from '../PinnedMark';
import { type ProblemChoice, ProblemTag } from '../problem-tags';
import { ViewTabs } from '../ViewTabs';
import { AccountName } from './AccountName';
import { WaitBadge } from './WaitBadge';

/** How many rows a page of the queue holds. */
const PAGE = 50;

const VIEW_LABEL = {
  open: 'clarification.desk.view.open',
  answered: 'clarification.desk.view.answered',
  announcements: 'clarification.desk.view.announcements',
  messages: 'clarification.desk.view.messages',
  all: 'clarification.desk.view.all',
} as const satisfies Record<DeskView, string>;

const EMPTY_LABEL = {
  open: 'clarification.desk.empty.open',
  answered: 'clarification.desk.empty.answered',
  announcements: 'clarification.desk.empty.announcements',
  messages: 'clarification.desk.empty.messages',
  all: 'clarification.desk.empty.all',
} as const satisfies Record<DeskView, string>;

/** The judge's switch between the queue and the other views, with counts. */
export function DeskViewTabs({
  view,
  counts,
  onChange,
}: {
  view: DeskView;
  counts: Record<DeskView, number>;
  onChange: (view: DeskView) => void;
}) {
  const { t } = useTranslation();
  return (
    <ViewTabs
      views={DESK_VIEWS}
      value={view}
      labelOf={(v) => t(VIEW_LABEL[v])}
      counts={counts}
      urgent={(v) => v === 'open'}
      label={t('clarification.desk.views')}
      onChange={onChange}
    />
  );
}

/**
 * The list a judge works down. Each row says what the thread is about, who
 * asked, how long they have waited and whether another judge has it. Rows
 * can be ticked to answer several duplicates at once.
 */
export function DeskQueue({
  view,
  items,
  selectedId,
  pickedId,
  onSelect,
  checked,
  onToggleCheck,
  onCheckAll,
  onClearChecks,
  onAnswerChecked,
  problems,
  viewerId,
  search,
  onSearchChange,
  filters,
  listKey,
}: {
  view: DeskView;
  items: readonly Clarification[];
  selectedId: number | null;
  /** The thread the reader picked, which the list pages to; none while the first thread opens on its own. */
  pickedId: number | null;
  onSelect: (id: number) => void;
  checked: ReadonlySet<number>;
  onToggleCheck: (id: number) => void;
  onCheckAll: () => void;
  onClearChecks: () => void;
  onAnswerChecked: () => void;
  problems: ReadonlyMap<number, ProblemChoice>;
  viewerId: number;
  search: string;
  onSearchChange: (search: string) => void;
  /** The problem filter, beside the search. */
  filters: ReactNode;
  /** Changes with the view, filter and search, to start the list short again. */
  listKey: string;
}) {
  const { t } = useTranslation();
  const now = useServerNow(30_000);
  // A contest's "all" view can hold thousands of threads: the list shows a
  // page at a time, and follows J and K onto the next page.
  const pickedAt = items.findIndex((c) => c.id === pickedId);
  const { page, setPage, start, pickedPage, moved } = useListPage(
    items.length,
    PAGE,
    listKey,
    pickedId,
    pickedAt,
  );
  const shown = items.slice(start, start + PAGE);
  const full = checked.size >= API_LIMITS.answerQuestionsMax;
  const checkable = items.filter((c) => c.clarification_type === 'question');
  const allChecked =
    checkable.length > 0 &&
    checkable
      .slice(0, API_LIMITS.answerQuestionsMax)
      .every((c) => checked.has(c.id));

  return (
    <div className="flex h-full min-h-0 flex-col">
      <div className="shrink-0 space-y-2 border-b p-3">
        <div className="flex flex-col gap-2 sm:flex-row">
          <SearchInput
            placeholder={t('clarification.desk.search')}
            value={search}
            onChange={onSearchChange}
            className="flex-1"
          />
          {filters}
        </div>
        {(checked.size > 0 || checkable.length > 1) && (
          // The checkbox sits in the rows' checkbox column.
          <div className="flex h-7 items-center gap-2 text-sm">
            <Checkbox
              aria-label={
                allChecked
                  ? t('clarification.desk.clearSelection')
                  : t('clarification.desk.selectAll', {
                      count: Math.min(
                        checkable.length,
                        API_LIMITS.answerQuestionsMax,
                      ),
                    })
              }
              checked={
                allChecked ? true : checked.size > 0 ? 'indeterminate' : false
              }
              onCheckedChange={() =>
                allChecked || checked.size > 0 ? onClearChecks() : onCheckAll()
              }
            />
            {checked.size > 0 ? (
              <>
                <span className="font-medium">
                  {t('clarification.desk.selected', { count: checked.size })}
                  {full && (
                    <span className="ml-1 font-normal text-muted-foreground">
                      {t('clarification.desk.selectedMax', {
                        max: API_LIMITS.answerQuestionsMax,
                      })}
                    </span>
                  )}
                </span>
                <Button
                  size="sm"
                  className="ml-auto h-7"
                  onClick={onAnswerChecked}
                >
                  {t('clarification.desk.answerTogether')}
                </Button>
              </>
            ) : (
              <span className="text-xs text-muted-foreground">
                {checkable.length > API_LIMITS.answerQuestionsMax
                  ? t('clarification.desk.selectFirst', {
                      count: API_LIMITS.answerQuestionsMax,
                    })
                  : t('clarification.desk.selectAll', {
                      count: checkable.length,
                    })}
              </span>
            )}
          </div>
        )}
      </div>

      {items.length === 0 ? (
        <div className="flex flex-1 flex-col items-center justify-center gap-2 p-8 text-center text-sm text-muted-foreground">
          {view === 'open' ? (
            <CheckCircle2 className="h-10 w-10 text-green-600/60" />
          ) : (
            <Inbox className="h-10 w-10 opacity-30" />
          )}
          <p>
            {search ? t('clarification.desk.noMatch') : t(EMPTY_LABEL[view])}
          </p>
        </div>
      ) : (
        <ul
          className="min-h-0 flex-1 divide-y overflow-y-auto"
          aria-label={t(VIEW_LABEL[view])}
        >
          {shown.map((c) => (
            <QueueRow
              key={c.id}
              clarification={c}
              problem={
                c.problem_id != null ? problems.get(c.problem_id) : undefined
              }
              selected={c.id === selectedId}
              checked={checked.has(c.id)}
              onSelect={() => onSelect(c.id)}
              onToggleCheck={() => onToggleCheck(c.id)}
              checkDisabled={full && !checked.has(c.id)}
              viewerId={viewerId}
              now={now}
            />
          ))}
        </ul>
      )}
      {/* The list keeps its page when other judges' answers move rows, so
          the open question can slide onto another page: say where it went. */}
      {moved && (
        <button
          type="button"
          className="shrink-0 border-t px-3 py-1.5 text-left text-xs text-primary hover:underline"
          onClick={() => setPage(pickedPage)}
        >
          {t('clarification.desk.openMoved', { page: pickedPage + 1 })}
        </button>
      )}
      <ListPager
        page={page}
        pageSize={PAGE}
        total={items.length}
        onPageChange={setPage}
      />
      <p className="hidden shrink-0 border-t px-3 py-1.5 text-xs text-muted-foreground md:block">
        {t('clarification.desk.keys')}
      </p>
    </div>
  );
}

function QueueRow({
  clarification: c,
  problem,
  selected,
  checked,
  onSelect,
  onToggleCheck,
  checkDisabled,
  viewerId,
  now,
}: {
  clarification: Clarification;
  problem: ProblemChoice | undefined;
  selected: boolean;
  checked: boolean;
  onSelect: () => void;
  onToggleCheck: () => void;
  checkDisabled: boolean;
  viewerId: number;
  /** The server clock, which says whether a claim has lapsed. */
  now: number;
}) {
  const { t } = useTranslation();
  const ref = useRef<HTMLLIElement>(null);
  // J and K move the selection past the edge of the list's scroll.
  useEffect(() => {
    if (selected) ref.current?.scrollIntoView?.({ block: 'nearest' });
  }, [selected]);
  const isQuestion = c.clarification_type === 'question';
  const waiting = needsAnswer(c);
  const last = c.replies.at(-1);
  const claimant = liveClaimant(c, now);
  // What the contestant wrote after an answer is what waits now.
  const preview =
    waiting && last && waitingSince(c) !== c.created_at
      ? last.content
      : c.content;
  return (
    <li
      ref={ref}
      data-selected={selected || undefined}
      className={cn(
        'relative flex gap-2 px-3 py-2.5 transition-colors',
        selected ? 'bg-primary/10' : 'hover:bg-muted/50',
      )}
    >
      {selected && (
        <span className="absolute inset-y-0 left-0 w-0.5 bg-primary" />
      )}
      <div className="pt-0.5">
        {isQuestion ? (
          <WithTooltip
            content={
              checkDisabled
                ? t('clarification.desk.selectedMax', {
                    max: API_LIMITS.answerQuestionsMax,
                  })
                : undefined
            }
          >
            <span className="inline-flex">
              <Checkbox
                aria-label={t('clarification.desk.selectOne', {
                  name:
                    c.author_name ?? t('clarification.contestant.askedByOther'),
                })}
                checked={checked}
                disabled={checkDisabled}
                onClick={(e) => e.stopPropagation()}
                onCheckedChange={onToggleCheck}
              />
            </span>
          </WithTooltip>
        ) : c.clarification_type === 'announcement' ? (
          <Megaphone className="h-4 w-4 text-blue-600" />
        ) : (
          <Mail className="h-4 w-4 text-purple-600" />
        )}
      </div>
      <button
        type="button"
        onClick={onSelect}
        className="min-w-0 flex-1 text-left"
        aria-current={selected || undefined}
      >
        <div className="flex items-center gap-1.5">
          <PinnedMark clarification={c} compact />
          <ProblemTag problem={problem} />
          {c.clarification_type === 'direct_message' ? (
            <span className="flex min-w-0 items-baseline gap-1 text-sm">
              <span className="shrink-0 font-medium">→</span>
              <AccountName
                username={c.recipient_name ?? ''}
                displayName={c.recipient_display_name}
              />
            </span>
          ) : c.author_name != null ? (
            <AccountName
              username={c.author_name}
              displayName={c.author_display_name}
              className="text-sm"
            />
          ) : (
            <span className="truncate text-sm font-medium">
              {t('clarification.contestant.askedByOther')}
            </span>
          )}
          {c.is_public && isQuestion && (
            <Globe
              className="h-3 w-3 shrink-0 text-blue-600"
              aria-label={t('clarification.desk.public')}
            />
          )}
          <span className="ml-auto shrink-0">
            {waiting ? (
              <WaitBadge clarification={c} />
            ) : isQuestion ? (
              <CheckCircle2
                className="h-3.5 w-3.5 text-green-600"
                aria-label={t('clarification.desk.answered')}
              />
            ) : null}
          </span>
        </div>
        <p className="mt-0.5 line-clamp-2 text-sm text-muted-foreground">
          {preview}
        </p>
        {(claimant != null || (last && !waiting && isQuestion)) && (
          <div className="mt-1 flex items-center gap-2 text-xs text-muted-foreground">
            {claimant != null && (
              <span
                className={cn(
                  'inline-flex items-center gap-1 rounded px-1 py-0.5',
                  claimant === viewerId
                    ? 'bg-primary/10 text-primary'
                    : 'bg-amber-100 text-amber-800 dark:bg-amber-950 dark:text-amber-300',
                )}
              >
                <Hand className="h-3 w-3" />
                {claimant === viewerId
                  ? t('clarification.desk.claimedByYou')
                  : t('clarification.desk.claimedBy', {
                      name: c.claimed_by_name ?? '',
                    })}
              </span>
            )}
            {last && !waiting && isQuestion && (
              <span className="truncate">
                {t('clarification.desk.lastAnswer', {
                  name: last.author_name ?? t('clarification.contestant.judge'),
                  text: last.content,
                })}
              </span>
            )}
          </div>
        )}
      </button>
    </li>
  );
}
