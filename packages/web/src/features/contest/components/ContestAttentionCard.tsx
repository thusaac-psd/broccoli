import { useServerNow } from '@broccoli/web-sdk/api';
import { useAuth } from '@broccoli/web-sdk/auth';
import type { Contest } from '@broccoli/web-sdk/contest';
import { useQueryState } from '@broccoli/web-sdk/hooks';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { CONTEST_MANAGE } from '@broccoli/web-sdk/permissions';
import { Slot } from '@broccoli/web-sdk/slot';
import { AttentionItem, QueryErrorState, Skeleton } from '@broccoli/web-sdk/ui';
import { MessageCircleQuestion, UserX } from 'lucide-react';
import { type ReactNode, useState } from 'react';
import { Link } from 'react-router';

import { useClarifications } from '@/features/clarification/hooks/use-clarifications';
import {
  minutesSince,
  needsAnswer,
  waitingSince,
  waitLevel,
} from '@/features/clarification/queue';
import { AbsentParticipantsDialog } from '@/features/contest/components/AbsentParticipantsDialog';
import { useContestAttendance } from '@/features/contest/hooks/use-contest-attendance';

/**
 * What waits on the people running the contest, one line each, wherever it
 * is dealt with: the host's own lines, and any a plugin adds through the
 * `contest-overview.attention` slot. A line shows only while there is
 * something to do, so an empty list means nothing waits.
 */
export function ContestAttentionCard({ contest }: { contest: Contest }) {
  const { t } = useTranslation();
  const { user } = useAuth();
  const answersQuestions = !!user?.permissions.includes(CONTEST_MANAGE);
  return (
    <section>
      <h2 className="mb-2 text-sm font-semibold">
        {t('contests.attention.title')}
      </h2>
      <div className="overflow-hidden rounded-lg border">
        <ul className="peer divide-y">
          {answersQuestions && <QuestionsWaiting contestId={contest.id} />}
          <NotSignedIn contest={contest} />
          <Slot
            name="contest-overview.attention"
            as={null}
            slotProps={{ contestId: contest.id }}
          />
        </ul>
        <p className="hidden px-3 py-2.5 text-sm text-muted-foreground peer-empty:block">
          {t('contests.attention.none')}
        </p>
      </div>
    </section>
  );
}

/** A line that could not be read says so: it never reads as nothing to do. */
function Unread({ children }: { children: ReactNode }) {
  return <li className="px-3 py-2.5">{children}</li>;
}

function QuestionsWaiting({ contestId }: { contestId: number }) {
  const { t } = useTranslation();
  const now = useServerNow(30_000);
  const state = useQueryState(useClarifications(contestId, true, false));
  if (state.status === 'error') {
    return (
      <Unread>
        <QueryErrorState
          state={state}
          failure={t('contests.attention.questionsFailed')}
        />
      </Unread>
    );
  }
  if (state.status !== 'data') return null;
  const waits = state.data
    .filter(needsAnswer)
    .map((c) => minutesSince(waitingSince(c), now));
  if (waits.length === 0) return null;
  const longest = Math.max(...waits);
  return (
    <AttentionItem
      icon={MessageCircleQuestion}
      label={t('contests.attention.questions', { count: waits.length })}
      detail={
        longest > 0
          ? t('contests.attention.longestWait', { minutes: longest })
          : undefined
      }
      urgent={waitLevel(longest) === 'overdue'}
    >
      <Link to={`/contests/${contestId}/qa`} />
    </AttentionItem>
  );
}

function NotSignedIn({ contest }: { contest: Contest }) {
  const { t } = useTranslation();
  const [open, setOpen] = useState(false);
  const state = useQueryState(useContestAttendance(contest));
  if (state.status === 'error') {
    return (
      <Unread>
        <QueryErrorState
          state={state}
          failure={t('contests.attention.attendanceFailed')}
        />
      </Unread>
    );
  }
  // Until the first answer the list must not say that nothing waits.
  if (state.status !== 'data') {
    return (
      <li className="px-3 py-2.5">
        <Skeleton className="h-5 w-48" />
      </li>
    );
  }
  const attendance = state.data;
  if (!attendance || attendance.absent_count === 0) return null;
  return (
    <>
      <AttentionItem
        icon={UserX}
        label={t('contests.attention.absent', {
          count: attendance.absent_count,
          total: attendance.participants,
        })}
      >
        <button type="button" onClick={() => setOpen(true)} />
      </AttentionItem>
      <AbsentParticipantsDialog
        attendance={attendance}
        open={open}
        onOpenChange={setOpen}
      />
    </>
  );
}
