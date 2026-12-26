import { useServerNow } from '@broccoli/web-sdk/api';
import type { Clarification } from '@broccoli/web-sdk/clarification';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Button, WithTooltip } from '@broccoli/web-sdk/ui';
import { ArrowLeft, Hand, X } from 'lucide-react';

import { liveClaimant } from '../../queue';
import { type ProblemChoice, ProblemTag } from '../problem-tags';
import { AccountName } from './AccountName';
import type { AnswerDraft } from './answer-draft';
import { AnswerComposer } from './AnswerComposer';

/**
 * One answer to several ticked questions, typically the same question asked
 * by many contestants. Published, it shows once to everyone, under the
 * earliest of them; every asker also gets it under their own question.
 */
export function DeskBulkAnswer({
  contestId,
  viewerId,
  questions,
  problems,
  draft,
  onDraftChange,
  onSend,
  sending,
  onUncheck,
  onCancel,
}: {
  contestId: number;
  viewerId: number;
  questions: readonly Clarification[];
  problems: ReadonlyMap<number, ProblemChoice>;
  draft: AnswerDraft;
  onDraftChange: (draft: AnswerDraft) => void;
  onSend: () => void;
  sending: boolean;
  onUncheck: (id: number) => void;
  onCancel: () => void;
}) {
  const { t } = useTranslation();
  const now = useServerNow(30_000);
  return (
    <div className="flex h-full min-h-0 flex-col">
      <div className="flex shrink-0 items-center gap-2 border-b px-4 py-3">
        <Button
          variant="ghost"
          size="sm"
          className="-ml-2 h-8 gap-1"
          onClick={onCancel}
        >
          <ArrowLeft className="h-4 w-4" />
          {t('clarification.desk.back')}
        </Button>
        <h2 className="font-semibold">
          {t('clarification.desk.bulkTitle', { count: questions.length })}
        </h2>
      </div>
      <ul className="min-h-0 flex-1 divide-y overflow-y-auto">
        {questions.map((c) => {
          const claimant = liveClaimant(c, now);
          return (
            <li key={c.id} className="flex items-start gap-2 px-4 py-2.5">
              <ProblemTag
                problem={
                  c.problem_id != null ? problems.get(c.problem_id) : undefined
                }
                className="mt-0.5"
              />
              <div className="min-w-0 flex-1">
                {c.author_name != null ? (
                  <AccountName
                    username={c.author_name}
                    displayName={c.author_display_name}
                    className="text-sm"
                  />
                ) : (
                  <span className="text-sm font-medium">
                    {t('clarification.contestant.askedByOther')}
                  </span>
                )}
                <p className="line-clamp-2 text-sm text-muted-foreground">
                  {c.content}
                </p>
                {claimant !== null && claimant !== viewerId && (
                  <p className="mt-0.5 flex items-center gap-1 text-xs text-amber-800 dark:text-amber-300">
                    <Hand className="h-3 w-3" />
                    {t('clarification.desk.claimedBy', {
                      name: c.claimed_by_name ?? '',
                    })}
                  </p>
                )}
              </div>
              <WithTooltip
                content={t('clarification.desk.removeFromBulk', {
                  name:
                    c.author_name ?? t('clarification.contestant.askedByOther'),
                })}
              >
                <Button
                  variant="ghost"
                  size="sm"
                  className="h-7 w-7 shrink-0 p-0"
                  aria-label={t('clarification.desk.removeFromBulk', {
                    name:
                      c.author_name ??
                      t('clarification.contestant.askedByOther'),
                  })}
                  onClick={() => onUncheck(c.id)}
                >
                  <X className="h-4 w-4" />
                </Button>
              </WithTooltip>
            </li>
          );
        })}
      </ul>
      <div className="shrink-0 border-t bg-muted/10 px-4 py-4">
        <AnswerComposer
          contestId={contestId}
          draft={draft}
          onChange={onDraftChange}
          onSend={onSend}
          sending={sending}
          publishHint={t('clarification.desk.publishBulkHint')}
          sendLabel={t('clarification.desk.sendToAll', {
            count: questions.length,
          })}
        />
      </div>
    </div>
  );
}
