import { useAuth } from '@broccoli/web-sdk/auth';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { useEffect } from 'react';
import { useLocation, useNavigate } from 'react-router';
import { toast } from 'sonner';

import {
  CONTEST_PAGE_POLL_MS,
  QA_PAGE_POLL_MS,
  useClarifications,
} from '../hooks/use-clarifications';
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

/** Whether `pathname` is contest `contestId`'s Q&A page. */
function isQaPage(pathname: string, contestId: number): boolean {
  return new RegExp(`^/contests/${contestId}/qa/?$`, 'i').test(pathname);
}

const NOTICE_TITLE = {
  announcement: 'clarification.notice.announcement',
  directMessage: 'clarification.notice.directMessage',
  reply: 'clarification.notice.reply',
} as const satisfies Record<ClarificationNotice['kind'], string>;

/**
 * The one poll of contest `contestId`'s clarifications, mounted by the
 * contest layout so it runs on every page of the contest. What is new and
 * addressed to the viewer (an announcement, a message to them, an answer to
 * their question) is toasted once, and the Q&A badge counts what the Q&A
 * page has not shown them yet. Renders nothing.
 */
export function ClarificationNotices({ contestId }: { contestId: number }) {
  const { t } = useTranslation();
  const { user } = useAuth();
  const { pathname } = useLocation();
  const navigate = useNavigate();
  const viewerId = user?.id ?? null;
  const onQaPage = isQaPage(pathname, contestId);
  const query = useClarifications(
    contestId,
    viewerId !== null,
    onQaPage ? QA_PAGE_POLL_MS : CONTEST_PAGE_POLL_MS,
  );
  const clarifications = query.data;

  useEffect(() => {
    if (!clarifications) return;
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
    for (const notice of fresh) {
      toast(t(NOTICE_TITLE[notice.kind]), {
        id: `clarification-notice:${contestId}:${notice.key}`,
        description: notice.content,
        duration: Infinity,
        action: {
          label: t('clarification.notice.open'),
          onClick: () => navigate(`/contests/${contestId}/qa`),
        },
      });
    }
  }, [clarifications, contestId, viewerId, onQaPage, navigate, t]);

  useEffect(() => () => publishUnseenCount(contestId, 0), [contestId]);

  return null;
}
