import type {
  Clarification,
  ClarificationReply,
} from '@broccoli/web-sdk/clarification';
import { useAsyncSubmit } from '@broccoli/web-sdk/hooks';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Badge, Button, Timestamp } from '@broccoli/web-sdk/ui';
import { cn } from '@broccoli/web-sdk/utils';
import {
  ArrowLeft,
  Check,
  CheckCircle2,
  Globe,
  Lock,
  Mail,
  Megaphone,
  Send,
} from 'lucide-react';
import { useState } from 'react';

import { isSendableMessage } from '../../message';
import {
  foldReplies,
  isAskerReply,
  needsAnswer,
  showsAnswer,
} from '../../queue';
import { MessageField } from '../MessageField';
import { PinnedMark } from '../PinnedMark';
import { type ProblemChoice, ProblemTag } from '../problem-tags';

/**
 * One thread as a contestant reads it: the announcement, message or
 * question, what the judges said, and, in their own threads, the box to
 * write back, kept at the bottom like a chat.
 */
export function ContestantThread({
  clarification: c,
  problem,
  viewerId,
  draft,
  onDraftChange,
  onReply,
  onResolve,
  onBack,
}: {
  clarification: Clarification;
  problem: ProblemChoice | undefined;
  viewerId: number;
  draft: string;
  onDraftChange: (draft: string) => void;
  onReply: (content: string) => Promise<unknown>;
  onResolve: () => void;
  /** Back to the list, on a phone where the list and thread take turns. */
  onBack: () => void;
}) {
  const { t } = useTranslation();
  const send = useAsyncSubmit({ silent: true });
  const [unfolded, setUnfolded] = useState(false);
  const isAnnouncement = c.clarification_type === 'announcement';
  const isMessage = c.clarification_type === 'direct_message';
  const isOwn = c.author_id === viewerId;
  const canWrite =
    !isAnnouncement && (isOwn || (isMessage && c.recipient_id === viewerId));
  const canSend = isSendableMessage(draft) && !send.submitting;
  const fold = foldReplies(c.replies);

  const submit = async () => {
    if (!canSend) return;
    if (await send.submit(() => onReply(draft))) onDraftChange('');
  };

  const reply = (r: ClarificationReply) => (
    <ReplyBubble
      key={r.id}
      reply={r}
      mine={r.author_id === viewerId}
      fromAsker={isAskerReply(c, r)}
    />
  );

  return (
    <div className="flex h-full min-h-0 flex-col">
      <div className="flex shrink-0 flex-wrap items-center gap-2 border-b px-4 py-3">
        <Button
          variant="ghost"
          size="sm"
          className="-ml-2 h-8 gap-1 md:hidden"
          onClick={onBack}
        >
          <ArrowLeft className="h-4 w-4" />
          {t('clarification.desk.back')}
        </Button>
        {isAnnouncement ? (
          <Badge variant="outline" className="shrink-0 gap-1 whitespace-nowrap">
            <Megaphone className="h-3 w-3 text-blue-600" />
            {t('clarification.announcement')}
          </Badge>
        ) : isMessage ? (
          <Badge variant="outline" className="shrink-0 gap-1 whitespace-nowrap">
            <Mail className="h-3 w-3 text-purple-600" />
            {t('clarification.contestant.fromJudges')}
          </Badge>
        ) : null}
        <PinnedMark clarification={c} />
        <ProblemTag problem={problem} />
        {!isAnnouncement && !isMessage && (
          <span className="truncate text-sm font-medium">
            {isOwn
              ? t('clarification.contestant.yourQuestion')
              : t('clarification.contestant.askedByOther')}
          </span>
        )}
        <span className="text-xs text-muted-foreground">
          <Timestamp value={c.created_at} format="time" />
        </span>
        <span className="ml-auto">
          <ThreadStatus clarification={c} viewerId={viewerId} />
        </span>
      </div>

      <div className="min-h-0 flex-1 overflow-y-auto">
        <p className="whitespace-pre-wrap break-words px-4 py-4 text-sm leading-relaxed">
          {c.content}
        </p>
        {c.replies.length > 0 && (
          <ol className="space-y-3 border-t px-4 py-4">
            {(unfolded ? c.replies : fold.head).map(reply)}
            {!unfolded && fold.folded > 0 && (
              <li>
                <button
                  type="button"
                  className="w-full rounded-md border border-dashed px-3 py-1.5 text-xs font-medium text-primary hover:bg-muted/50"
                  onClick={() => setUnfolded(true)}
                >
                  {t('clarification.list.foldedReplies', {
                    count: fold.folded,
                  })}
                </button>
              </li>
            )}
            {!unfolded && fold.rest.map(reply)}
          </ol>
        )}
        {!isAnnouncement && !isMessage && c.replies.length === 0 && (
          <p className="border-t px-4 py-4 text-sm text-muted-foreground">
            {t('clarification.awaitingReply')}
          </p>
        )}
      </div>

      {canWrite && (
        <div className="shrink-0 space-y-2 border-t bg-muted/10 px-4 py-3">
          {/* Writing again opens a resolved thread, and tells the judges why. */}
          {c.resolved && (
            <div className="flex items-center gap-2 text-xs text-muted-foreground">
              <CheckCircle2 className="h-3.5 w-3.5 text-green-600" />
              {t('clarification.resolvedBy', {
                name: t(
                  c.resolved_by === viewerId
                    ? 'clarification.contestant.you'
                    : 'clarification.contestant.judge',
                ),
              })}
            </div>
          )}
          <MessageField
            value={draft}
            onChange={onDraftChange}
            placeholder={
              c.resolved
                ? t('clarification.contestant.writeAgain')
                : t('clarification.replyPlaceholder')
            }
            disabled={send.submitting}
            className="min-h-[72px] text-sm"
            onKeyDown={(e) => {
              if (e.key === 'Enter' && (e.ctrlKey || e.metaKey)) {
                e.preventDefault();
                void submit();
              }
            }}
          />
          <div className="flex items-center gap-2">
            {!isMessage && !c.resolved && c.replies.length > 0 && (
              <Button
                variant="ghost"
                size="sm"
                className="h-8 gap-1 text-xs"
                onClick={onResolve}
              >
                <Check className="h-3 w-3" />
                {t('clarification.markResolved')}
              </Button>
            )}
            <Button
              size="sm"
              className="ml-auto gap-1"
              onClick={() => void submit()}
              disabled={!canSend}
            >
              <Send className="h-3.5 w-3.5" />
              {send.submitting
                ? t('clarification.sending')
                : t('clarification.send')}
            </Button>
          </div>
        </div>
      )}
    </div>
  );
}

