import { type IdempotentResult, useErrorMessage } from '@broccoli/web-sdk/api';
import { useAuth } from '@broccoli/web-sdk/auth';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { CONTEST_REVIEW_ACTIVITY } from '@broccoli/web-sdk/permissions';
import {
  SourceViewToggle,
  useSourceView,
  useSourceViewPreference,
  viewLines,
} from '@broccoli/web-sdk/submission';
import {
  Button,
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
  QueryView,
  Textarea,
  toast,
  WithTooltip,
} from '@broccoli/web-sdk/ui';
import { cn } from '@broccoli/web-sdk/utils';
import { useQuery, useQueryClient } from '@tanstack/react-query';
import {
  ArrowLeftRight,
  CheckCircle2,
  ChevronLeft,
  ChevronRight,
  ChevronsUpDown,
  CircleDashed,
  ExternalLink,
  History,
  XCircle,
} from 'lucide-react';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { Link } from 'react-router';

import { keys, useSimilarityApi } from '../api';
import { LIMITS } from '../contract.gen';
import {
  foldLines,
  fragmentColor,
  fragmentsInView,
  fragmentSwatch,
  lineFragments,
  orderedFragments,
  percent,
  personName,
  sourceLines,
} from '../lib/format';
import { integrityPairPath, submissionPath } from '../lib/links';
import { settled } from '../lib/settle';
import type { Fragment, PairDetail, Review } from '../types';
import { Consequences, DqMark } from './Contestant';
import { PairReview, type ReviewKind, reviewWords } from './ReviewPill';
import { SimilarityBar } from './SimilarityBar';

export interface CompareDialogProps {
  contestId: number;
  pairId: number | null;
  /** The percent a problem's pairs are flagged from. */
  flagThreshold: (problemId: number) => number;
  onClose: () => void;
  /** Step through the list the pair was opened from. */
  onPrev?: () => void;
  onNext?: () => void;
}

/** Two submissions side by side with their matched fragments highlighted. */
export function CompareDialog({
  contestId,
  pairId,
  flagThreshold,
  onClose,
  onPrev,
  onNext,
}: CompareDialogProps) {
  const { t } = useTranslation();
  const api = useSimilarityApi(contestId);
  const query = useQuery({
    queryKey: keys.pair(contestId, pairId ?? 0),
    queryFn: () => api.pair(pairId ?? 0),
    enabled: pairId != null,
  });

  return (
    <Dialog open={pairId != null} onOpenChange={(open) => !open && onClose()}>
      <DialogContent className="flex h-[92vh] w-[96vw] max-w-[1400px] flex-col gap-3 p-5 max-sm:p-4 sm:max-w-[1400px]">
        <QueryView
          query={query}
          failure={t('dolos.compare.loadFailed')}
          notFound={t('dolos.compare.notFound')}
        >
          {(detail) => (
            <CompareBody
              key={detail.pair.id}
              contestId={contestId}
              detail={detail}
              flagThreshold={flagThreshold(detail.pair.problem_id)}
              onPrev={onPrev}
              onNext={onNext}
            />
          )}
        </QueryView>
        {query.data === undefined && (
          <DialogHeader className="sr-only">
            <DialogTitle>{t('dolos.compare.title')}</DialogTitle>
            <DialogDescription>
              {t('dolos.compare.description')}
            </DialogDescription>
          </DialogHeader>
        )}
      </DialogContent>
    </Dialog>
  );
}

