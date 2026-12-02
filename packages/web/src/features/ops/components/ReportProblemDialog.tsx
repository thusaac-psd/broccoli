import { errorKind, useApiClient } from '@broccoli/web-sdk/api';
import { useAsyncDialog } from '@broccoli/web-sdk/hooks';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import {
  Button,
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
  Label,
  Textarea,
} from '@broccoli/web-sdk/ui';
import { MessageCircleQuestion, Paperclip } from 'lucide-react';
import { useState } from 'react';
import { Link } from 'react-router';
import { toast } from 'sonner';

import { clientIssues } from '../client-issue-store';
import { contestOfPage } from '../client-issues';

const MESSAGE_MAX = 500;

/**
 * A contestant tells the platform staff about a technical problem (a page
 * that will not load, a submission that fails to send) without raising a
 * hand and waiting. It reaches the operations view with what the browser
 * ran into attached. Questions about a problem's statement belong in the
 * contest's Q&A, which it points to.
 */
export function ReportProblemDialog({
  open,
  onOpenChange,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
}) {
  const { t } = useTranslation();
  const apiClient = useApiClient();
  const dialog = useAsyncDialog({ open, onOpenChange });
  const [message, setMessage] = useState('');
  const pathname =
    typeof window === 'undefined' ? '/' : window.location.pathname;
  const contestId = contestOfPage(pathname);
  const recentCount = open
    ? clientIssues.recentEvents(performance.now()).length
    : 0;

  async function send() {
    const report = clientIssues.report(
      message.trim(),
      pathname,
      performance.now(),
    );
    const { error } = await apiClient.POST('/telemetry/issues', {
      body: {
        kind: report.kind,
        summary: report.summary,
        contest_id: contestId ?? null,
        detail: { ...report.detail, recent: report.detail.recent ?? [] },
      },
    });
    if (error) {
      toast.error(
        errorKind(error) === 'rateLimited'
          ? t('report.tooMany')
          : t('report.failed'),
      );
      throw error;
    }
    toast.success(t('report.sent'));
    setMessage('');
  }

  return (
    <Dialog open={dialog.open} onOpenChange={dialog.onOpenChange}>
      <DialogContent className="sm:max-w-lg">
        <form
          onSubmit={(e) => {
            e.preventDefault();
            if (message.trim()) void dialog.submit(send);
          }}
          className="space-y-4"
        >
          <DialogHeader>
            <DialogTitle>{t('report.title')}</DialogTitle>
            <DialogDescription>{t('report.description')}</DialogDescription>
          </DialogHeader>
          <fieldset disabled={dialog.submitting} className="space-y-2">
            <Label htmlFor="report-message">{t('report.message.label')}</Label>
            <Textarea
              id="report-message"
              value={message}
              maxLength={MESSAGE_MAX}
              rows={4}
              autoFocus
              placeholder={t('report.message.placeholder')}
              onChange={(e) => setMessage(e.target.value)}
            />
          </fieldset>
          <p className="flex items-start gap-2 text-xs text-muted-foreground">
            <Paperclip className="mt-0.5 h-3.5 w-3.5 shrink-0" aria-hidden />
            {t('report.attached', { count: recentCount })}
          </p>
          {contestId !== undefined && (
            <div className="flex flex-wrap items-center gap-x-2 gap-y-1 rounded-md bg-muted px-3 py-2 text-xs text-muted-foreground">
              <MessageCircleQuestion className="h-3.5 w-3.5" aria-hidden />
              <span>{t('report.qaHint')}</span>
              <Link
                to={`/contests/${contestId}/qa`}
                className="font-medium text-primary underline-offset-2 hover:underline"
                onClick={() => dialog.onOpenChange(false)}
              >
                {t('report.qaLink')}
              </Link>
            </div>
          )}
          <DialogFooter>
            <Button
              type="submit"
              disabled={!message.trim() || dialog.submitting}
            >
              {t('report.send')}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}
