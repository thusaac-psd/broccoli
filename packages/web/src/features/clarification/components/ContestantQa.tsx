import type { Clarification } from '@broccoli/web-sdk/clarification';
import { useIsMobile } from '@broccoli/web-sdk/hooks';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Timestamp } from '@broccoli/web-sdk/ui';
import { cn } from '@broccoli/web-sdk/utils';
import { Megaphone, MessageCircle } from 'lucide-react';
import { useEffect, useMemo, useState } from 'react';
import { useSearchParams } from 'react-router';

import { ClampedText } from '@/features/clarification/components/ClampedText';
import {
  CONTESTANT_LIST_PAGE,
  ContestantList,
} from '@/features/clarification/components/contestant/ContestantList';
import { ContestantThread } from '@/features/clarification/components/contestant/ContestantThread';
import { PinnedMark } from '@/features/clarification/components/PinnedMark';
import {
  type ProblemChoice,
  ProblemFilterSelect,
  ProblemTag,
} from '@/features/clarification/components/problem-tags';
import { ViewTabs } from '@/features/clarification/components/ViewTabs';
import {
  useReplyClarification,
  useResolveClarification,
} from '@/features/clarification/hooks/use-clarifications';
import { useDefaultThread } from '@/features/clarification/hooks/use-default-thread';
import { useListPage } from '@/features/clarification/hooks/use-list-page';
import { useLockBodyScroll } from '@/features/clarification/hooks/use-lock-body-scroll';
import {
  addToNoticeRecord,
  loadNoticeRecord,
  useNoticeRecord,
} from '@/features/clarification/notice-store';
import { newlySeen, noticesFor } from '@/features/clarification/notices';
import {
  CONTESTANT_VIEWS,
  contestantCounts,
  contestantList,
  type ContestantView,
  parseContestantView,
  type ProblemFilter,
} from '@/features/clarification/queue';
import { useFillHeight } from '@/hooks/use-fill-height';
import { usePageHidden } from '@/hooks/use-page-hidden';

const VIEW_LABEL = {
  all: 'clarification.contestant.view.all',
  announcements: 'clarification.contestant.view.announcements',
  mine: 'clarification.contestant.view.mine',
  everyone: 'clarification.contestant.view.everyone',
} as const satisfies Record<ContestantView, string>;

const EMPTY_LABEL = {
  all: 'clarification.contestant.empty',
  announcements: 'clarification.contestant.emptyAnnouncements',
  mine: 'clarification.contestant.emptyMine',
  everyone: 'clarification.contestant.emptyEveryone',
} as const satisfies Record<ContestantView, string>;

/**
 * A contestant's Q&A, laid out like an inbox: a compact list of what the
 * judges announced, what they told this contestant, the contestant's own
 * questions and the answers published to everyone, beside the thread being
 * read. Which view, problem and thread are open lives in the URL.
 */
