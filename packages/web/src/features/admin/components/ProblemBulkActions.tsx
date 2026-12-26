import { useApiClient, useErrorMessage } from '@broccoli/web-sdk/api';
import { useAuth } from '@broccoli/web-sdk/auth';
import { useFormat, useTranslation } from '@broccoli/web-sdk/i18n';
import { useAnnounceChange } from '@broccoli/web-sdk/live';
import { CONTEST_MANAGE, PROBLEM_DELETE } from '@broccoli/web-sdk/permissions';
import {
  Button,
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
  useConfirmDialog,
} from '@broccoli/web-sdk/ui';
import { useMutation } from '@tanstack/react-query';
import { FolderPlus, Loader2, Trash2, Unlink } from 'lucide-react';
import { useState } from 'react';
import { toast } from 'sonner';

import { ContestPicker } from '@/components/RecordPickers';
import {
  type BulkOutcome,
  keptLine,
  keptRecords,
} from '@/features/admin/bulk-outcome';

/**
 * Says what a bulk action on problems did: how many it changed, and each
 * problem it kept with why.
 */
function useAnnounce(nameOf: (id: number) => string) {
  const { t } = useTranslation();
  const format = useFormat();
  return (
    outcome: BulkOutcome,
    done: string,
    reasonOf: (code: string) => string,
  ) => {
    if (outcome.done.length > 0) toast.success(done);
    if (outcome.refused.length > 0) {
      toast.warning(
        t('admin.bulk.kept', {
          count: outcome.refused.length,
          names: keptLine(
            keptRecords(outcome, nameOf, reasonOf),
            (k) => t('admin.bulk.keptItem', { name: k.name, reason: k.reason }),
            format.list,
            (count) => t('admin.bulk.keptMore', { count }),
          ),
        }),
      );
    }
  };
}

/**
 * The actions on problems picked in the problem library: add them to a
 * contest, or delete them.
 */
export function ProblemLibraryBulkActions({
  selected,
  nameOf,
  onDone,
}: {
  selected: ReadonlySet<number>;
  nameOf: (id: number) => string;
  /** Called after an action ran, with the problems it changed. */
  onDone: (changed: number[]) => void;
}) {
  const { user } = useAuth();
  const { t } = useTranslation();
  const apiClient = useApiClient();
  const announceChange = useAnnounceChange();
  const [confirm, confirmDialog] = useConfirmDialog();
  const [addOpen, setAddOpen] = useState(false);
  const announce = useAnnounce(nameOf);
  const ids = [...selected];
  const count = ids.length;

  const remove = () =>
    confirm({
      title: t('admin.bulk.deleteTitle', { count }),
      description: t('admin.bulk.deleteDesc'),
      confirmLabel: t('admin.bulk.deleteAction', { count }),
      destructive: true,
      failureMessage: t('toast.problem.deleteError'),
      onConfirm: async () => {
        // Refreshed however the request ended, a dropped one included: one
        // the server failed partway may have changed records before it stopped.
        const { data, error } = await apiClient
          .DELETE('/problems/bulk', { body: { problem_ids: ids } })
          .finally(() => announceChange('problem-list'));
        if (error) throw error;
        announce(
          data,
          t('admin.bulk.deleted', { count: data.done.length }),
          (code) =>
            code === 'CONFLICT'
              ? t('admin.bulk.reason.inContest')
              : code === 'NOT_FOUND'
                ? t('admin.bulk.reason.gone')
                : t('admin.bulk.reason.refused'),
        );
        onDone(data.done);
      },
    });

  return (
    <>
      {user?.permissions.includes(CONTEST_MANAGE) && (
        <Button
          variant="outline"
          className="h-8 gap-1"
          onClick={() => setAddOpen(true)}
        >
          <FolderPlus className="h-3.5 w-3.5" />
          {t('admin.bulk.addToContest')}
        </Button>
      )}
      {user?.permissions.includes(PROBLEM_DELETE) && (
        <Button
          variant="outline"
          className="h-8 gap-1 text-destructive hover:text-destructive"
          onClick={remove}
        >
          <Trash2 className="h-3.5 w-3.5" />
          {t('admin.delete')}
        </Button>
      )}
      <AddToContestDialog
        open={addOpen}
        onOpenChange={setAddOpen}
        problemIds={ids}
        onAdded={(outcome) => {
          announce(
            outcome,
            t('admin.bulk.added', { count: outcome.done.length }),
            (code) =>
              code === 'CONFLICT'
                ? t('admin.bulk.reason.alreadyInContest')
                : code === 'NOT_FOUND'
                  ? t('admin.bulk.reason.gone')
                  : t('admin.bulk.reason.refused'),
          );
          onDone(outcome.done);
        }}
      />
      {confirmDialog}
    </>
  );
}

