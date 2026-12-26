import { useAuth } from '@broccoli/web-sdk/auth';
import type { Clarification } from '@broccoli/web-sdk/clarification';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { CONTEST_ASSIST, CONTEST_MANAGE } from '@broccoli/web-sdk/permissions';
import {
  Button,
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@broccoli/web-sdk/ui';
import { Megaphone } from 'lucide-react';
import { useEffect, useMemo } from 'react';
import { useLocation, useNavigate } from 'react-router';
import { toast } from 'sonner';

import { useLastShownInBackground } from '@/hooks/use-page-hidden';
import { useUnpromptedDialog } from '@/hooks/use-unprompted-dialog';

import {
  BACKGROUND_POLL_MS,
  CONTEST_PAGE_POLL_MS,
  QA_PAGE_POLL_MS,
  useClarifications,
} from '../hooks/use-clarifications';
import { useProblemChoices } from '../hooks/use-problem-choices';
import {
  addToNoticeRecord,
  publishUnseenCount,
  useNoticeRecord,
} from '../notice-store';
import {
  type ClarificationNotice,
  noticesFor,
  surfaceNotices,
} from '../notices';
import { byPin, needsAnswer } from '../queue';
import { AnnouncementItem } from './ContestantQa';

/** The most notices toasted one by one; more become a single toast. */
const TOAST_MAX = 2;

/** The most announcements the popup prints in full; older ones wait in Q&A. */
const POPUP_MAX = 5;

/** Whether `pathname` is contest `contestId`'s Q&A page. */
function isQaPage(pathname: string, contestId: number): boolean {
  return new RegExp(`^/contests/${contestId}/qa/?$`, 'i').test(pathname);
}

const NOTICE_TITLE = {
  announcement: 'clarification.notice.announcement',
  directMessage: 'clarification.notice.directMessage',
  reply: 'clarification.notice.reply',
  publicAnswer: 'clarification.notice.publicAnswer',
} as const satisfies Record<ClarificationNotice['kind'], string>;

/**
 * The one poll of contest `contestId`'s clarifications, mounted by the
 * contest layout so it runs on every page of the contest.
 *
 * For a contestant, what is new and addressed to them is surfaced once: an
 * announcement pops up and stays until they dismiss it (in any tab, and
 * across a reload), since it can change what they are solving; a message, an
 * answer to their question or an answer published to everyone is toasted,
 * except on the Q&A page, which lists it. The Q&A badge counts what the Q&A
 * page has not shown them yet, and so does the tab's title, which one tab
 * keeps up to date while the browser is in the background.
 *
 * For a judge, the badge counts the questions waiting on a judge instead.
 *
 * Staff who assist but do not manage, such as runners, see announcements as
 * toasts that fade, never the popup: they are mid-task (carrying a balloon,
 * fetching a printout) and nothing in an announcement changes what they
 * are solving. Renders the announcement popup, or nothing.
 */
export function ClarificationNotices({ contestId }: { contestId: number }) {
  const { t } = useTranslation();
  const { user } = useAuth();
  const { pathname } = useLocation();
  const navigate = useNavigate();
  const viewerId = user?.id ?? null;
  const isStaff = !!user?.permissions?.includes(CONTEST_MANAGE);
  const assistsOnly = !isStaff && !!user?.permissions?.includes(CONTEST_ASSIST);
  const onQaPage = isQaPage(pathname, contestId);
  const inBackground = useLastShownInBackground() && !isStaff;
  const query = useClarifications(
    contestId,
    viewerId !== null,
    inBackground
      ? BACKGROUND_POLL_MS
      : onQaPage
        ? QA_PAGE_POLL_MS
        : CONTEST_PAGE_POLL_MS,
    inBackground,
  );
  const clarifications = query.data;
  const record = useNoticeRecord(contestId, viewerId);
  const surfaced = useMemo(
    () =>
      clarifications && !isStaff
        ? surfaceNotices(noticesFor(clarifications, viewerId), record, onQaPage)
        : null,
    [clarifications, isStaff, viewerId, record, onQaPage],
  );

  useEffect(() => {
    if (!clarifications) return;
    if (isStaff) {
      publishUnseenCount(contestId, clarifications.filter(needsAnswer).length);
      return;
    }
    if (!surfaced) return;
    publishUnseenCount(contestId, surfaced.unseen.length);
    const others = assistsOnly
      ? [...surfaced.popup, ...surfaced.toast]
      : surfaced.toast;
    addToNoticeRecord(contestId, viewerId, {
      seen: surfaced.update.seen,
      told: [...(surfaced.update.told ?? []), ...others.map((n) => n.key)],
    });
    // A contestant's toast waits to be dismissed; an assistant's fades.
    const duration = assistsOnly ? undefined : Infinity;
    const openQa = {
      label: t('clarification.notice.open'),
      onClick: () => navigate(`/contests/${contestId}/qa`),
    };
    // A contestant back from a while away can have many at once: past a
    // couple they are one toast pointing at Q&A, not a stack to dismiss.
    if (others.length > TOAST_MAX) {
      toast(t('clarification.notice.many', { count: others.length }), {
        id: `clarification-notice:${contestId}:many`,
        duration,
        action: openQa,
      });
      return;
    }
    for (const notice of others) {
      toast(t(NOTICE_TITLE[notice.kind]), {
        id: `clarification-notice:${contestId}:${notice.key}`,
        description: notice.content,
        duration,
        action: openQa,
      });
    }
  }, [
    clarifications,
    surfaced,
    contestId,
    viewerId,
    isStaff,
    assistsOnly,
    navigate,
    t,
  ]);

  useEffect(() => () => publishUnseenCount(contestId, 0), [contestId]);

  if (!clarifications || !surfaced || assistsOnly) return null;
  const { popup } = surfaced;
  if (popup.length === 0) return null;
  const ids = new Set(popup.map((n) => n.clarificationId));
  const dismiss = () =>
    addToNoticeRecord(contestId, viewerId, { told: popup.map((n) => n.key) });
  return (
    <AnnouncementPopup
      contestId={contestId}
      announcements={clarifications.filter((c) => ids.has(c.id))}
      onDismiss={dismiss}
      onOpenQa={() => {
        dismiss();
        navigate(`/contests/${contestId}/qa`);
      }}
    />
  );
}

/**
 * New announcements, pinned ones first, then newest first, over whatever
 * page the contestant is on.
 * It stays until dismissed, so a contestant deep in the editor cannot miss
 * a correction to a problem.
 */
function AnnouncementPopup({
  contestId,
  announcements,
  onDismiss,
  onOpenQa,
}: {
  contestId: number;
  announcements: readonly Clarification[];
  onDismiss: () => void;
  onOpenQa: () => void;
}) {
  const { t } = useTranslation();
  const { byId } = useProblemChoices(contestId);
  const unprompted = useUnpromptedDialog();
  const sorted = [...announcements].sort((a, b) => byPin(a, b) || b.id - a.id);
  const newest = sorted.slice(0, POPUP_MAX);
  const older = sorted.length - newest.length;
  return (
    <Dialog open onOpenChange={(open) => !open && onDismiss()}>
      <DialogContent className="max-w-lg" {...unprompted}>
        <DialogHeader>
          <DialogTitle className="flex items-center gap-2">
            <Megaphone className="h-5 w-5 text-blue-600" />
            {t('clarification.popup.title', { count: sorted.length })}
          </DialogTitle>
          <DialogDescription>
            {t('clarification.popup.description')}
          </DialogDescription>
        </DialogHeader>
        <ul className="max-h-[50vh] divide-y overflow-y-auto rounded-md border">
          {newest.map((c) => (
            <li key={c.id}>
              <AnnouncementItem
                announcement={c}
                problem={
                  c.problem_id != null ? byId.get(c.problem_id) : undefined
                }
              />
            </li>
          ))}
          {older > 0 && (
            <li className="px-4 py-2 text-xs text-muted-foreground">
              {t('clarification.popup.more', { count: older })}
            </li>
          )}
        </ul>
        <DialogFooter className="gap-2 sm:gap-0">
          <Button variant="outline" onClick={onOpenQa}>
            {t('clarification.notice.open')}
          </Button>
          <Button onClick={onDismiss}>
            {t('clarification.popup.dismiss')}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
