import {
  API_LIMITS,
  errorKind,
  TranslatedError,
  useApiClient,
} from '@broccoli/web-sdk/api';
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
  Switch,
  Textarea,
} from '@broccoli/web-sdk/ui';
import { ImageOff, MessageCircleQuestion, Paperclip } from 'lucide-react';
import { useEffect, useState } from 'react';
import { Link } from 'react-router';
import { toast } from 'sonner';

import { clientIssues } from '../client-issue-store';
import { contestOfPage, type Step } from '../client-issues';
import { capturePage, toBase64 } from '../page-screenshot';
import { StepList } from './StepList';

type Shot =
  | { state: 'taking'; progress: number }
  | { state: 'taken'; blob: Blob; url: string }
  | { state: 'failed' };

/** How long the dialog takes to open (its zoom and fade). */
const OPEN_ANIMATION_MS = 200;

/** Resolves once the dialog has been drawn and finished opening. */
function afterOpening() {
  return new Promise<void>((resolve) =>
    requestAnimationFrame(() => setTimeout(resolve, OPEN_ANIMATION_MS)),
  );
}

/**
 * The picture of the page and the steps that led to it, taken as the
 * dialog opens, before the user does anything in it. The picture leaves
 * the dialog out, and is taken a little at a time so the dialog stays
 * usable meanwhile; closing the dialog stops it.
 */
function useAttachments(open: boolean) {
  const [shot, setShot] = useState<Shot>({ state: 'taking', progress: 0 });
  const [steps, setSteps] = useState<Step[]>([]);
  useEffect(() => {
    if (!open) return;
    setSteps(clientIssues.steps(performance.now()));
    setShot({ state: 'taking', progress: 0 });
    let url: string | undefined;
    const abort = new AbortController();
    const { signal } = abort;
    afterOpening()
      .then(() =>
        capturePage({
          signal,
          onProgress: (progress) => {
            if (!signal.aborted) setShot({ state: 'taking', progress });
          },
        }),
      )
      .then(
        (blob) => {
          if (signal.aborted) return;
          if (!blob) {
            setShot({ state: 'failed' });
            return;
          }
          url = URL.createObjectURL(blob);
          setShot({ state: 'taken', blob, url });
        },
        () => {
          if (!signal.aborted) setShot({ state: 'failed' });
        },
      );
    return () => {
      abort.abort();
      if (url) URL.revokeObjectURL(url);
    };
  }, [open]);
  return { shot, steps };
}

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
  const { shot, steps } = useAttachments(open);
  const [attachShot, setAttachShot] = useState(true);

  async function send() {
    const report = clientIssues.report(message.trim(), pathname, steps);
    const screenshot =
      attachShot && shot.state === 'taken' ? await toBase64(shot.blob) : null;
    const { error } = await apiClient.POST('/telemetry/issues', {
      body: {
        kind: report.kind,
        summary: report.summary,
        contest_id: contestId ?? null,
        detail: { ...report.detail, steps: report.detail.steps ?? [] },
        screenshot,
      },
    });
    if (error) {
      throw errorKind(error) === 'rateLimited'
        ? new TranslatedError(t('report.tooMany'))
        : error;
    }
    toast.success(t('report.sent'));
    setMessage('');
    setAttachShot(true);
  }

  return (
    <Dialog open={dialog.open} onOpenChange={dialog.onOpenChange}>
      <DialogContent className="sm:max-w-lg">
        <form
          onSubmit={(e) => {
            e.preventDefault();
            if (message.trim()) void dialog.submit(send, t('report.failed'));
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
              maxLength={API_LIMITS.reportMessageMaxChars}
              rows={4}
              autoFocus
              placeholder={t('report.message.placeholder')}
              onChange={(e) => setMessage(e.target.value)}
            />
          </fieldset>
          <div className="space-y-2">
            <div className="flex items-center justify-between gap-3">
              <Label htmlFor="report-screenshot" className="text-sm">
                {t('report.screenshot.label')}
              </Label>
              <Switch
                id="report-screenshot"
                checked={attachShot && shot.state === 'taken'}
                disabled={shot.state !== 'taken' || dialog.submitting}
                onCheckedChange={setAttachShot}
              />
            </div>
            {shot.state === 'taking' && (
              <div className="flex aspect-video max-h-40 w-full flex-col items-center justify-center gap-2 rounded-md border bg-muted px-8 text-xs text-muted-foreground">
                <span id="report-screenshot-taking">
                  {t('report.screenshot.taking')}
                </span>
                <div
                  role="progressbar"
                  aria-labelledby="report-screenshot-taking"
                  aria-valuemin={0}
                  aria-valuemax={100}
                  aria-valuenow={Math.round(shot.progress * 100)}
                  className="h-1 w-full max-w-48 overflow-hidden rounded-full bg-background"
                >
                  <div
                    className="h-full rounded-full bg-primary transition-[width] duration-150"
                    style={{ width: `${shot.progress * 100}%` }}
                  />
                </div>
              </div>
            )}
            {shot.state === 'taken' && attachShot && (
              <img
                src={shot.url}
                alt={t('report.screenshot.alt')}
                className="max-h-40 w-full rounded-md border object-contain object-top"
              />
            )}
            {shot.state === 'failed' && (
              <p className="flex items-center gap-2 text-xs text-muted-foreground">
                <ImageOff className="h-3.5 w-3.5 shrink-0" aria-hidden />
                {t('report.screenshot.failed')}
              </p>
            )}
          </div>
          <details className="group text-xs text-muted-foreground">
            <summary className="flex cursor-pointer list-none items-start gap-2 [&::-webkit-details-marker]:hidden">
              <Paperclip className="mt-0.5 h-3.5 w-3.5 shrink-0" aria-hidden />
              <span>
                {t('report.attached', { count: steps.length })}{' '}
                {steps.length > 0 && (
                  <span className="text-primary underline-offset-2 group-open:hidden hover:underline">
                    {t('report.steps.show')}
                  </span>
                )}
              </span>
            </summary>
            {steps.length > 0 && (
              <StepList
                steps={steps}
                className="mt-2 max-h-40 overflow-auto rounded-md bg-muted px-3 py-2 text-foreground"
              />
            )}
          </details>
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
