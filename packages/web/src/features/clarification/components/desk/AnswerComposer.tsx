import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Button, Label, Switch, Textarea } from '@broccoli/web-sdk/ui';
import { cn } from '@broccoli/web-sdk/utils';
import { Globe, Lock, Send } from 'lucide-react';
import { type RefObject, useId } from 'react';

import { isSendableMessage, MESSAGE_MAX_LENGTH } from '../../message';
import type { AnswerDraft } from './answer-draft';
import { CannedReplies } from './CannedReplies';

/**
 * Where a judge writes an answer: a canned reply to start from, who reads
 * it, and whether it closes the question. Ctrl+Enter (Cmd+Enter) sends.
 */
export function AnswerComposer({
  contestId,
  draft,
  onChange,
  onSend,
  sending,
  publishHint,
  sendLabel,
  canResolve = true,
  textareaRef,
  onFirstInput,
  blockedReason,
}: {
  contestId: number;
  draft: AnswerDraft;
  onChange: (draft: AnswerDraft) => void;
  onSend: () => void;
  sending: boolean;
  /** What publishing means here, under the switch. */
  publishHint: string;
  sendLabel: string;
  /** Whether "mark answered" applies (not to a direct message). */
  canResolve?: boolean;
  textareaRef?: RefObject<HTMLTextAreaElement | null>;
  /** Called on the first keystroke into an empty box (to claim the question). */
  onFirstInput?: () => void;
  /**
   * Why sending waits, shown beside the button: another judge is answering
   * this question and has to be taken over first, so two answers never
   * cross.
   */
  blockedReason?: string;
}) {
  const { t } = useTranslation();
  const publishId = useId();
  const resolveId = useId();
  const length = draft.content.trim().length;
  const canSend =
    isSendableMessage(draft.content) && !sending && blockedReason === undefined;

  const send = () => {
    if (canSend) onSend();
  };

  return (
    <div className="space-y-3">
      <div className="flex flex-wrap items-center gap-2">
        <CannedReplies
          contestId={contestId}
          draft={draft.content}
          onPick={(text) => {
            if (!draft.content) onFirstInput?.();
            onChange({
              ...draft,
              content: draft.content.trim()
                ? `${draft.content.trimEnd()}\n\n${text}`
                : text,
            });
          }}
        />
        <span className="ml-auto hidden text-xs text-muted-foreground sm:inline">
          {t('clarification.desk.sendShortcut')}
        </span>
      </div>
      <Textarea
        ref={textareaRef}
        aria-label={t('clarification.desk.answerPlaceholder')}
        placeholder={t('clarification.desk.answerPlaceholder')}
        className="min-h-[120px] text-sm"
        maxLength={MESSAGE_MAX_LENGTH}
        value={draft.content}
        disabled={sending}
        onChange={(e) => {
          if (!draft.content && e.target.value) onFirstInput?.();
          onChange({ ...draft, content: e.target.value });
        }}
        onKeyDown={(e) => {
          if (e.key === 'Enter' && (e.ctrlKey || e.metaKey)) {
            e.preventDefault();
            send();
          }
        }}
      />
      <div
        className={cn(
          'flex items-start gap-3 rounded-md border p-3 transition-colors',
          draft.publish
            ? 'border-blue-300 bg-blue-50 dark:border-blue-800 dark:bg-blue-950/40'
            : 'bg-muted/30',
        )}
      >
        {draft.publish ? (
          <Globe className="mt-0.5 h-4 w-4 shrink-0 text-blue-600" />
        ) : (
          <Lock className="mt-0.5 h-4 w-4 shrink-0 text-muted-foreground" />
        )}
        <div className="min-w-0 flex-1">
          <Label htmlFor={publishId} className="text-sm font-medium">
            {draft.publish
              ? t('clarification.desk.publishOn')
              : t('clarification.desk.publishOff')}
          </Label>
          <p className="text-xs text-muted-foreground">
            {draft.publish ? publishHint : t('clarification.desk.privateHint')}
          </p>
        </div>
        <Switch
          id={publishId}
          checked={draft.publish}
          onCheckedChange={(publish) => onChange({ ...draft, publish })}
        />
      </div>
      <div className="flex flex-wrap items-center gap-3">
        {canResolve && (
          <label
            htmlFor={resolveId}
            className="flex cursor-pointer items-center gap-2 text-sm"
          >
            <input
              id={resolveId}
              type="checkbox"
              className="h-4 w-4 accent-primary"
              checked={draft.resolve}
              onChange={(e) =>
                onChange({ ...draft, resolve: e.target.checked })
              }
            />
            {t('clarification.desk.markAnswered')}
          </label>
        )}
        <span
          className={cn(
            'ml-auto text-xs tabular-nums',
            length > MESSAGE_MAX_LENGTH
              ? 'text-destructive'
              : 'text-muted-foreground',
          )}
        >
          {`${length}/${MESSAGE_MAX_LENGTH}`}
        </span>
        <Button onClick={send} disabled={!canSend} className="gap-1.5">
          <Send className="h-4 w-4" />
          {sending ? t('clarification.sending') : sendLabel}
        </Button>
      </div>
      {blockedReason !== undefined && (
        <p className="text-right text-xs text-muted-foreground">
          {blockedReason}
        </p>
      )}
    </div>
  );
}
