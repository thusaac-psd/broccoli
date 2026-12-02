import type { Clarification } from '@broccoli/web-sdk/clarification';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Timestamp } from '@broccoli/web-sdk/ui';
import { cn } from '@broccoli/web-sdk/utils';
import { Megaphone, MessageCircle } from 'lucide-react';
import type { ReactNode } from 'react';

import { ClarificationCard } from '@/features/clarification/components/ClarificationCard';
import {
  type ProblemChoice,
  ProblemTag,
} from '@/features/clarification/components/problem-tags';
import {
  useReplyClarification,
  useResolveClarification,
} from '@/features/clarification/hooks/use-clarifications';
import {
  clarificationsFor,
  type ProblemFilter,
} from '@/features/clarification/queue';

/**
 * A contestant's Q&A: what the judges announced, what they told this
 * contestant, the contestant's own questions, and the answers published to
 * everyone, each narrowed to one problem when the contestant picks one.
 */
export function ContestantQa({
  contestId,
  clarifications,
  viewerId,
  problems,
  problem,
  onProblemChange,
}: {
  contestId: number;
  clarifications: readonly Clarification[];
  viewerId: number;
  problems: readonly ProblemChoice[];
  problem: ProblemFilter;
  onProblemChange: (problem: ProblemFilter) => void;
}) {
  const { t } = useTranslation();
  const reply = useReplyClarification(contestId);
  const resolve = useResolveClarification(contestId);
  const byId = new Map(problems.map((p) => [p.id, p]));
  const problemOf = (c: Clarification) =>
    c.problem_id != null ? byId.get(c.problem_id) : undefined;

  const shown = clarificationsFor(clarifications, problem);
  const announcements = shown.filter(
    (c) => c.clarification_type === 'announcement',
  );
  const messages = shown.filter(
    (c) => c.clarification_type === 'direct_message',
  );
  const mine = shown.filter(
    (c) => c.clarification_type === 'question' && c.author_id === viewerId,
  );
  const everyone = shown.filter(
    (c) => c.clarification_type === 'question' && c.author_id !== viewerId,
  );

  const card = (c: Clarification) => (
    <ClarificationCard
      key={c.id}
      clarification={c}
      problem={problemOf(c)}
      isAdmin={false}
      currentUserId={viewerId}
      onReply={(content) =>
        reply.mutateAsync({ clarificationId: c.id, content })
      }
      onResolve={(resolved) =>
        resolve.mutate({ clarificationId: c.id, resolved })
      }
      onToggleReplyPublic={() => undefined}
    />
  );

  return (
    <div className="flex flex-col gap-6">
      {problems.length > 0 && (
        <ProblemChips
          problems={problems}
          value={problem}
          onChange={onProblemChange}
        />
      )}

      {shown.length === 0 && (
        <div className="rounded-lg border border-dashed p-8 text-center text-sm text-muted-foreground">
          <MessageCircle className="mx-auto mb-2 h-10 w-10 opacity-20" />
          <p>
            {problem === 'all'
              ? t('clarification.contestant.empty')
              : t('clarification.contestant.emptyProblem')}
          </p>
        </div>
      )}

      {announcements.length > 0 && (
        <Section title={t('clarification.contestant.announcements')}>
          <ul className="divide-y rounded-lg border bg-card">
            {announcements.map((c) => (
              <li key={c.id}>
                <AnnouncementItem announcement={c} problem={problemOf(c)} />
              </li>
            ))}
          </ul>
        </Section>
      )}
      {messages.length > 0 && (
        <Section title={t('clarification.contestant.messages')}>
          {messages.map(card)}
        </Section>
      )}
      {mine.length > 0 && (
        <Section title={t('clarification.contestant.mine')}>
          {mine.map(card)}
        </Section>
      )}
      {everyone.length > 0 && (
        <Section
          title={t('clarification.contestant.everyone')}
          hint={t('clarification.contestant.everyoneHint')}
        >
          {everyone.map(card)}
        </Section>
      )}
    </div>
  );
}

function Section({
  title,
  hint,
  children,
}: {
  title: string;
  hint?: string;
  children: ReactNode;
}) {
  return (
    <section className="space-y-3">
      <div>
        <h2 className="text-sm font-semibold uppercase tracking-wide text-muted-foreground">
          {title}
        </h2>
        {hint && <p className="text-xs text-muted-foreground">{hint}</p>}
      </div>
      <div className="space-y-4">{children}</div>
    </section>
  );
}

/** One announcement, as a contestant reads it in a list or a popup. */
export function AnnouncementItem({
  announcement,
  problem,
}: {
  announcement: Clarification;
  problem: ProblemChoice | undefined;
}) {
  return (
    <div className="flex gap-3 px-4 py-3">
      <Megaphone className="mt-0.5 h-4 w-4 shrink-0 text-blue-600" />
      <div className="min-w-0 flex-1 space-y-1">
        <div className="flex items-center gap-2 text-xs text-muted-foreground">
          <ProblemTag problem={problem} />
          <Timestamp value={announcement.created_at} format="time" />
        </div>
        <p className="whitespace-pre-wrap text-sm">{announcement.content}</p>
      </div>
    </div>
  );
}

function ProblemChips({
  problems,
  value,
  onChange,
}: {
  problems: readonly ProblemChoice[];
  value: ProblemFilter;
  onChange: (value: ProblemFilter) => void;
}) {
  const { t } = useTranslation();
  const entries: [ProblemFilter, string][] = [
    ['all', t('clarification.problem.all')],
    ...problems.map((p): [ProblemFilter, string] => [p.id, p.short]),
    ['general', t('clarification.problem.general')],
  ];
  const chip = ([target, label]: [ProblemFilter, string]) => (
    <button
      key={String(target)}
      type="button"
      aria-pressed={value === target}
      onClick={() => onChange(target)}
      className={cn(
        'shrink-0 rounded-full border px-3 py-1 text-sm transition-colors',
        value === target
          ? 'border-primary bg-primary text-primary-foreground'
          : 'bg-background hover:bg-muted',
      )}
    >
      {label}
    </button>
  );
  return (
    <div
      role="group"
      aria-label={t('clarification.problem.filter')}
      className="-mx-1 flex gap-1.5 overflow-x-auto px-1 pb-1"
    >
      {entries.map(chip)}
    </div>
  );
}