function CompareBody({
  contestId,
  detail,
  flagThreshold,
  onPrev,
  onNext,
}: {
  contestId: number;
  detail: PairDetail;
  flagThreshold: number;
  onPrev?: () => void;
  onNext?: () => void;
}) {
  const { t } = useTranslation();
  const api = useSimilarityApi(contestId);
  const { pair } = detail;
  const { user } = useAuth();
  const canReview = !!user?.permissions.includes(CONTEST_REVIEW_ACTIVITY);
  const leftName = personName(pair.left_username, pair.left_display_name);
  const rightName = personName(pair.right_username, pair.right_display_name);

  return (
    <>
      <DialogHeader className="space-y-1 text-left">
        <div className="flex flex-wrap items-center gap-2 pr-8">
          <ProblemLabel label={pair.label} />
          <DialogTitle className="flex flex-wrap items-center gap-2 text-base">
            <span>{leftName}</span>
            <DqMark on={pair.left_disqualified} />
            <ArrowLeftRight className="h-4 w-4 text-muted-foreground" />
            <span>{rightName}</span>
            <DqMark on={pair.right_disqualified} />
          </DialogTitle>
          <PairReview pair={pair} />
          <StepButtons onPrev={onPrev} onNext={onNext} />
        </div>
        <DialogDescription asChild>
          <div className="flex flex-wrap items-center gap-x-5 gap-y-1 text-sm text-muted-foreground">
            <SimilarityBar
              similarity={pair.similarity}
              flagThreshold={flagThreshold}
            />
            <span>{pair.title}</span>
            <span>{t('dolos.compare.longest', { count: pair.longest })}</span>
            <span>{t('dolos.compare.overlap', { count: pair.overlap })}</span>
            {canReview && (
              <Link
                to={integrityPairPath(
                  contestId,
                  pair.left_user,
                  pair.right_user,
                )}
                className="inline-flex items-center gap-1 text-primary hover:underline"
              >
                <History className="h-3.5 w-3.5" />
                {t('dolos.compare.timeline')}
              </Link>
            )}
          </div>
        </DialogDescription>
      </DialogHeader>

      <ReviewControls
        contestId={contestId}
        review={pair.review}
        note={pair.note}
        save={(status, note) => api.review([pair.id], status, note)}
        onDismissed={onNext}
      />
      {pair.review === 'confirmed' && !pair.versions_changed && (
        <Consequences
          contestId={contestId}
          contestants={[
            {
              userId: pair.left_user,
              name: leftName,
              disqualified: pair.left_disqualified,
            },
            {
              userId: pair.right_user,
              name: rightName,
              disqualified: pair.right_disqualified,
            },
          ]}
          reason={t('dolos.review.reason', {
            problem: pair.label ?? pair.title ?? '?',
            percent: percent(pair.similarity),
            left: pair.left_submission,
            right: pair.right_submission,
          })}
        />
      )}

      <ComparePanes
        fragments={detail.fragments}
        left={{
          title: leftName,
          language: detail.left.language,
          href: submissionPath(contestId, pair.left_submission),
          source: detail.left.source,
        }}
        right={{
          title: rightName,
          language: detail.right.language,
          href: submissionPath(contestId, pair.right_submission),
          source: detail.right.source,
        }}
      />
    </>
  );
}

/** A problem's label, as a small badge. */
export function ProblemLabel({ label }: { label: string | null }) {
  if (!label) return null;
  return (
    <span className="inline-flex h-6 min-w-6 items-center justify-center rounded-md border border-border bg-muted px-1.5 font-mono text-xs font-semibold">
      {label}
    </span>
  );
}

/** Previous and next, through the list the dialog was opened from. */
export function StepButtons({
  onPrev,
  onNext,
}: {
  onPrev?: () => void;
  onNext?: () => void;
}) {
  const { t } = useTranslation();
  return (
    <div className="ml-auto flex items-center gap-1">
      <WithTooltip content={t('dolos.compare.prev')}>
        <Button
          variant="outline"
          size="sm"
          className="h-8 w-8 p-0"
          disabled={!onPrev}
          onClick={onPrev}
          aria-label={t('dolos.compare.prev')}
          title={t('dolos.compare.prev')}
        >
          <ChevronLeft className="h-4 w-4" />
        </Button>
      </WithTooltip>
      <WithTooltip content={t('dolos.compare.next')}>
        <Button
          variant="outline"
          size="sm"
          className="h-8 w-8 p-0"
          disabled={!onNext}
          onClick={onNext}
          aria-label={t('dolos.compare.next')}
          title={t('dolos.compare.next')}
        >
          <ChevronRight className="h-4 w-4" />
        </Button>
      </WithTooltip>
    </div>
  );
}

