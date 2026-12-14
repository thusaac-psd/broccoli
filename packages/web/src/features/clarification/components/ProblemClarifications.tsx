import { useAuth } from '@broccoli/web-sdk/auth';
import { useQueryState } from '@broccoli/web-sdk/hooks';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { CONTEST_MANAGE } from '@broccoli/web-sdk/permissions';
import { Button, Timestamp } from '@broccoli/web-sdk/ui';
import { cn } from '@broccoli/web-sdk/utils';
import {
  ChevronDown,
  Globe,
  Megaphone,
  MessageCircle,
  Pin,
  User,
} from 'lucide-react';
import { useState } from 'react';
import { Link } from 'react-router';

import { AskQuestionDialog } from '@/features/clarification/components/AskQuestionDialog';
import { ClampedText } from '@/features/clarification/components/ClampedText';
import {
  useClarifications,
  useCreateClarification,
} from '@/features/clarification/hooks/use-clarifications';
import { useProblemChoices } from '@/features/clarification/hooks/use-problem-choices';
import { clarificationsFor, needsAnswer } from '@/features/clarification/queue';

/** The most a statement's panel lists; the rest are a click away in Q&A. */
const PANEL_MAX = 5;

/**
 * What was clarified about one problem, on that problem's page: its
 * announcements, the answers published to everyone and the reader's own
 * questions, with a way to ask about it without leaving the statement.
 * Announcements pinned for the whole contest lead every problem's panel.
 * Reads the contest layout's poll; it starts none of its own.
 */
export function ProblemClarifications({
  contestId,
  problemId,
  className,
}: {
  contestId: number;
  problemId: number;
  className?: string;
}) {
  const { t } = useTranslation();
  const { user } = useAuth();
  const isStaff = !!user?.permissions?.includes(CONTEST_MANAGE);
  const state = useQueryState(useClarifications(contestId, !!user, false));
  const create = useCreateClarification(contestId);
  const { choices } = useProblemChoices(contestId);
  const [open, setOpen] = useState(false);
  // Until the contest's poll has the list there is nothing to tell; a failed
  // poll is shown on the Q&A page, so the statement stays uncluttered.
  if (!user || (state.status !== 'data' && state.status !== 'empty')) {
    return null;
  }

  const all = state.data;
  // A judge sees every question about the problem, private ones included;
  // a contestant the announcements, the published answers and their own.
  const about = clarificationsFor(
    all.filter(
      (c) =>
        c.problem_id === problemId ||
        (c.problem_id == null && c.pinned_at != null),
    ),
    'all',
  ).filter(
    (c) =>
      c.clarification_type === 'announcement' ||
      (c.clarification_type === 'question' &&
        (isStaff || c.author_id === user.id || c.is_public)),
  );
  const waiting = isStaff ? about.filter(needsAnswer).length : 0;
  const top = about[0];
  const qaLink = `/contests/${contestId}/qa?problem=${problemId}`;

  return (
    <div
      className={cn('rounded-lg border bg-card text-sm', className)}
      data-testid="problem-clarifications"
    >
      <div className="flex flex-wrap items-center gap-2 px-3 py-2">
        <button
          type="button"
          className="flex min-w-0 flex-1 items-center gap-2 text-left"
          aria-expanded={open}
          disabled={about.length === 0}
          onClick={() => setOpen(!open)}
        >
          <MessageCircle className="h-4 w-4 shrink-0 text-muted-foreground" />
          <span className="shrink-0 whitespace-nowrap font-medium">
            {about.length === 0
              ? t('clarification.problemPanel.none')
              : t('clarification.problemPanel.count', { count: about.length })}
          </span>
          {waiting > 0 && (
            <span className="shrink-0 whitespace-nowrap rounded-full bg-amber-500 px-1.5 text-xs text-white">
              {t('clarification.problemPanel.waiting', { count: waiting })}
            </span>
          )}
          {!open && top && (
            <span className="hidden min-w-0 truncate text-muted-foreground sm:inline">
              {top.content}
            </span>
          )}
          {about.length > 0 && (
            <ChevronDown
              className={cn(
                'ml-auto h-4 w-4 shrink-0 text-muted-foreground transition-transform',
                open && 'rotate-180',
              )}
            />
          )}
        </button>
        {isStaff ? (
          <Button asChild variant="ghost" size="sm" className="h-7">
            <Link to={qaLink}>{t('clarification.problemPanel.openDesk')}</Link>
          </Button>
        ) : (
          <AskQuestionDialog
            problems={choices}
            clarifications={all}
            initialProblem={problemId}
            onSubmit={(content, problem) =>
              create.mutateAsync({
                content,
                clarification_type: 'question',
                problem_id: problem,
              })
            }
            trigger={
              <Button variant="outline" size="sm" className="h-7">
                {t('clarification.problemPanel.ask')}
              </Button>
            }
          />
        )}
      </div>
      {open && about.length > 0 && (
        <ul className="max-h-[28rem] divide-y overflow-y-auto border-t">
          {about.slice(0, PANEL_MAX).map((c) => {
            const answers = c.replies.filter(
              (r) => r.is_public || c.author_id === user.id || isStaff,
            );
            const latest = answers.at(-1);
            const Icon =
              c.pinned_at != null
                ? Pin
                : c.clarification_type === 'announcement'
                  ? Megaphone
                  : c.author_id === user.id
                    ? User
                    : Globe;
            return (
              <li key={c.id} className="flex gap-2 px-3 py-2">
                <Icon
                  className={cn(
                    'mt-0.5 h-3.5 w-3.5 shrink-0',
                    c.pinned_at != null
                      ? 'text-blue-600'
                      : 'text-muted-foreground',
                  )}
                />
                <div className="min-w-0 flex-1 space-y-1">
                  <ClampedText text={c.content} lines={3} />
                  {latest && (
                    <ClampedText
                      text={latest.content}
                      lines={4}
                      className="border-l-2 border-primary/40 pl-2 text-muted-foreground"
                    />
                  )}
                  {answers.length > 1 && (
                    <Link
                      to={qaLink}
                      className="block text-xs text-muted-foreground underline-offset-2 hover:underline"
                    >
                      {t('clarification.problemPanel.moreReplies', {
                        count: answers.length - 1,
                      })}
                    </Link>
                  )}
                  {c.clarification_type === 'question' &&
                    answers.length === 0 && (
                      <p className="text-xs text-muted-foreground">
                        {t('clarification.problemPanel.awaiting')}
                      </p>
                    )}
                </div>
                <span className="shrink-0 text-xs text-muted-foreground">
                  <Timestamp value={c.created_at} format="time" />
                </span>
              </li>
            );
          })}
          <li className="px-3 py-2 text-right">
            <Link
              to={qaLink}
              className="text-xs text-primary underline-offset-2 hover:underline"
            >
              {about.length > PANEL_MAX
                ? t('clarification.problemPanel.seeAllCount', {
                    count: about.length,
                  })
                : t('clarification.problemPanel.seeAll')}
            </Link>
          </li>
        </ul>
      )}
    </div>
  );
}
