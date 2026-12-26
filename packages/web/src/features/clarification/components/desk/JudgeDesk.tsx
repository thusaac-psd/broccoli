import { API_LIMITS } from '@broccoli/web-sdk/api';
import type { Clarification } from '@broccoli/web-sdk/clarification';
import { useIsMobile, useSelection } from '@broccoli/web-sdk/hooks';
import { useFormat, useTranslation } from '@broccoli/web-sdk/i18n';
import { cn } from '@broccoli/web-sdk/utils';
import { MessageSquare } from 'lucide-react';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { useSearchParams } from 'react-router';

import { useFillHeight } from '@/hooks/use-fill-height';

import {
  useAnswerClarifications,
  useClaimClarification,
  useClarificationJudges,
  usePinClarification,
  useReplyClarification,
  useResolveClarification,
  useSetReplyPublic,
} from '../../hooks/use-clarifications';
import { useDefaultThread } from '../../hooks/use-default-thread';
import { useLockBodyScroll } from '../../hooks/use-lock-body-scroll';
import { useParticipantPlaces } from '../../hooks/use-participants';
import { useProblemChoices } from '../../hooks/use-problem-choices';
import {
  deskList,
  type DeskView,
  nextAfter,
  parseDeskView,
  parseProblemFilter,
  type ProblemFilter,
  problemFilterParam,
  viewCounts,
} from '../../queue';
import { ProblemFilterSelect } from '../problem-tags';
import { type AnswerDraft, EMPTY_DRAFT, keptDrafts } from './answer-draft';
import { DeskBulkAnswer } from './DeskBulkAnswer';
import { DeskQueue, DeskViewTabs } from './DeskQueue';
import { DeskThread } from './DeskThread';
import { JudgeAssignments } from './JudgeAssignments';

/** Whether a key press came from somewhere the judge is typing. */
function isTyping(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  return (
    target.isContentEditable ||
    ['INPUT', 'TEXTAREA', 'SELECT'].includes(target.tagName) ||
    target.closest('[role="dialog"],[role="menu"],[role="listbox"]') !== null
  );
}

/**
 * The judges' side of a contest's Q&A: the questions waiting on a judge,
 * longest wait first, beside the thread being answered. Which view, problem
 * and thread are open lives in the URL, so a judge can share or reload it.
 */