export interface PaneProgram {
  title: string;
  language: string;
  /** Where the program opens in full; none for a program with no page. */
  href?: string;
  source: string;
}

/** The matched fragments, and both programs with them highlighted. */
export function ComparePanes({
  fragments: raw,
  left,
  right,
}: {
  fragments: Fragment[];
  left: PaneProgram;
  right: PaneProgram;
}) {
  const { t } = useTranslation();
  const [viewKind, setViewKind] = useSourceViewPreference();
  const leftView = useSourceView(left.source, left.language, viewKind);
  const rightView = useSourceView(right.source, right.language, viewKind);
  const ordered = useMemo(() => orderedFragments(raw), [raw]);
  const fragments = useMemo(
    () =>
      fragmentsInView(
        ordered,
        {
          source: left.source,
          lines: (from, to) => viewLines(leftView.view, from, to),
        },
        {
          source: right.source,
          lines: (from, to) => viewLines(rightView.view, from, to),
        },
      ),
    [ordered, left.source, right.source, leftView.view, rightView.view],
  );
  const [selected, setSelected] = useState<number | null>(
    fragments.length > 0 ? 0 : null,
  );
  const leftPane = useRef<HTMLDivElement>(null);
  const rightPane = useRef<HTMLDivElement>(null);

  const scrollTo = useCallback((pane: HTMLDivElement | null, line: number) => {
    const row = pane?.querySelector<HTMLElement>(`[data-line="${line}"]`);
    if (pane && row) {
      pane.scrollTo({
        top: Math.max(0, row.offsetTop - pane.clientHeight / 4),
        behavior: 'smooth',
      });
    }
  }, []);

  const select = useCallback(
    (index: number) => {
      setSelected(index);
      const fragment = fragments[index];
      if (!fragment) return;
      scrollTo(leftPane.current, fragment.left[0]);
      scrollTo(rightPane.current, fragment.right[0]);
    },
    [fragments, scrollTo],
  );

  // The dialog opens on the longest match, which can sit below the fold on
  // either side: bring both panes to it, and again when the view changes
  // where it sits. The panes are keyed by what they compare.
  useEffect(() => {
    if (fragments.length > 0) select(0);
  }, [fragments, select]);

  return (
    // max-lg: rather than flex-col plus lg:flex-row: the host emits
    // flex-col in a higher cascade layer, which would beat a plugin's
    // lg:flex-row.
    <div className="flex min-h-0 flex-1 gap-3 max-lg:flex-col">
      <FragmentList
        fragments={fragments}
        selected={selected}
        onSelect={select}
      />
      <div className="flex min-h-0 flex-1 flex-col gap-2">
        <div className="flex flex-wrap items-center justify-end gap-2">
          {(leftView.failed || rightView.failed) && (
            <span className="text-xs text-muted-foreground">
              {t('sourceView.failed')}
            </span>
          )}
          <SourceViewToggle
            languages={[left.language, right.language]}
            value={viewKind}
            onChange={setViewKind}
            busy={!leftView.ready || !rightView.ready}
          />
        </div>
        <div className="grid min-h-0 flex-1 gap-3 md:grid-cols-2">
          <CodePane
            paneRef={leftPane}
            program={{ ...left, source: leftView.view.text }}
            fragments={fragments}
            side="left"
            selected={selected}
            onSelect={(index) => {
              setSelected(index);
              const fragment = fragments[index];
              if (fragment) scrollTo(rightPane.current, fragment.right[0]);
            }}
          />
          <CodePane
            paneRef={rightPane}
            program={{ ...right, source: rightView.view.text }}
            fragments={fragments}
            side="right"
            selected={selected}
            onSelect={(index) => {
              setSelected(index);
              const fragment = fragments[index];
              if (fragment) scrollTo(leftPane.current, fragment.left[0]);
            }}
          />
        </div>
      </div>
    </div>
  );
}

