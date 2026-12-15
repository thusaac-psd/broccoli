import { useAuth } from '@broccoli/web-sdk/auth';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { CONTEST_MANAGE } from '@broccoli/web-sdk/permissions';
import type { IntegritySubmissionSlotProps } from '@broccoli/web-sdk/slot';
import { Timestamp, WithTooltip } from '@broccoli/web-sdk/ui';
import { cn } from '@broccoli/web-sdk/utils';
import { useQuery } from '@tanstack/react-query';
import {
  Bot,
  CheckCircle2,
  Columns2,
  GitCompareArrows,
  LocateFixed,
  XCircle,
} from 'lucide-react';
import { useState } from 'react';
import { Link } from 'react-router';

import { keys, useSimilarityApi } from './api';
import { AiFlagsChip } from './components/AiFlagsChip';
import { CompareDialog } from './components/CompareDialog';
import { ReferenceCompareDialog } from './components/ReferenceMatches';
import { flagThreshold, percent, personName, tone } from './lib/format';
import { similarityPath } from './lib/links';
import { partnerOf } from './lib/partner';
import type { Pair, ReferenceMatch, Review } from './types';

/** Pairs a timeline row lists before it links to the rest. */
const ROW_PAIRS = 3;

const CHIP = {
  high: 'border-red-500/40 bg-red-500/10',
  flagged: 'border-amber-500/40 bg-amber-500/10',
  low: 'border-border bg-muted/40',
} as const;

const VALUE = {
  high: 'text-red-700 dark:text-red-400',
  flagged: 'text-amber-700 dark:text-amber-400',
  low: 'text-muted-foreground',
} as const;

/**
 * Under a submission on the integrity timeline: the flagged programs it is
 * similar to and its closest reference when that is flagged, each opening
 * the side-by-side comparison.
 * The other side of a pair is shown on the timeline when it is there, and
 * pointing at a pair marks both rows.
 */
export function SimilaritySubmissionLinks(
  props: Partial<IntegritySubmissionSlotProps>,
) {
  const { user } = useAuth();
  const { contestId, submissionId, userId, pageSubmissionIds, timeline } =
    props;
  if (
    !contestId ||
    !submissionId ||
    !userId ||
    !pageSubmissionIds ||
    !timeline ||
    !user?.permissions.includes(CONTEST_MANAGE)
  )
    return null;
  return (
    <Links
      contestId={contestId}
      submissionId={submissionId}
      userId={userId}
      pageSubmissionIds={pageSubmissionIds}
      timeline={timeline}
    />
  );
}

function Links({
  contestId,
  submissionId,
  userId,
  pageSubmissionIds,
  timeline,
}: IntegritySubmissionSlotProps) {
  const { t } = useTranslation();
  const api = useSimilarityApi(contestId);
  // Every row of the page reads the one answer for the page.
  const links = useQuery({
    queryKey: keys.submissionLinks(contestId, pageSubmissionIds),
    queryFn: () => api.submissionLinks(pageSubmissionIds),
    enabled: pageSubmissionIds.length > 0,
    staleTime: 60_000,
  });
  // Where each problem flags: its own threshold once its check found one.
  const overview = useQuery({
    queryKey: keys.overview(contestId),
    queryFn: () => api.overview(),
    staleTime: 60_000,
  });
  const [openPair, setOpenPair] = useState<number | null>(null);
  const [openMatch, setOpenMatch] = useState<number | null>(null);

  // A row says nothing while the page's answer loads. A failure is said once
  // a page, under its first submission, so the timeline stays readable.
  if (
    (links.isError || overview.isError) &&
    submissionId === pageSubmissionIds[0]
  ) {
    return (
      <span className="text-xs text-destructive">
        {t('dolos.timeline.loadFailed')}
      </span>
    );
  }
  if (!links.data || !overview.data) return null;
  const view = overview.data;
  const referenceFlag = view.reference_flag_threshold;
  // A row lists what is flagged; weaker pairs stay in the side panel, so a
  // page of everyday code reads clean.
  const pairs = links.data.pairs.filter(
    (p) =>
      (p.left_submission === submissionId ||
        p.right_submission === submissionId) &&
      p.similarity * 100 >= flagThreshold(view, p.problem_id),
  );
  const match = links.data.matches.find(
    (m) =>
      m.submission_id === submissionId && m.similarity * 100 >= referenceFlag,
  );
  const flags = links.data.flags.find((f) => f.submission_id === submissionId);
  if (pairs.length === 0 && !match && !flags) return null;
  const shown = pairs.slice(0, ROW_PAIRS);
  const more = pairs.length - shown.length;

  return (
    <>
      {shown.map((pair) => (
        <PairChip
          key={pair.id}
          pair={pair}
          submissionId={submissionId}
          flagThreshold={flagThreshold(view, pair.problem_id)}
          timeline={timeline}
          onOpen={() => setOpenPair(pair.id)}
        />
      ))}
      {more > 0 && <MoreLink contestId={contestId} userId={userId} />}
      {match && (
        <MatchChip
          match={match}
          flagThreshold={referenceFlag}
          onOpen={() => setOpenMatch(match.id)}
        />
      )}
      {flags && (
        <AiFlagsChip
          contestId={contestId}
          userId={flags.user_id}
          problemId={flags.problem_id}
          kinds={flags.kinds}
        />
      )}
      <CompareDialog
        contestId={contestId}
        pairId={openPair}
        flagThreshold={flagThreshold(
          view,
          links.data.pairs.find((p) => p.id === openPair)?.problem_id,
        )}
        onClose={() => setOpenPair(null)}
      />
      <ReferenceCompareDialog
        contestId={contestId}
        matchId={openMatch}
        flagThreshold={referenceFlag}
        onClose={() => setOpenMatch(null)}
      />
    </>
  );
}

