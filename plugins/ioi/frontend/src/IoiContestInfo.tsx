import { useTranslation } from '@broccoli/web-sdk/i18n';
import { QueryView } from '@broccoli/web-sdk/ui';
import { useParams } from 'react-router';

import { useIoiContestInfo } from './hooks/useIoiContestInfo';
import type { ContestInfoResponse, ScoringMode } from './types';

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

const FEEDBACK_KEYS: Record<string, string> = {
  full: 'ioi.contestInfo.feedback.full',
  subtask_scores: 'ioi.contestInfo.feedback.subtaskScores',
  total_only: 'ioi.contestInfo.feedback.totalOnly',
  none: 'ioi.contestInfo.feedback.none',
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

/** One line of the contest's rules; the scoring mode's meaning is its tooltip. */
function IoiContestLine({ contestInfo }: { contestInfo: ContestInfoResponse }) {
  const { t } = useTranslation();
  const modeKeys = SCORING_MODE_KEYS[contestInfo.scoring_mode as ScoringMode];
  const mode = modeKeys
    ? { title: t(modeKeys.title), description: t(modeKeys.description) }
    : { title: contestInfo.scoring_mode, description: '' };
  const items = [
    FEEDBACK_KEYS[contestInfo.feedback_level]
      ? t(FEEDBACK_KEYS[contestInfo.feedback_level])
      : contestInfo.feedback_level,
    ...(contestInfo.token_mode === 'none'
      ? []
      : [
          contestInfo.token_mode === 'fixed_budget'
            ? t('ioi.contestInfo.tokenMode.fixedBudget')
            : t('ioi.contestInfo.tokenMode.regenerating'),
        ]),
  ];

  return (
    <p className="mb-3 flex flex-wrap items-center gap-x-2 gap-y-1 text-xs text-muted-foreground">
      <span className="font-semibold text-foreground">{FORMAT_NAME}</span>
      <span aria-hidden>·</span>
      <span title={mode.description || undefined} className="text-foreground">
        {mode.title}
      </span>
      {items.map((item) => (
        <span key={item} className="contents">
          <span aria-hidden>·</span>
          <span>{item}</span>
        </span>
      ))}
    </p>
  );
}