/** The note and the review buttons of one pair or match. */
export function ReviewControls({
  contestId,
  review: current,
  note: savedNote,
  save,
  onDismissed,
  kind = 'pair',
}: {
  contestId: number;
  review: Review;
  note: string;
  save: (status: Review, note: string) => Promise<IdempotentResult<unknown>>;
  /**
   * Goes on to the next result: a dismissed one is done with, while a
   * confirmed one stays open for what follows from it.
   */
  onDismissed?: () => void;
  kind?: ReviewKind;
}) {
  const words = reviewWords(kind);
  const { t } = useTranslation();
  const errorMessage = useErrorMessage();
  const queryClient = useQueryClient();
  const [note, setNote] = useState(savedNote);
  const [busy, setBusy] = useState<Review | null>(null);

  const review = async (status: Review) => {
    setBusy(status);
    try {
      await settled(save(status, note), t);
      toast.success(t(`${words}.done.${status}`));
      if (status === 'dismissed') onDismissed?.();
    } catch (error) {
      toast.error(errorMessage(error, t('dolos.review.failed')));
    } finally {
      setBusy(null);
      void queryClient.invalidateQueries({ queryKey: keys.all(contestId) });
    }
  };

  return (
    <div className="flex flex-wrap items-center gap-2">
      <Textarea
        aria-label={t('dolos.review.note')}
        placeholder={t('dolos.review.notePlaceholder')}
        value={note}
        onChange={(e) => setNote(e.target.value)}
        maxLength={LIMITS.MAX_NOTE_LEN}
        rows={1}
        className="min-h-8 min-w-48 grow basis-64 resize-y py-1.5 text-sm"
      />
      <div className="flex flex-wrap gap-2">
        <Button
          size="sm"
          variant={current === 'confirmed' ? 'destructive' : 'outline'}
          className="gap-1"
          disabled={busy !== null}
          onClick={() => review('confirmed')}
        >
          <XCircle className="h-4 w-4" />
          {t(`${words}.confirm`)}
        </Button>
        <Button
          size="sm"
          variant={current === 'dismissed' ? 'default' : 'outline'}
          className="gap-1"
          disabled={busy !== null}
          onClick={() => review('dismissed')}
        >
          <CheckCircle2 className="h-4 w-4" />
          {t(`${words}.dismiss`)}
        </Button>
        {current !== 'unreviewed' && (
          <Button
            size="sm"
            variant="ghost"
            className="gap-1"
            disabled={busy !== null}
            onClick={() => review('unreviewed')}
          >
            <CircleDashed className="h-4 w-4" />
            {t('dolos.review.reset')}
          </Button>
        )}
      </div>
    </div>
  );
}

