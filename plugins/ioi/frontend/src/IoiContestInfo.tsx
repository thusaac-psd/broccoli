import { useTranslation } from '@broccoli/web-sdk/i18n';
import { QueryView } from '@broccoli/web-sdk/ui';
import { useParams } from 'react-router';

import { useIoiContestInfo } from './hooks/useIoiContestInfo';
import type { ContestInfoResponse, FeedbackLevel, ScoringMode } from './types';

const SCORING_MODE_KEYS: Record<
  ScoringMode,
  { title: string; description: string }
> = {
  max_submission: {
    title: 'ioi.contestInfo.scoringMode.maxSubmission.title',
    description: 'ioi.contestInfo.scoringMode.maxSubmission.description',
  },
  sum_best_subtask: {
    title: 'ioi.contestInfo.scoringMode.sumBestSubtask.title',
    description: 'ioi.contestInfo.scoringMode.sumBestSubtask.description',
  },
  best_tokened_or_last: {
    title: 'ioi.contestInfo.scoringMode.bestTokenedOrLast.title',
    description: 'ioi.contestInfo.scoringMode.bestTokenedOrLast.description',
  },
};

/**
 * What a submission shows during the contest: `plain` in a contest without
 * tokens, `untokened` where a token shows more.
 */
const FEEDBACK_KEYS: Record<
  FeedbackLevel,
  { plain: string; untokened: string }
> = {
  full: {
    plain: 'ioi.contestInfo.feedback.plain.full',
    untokened: 'ioi.contestInfo.feedback.full',
  },
  subtask_scores: {
    plain: 'ioi.contestInfo.feedback.plain.subtaskScores',
    untokened: 'ioi.contestInfo.feedback.subtaskScores',
  },
  total_only: {
    plain: 'ioi.contestInfo.feedback.plain.totalOnly',
    untokened: 'ioi.contestInfo.feedback.totalOnly',
  },
  none: {
    plain: 'ioi.contestInfo.feedback.plain.none',
    untokened: 'ioi.contestInfo.feedback.none',
  },
};

/** The contest format's proper name, shown as is in every language. */
const FORMAT_NAME = 'IOI';

export function IoiContestInfo() {
  const { contestId } = useParams();
  const cId = contestId ? Number(contestId) : undefined;
  const query = useIoiContestInfo(cId);
  const { t } = useTranslation();

  return (
    <QueryView
      query={query}
      loading={null}
      failure={t('ioi.contestInfo.loadFailed')}
    >
      {(contestInfo) => <IoiContestLine contestInfo={contestInfo} />}
    </QueryView>
  );
}

/** One line of the contest's rules, and under it how a problem is scored. */
function IoiContestLine({ contestInfo }: { contestInfo: ContestInfoResponse }) {
  const { t } = useTranslation();
  const mode = SCORING_MODE_KEYS[contestInfo.scoring_mode];
  const feedback = FEEDBACK_KEYS[contestInfo.feedback_level];
  const items = [
    t(contestInfo.token_mode === 'none' ? feedback.plain : feedback.untokened),
    ...(contestInfo.token_mode === 'none'
      ? []
      : [
          contestInfo.token_mode === 'fixed_budget'
            ? t('ioi.contestInfo.tokenMode.fixedBudget')
            : t('ioi.contestInfo.tokenMode.regenerating'),
        ]),
  ];

  return (
    <div className="mb-3 space-y-1 text-xs text-muted-foreground">
      <p className="flex flex-wrap items-center gap-x-2 gap-y-1">
        <span className="font-semibold text-foreground">{FORMAT_NAME}</span>
        <span aria-hidden>·</span>
        <span className="text-foreground">{t(mode.title)}</span>
        {items.map((item) => (
          <span key={item} className="contents">
            <span aria-hidden>·</span>
            <span>{item}</span>
          </span>
        ))}
      </p>
      <p>{t(mode.description)}</p>
    </div>
  );
}
