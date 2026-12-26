import { useServerNow } from '@broccoli/web-sdk/api';
import type {
  Clarification,
  ClarificationReply,
} from '@broccoli/web-sdk/clarification';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import {
  Badge,
  Button,
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
  Timestamp,
  WithTooltip,
} from '@broccoli/web-sdk/ui';
import { cn } from '@broccoli/web-sdk/utils';
import {
  ArrowLeft,
  CheckCircle2,
  Globe,
  Hand,
  Lock,
  Mail,
  Megaphone,
  MoreHorizontal,
  Pin,
  PinOff,
  RotateCcw,
} from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { Link } from 'react-router';

import {
  claimNeedsRenewal,
  foldReplies,
  isAskerReply,
  liveClaimant,
  needsAnswer,
} from '../../queue';
import { PinnedMark } from '../PinnedMark';
import { type ProblemChoice, ProblemTag } from '../problem-tags';
import { AccountName } from './AccountName';
import type { AnswerDraft } from './answer-draft';
import { AnswerComposer } from './AnswerComposer';
import { WaitBadge } from './WaitBadge';

/**
 * One thread as a judge works it: the question, what has been said, who is
 * answering, and the answer box. Typing into an unclaimed question claims
 * it, so the other judges see it is taken; leaving it unanswered releases
 * the claim again.
 */