function PairChip({
  pair,
  submissionId,
  flagThreshold,
  timeline,
  onOpen,
}: {
  pair: Pair;
  submissionId: number;
  flagThreshold: number;
  timeline: IntegritySubmissionSlotProps['timeline'];
  onOpen: () => void;
}) {
  const { t } = useTranslation();
  const other = partnerOf(pair, submissionId);
  const level = tone(pair.similarity, flagThreshold);
  const name = personName(other.username, other.displayName);
  const onTimeline = timeline.userIds.includes(other.userId);
  const point = () =>
    timeline.highlightSubmissions([submissionId, other.submissionId]);
  const leave = () => timeline.highlightSubmissions(null);

  return (
    <span
      className={cn(
        'inline-flex max-w-full items-center rounded-md border text-xs',
        CHIP[level],
      )}
      onPointerEnter={point}
      onPointerLeave={leave}
      onFocus={point}
      onBlur={leave}
    >
      <button
        type="button"
        onClick={onOpen}
        title={t('dolos.timeline.compare')}
        className="inline-flex min-w-0 items-center gap-1 rounded-l-md py-0.5 pl-1.5 pr-1 hover:bg-background/60"
      >
        <Columns2
          className="size-3 shrink-0 text-muted-foreground"
          aria-hidden
        />
        <span className="min-w-[4.5em] truncate" title={name}>
          {t('dolos.timeline.similarTo', { name })}
        </span>
        <span className={cn('font-semibold tabular-nums', VALUE[level])}>
          {percent(pair.similarity)}%
        </span>
        <ReviewMark review={pair.review} kind="pair" />
      </button>
      {onTimeline && other.at ? (
        <WithTooltip content={t('dolos.timeline.showOther', { name })}>
          <button
            type="button"
            onClick={() =>
              timeline.showSubmission(other.submissionId, other.at!)
            }
            title={t('dolos.timeline.show')}
            aria-label={t('dolos.timeline.showOther', { name })}
            className="inline-flex items-center gap-1 rounded-r-md border-l border-inherit px-1.5 py-0.5 tabular-nums text-muted-foreground hover:bg-background/60 hover:text-foreground"
          >
            <LocateFixed className="size-3" aria-hidden />
            <Timestamp value={other.at} format="time" />
          </button>
        </WithTooltip>
      ) : (
        <WithTooltip
          content={t('dolos.timeline.compareActivityWith', { name })}
        >
          <button
            type="button"
            onClick={() => timeline.compareWith(other.userId)}
            title={t('dolos.timeline.compareActivity')}
            aria-label={t('dolos.timeline.compareActivityWith', { name })}
            className="inline-flex items-center self-stretch rounded-r-md border-l border-inherit px-1.5 text-muted-foreground hover:bg-background/60 hover:text-foreground"
          >
            <GitCompareArrows className="size-3" aria-hidden />
          </button>
        </WithTooltip>
      )}
    </span>
  );
}

function MatchChip({
  match,
  flagThreshold,
  onOpen,
}: {
  match: ReferenceMatch;
  flagThreshold: number;
  onOpen: () => void;
}) {
  const { t } = useTranslation();
  const level = tone(match.similarity, flagThreshold);
  return (
    <button
      type="button"
      onClick={onOpen}
      title={match.reference_label}
      className={cn(
        'inline-flex items-center gap-1 whitespace-nowrap rounded-md border px-1.5 py-0.5 text-xs hover:bg-background/60',
        CHIP[level],
      )}
    >
      <Bot className="size-3 shrink-0 text-muted-foreground" aria-hidden />
      {t('dolos.timeline.reference')}
      <span className={cn('font-semibold tabular-nums', VALUE[level])}>
        {percent(match.similarity)}%
      </span>
      <ReviewMark review={match.review} kind="reference" />
    </button>
  );
}

/** A decided review as an icon; an open one says nothing. */
function ReviewMark({
  review,
  kind,
}: {
  review: Review;
  kind: 'pair' | 'reference';
}) {
  const { t } = useTranslation();
  if (review === 'unreviewed') return null;
  const label = t(
    `${kind === 'pair' ? 'dolos.review' : 'dolos.matches.review'}.${review}`,
  );
  return review === 'confirmed' ? (
    <XCircle
      className="size-3 shrink-0 text-red-600 dark:text-red-400"
      aria-label={label}
    />
  ) : (
    <CheckCircle2
      className="size-3 shrink-0 text-emerald-600 dark:text-emerald-400"
      aria-label={label}
    />
  );
}

function MoreLink({
  contestId,
  userId,
}: {
  contestId: number;
  userId: number;
}) {
  const { t } = useTranslation();
  return (
    <Link
      to={similarityPath(contestId, { userId })}
      className="text-xs text-primary hover:underline"
    >
      {t('dolos.timeline.more')}
    </Link>
  );
}
