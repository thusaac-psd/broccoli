import { useAuth } from '@broccoli/web-sdk/auth';
import type { Clarification } from '@broccoli/web-sdk/clarification';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { CONTEST_ASSIST } from '@broccoli/web-sdk/permissions';
import { Button } from '@broccoli/web-sdk/ui';
import { MessageCircle } from 'lucide-react';
import { useId } from 'react';

import { AskQuestionDialog } from '@/features/clarification/components/AskQuestionDialog';
import { useCreateClarification } from '@/features/clarification/hooks/use-clarifications';
import { useProblemChoices } from '@/features/clarification/hooks/use-problem-choices';
import { useContestContentGate } from '@/features/contest/hooks/use-contest-content-gate';
import { useContestEnroll } from '@/features/contest/hooks/use-contest-enroll';

/**
 * A contestant's way to ask in a contest. Someone the server would refuse
 * (they do not take part, or start late and have not started) reads why
 * beside a disabled button, before writing anything. Staff who assist do not
 * compete and have nothing to ask.
 */
export function AskQuestion({
  contestId,
  clarifications,
  initialProblem,
  compact = false,
}: {
  contestId: number;
  /** Everything the asker can read, to find what was published already. */
  clarifications: readonly Clarification[];
  /** The problem to start with, from a problem's page. */
  initialProblem?: number;
  /** A small outlined button, for a problem's panel. */
  compact?: boolean;
}) {
  const { t } = useTranslation();
  const { user } = useAuth();
  const reasonId = useId();
  const create = useCreateClarification(contestId);
  const { choices } = useProblemChoices(contestId);
  const { contest, canManage, awaitingOwnStart } =
    useContestContentGate(contestId);
  const enroll = useContestEnroll({
    contestId,
    contest,
    canManageContest: canManage,
  });
  if (user?.permissions.includes(CONTEST_ASSIST)) return null;

  const button = compact ? (
    <Button variant="outline" size="sm" className="h-7">
      {t('clarification.problemPanel.ask')}
    </Button>
  ) : (
    <Button size="sm">
      <MessageCircle className="mr-1.5 h-3.5 w-3.5" />
      {t('clarification.ask.trigger')}
    </Button>
  );
  const refusal = enroll.canShowEnrollCard
    ? t('clarification.ask.notRegistered')
    : enroll.isSpectator
      ? t('clarification.ask.registrationClosed')
      : awaitingOwnStart
        ? t('clarification.ask.beforeStart')
        : null;
  if (refusal !== null) {
    return (
      <div className="flex min-w-0 flex-wrap items-center gap-2">
        <span id={reasonId} className="text-xs text-muted-foreground">
          {refusal}
        </span>
        <fieldset disabled aria-describedby={reasonId} className="contents">
          {button}
        </fieldset>
      </div>
    );
  }
  return (
    <AskQuestionDialog
      problems={choices}
      clarifications={clarifications}
      initialProblem={initialProblem}
      onSubmit={(content, problemId) =>
        create.mutateAsync({
          content,
          clarification_type: 'question',
          problem_id: problemId,
        })
      }
      trigger={button}
    />
  );
}