export function DeskThread({
  contestId,
  clarification: c,
  problem,
  place,
  viewerId,
  draft,
  onDraftChange,
  onSend,
  sending,
  onClaim,
  onResolve,
  onSetPublic,
  onPin,
  pinning,
  onBack,
}: {
  contestId: number;
  clarification: Clarification;
  problem: ProblemChoice | undefined;
  /** Where the contestant sits, for a judge who has to go there. */
  place: string | undefined;
  viewerId: number;
  draft: AnswerDraft;
  onDraftChange: (draft: AnswerDraft) => void;
  onSend: () => void;
  sending: boolean;
  /** Claims the question, or releases it; `takeOver` even from another judge. */
  onClaim: (claimed: boolean, takeOver?: boolean) => void;
  onResolve: (resolved: boolean) => void;
  onSetPublic: (replyId: number, isPublic: boolean) => void;
  /** Pins the announcement on top of the contestants' Q&A, or unpins it. */
  onPin: (pinned: boolean) => void;
  pinning: boolean;
  /** Back to the list, on a phone where the list and thread take turns. */
  onBack: () => void;
}) {
  const { t } = useTranslation();
  const textareaRef = useRef<HTMLTextAreaElement>(null);
  const isQuestion = c.clarification_type === 'question';
  const isAnnouncement = c.clarification_type === 'announcement';
  const isMessage = c.clarification_type === 'direct_message';
  const waiting = needsAnswer(c);
  // A claim left behind by a judge who closed the desk lapses, and the
  // question is free again.
  const now = useServerNow(30_000);
  const claimant = liveClaimant(c, now);
  const claimedByOther = claimant != null && claimant !== viewerId;

  // A claim this pane made and the judge left without answering is given
  // back, so the question does not sit claimed by someone who moved on.
  const claimedHere = useRef(false);
  const releaseRef = useRef(onClaim);
  releaseRef.current = onClaim;
  useEffect(() => {
    claimedHere.current = false;
    return () => {
      if (claimedHere.current) releaseRef.current(false);
    };
  }, [c.id]);
  // Only another judge's claim ends this pane's: its own claim, even one
  // past the lapse, is still the one to give back.
  const heldByMe = c.claimed_by === viewerId;
  useEffect(() => {
    if (!heldByMe) claimedHere.current = false;
  }, [heldByMe]);
  // Drafting renews this judge's ageing claim once per claim, so it never
  // lapses while they write.
  const renewedFor = useRef<string | null>(null);
  const onDraft = (value: AnswerDraft) => {
    onDraftChange(value);
    if (
      isQuestion &&
      claimNeedsRenewal(c, viewerId, now) &&
      renewedFor.current !== c.claimed_at
    ) {
      renewedFor.current = c.claimed_at ?? null;
      claim();
    }
  };

  // A long back-and-forth folds its middle, keeping the question's first
  // answer and the latest messages in view.
  const fold = foldReplies(c.replies);
  const [unfolded, setUnfolded] = useState(false);
  const item = (r: ClarificationReply) => (
    <ReplyItem
      key={r.id}
      reply={r}
      fromAsker={isAskerReply(c, r)}
      onTogglePublic={() => onSetPublic(r.id, !r.is_public)}
    />
  );

  const claim = (takeOver = false) => {
    claimedHere.current = true;
    onClaim(true, takeOver);
  };

  // Beside the contestant's name: the recipient of a message, else the author.
  const seat = place && (
    <span className="shrink-0 whitespace-nowrap text-xs text-muted-foreground">
      {place}
    </span>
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
            <Megaphone className="h-3 w-3" />
            {t('clarification.announcement')}
          </Badge>
        ) : isMessage ? (
          <Badge variant="outline" className="shrink-0 gap-1 whitespace-nowrap">
            <Mail className="h-3 w-3" />
            {t('clarification.desk.messageTo', {
              name:
                c.recipient_display_name?.trim() || (c.recipient_name ?? ''),
            })}
          </Badge>
        ) : null}
        {isMessage && seat}
        {problem ? (
          <WithTooltip content={problem.long}>
            <Link
              to={`/contests/${contestId}/problems/${problem.id}`}
              aria-label={problem.long}
              className="rounded-sm hover:underline"
            >
              <ProblemTag problem={problem} />
            </Link>
          </WithTooltip>
        ) : (
          <ProblemTag problem={problem} />
        )}
        {c.author_name != null ? (
          <AccountName
            username={c.author_name}
            displayName={c.author_display_name}
          />
        ) : (
          <span className="truncate font-medium">
            {t('clarification.contestant.askedByOther')}
          </span>
        )}
        {!isMessage && seat}
        <span className="shrink-0 whitespace-nowrap text-xs text-muted-foreground">
          <Timestamp value={c.created_at} format="time" />
        </span>
        <span className="ml-auto flex shrink-0 items-center gap-2">
          <PinnedMark clarification={c} />
          {waiting && <WaitBadge clarification={c} />}
          {c.is_public ? (
            <Badge
              variant="outline"
              className="shrink-0 gap-1 whitespace-nowrap border-blue-200 text-blue-700 dark:border-blue-800 dark:text-blue-300"
            >
              <Globe className="h-3 w-3" />
              {t('clarification.desk.public')}
            </Badge>
          ) : (
            <Badge
              variant="outline"
              className="shrink-0 gap-1 whitespace-nowrap text-muted-foreground"
            >
              <Lock className="h-3 w-3" />
              {t('clarification.desk.private')}
            </Badge>
          )}
          {c.resolved && (
            <Badge className="shrink-0 gap-1 whitespace-nowrap bg-green-600 text-white hover:bg-green-600">
              <CheckCircle2 className="h-3 w-3" />
              {t('clarification.statusResolved')}
            </Badge>
          )}
          {isAnnouncement && (
            <Button
              variant="outline"
              size="sm"
              className="h-7 gap-1"
              disabled={pinning}
              onClick={() => onPin(c.pinned_at == null)}
            >
              {c.pinned_at == null ? (
                <Pin className="h-3.5 w-3.5" />
              ) : (
                <PinOff className="h-3.5 w-3.5" />
              )}
              {c.pinned_at == null
                ? t('clarification.pin.pin')
                : t('clarification.pin.unpin')}
            </Button>
          )}
        </span>
      </div>

      <div className="min-h-0 flex-1 overflow-y-auto">
        <div className="px-4 py-4">
          <p className="whitespace-pre-wrap text-sm leading-relaxed">
            {c.content}
          </p>
        </div>
        {c.replies.length > 0 && (
          <ol className="space-y-3 border-t px-4 py-4">
            {(unfolded ? c.replies : fold.head).map(item)}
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
            {!unfolded && fold.rest.map(item)}
          </ol>
        )}
      </div>

      {!isAnnouncement && (
        <div className="shrink-0 space-y-3 border-t bg-muted/10 px-4 py-4">
          {claimedByOther && (
            <div className="flex flex-wrap items-center gap-2 rounded-md border border-amber-300 bg-amber-50 px-3 py-2 text-sm text-amber-900 dark:border-amber-800 dark:bg-amber-950/40 dark:text-amber-200">
              <Hand className="h-4 w-4 shrink-0" />
              <span className="min-w-0 flex-1">
                {t('clarification.desk.claimedByOther', {
                  name: c.claimed_by_name ?? '',
                })}
                {c.claimed_at && (
                  <>
                    {' · '}
                    <Timestamp value={c.claimed_at} format="relative" />
                  </>
                )}
              </span>
              <Button
                size="sm"
                variant="outline"
                className="h-7"
                onClick={() => claim(true)}
              >
                {t('clarification.desk.takeOver')}
              </Button>
            </div>
          )}
          {c.resolved && (
            <div className="flex items-center gap-2 text-xs text-muted-foreground">
              <CheckCircle2 className="h-3.5 w-3.5 text-green-600" />
              {t('clarification.resolvedBy', {
                name: c.resolved_by_name ?? '',
              })}
              <Button
                variant="ghost"
                size="sm"
                className="-mr-3 ml-auto h-7 gap-1 text-xs"
                onClick={() => onResolve(false)}
              >
                <RotateCcw className="h-3 w-3" />
                {t('clarification.reopen')}
              </Button>
            </div>
          )}
          {/* A follow-up that asks nothing ("thanks!") is closed as it is. */}
          {!c.resolved && c.replies.length > 0 && (isQuestion || waiting) && (
            <div className="flex items-center gap-2 text-xs text-muted-foreground">
              {waiting
                ? t('clarification.desk.wroteBack')
                : t('clarification.desk.answeredOpen')}
              <Button
                variant="ghost"
                size="sm"
                className="-mr-3 ml-auto h-7 gap-1 text-xs"
                onClick={() => onResolve(true)}
              >
                <CheckCircle2 className="h-3 w-3" />
                {t('clarification.markResolved')}
              </Button>
            </div>
          )}
          <AnswerComposer
            contestId={contestId}
            draft={draft}
            onChange={onDraft}
            onSend={() => {
              claimedHere.current = false;
              onSend();
            }}
            sending={sending}
            textareaRef={textareaRef}
            canResolve={isQuestion}
            publishHint={
              isMessage
                ? t('clarification.desk.publishMessageHint')
                : t('clarification.desk.publishHint')
            }
            sendLabel={
              isQuestion
                ? t('clarification.desk.sendAnswer')
                : t('clarification.send')
            }
            onFirstInput={() => {
              if (isQuestion && (claimant == null || heldByMe)) claim();
            }}
            blockedReason={
              isQuestion && claimedByOther
                ? t('clarification.desk.takeOverToAnswer', {
                    name: c.claimed_by_name ?? '',
                  })
                : undefined
            }
          />
        </div>
      )}
    </div>
  );
}

