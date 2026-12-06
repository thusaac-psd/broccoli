import type { ContestSummary } from '@broccoli/web-sdk/contest';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { useQueryClient } from '@tanstack/react-query';
import { Flame, List, Pencil, Settings, Trash2, Users } from 'lucide-react';
import { type ReactNode, useState } from 'react';

import { ResourceConfigDialog } from '@/components/config';
import {
  ContestFormDialog,
  ContestProblemsDialog,
  useDeleteContestConfirm,
} from '@/features/admin/components/AdminContestsTab';
import {
  ManageParticipantsDialog,
  type ParticipantsTab,
} from '@/features/admin/components/ManageParticipantsDialog';
import { invalidateReadiness } from '@/features/admin/hooks/use-readiness';
import { PrewarmDialog } from '@/features/contest/components/PrewarmDialog';
import type { MessageKey } from '@/lib/i18n/catalog';

/** Everything an organizer can do to a contest, in the order it is offered. */
export type ContestActionId =
  | 'problems'
  | 'participants'
  | 'settings'
  | 'warm'
  | 'details'
  | 'delete';

export interface ContestAction {
  id: ContestActionId;
  label: string;
  icon: React.ComponentType<{ className?: string }>;
  destructive: boolean;
  run: () => void;
}

const ACTIONS: {
  id: ContestActionId;
  label: MessageKey;
  icon: ContestAction['icon'];
}[] = [
  { id: 'problems', label: 'admin.contestProblems', icon: List },
  { id: 'participants', label: 'admin.bulkParticipantsAction', icon: Users },
  { id: 'settings', label: 'sidebar.contestSettings', icon: Settings },
  { id: 'warm', label: 'admin.warmCaches', icon: Flame },
  { id: 'details', label: 'admin.editDetails', icon: Pencil },
  { id: 'delete', label: 'admin.delete', icon: Trash2 },
];

type Open = {
  id: Exclude<ContestActionId, 'delete'>;
  contest: ContestSummary;
} | null;

/**
 * The one list of contest actions. The contest's own admin card and its row
 * on the contests list both render it, so what an organizer can do never
 * depends on the page they came from; the dialogs live here, outside any
 * menu, so closing a menu does not close the dialog it opened.
 */
export function useContestActions({
  onDeleted,
}: {
  onDeleted?: () => void;
} = {}): {
  actionsFor: (contest: ContestSummary) => ContestAction[];
  /** Opens an action; `tab` picks the participants dialog's tab. */
  open: (
    id: ContestActionId,
    contest: ContestSummary,
    tab?: ParticipantsTab,
  ) => void;
  close: () => void;
  dialogs: ReactNode;
} {
  const { t } = useTranslation();
  const queryClient = useQueryClient();
  const [confirmDelete, deleteDialog] = useDeleteContestConfirm();
  const [opened, setOpened] = useState<Open>(null);
  // A dialog keeps its contest while it animates closed.
  const [last, setLast] = useState<Open>(null);
  const [participantsTab, setParticipantsTab] =
    useState<ParticipantsTab>('enrolled');

  const open = (
    id: ContestActionId,
    contest: ContestSummary,
    tab: ParticipantsTab = 'enrolled',
  ) => {
    setParticipantsTab(tab);
    if (id === 'delete') {
      confirmDelete(contest, onDeleted);
      return;
    }
    setOpened({ id, contest });
    setLast({ id, contest });
  };
  const close = () => setOpened(null);
  const isOpen = (id: ContestActionId) => opened?.id === id;
  const onOpenChange = (next: boolean) => {
    if (!next) close();
  };

  const shown = opened ?? last;
  const contest = shown?.contest;

  return {
    actionsFor: (c) =>
      ACTIONS.map((a) => ({
        id: a.id,
        label: t(a.label),
        icon: a.icon,
        destructive: a.id === 'delete',
        run: () => open(a.id, c),
      })),
    open,
    close,
    dialogs: (
      <>
        {contest && shown.id === 'details' && (
          <ContestFormDialog
            contest={contest}
            open={isOpen('details')}
            onOpenChange={onOpenChange}
          />
        )}
        {contest && shown.id === 'problems' && (
          <ContestProblemsDialog
            contest={contest}
            open={isOpen('problems')}
            onOpenChange={onOpenChange}
          />
        )}
        {contest && shown.id === 'participants' && (
          <ManageParticipantsDialog
            contest={contest}
            open={isOpen('participants')}
            onOpenChange={onOpenChange}
            initialTab={participantsTab}
          />
        )}
        {contest && shown.id === 'warm' && (
          <PrewarmDialog
            contestId={contest.id}
            open={isOpen('warm')}
            onOpenChange={onOpenChange}
          />
        )}
        {contest && shown.id === 'settings' && (
          <ResourceConfigDialog
            scope={{ scope: 'contest', contestId: contest.id }}
            resourceLabel={contest.title}
            open={isOpen('settings')}
            onOpenChange={(next) => {
              if (!next) {
                close();
                invalidateReadiness(queryClient);
              }
            }}
          />
        )}
        {deleteDialog}
      </>
    ),
  };
}