export function JudgeDesk({
  contestId,
  clarifications,
  viewerId,
}: {
  contestId: number;
  clarifications: readonly Clarification[];
  viewerId: number;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  const isMobile = useIsMobile();
  const [params, setParams] = useSearchParams();
  const view = parseDeskView(params.get('view'));
  const problem = parseProblemFilter(params.get('problem'));
  const requestedId = Number(params.get('id')) || null;
  const [search, setSearch] = useState('');
  // Ticked questions, dropped when the view, problem or search changes, so
  // answering together never reaches a question the list no longer shows.
  const [checked, setChecked] = useSelection<number>([
    view,
    params.get('problem'),
    search,
  ]);
  // Answering several at once is a step of its own in the history, so the
  // back button on a phone returns to the list.
  const bulkParam = params.get('bulk') === '1';
  const bulk = bulkParam && checked.size > 0;
  // Kept while the judge reads the problem or the team's code on another
  // page, so an answer half written is there on the way back.
  const kept = keptDrafts(contestId, viewerId);
  const [drafts, setDrafts] = useState<Record<number, AnswerDraft>>(kept.read);
  useEffect(() => kept.write(drafts), [kept, drafts]);
  const [bulkDraft, setBulkDraft] = useState<AnswerDraft>(EMPTY_DRAFT);

  const { choices: allChoices, byId } = useProblemChoices(contestId);
  // A judge assigned to problems answers those and the general questions,
  // and the server lists only those: the filter offers only their problems.
  const mine = useClarificationJudges(contestId).data?.mine;
  const choices = useMemo(
    () =>
      mine && mine.length > 0
        ? allChoices.filter((c) => mine.includes(c.id))
        : allChoices,
    [allChoices, mine],
  );
  const placeOf = useParticipantPlaces(contestId);
  const items = useMemo(
    () => deskList(clarifications, view, problem, search),
    [clarifications, view, problem, search],
  );
  const counts = useMemo(
    () => viewCounts(clarifications, problem),
    [clarifications, problem],
  );

  // On a wide screen the first thread opens with the list; on a phone the
  // list shows until the judge picks one.
  const listKey = `${view}|${String(problem)}|${search}`;
  const defaultId = useDefaultThread(items, listKey);
  const selectedId = requestedId ?? (isMobile ? null : defaultId);
  const selected = clarifications.find((c) => c.id === selectedId) ?? null;
  const walkedTo = useRef<number | null>(null);
  useEffect(() => {
    if (walkedTo.current === selectedId) walkedTo.current = null;
  }, [selectedId]);

  const setBulk = (on: boolean) => {
    if (on === bulkParam) return;
    const next = new URLSearchParams(params);
    if (on) next.set('bulk', '1');
    else next.delete('bulk');
    setParams(next);
  };

  const update = useCallback(
    (change: (next: URLSearchParams) => void, replace = false) => {
      const next = new URLSearchParams(params);
      change(next);
      setParams(next, { replace });
    },
    [params, setParams],
  );
  const select = useCallback(
    (id: number | null) =>
      update((next) => {
        next.delete('bulk');
        if (id === null) next.delete('id');
        else next.set('id', String(id));
      }),
    [update],
  );
  const setView = (v: DeskView) =>
    update((next) => {
      if (v === 'open') next.delete('view');
      else next.set('view', v);
      next.delete('id');
    });
  const setProblem = (p: ProblemFilter) =>
    update((next) => {
      const value = problemFilterParam(p);
      if (value === null) next.delete('problem');
      else next.set('problem', value);
      next.delete('id');
    });

  // Ticks only make sense on questions still listed: one another judge
  // answers leaves the open view, and its tick with it.
  useEffect(() => {
    const listed = new Set(items.map((c) => c.id));
    if ([...checked].some((id) => !listed.has(id))) {
      setChecked(new Set([...checked].filter((id) => listed.has(id))));
    }
  }, [items, checked, setChecked]);

  const reply = useReplyClarification(contestId);
  const answerMany = useAnswerClarifications(contestId);
  const claim = useClaimClarification(contestId);
  const claimInFlight = useRef<Promise<unknown>>(Promise.resolve());
  const resolve = useResolveClarification(contestId);
  const pin = usePinClarification(contestId);
  const setPublic = useSetReplyPublic(contestId);

  const draftFor = (id: number) => drafts[id] ?? EMPTY_DRAFT;
  const setDraft = (id: number, draft: AnswerDraft) => {
    setDrafts((all) => ({ ...all, [id]: draft }));
    // A thread that opened by itself, as the first of the list, stays open
    // once the judge writes in it, whatever tops the list meanwhile.
    if (requestedId === null) {
      update((next) => next.set('id', String(id)), true);
    }
  };

  const sendReply = async (c: Clarification) => {
    const draft = draftFor(c.id);
    const before = items;
    // Any judge's reply takes a question off the queue, resolved or not.
    const leavesView = view === 'open';
    // A claim sent on the first keystroke lands before the reply that
    // releases it, never after.
    await claimInFlight.current;
    try {
      await reply.mutateAsync({
        clarificationId: c.id,
        content: draft.content,
        isPublic: draft.publish,
        // Answered, a message waits on nobody and has nothing to close.
        resolve: c.clarification_type === 'question' && draft.resolve,
      });
    } catch {
      return;
    }
    setDrafts((all) => {
      const rest = { ...all };
      delete rest[c.id];
      return rest;
    });
    // Answered, the question leaves the queue: go straight to the next one.
    if (leavesView) select(nextAfter(before, c.id));
  };

  // Earliest first: the order the server answers them in, and the first is
  // the one a published answer goes under.
  const checkedQuestions = clarifications
    .filter((c) => checked.has(c.id) && c.clarification_type === 'question')
    .sort(
      (a, b) =>
        Date.parse(a.created_at) - Date.parse(b.created_at) || a.id - b.id,
    );
  const sendBulk = async () => {
    const ids = checkedQuestions.map((c) => c.id);
    try {
      await answerMany.mutateAsync({
        clarification_ids: ids,
        content: bulkDraft.content,
        publish: bulkDraft.publish,
        resolve: bulkDraft.resolve,
      });
    } catch {
      return;
    }
    setBulkDraft(EMPTY_DRAFT);
    setChecked(new Set());
    setBulk(false);
    const remaining = items.filter((c) => !ids.includes(c.id));
    select(remaining[0]?.id ?? null);
  };

  const toggleCheck = (id: number) => {
    const next = new Set(checked);
    if (next.has(id)) next.delete(id);
    else if (next.size >= API_LIMITS.answerQuestionsMax) return;
    else next.add(id);
    setChecked(next);
    if (next.size === 0) setBulk(false);
  };

  // J and K walk the list, X ticks the open thread, and Enter (or R) jumps
  // to its answer box, so a judge can work the queue from the keyboard.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.altKey || e.ctrlKey || e.metaKey || isTyping(e.target)) return;
      // A held J moves faster than the URL catches up: walk from where the
      // last press went, not from what is rendered yet.
      const from = walkedTo.current ?? selectedId;
      const at = items.findIndex((c) => c.id === from);
      if (e.key === 'j' || e.key === 'k') {
        const to = items[at + (e.key === 'j' ? 1 : -1)] ?? null;
        if (to) {
          e.preventDefault();
          walkedTo.current = to.id;
          select(to.id);
        }
      } else if (e.key === 'x' && selected?.clarification_type === 'question') {
        e.preventDefault();
        toggleCheck(selected.id);
      } else if (
        // Enter only from no control in particular: on a focused button it
        // is that button's own action.
        (e.key === 'r' || (e.key === 'Enter' && e.target === document.body)) &&
        selected
      ) {
        const box = document.querySelector<HTMLTextAreaElement>(
          '[data-desk-thread] textarea',
        );
        if (box) {
          e.preventDefault();
          box.focus();
        }
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  });

  const showPane = bulk || selected !== null;
  useLockBodyScroll(isMobile && showPane);
  const panesRef = useFillHeight();

  return (
    <div className="flex flex-col gap-3">
      <div className="flex flex-wrap items-center gap-2">
        <DeskViewTabs view={view} counts={counts} onChange={setView} />
        <div className="ml-auto flex items-center gap-2">
          {mine && mine.length > 0 && (
            <p className="text-xs text-muted-foreground">
              {t('clarification.judges.scoped', {
                problems: format.list(choices.map((c) => c.short)),
              })}
            </p>
          )}
          <JudgeAssignments contestId={contestId} choices={allChoices} />
        </div>
      </div>
      <div
        ref={panesRef}
        className="grid overflow-hidden rounded-lg border bg-card md:h-[var(--fill-height,calc(100dvh-10rem))] md:min-h-[480px] md:grid-cols-[minmax(300px,380px)_1fr]"
      >
        <section
          aria-label={t('clarification.desk.listLabel')}
          className={cn('min-h-0 md:border-r', showPane && 'hidden md:block')}
        >
          <DeskQueue
            view={view}
            items={items}
            selectedId={bulk ? null : selectedId}
            pickedId={bulk ? null : requestedId}
            onSelect={(id) => {
              setBulk(false);
              select(id);
            }}
            checked={checked}
            onToggleCheck={toggleCheck}
            onCheckAll={() => {
              // One answer goes to a bounded number of questions, so
              // "select all" on a long list takes the first that many.
              const questions = items
                .filter((c) => c.clarification_type === 'question')
                .slice(0, API_LIMITS.answerQuestionsMax);
              const all = questions.every((c) => checked.has(c.id));
              setChecked(all ? new Set() : new Set(questions.map((c) => c.id)));
              if (all) setBulk(false);
            }}
            onClearChecks={() => {
              setChecked(new Set());
              setBulk(false);
            }}
            onAnswerChecked={() => setBulk(true)}
            problems={byId}
            viewerId={viewerId}
            search={search}
            onSearchChange={setSearch}
            listKey={listKey}
            filters={
              <ProblemFilterSelect
                choices={choices}
                value={problem}
                onChange={setProblem}
              />
            }
          />
        </section>
        <section
          data-desk-thread
          aria-label={t('clarification.desk.threadLabel')}
          // On a phone an open thread takes the whole screen, like a chat:
          // the conversation scrolls and the answer box stays at the bottom.
          className={cn(
            'md:static md:z-auto md:min-h-0 md:bg-transparent',
            showPane ? 'fixed inset-0 z-40 bg-background' : 'hidden md:block',
          )}
        >
          {bulk && checkedQuestions.length > 0 ? (
            <DeskBulkAnswer
              contestId={contestId}
              viewerId={viewerId}
              questions={checkedQuestions}
              problems={byId}
              draft={bulkDraft}
              onDraftChange={setBulkDraft}
              onSend={sendBulk}
              sending={answerMany.isPending}
              onUncheck={toggleCheck}
              onCancel={() => setBulk(false)}
            />
          ) : selected ? (
            <DeskThread
              key={selected.id}
              contestId={contestId}
              clarification={selected}
              problem={
                selected.problem_id != null
                  ? byId.get(selected.problem_id)
                  : undefined
              }
              place={placeOf(
                selected.clarification_type === 'direct_message'
                  ? selected.recipient_id
                  : selected.author_id,
              )}
              viewerId={viewerId}
              draft={draftFor(selected.id)}
              onDraftChange={(d) => setDraft(selected.id, d)}
              onSend={() => void sendReply(selected)}
              sending={reply.isPending}
              onClaim={(claimed, takeOver = false) => {
                claimInFlight.current = claim
                  .mutateAsync({
                    clarificationId: selected.id,
                    claimed,
                    takeOver,
                  })
                  .catch(() => undefined);
              }}
              onResolve={(resolved) =>
                resolve.mutate({ clarificationId: selected.id, resolved })
              }
              onSetPublic={(replyId, isPublic) =>
                setPublic.mutate({
                  clarificationId: selected.id,
                  replyId,
                  isPublic,
                })
              }
              onPin={(pinned) =>
                pin.mutate({ clarificationId: selected.id, pinned })
              }
              pinning={pin.isPending}
              onBack={() => select(null)}
            />
          ) : (
            <div className="flex h-full flex-col items-center justify-center gap-2 p-8 text-center text-sm text-muted-foreground">
              <MessageSquare className="h-10 w-10 opacity-20" />
              <p>
                {counts.open > 0
                  ? t('clarification.desk.pickOne')
                  : t('clarification.desk.allCaughtUp')}
              </p>
            </div>
          )}
        </section>
      </div>
    </div>
  );
}