function ReplyItem({
  reply,
  fromAsker,
  onTogglePublic,
}: {
  reply: ClarificationReply;
  fromAsker: boolean;
  onTogglePublic: () => void;
}) {
  const { t } = useTranslation();
  return (
    <li
      className={cn(
        'rounded-lg border px-3 py-2',
        fromAsker ? 'bg-background' : 'bg-primary/5 border-primary/20',
      )}
    >
      <div className="mb-1 flex items-center gap-2 text-xs">
        {reply.author_name != null ? (
          <AccountName
            username={reply.author_name}
            displayName={reply.author_display_name}
            className="text-foreground"
          />
        ) : (
          <span className="font-medium text-foreground">
            {t(
              fromAsker
                ? 'clarification.contestant.askedByOther'
                : 'clarification.contestant.judge',
            )}
          </span>
        )}
        <span className="shrink-0 whitespace-nowrap text-muted-foreground">
          {fromAsker
            ? t('clarification.desk.fromAsker')
            : t('clarification.desk.fromJudge')}
        </span>
        <span className="shrink-0 whitespace-nowrap text-muted-foreground">
          <Timestamp value={reply.created_at} format="time" />
        </span>
        {!fromAsker && (
          <span
            className={cn(
              'inline-flex items-center gap-1',
              reply.is_public ? 'text-blue-600' : 'text-muted-foreground',
            )}
          >
            {reply.is_public ? (
              <Globe className="h-3 w-3" />
            ) : (
              <Lock className="h-3 w-3" />
            )}
            {reply.is_public
              ? t('clarification.desk.public')
              : t('clarification.desk.private')}
          </span>
        )}
        {!fromAsker && (
          <DropdownMenu>
            {/* The tooltip goes outside: as the trigger's own child it would
                drop the click and state the trigger hands the button. */}
            <WithTooltip content={t('admin.actions')}>
              <DropdownMenuTrigger asChild>
                <button
                  aria-label={t('admin.actions')}
                  type="button"
                  className="ml-auto rounded p-0.5 text-muted-foreground hover:bg-muted hover:text-foreground"
                >
                  <MoreHorizontal className="h-4 w-4" />
                </button>
              </DropdownMenuTrigger>
            </WithTooltip>
            <DropdownMenuContent align="end">
              <DropdownMenuItem onClick={onTogglePublic}>
                {reply.is_public ? (
                  <Lock className="mr-2 h-4 w-4" />
                ) : (
                  <Globe className="mr-2 h-4 w-4" />
                )}
                {reply.is_public
                  ? t('clarification.makePrivate')
                  : t('clarification.publishWithQuestion')}
              </DropdownMenuItem>
            </DropdownMenuContent>
          </DropdownMenu>
        )}
      </div>
      <p className="whitespace-pre-wrap text-sm">{reply.content}</p>
    </li>
  );
}
