import {
  API_LIMITS,
  type ApiSchemas,
  serverNow,
  useApiClient,
  useErrorMessage,
} from '@broccoli/web-sdk/api';
import type { ContestSummary } from '@broccoli/web-sdk/contest';
import {
  isAlreadyDone,
  useAsyncSubmit,
  useIdempotentRequest,
} from '@broccoli/web-sdk/hooks';
import { pluginName, useFormat, useTranslation } from '@broccoli/web-sdk/i18n';
import {
  Button,
  DateTimePicker,
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
  Input,
  Label,
} from '@broccoli/web-sdk/ui';
import { useQueryClient } from '@tanstack/react-query';
import { useState } from 'react';
import { useNavigate } from 'react-router';
import { toast } from 'sonner';

import { invalidateContestLists } from '@/features/admin/components/AdminContestsTab';
import { nextSameWeekday } from '@/features/contest/utils/copy-contest';
import { toastUnsettled } from '@/lib/idempotency-feedback';

type Copied = ApiSchemas['CopyContestResponse'];

/**
 * Copies a contest to another time, then opens the copy. When some plugin's
 * settings need a hand first, it says which before it does.
 */
export function CopyContestDialog({
  contest,
  open,
  onOpenChange,
}: {
  contest: ContestSummary;
  open: boolean;
  onOpenChange: (open: boolean) => void;
}) {
  const { t } = useTranslation();
  const { submitting, submit } = useAsyncSubmit();
  const [copied, setCopied] = useState<Copied | null>(null);
  return (
    <Dialog
      open={open}
      onOpenChange={(next) => !submitting && onOpenChange(next)}
    >
      <DialogContent className="sm:max-w-lg">
        <DialogHeader>
          <DialogTitle>
            {copied
              ? t('admin.copyContest.done')
              : t('admin.copyContest.title', { title: contest.title })}
          </DialogTitle>
          <DialogDescription>
            {copied
              ? t('admin.copyContest.doneDescription', {
                  title: copied.contest.title,
                })
              : t('admin.copyContest.description')}
          </DialogDescription>
        </DialogHeader>
        {copied ? (
          <LeftToSet copied={copied} onClose={() => onOpenChange(false)} />
        ) : (
          <CopyForm
            contest={contest}
            submitting={submitting}
            submit={submit}
            onCopied={setCopied}
            onClose={() => onOpenChange(false)}
          />
        )}
      </DialogContent>
    </Dialog>
  );
}

function CopyForm({
  contest,
  submitting,
  submit,
  onCopied,
  onClose,
}: {
  contest: ContestSummary;
  onCopied: (copied: Copied) => void;
  onClose: () => void;
} & Pick<ReturnType<typeof useAsyncSubmit>, 'submitting' | 'submit'>) {
  const { t } = useTranslation();
  const format = useFormat();
  const errorMessage = useErrorMessage();
  const queryClient = useQueryClient();
  const apiClient = useApiClient();
  const sendIdempotent = useIdempotentRequest();
  const navigate = useNavigate();
  const [title, setTitle] = useState(() =>
    t('admin.copyContest.defaultTitle', { title: contest.title }),
  );
  const [start, setStart] = useState<Date | undefined>(() =>
    nextSameWeekday(new Date(contest.start_time), serverNow()),
  );
  const length =
    new Date(contest.end_time).getTime() -
    new Date(contest.start_time).getTime();

  async function copy(start_time: string) {
    const body = { title, start_time };
    const { data, error } = await sendIdempotent(
      { contest: contest.id, ...body },
      (key) =>
        apiClient.POST('/contests/{id}/copy', {
          params: { path: { id: contest.id } },
          headers: { 'Idempotency-Key': key },
          body,
        }),
    );
    const refetch = () => invalidateContestLists(queryClient);
    if (toastUnsettled(error, t, { refetch })) throw error;
    if (error && !isAlreadyDone(error)) {
      toast.error(errorMessage(error, t('admin.copyContest.failed')));
      throw error;
    }
    refetch();
    if (data && data.secrets_unset.length + data.settings_left_out.length > 0) {
      onCopied(data);
      return;
    }
    toast.success(t('admin.copyContest.done'));
    onClose();
    if (data) navigate(`/contests/${data.contest.id}`);
  }

  return (
    <form
      className="space-y-4"
      onSubmit={(e) => {
        e.preventDefault();
        if (start) void submit(() => copy(start.toISOString()));
      }}
    >
      <fieldset disabled={submitting} className="space-y-4">
        <div className="space-y-2">
          <Label htmlFor="copy-contest-title">{t('admin.field.title')}</Label>
          <Input
            id="copy-contest-title"
            value={title}
            onChange={(e) => setTitle(e.target.value)}
            required
            maxLength={API_LIMITS.titleMaxChars}
          />
        </div>
        <div className="space-y-2">
          <Label htmlFor="copy-contest-start">
            {t('admin.field.startTime')}
          </Label>
          <DateTimePicker
            id="copy-contest-start"
            value={start}
            onChange={setStart}
            placeholder={t('admin.field.startTime')}
          />
          {start && (
            <p className="text-xs text-muted-foreground">
              {t('admin.copyContest.ends', {
                time: format.dateTime(new Date(start.getTime() + length)),
              })}
            </p>
          )}
        </div>
      </fieldset>
      <DialogFooter>
        <Button type="submit" disabled={submitting || !start || !title.trim()}>
          {submitting ? t('admin.copyContest.copying') : t('admin.copyContest')}
        </Button>
      </DialogFooter>
    </form>
  );
}

/** What the copy still needs, and the way to its settings. */
function LeftToSet({
  copied,
  onClose,
}: {
  copied: Copied;
  onClose: () => void;
}) {
  const { t, lookup } = useTranslation();
  const format = useFormat();
  const navigate = useNavigate();
  const names = (ids: string[]) =>
    format.list(ids.map((id) => pluginName(lookup, id)));
  const go = (query: string) => {
    onClose();
    navigate(`/contests/${copied.contest.id}${query}`);
  };
  return (
    <>
      <ul className="space-y-3 text-sm">
        {copied.secrets_unset.length > 0 && (
          <li>
            {t('admin.copyContest.secretsUnset', {
              plugins: names(copied.secrets_unset),
            })}
          </li>
        )}
        {copied.settings_left_out.length > 0 && (
          <li>
            {t('admin.copyContest.leftOut', {
              plugins: names(copied.settings_left_out),
            })}
          </li>
        )}
      </ul>
      <DialogFooter>
        <Button variant="outline" onClick={() => go('')}>
          {t('admin.copyContest.open')}
        </Button>
        <Button onClick={() => go('?manage=settings')}>
          {t('admin.copyContest.openSettings')}
        </Button>
      </DialogFooter>
    </>
  );
}
