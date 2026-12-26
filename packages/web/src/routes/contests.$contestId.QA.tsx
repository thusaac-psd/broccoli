import { currentPath, signInPath, useAuth } from '@broccoli/web-sdk/auth';
import { useQueryState } from '@broccoli/web-sdk/hooks';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { CONTEST_ASSIST, CONTEST_MANAGE } from '@broccoli/web-sdk/permissions';
import {
  Button,
  QueryErrorState,
  QueryLoading,
  Skeleton,
} from '@broccoli/web-sdk/ui';
import { LogIn } from 'lucide-react';
import type { ReactNode } from 'react';
import { Link, useParams, useSearchParams } from 'react-router';

import { PageLayout } from '@/components/PageLayout';
import { AskQuestionDialog } from '@/features/clarification/components/AskQuestionDialog';
import { ContestantQa } from '@/features/clarification/components/ContestantQa';
import { JudgeDesk } from '@/features/clarification/components/desk/JudgeDesk';
import { PostAnnouncementDialog } from '@/features/clarification/components/PostAnnouncementDialog';
import { SendDirectMessageDialog } from '@/features/clarification/components/SendDirectMessageDialog';
import {
  useClarificationJudges,
  useClarifications,
  useCreateClarification,
} from '@/features/clarification/hooks/use-clarifications';
import { useProblemChoices } from '@/features/clarification/hooks/use-problem-choices';
import {
  parseProblemFilter,
  type ProblemFilter,
  problemFilterParam,
} from '@/features/clarification/queue';
import { NotifyMenu } from '@/features/ops/components/NotifyMenu';
import { contestPageTitle, type RouteHandle } from '@/lib/route-title';

export const handle: RouteHandle = contestPageTitle('sidebar.qa');

/**
 * A contest's Q&A. Judges (`contest:manage`) get the desk they answer from;
 * contestants get what was announced, asked and answered.
 */
export default function ContestQAPage() {
  const { t } = useTranslation();
  const { user, isLoading: authLoading } = useAuth();
  const { contestId } = useParams();
  const [searchParams, setSearchParams] = useSearchParams();
  const id = Number(contestId ?? '0');
  const isAdmin = !!user?.permissions?.includes(CONTEST_MANAGE);
  // Runners read the announcements but do not compete, so have nothing to ask.
  const assistsOnly = !isAdmin && !!user?.permissions?.includes(CONTEST_ASSIST);

  // The contest layout polls this list; the page reads that poll.
  const clarificationsQuery = useClarifications(
    id,
    !!user && !!contestId && !Number.isNaN(id),
    false,
  );
  const listState = useQueryState(clarificationsQuery);
  const createMutation = useCreateClarification(id);
  const { choices } = useProblemChoices(id);
  // A judge assigned to problems announces about those or the contest.
  const mine = useClarificationJudges(id, isAdmin).data?.mine;
  const clarifications =
    listState.status === 'data' || listState.status === 'empty'
      ? listState.data
      : [];

  const problem = parseProblemFilter(searchParams.get('problem'));
  const setProblem = (next: ProblemFilter) => {
    const params = new URLSearchParams(searchParams);
    const value = problemFilterParam(next);
    if (value === null) params.delete('problem');
    else params.set('problem', value);
    setSearchParams(params, { replace: true });
  };

  if (!contestId || Number.isNaN(Number(contestId))) {
    return <div className="text-2xl font-bold">{t('contests.notFound')}</div>;
  }

  const layout = (actions: ReactNode, body: ReactNode) => (
    <PageLayout
      pageId="contest-qa"
      title={t('sidebar.qa')}
      actions={actions}
      contentClassName="flex flex-col gap-6"
    >
      {body}
    </PageLayout>
  );

  if (authLoading) return layout(null, <QueryLoading />);

  if (!user) {
    return layout(
      null,
      <div className="flex flex-col items-center justify-center py-16 text-center">
        <LogIn className="h-10 w-10 text-muted-foreground mb-4" />
        <p className="text-muted-foreground mb-4">{t('auth.loginToAsk')}</p>
        <Button asChild>
          <Link to={signInPath(currentPath())}>{t('nav.signIn')}</Link>
        </Button>
      </div>,
    );
  }

  const body =
    listState.status === 'error' ? (
      <QueryErrorState state={listState} failure={t('contest.qa.loadFailed')} />
    ) : listState.status === 'loading' || listState.status === 'idle' ? (
      <div role="status" aria-busy className="space-y-4">
        <span className="sr-only">{t('common.loading')}</span>
        <Skeleton className="h-32 w-full" />
        <Skeleton className="h-32 w-full" />
      </div>
    ) : isAdmin ? (
      <JudgeDesk
        contestId={id}
        clarifications={clarifications}
        viewerId={user.id}
      />
    ) : (
      <ContestantQa
        contestId={id}
        clarifications={clarifications}
        viewerId={user.id}
        problems={choices}
        problem={problem}
        onProblemChange={setProblem}
      />
    );

  const actions = (
    <div className="flex flex-wrap items-center gap-2 sm:justify-end">
      {isAdmin ? (
        <>
          {/* A judge turns the tone for new questions on where they work. */}
          <NotifyMenu />
          <PostAnnouncementDialog
            problems={
              mine && mine.length > 0
                ? choices.filter((c) => mine.includes(c.id))
                : choices
            }
            onSubmit={(content, problemId) =>
              createMutation.mutateAsync({
                content,
                clarification_type: 'announcement',
                problem_id: problemId,
              })
            }
          />
          <SendDirectMessageDialog
            contestId={id}
            onSubmit={(content, recipientId) =>
              createMutation.mutateAsync({
                content,
                clarification_type: 'direct_message',
                recipient_id: recipientId,
              })
            }
          />
        </>
      ) : assistsOnly ? null : (
        <AskQuestionDialog
          // A new problem filter starts the dialog on that problem.
          key={String(problem)}
          problems={choices}
          clarifications={clarifications}
          initialProblem={typeof problem === 'number' ? problem : undefined}
          onSubmit={(content, problemId) =>
            createMutation.mutateAsync({
              content,
              clarification_type: 'question',
              problem_id: problemId,
            })
          }
        />
      )}
    </div>
  );

  return layout(actions, body);
}
