import { useTranslation } from '@broccoli/web-sdk/i18n';
import { cn } from '@broccoli/web-sdk/utils';
import { CheckCircle2, CircleDashed, XCircle } from 'lucide-react';

import type { Pair, Review } from '../types';

const STYLE: Record<Review, string> = {
  unreviewed: 'border-border bg-muted/50 text-muted-foreground',
  confirmed: 'border-red-500/30 bg-red-500/10 text-red-800 dark:text-red-300',
  dismissed:
    'border-emerald-500/30 bg-emerald-500/10 text-emerald-800 dark:text-emerald-300',
};

/** What a review decides: whether a pair was copied, or a match is AI code. */
export type ReviewKind = 'pair' | 'reference';

/** The translation key prefix of a review kind's words. */
export function reviewWords(kind: ReviewKind): string {
  return kind === 'pair' ? 'dolos.review' : 'dolos.matches.review';
}

export function ReviewPill({
  review,
  kind = 'pair',
}: {
  review: Review;
  kind?: ReviewKind;
}) {
  const { t } = useTranslation();
  const Icon =
    review === 'confirmed'
      ? XCircle
      : review === 'dismissed'
        ? CheckCircle2
        : CircleDashed;
  return (
    <span
      className={cn(
        'inline-flex items-center gap-1 whitespace-nowrap rounded-full border px-2 py-0.5 text-xs font-medium',
        STYLE[review],
      )}
    >
      <Icon className="h-3 w-3" />
      {t(`${reviewWords(kind)}.${review}`)}
    </span>
  );
}

export function PairReview({ pair }: { pair: Pair }) {
  const { t } = useTranslation();
  return (
    <span className="inline-flex flex-col items-start gap-1">
      <ReviewPill review={pair.review} />
      {pair.versions_changed && (
        <span className="text-xs text-muted-foreground">
          {t('dolos.review.previous', {
            left: pair.reviewed_left ?? '',
            right: pair.reviewed_right ?? '',
          })}
        </span>
      )}
    </span>
  );
}