function FragmentList({
  fragments,
  selected,
  onSelect,
}: {
  fragments: Fragment[];
  selected: number | null;
  onSelect: (index: number) => void;
}) {
  const { t } = useTranslation();
  return (
    <div className="flex shrink-0 flex-col rounded-lg border lg:w-56">
      <p className="border-b px-3 py-2 text-sm font-semibold">
        {t('dolos.compare.fragments', { count: fragments.length })}
      </p>
      {fragments.length === 0 ? (
        <p className="p-3 text-xs text-muted-foreground">
          {t('dolos.compare.noFragments')}
        </p>
      ) : (
        <ul className="flex gap-1 overflow-auto p-1 max-lg:max-h-28 lg:flex-1 lg:flex-col">
          {fragments.map((fragment, index) => (
            <li key={`${fragment.left[0]}-${fragment.right[0]}-${index}`}>
              <button
                type="button"
                onClick={() => onSelect(index)}
                aria-pressed={selected === index}
                className={cn(
                  'flex w-full items-center gap-2 whitespace-nowrap rounded-md px-2 py-1.5 text-left text-xs hover:bg-muted',
                  selected === index && 'bg-muted ring-1 ring-primary/40',
                )}
              >
                <span
                  aria-hidden
                  className={cn(
                    'h-3 w-1.5 shrink-0 rounded-sm',
                    fragmentSwatch(index),
                  )}
                />
                <span className="font-mono tabular-nums">
                  {t('dolos.compare.fragmentLines', {
                    left: rangeText(fragment.left),
                    right: rangeText(fragment.right),
                  })}
                </span>
                <span className="ml-auto text-muted-foreground tabular-nums">
                  {fragment.length}
                </span>
              </button>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

function rangeText([from, to]: [number, number]): string {
  return from === to ? String(from) : `${from}–${to}`;
}

function CodePane({
  paneRef,
  program: { title, language, href, source },
  fragments,
  side,
  selected,
  onSelect,
}: {
  paneRef: React.RefObject<HTMLDivElement | null>;
  program: PaneProgram;
  fragments: Fragment[];
  side: 'left' | 'right';
  selected: number | null;
  onSelect: (index: number) => void;
}) {
  const { t } = useTranslation();
  const lines = useMemo(() => sourceLines(source), [source]);
  const owners = useMemo(
    () => lineFragments(fragments, side, lines.length),
    [fragments, side, lines.length],
  );
  const segments = useMemo(() => foldLines(owners), [owners]);
  // Folds opened for this source; another pair starts folded again.
  const [opened, setOpened] = useState<{
    source: string;
    from: Set<number>;
  }>({ source, from: new Set() });
  const unfolded = opened.source === source ? opened.from : new Set<number>();
  const unfold = (from: number) =>
    setOpened({ source, from: new Set(unfolded).add(from) });

  const renderLine = (line: string, i: number) => {
    const owner = owners[i];
    const highlighted = owner !== undefined;
    return (
      <tr
        key={i}
        data-line={i + 1}
        onClick={highlighted ? () => onSelect(owner) : undefined}
        className={cn(
          highlighted && fragmentColor(owner),
          highlighted && 'cursor-pointer',
          highlighted &&
            owner === selected &&
            'outline outline-1 -outline-offset-1 outline-primary/50',
        )}
      >
        <td className="select-none border-r px-2 text-right align-top text-muted-foreground tabular-nums">
          {i + 1}
        </td>
        <td className="whitespace-pre px-3 align-top">{line || ' '}</td>
      </tr>
    );
  };

  return (
    <section
      aria-label={title}
      className="flex min-h-0 flex-col overflow-hidden rounded-lg border"
    >
      <header className="flex items-center gap-2 border-b bg-muted/40 px-3 py-1.5">
        <span className="truncate text-sm font-medium">{title}</span>
        <span className="shrink-0 whitespace-nowrap text-xs text-muted-foreground">
          {language}
        </span>
        {href && (
          <Link
            to={href}
            className="ml-auto inline-flex shrink-0 items-center gap-1 whitespace-nowrap text-xs text-primary hover:underline"
          >
            {t('dolos.compare.openSubmission')}
            <ExternalLink className="h-3 w-3" />
          </Link>
        )}
      </header>
      <div
        ref={paneRef}
        className="relative min-h-40 flex-1 overflow-auto bg-background font-mono text-xs leading-5"
      >
        <table className="w-full border-collapse">
          <tbody>
            {segments.map((segment) => {
              if (segment.kind === 'fold' && !unfolded.has(segment.from)) {
                const count = segment.to - segment.from + 1;
                return (
                  <tr key={`fold-${segment.from}`}>
                    <td colSpan={2} className="border-y bg-muted/40 p-0">
                      <button
                        type="button"
                        onClick={() => unfold(segment.from)}
                        className="flex w-full items-center gap-2 px-3 py-1 text-left font-sans text-xs text-muted-foreground hover:bg-muted hover:text-foreground"
                      >
                        <ChevronsUpDown className="h-3.5 w-3.5" />
                        {t('dolos.compare.hiddenLines', {
                          count,
                          from: segment.from + 1,
                          to: segment.to + 1,
                        })}
                      </button>
                    </td>
                  </tr>
                );
              }
              return lines
                .slice(segment.from, segment.to + 1)
                .map((line, offset) => renderLine(line, segment.from + offset));
            })}
          </tbody>
        </table>
      </div>
    </section>
  );
}