function AddToContestDialog({
  open,
  onOpenChange,
  problemIds,
  onAdded,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  problemIds: number[];
  onAdded: (outcome: BulkOutcome) => void;
}) {
  const { t } = useTranslation();
  const errorMessage = useErrorMessage();
  const apiClient = useApiClient();
  const announceChange = useAnnounceChange();
  const [contestId, setContestId] = useState<number | null>(null);
  const add = useMutation({
    mutationFn: async (contest: number) => {
      const { data, error } = await apiClient.POST(
        '/contests/{id}/problems/bulk',
        {
          params: { path: { id: contest } },
          body: { problem_ids: problemIds },
        },
      );
      if (error) throw error;
      return data;
    },
    // Refreshed however the request ended: one the server failed partway may
    // have added problems before it stopped.
    onSettled: (_outcome, _error, contest) =>
      announceChange('contest-problems', { contest }),
    onSuccess: (outcome) => {
      onOpenChange(false);
      setContestId(null);
      onAdded(outcome);
    },
  });

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-w-md">
        <DialogHeader>
          <DialogTitle>
            {t('admin.bulk.addToContestTitle', { count: problemIds.length })}
          </DialogTitle>
          <DialogDescription>
            {t('admin.bulk.addToContestDesc')}
          </DialogDescription>
        </DialogHeader>
        <ContestPicker value={contestId} onChange={setContestId} />
        {add.isError && (
          <p role="alert" className="text-sm text-destructive">
            {errorMessage(add.error, t('admin.bulk.addFailed'))}
          </p>
        )}
        <DialogFooter>
          <Button variant="outline" onClick={() => onOpenChange(false)}>
            {t('common.cancel')}
          </Button>
          <Button
            disabled={contestId === null || add.isPending}
            onClick={() => contestId !== null && add.mutate(contestId)}
          >
            {add.isPending && <Loader2 className="mr-1 h-4 w-4 animate-spin" />}
            {t('admin.bulk.addAction', { count: problemIds.length })}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

/** The action on problems picked in a contest's list: take them out of it. */
export function ContestProblemsBulkActions({
  contestId,
  selected,
  onDone,
}: {
  contestId: number;
  selected: ReadonlySet<number>;
  onDone: (changed: number[]) => void;
}) {
  const { t } = useTranslation();
  const apiClient = useApiClient();
  const announceChange = useAnnounceChange();
  const [confirm, confirmDialog] = useConfirmDialog();
  const ids = [...selected];
  const count = ids.length;

  return (
    <>
      <Button
        variant="outline"
        className="h-8 gap-1 text-destructive hover:text-destructive"
        onClick={() =>
          confirm({
            title: t('admin.bulk.removeTitle', { count }),
            description: t('admin.bulk.removeDesc'),
            confirmLabel: t('admin.bulk.removeAction', { count }),
            destructive: true,
            failureMessage: t('toast.problem.removeError'),
            onConfirm: async () => {
              // Refreshed however the request ended, a dropped one included:
              // one the server failed partway may have changed records before
              // it stopped.
              const { data, error } = await apiClient
                .DELETE('/contests/{id}/problems/bulk', {
                  params: { path: { id: contestId } },
                  body: { problem_ids: ids },
                })
                .finally(() =>
                  announceChange('contest-problems', { contest: contestId }),
                );
              if (error) throw error;
              toast.success(t('admin.bulk.removed', { count: data.removed }));
              onDone(ids);
            },
          })
        }
      >
        <Unlink className="h-3.5 w-3.5" />
        {t('admin.removeFromContest')}
      </Button>
      {confirmDialog}
    </>
  );
}