/** Where a thread stands, as its reader cares: waiting, answered, done. */
export function ThreadStatus({
  clarification: c,
  viewerId,
  compact = false,
}: {
  clarification: Clarification;
  viewerId: number;
  compact?: boolean;
}) {
  const { t } = useTranslation();
  if (c.clarification_type !== 'question') return null;
  const size = cn(
    'shrink-0 whitespace-nowrap',
    compact && 'h-5 px-1.5 text-xs',
  );
  if (c.resolved) {
    return (
      <Badge
        variant="outline"
        className={cn(
          'gap-1 border-green-200 text-green-700 dark:border-green-800 dark:text-green-300',
          size,
        )}
      >
        <CheckCircle2 className="h-3 w-3" />
        {t('clarification.statusResolved')}
      </Badge>
    );
  }
  if ((c.author_id === viewerId && needsAnswer(c)) || !showsAnswer(c)) {
    return (
      <Badge
        variant="outline"
        className={cn(
          'border-amber-300 text-amber-700 dark:border-amber-800 dark:text-amber-300',
          size,
        )}
      >
        {t('clarification.contestant.waiting')}
      </Badge>
    );
  }
  return (
    <Badge
      variant="outline"
      className={cn(
        'border-blue-200 text-blue-700 dark:border-blue-800 dark:text-blue-300',
        size,
      )}
    >
      {t('clarification.contestant.answered')}
    </Badge>
  );
}

function ReplyBubble({
  reply,
  mine,
  fromAsker,
}: {
  reply: ClarificationReply;
  mine: boolean;
  /** Written by the question's asker, who may be another contestant. */
  fromAsker: boolean;
}) {
  const { t } = useTranslation();
  // A contestant reads a judge by their display name, never by the name
  // they sign in with.
  const judge = reply.author_display_name?.trim();
  const judgeName =
    judge && judge !== reply.author_name
      ? judge
      : t('clarification.contestant.judge');
  return (
    <li
      className={cn(
        'max-w-[90%] rounded-lg border px-3 py-2',
        mine ? 'ml-auto bg-background' : 'border-primary/20 bg-primary/5',
      )}
    >
      <div className="mb-1 flex flex-wrap items-center gap-x-2 text-xs text-muted-foreground">
        <span className="font-medium text-foreground">
          {mine
            ? t('clarification.contestant.you')
            : fromAsker
              ? t('clarification.contestant.askedByOther')
              : judgeName}
        </span>
        <Timestamp value={reply.created_at} format="time" />
        {!mine &&
          (reply.is_public ? (
            <span className="inline-flex items-center gap-0.5 text-blue-600">
              <Globe className="h-3 w-3" />
              {t('clarification.desk.public')}
            </span>
          ) : (
            <span className="inline-flex items-center gap-0.5">
              <Lock className="h-3 w-3" />
              {t('clarification.contestant.justYou')}
            </span>
          ))}
      </div>
      <p className="whitespace-pre-wrap break-words text-sm">{reply.content}</p>
    </li>
  );
}