export function ContestantQa({
  contestId,
  clarifications,
  viewerId,
  problems,
  problem,
  onProblemChange,
  awaitingStart,
}: {
  contestId: number;
  clarifications: readonly Clarification[];
  viewerId: number;
  problems: readonly ProblemChoice[];
  problem: ProblemFilter;
  onProblemChange: (problem: ProblemFilter) => void;
  /** Whether the contestant starts late and has not started: the server lists nothing yet. */
  awaitingStart: boolean;
}) {
  const { t } = useTranslation();
  const isMobile = useIsMobile();
  const [params, setParams] = useSearchParams();
  const view = parseContestantView(params.get('view'));
  const requestedId = Number(params.get('id')) || null;
  const [search, setSearch] = useState('');
  const [drafts, setDrafts] = useState<Record<number, string>>({});
  const reply = useReplyClarification(contestId);
  const resolve = useResolveClarification(contestId);
  const byId = useMemo(
    () => new Map(problems.map((p) => [p.id, p])),
    [problems],
  );

  const notices = useMemo(
    () => noticesFor(clarifications, viewerId),
    [clarifications, viewerId],
  );

  // What was new when the contestant arrived, and whatever arrives while
  // they are here, keeps a dot until they see it in its open thread. The
  // record is read before this visit adds to it; on a first visit nothing
  // already there counts as new.
  const [baseline] = useState(() => {
    const record = loadNoticeRecord(contestId, viewerId);
    return new Set(record?.seen ?? notices.map((n) => n.key));
  });
  const [opened, setOpened] = useState<ReadonlySet<string>>(() => new Set());
  const fresh = useMemo(() => {
    const ids = new Set<number>();
    for (const n of notices) {
      if (!baseline.has(n.key) && !opened.has(n.key)) {
        ids.add(n.clarificationId);
      }
    }
    return ids;
  }, [notices, baseline, opened]);

  const items = useMemo(
    () => contestantList(clarifications, viewerId, view, problem, search),
    [clarifications, viewerId, view, problem, search],
  );
  const counts = useMemo(
    () => contestantCounts(clarifications, viewerId, problem),
    [clarifications, viewerId, problem],
  );
  const listKey = `${view}|${String(problem)}|${search}`;
  const defaultId = useDefaultThread(items, listKey);
  const selectedId = requestedId ?? (isMobile ? null : defaultId);
  const selected = clarifications.find((c) => c.id === selectedId) ?? null;
  useLockBodyScroll(isMobile && selected !== null);
  const panesRef = useFillHeight();
  // The list pages to the thread the reader picked, not to the one that
  // opened on its own.
  const { page, setPage, start } = useListPage(
    items.length,
    CONTESTANT_LIST_PAGE,
    listKey,
    requestedId,
    items.findIndex((c) => c.id === requestedId),
  );
  const rows = useMemo(
    () => items.slice(start, start + CONTESTANT_LIST_PAGE),
    [items, start],
  );

  // What is on screen in the open thread counts as read, the one opened by
  // default too, and what the list shows as seen: a thread another view, a
  // filter or a later page holds, or that a phone's open thread covers, stays
  // on the badge. Nothing is on screen while the page is in the background.
  const pageHidden = usePageHidden();
  const record = useNoticeRecord(contestId, viewerId);
  const listCovered = isMobile && selected !== null;
  useEffect(() => {
    if (pageHidden) return;
    const read = notices.filter((n) => n.clarificationId === selectedId);
    setOpened((all) =>
      read.every((n) => all.has(n.key))
        ? all
        : new Set([...all, ...read.map((n) => n.key)]),
    );
  }, [pageHidden, notices, selectedId]);
  useEffect(() => {
    if (pageHidden || !record) return;
    const shown = new Set(listCovered ? [] : rows.map((c) => c.id));
    if (selectedId !== null) shown.add(selectedId);
    const seen = newlySeen(notices, record, shown);
    if (seen.length > 0) addToNoticeRecord(contestId, viewerId, { seen });
  }, [
    pageHidden,
    record,
    listCovered,
    rows,
    selectedId,
    notices,
    contestId,
    viewerId,
  ]);

  const update = (change: (next: URLSearchParams) => void) => {
    const next = new URLSearchParams(params);
    change(next);
    setParams(next);
  };
  const select = (id: number | null) => {
    update((next) => {
      if (id === null) next.delete('id');
      else next.set('id', String(id));
    });
  };
  const setView = (v: ContestantView) =>
    update((next) => {
      if (v === 'all') next.delete('view');
      else next.set('view', v);
      next.delete('id');
    });

  if (clarifications.length === 0) {
    return (
      <div className="rounded-lg border border-dashed p-8 text-center text-sm text-muted-foreground">
        <MessageCircle className="mx-auto mb-2 h-10 w-10 opacity-20" />
        <p>
          {t(
            awaitingStart
              ? 'clarification.contestant.emptyBeforeStart'
              : 'clarification.contestant.empty',
          )}
        </p>
      </div>
    );
  }

  return (
    <div className="flex flex-col gap-3">
      <ViewTabs
        views={CONTESTANT_VIEWS}
        value={view}
        labelOf={(v) => t(VIEW_LABEL[v])}
        counts={counts}
        label={t('clarification.desk.views')}
        onChange={setView}
      />
      <div
        ref={panesRef}
        className="grid overflow-hidden rounded-lg border bg-card md:h-[var(--fill-height,calc(100dvh-10rem))] md:min-h-[480px] md:grid-cols-[minmax(300px,400px)_1fr]"
      >
        <section
          aria-label={t('clarification.desk.listLabel')}
          className={cn(
            'min-h-[60dvh] md:min-h-0 md:border-r',
            selected && 'hidden md:block',
          )}
        >
          <ContestantList
            rows={rows}
            total={items.length}
            page={page}
            onPageChange={setPage}
            selectedId={selectedId}
            onSelect={select}
            fresh={fresh}
            problems={byId}
            viewerId={viewerId}
            search={search}
            onSearchChange={setSearch}
            empty={
              problem === 'all'
                ? t(EMPTY_LABEL[view])
                : t('clarification.contestant.emptyProblem')
            }
            filters={
              problems.length > 0 && (
                <ProblemFilterSelect
                  choices={problems}
                  value={problem}
                  onChange={onProblemChange}
                />
              )
            }
          />
        </section>
        <section
          aria-label={t('clarification.desk.threadLabel')}
          // On a phone an open thread takes the whole screen, like a chat.
          className={cn(
            'md:static md:z-auto md:min-h-0 md:bg-transparent',
            selected ? 'fixed inset-0 z-40 bg-background' : 'hidden md:block',
          )}
        >
          {selected ? (
            <ContestantThread
              key={selected.id}
              clarification={selected}
              problem={
                selected.problem_id != null
                  ? byId.get(selected.problem_id)
                  : undefined
              }
              viewerId={viewerId}
              draft={drafts[selected.id] ?? ''}
              onDraftChange={(d) =>
                setDrafts((all) => ({ ...all, [selected.id]: d }))
              }
              onReply={(content) =>
                reply.mutateAsync({ clarificationId: selected.id, content })
              }
              onResolve={() =>
                resolve.mutate({ clarificationId: selected.id, resolved: true })
              }
              onBack={() => select(null)}
            />
          ) : (
            <div className="flex h-full flex-col items-center justify-center gap-2 p-8 text-center text-sm text-muted-foreground">
              <MessageCircle className="h-10 w-10 opacity-20" />
              <p>{t('clarification.contestant.pickOne')}</p>
            </div>
          )}
        </section>
      </div>
    </div>
  );
}

/** One announcement, as a contestant reads it in a list or a popup. */
export function AnnouncementItem({
  announcement,
  problem,
}: {
  announcement: Clarification;
  problem: ProblemChoice | undefined;
}) {
  return (
    <div className="flex gap-3 px-4 py-3">
      <Megaphone className="mt-0.5 h-4 w-4 shrink-0 text-blue-600" />
      <div className="min-w-0 flex-1 space-y-1">
        <div className="flex items-center gap-2 text-xs text-muted-foreground">
          <PinnedMark clarification={announcement} compact />
          <ProblemTag problem={problem} />
          <Timestamp value={announcement.created_at} format="time" />
        </div>
        <ClampedText
          text={announcement.content}
          lines={6}
          className="text-sm"
        />
      </div>
    </div>
  );
}
