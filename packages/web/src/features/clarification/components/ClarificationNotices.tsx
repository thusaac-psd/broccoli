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
import { useEffect, useState } from 'react';
import { useLocation, useNavigate } from 'react-router';
import { toast } from 'sonner';

import {
  CONTEST_PAGE_POLL_MS,
  QA_PAGE_POLL_MS,
  useClarifications,
} from '../hooks/use-clarifications';
import { useProblemChoices } from '../hooks/use-problem-choices';
import {
  loadNoticeRecord,
  publishUnseenCount,
  saveNoticeRecord,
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
 * announcement pops up and stays until they dismiss it, since it can change
 * what they are solving; a message, an answer to their question or an
 * answer published to everyone is toasted. The Q&A badge counts what the
 * Q&A page has not shown them yet.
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
  const query = useClarifications(
    contestId,
    viewerId !== null,
    onQaPage ? QA_PAGE_POLL_MS : CONTEST_PAGE_POLL_MS,
  );
  const clarifications = query.data;
  const [popup, setPopup] = useState<number[]>([]);

  useEffect(() => {
    if (!clarifications) return;
    if (isStaff) {
      publishUnseenCount(contestId, clarifications.filter(needsAnswer).length);
      return;
    }
    const {
      unseen,
      toast: fresh,
      record,
    } = surfaceNotices(
      noticesFor(clarifications, viewerId),
      loadNoticeRecord(contestId, viewerId),
      onQaPage,
    );
    saveNoticeRecord(contestId, viewerId, record);
    publishUnseenCount(contestId, unseen.length);
    const popsUp = (n: ClarificationNotice) =>
      n.kind === 'announcement' && !assistsOnly;
    const announced = fresh.filter(popsUp).map((n) => n.clarificationId);
    if (announced.length > 0) {
      setPopup((open) => [...new Set([...open, ...announced])]);
    }
    const others = fresh.filter((n) => !popsUp(n));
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
    contestId,
    viewerId,
    isStaff,
    assistsOnly,
    onQaPage,
    navigate,
    t,
  ]);

  useEffect(() => () => publishUnseenCount(contestId, 0), [contestId]);

  if (!clarifications) return null;
  const shown = clarifications.filter((c) => popup.includes(c.id));
  if (shown.length === 0) return null;
  return (
    <AnnouncementPopup
      contestId={contestId}
      announcements={shown}
      onDismiss={() => setPopup([])}
      onOpenQa={() => {
        setPopup([]);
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
  const sorted = [...announcements].sort((a, b) => byPin(a, b) || b.id - a.id);
  const newest = sorted.slice(0, POPUP_MAX);
  const older = sorted.length - newest.length;
  return (
    <Dialog open onOpenChange={(open) => !open && onDismiss()}>
      <DialogContent className="max-w-lg">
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
