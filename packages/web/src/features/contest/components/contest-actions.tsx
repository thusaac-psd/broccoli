import { useAuth } from '@broccoli/web-sdk/auth';
import type { ContestSummary } from '@broccoli/web-sdk/contest';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { CONTEST_CREATE, CONTEST_DELETE } from '@broccoli/web-sdk/permissions';
import { Copy, Flame, List, Settings, Trash2, Users } from 'lucide-react';
import { type ReactNode, useState } from 'react';

import { ResourceConfigDialog } from '@/components/config';
import {
  ContestDetailsPanel,
  ContestProblemsDialog,
  useDeleteContestConfirm,
} from '@/features/admin/components/AdminContestsTab';
import {
  ManageParticipantsDialog,
  type ParticipantsTab,
} from '@/features/admin/components/ManageParticipantsDialog';
import { CopyContestDialog } from '@/features/contest/components/CopyContestDialog';
import { PrewarmDialog } from '@/features/contest/components/PrewarmDialog';
import type { MessageKey } from '@/lib/i18n/catalog';

/** Everything an organizer can do to a contest, in the order it is offered. */
export type ContestActionId =
  | 'problems'
  | 'participants'
  | 'settings'
  | 'warm'
  | 'copy'
  | 'delete';

export interface ContestAction {
  id: ContestActionId;
  label: string;
  icon: React.ComponentType<{ className?: string }>;
  destructive: boolean;
  run: () => void;
}

export const CONTEST_ACTIONS: {
  id: ContestActionId;
  label: MessageKey;
  icon: ContestAction['icon'];
}[] = [
  { id: 'problems', label: 'admin.contestProblems', icon: List },
  { id: 'participants', label: 'admin.bulkParticipantsAction', icon: Users },
  { id: 'settings', label: 'sidebar.contestSettings', icon: Settings },
  { id: 'warm', label: 'admin.warmCaches', icon: Flame },
  { id: 'copy', label: 'admin.copyContest', icon: Copy },
  { id: 'delete', label: 'admin.delete', icon: Trash2 },
];

/** What an action needs beyond `contest:manage`, which every one does. */
const ACTION_PERMISSION: Partial<Record<ContestActionId, string>> = {
  copy: CONTEST_CREATE,
  delete: CONTEST_DELETE,
};

/** Where in its dialog an action opens. */
export interface ContestActionAt {
  /** The participants dialog's tab. */
  tab?: ParticipantsTab;
  /** The plugin namespace the settings show first. */
  settings?: { pluginId: string; namespace: string };
}

type Open = {
  id: Exclude<ContestActionId, 'delete'>;
  contest: ContestSummary;
  at: ContestActionAt;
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
  open: (
    id: ContestActionId,
    contest: ContestSummary,
    at?: ContestActionAt,
  ) => void;
  close: () => void;
  dialogs: ReactNode;
} {
  const { t } = useTranslation();
  const { user } = useAuth();
  const [confirmDelete, deleteDialog] = useDeleteContestConfirm();
  const [opened, setOpened] = useState<Open>(null);
  // A dialog keeps its contest while it animates closed.
  const [last, setLast] = useState<Open>(null);
  // Each copy starts from a fresh form.
  const [copies, setCopies] = useState(0);

  const open = (
    id: ContestActionId,
    contest: ContestSummary,
    at: ContestActionAt = {},
  ) => {
    if (id === 'delete') {
      confirmDelete(contest, onDeleted);
      return;
    }
    if (id === 'copy') setCopies((n) => n + 1);
    setOpened({ id, contest, at });
    setLast({ id, contest, at });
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
      CONTEST_ACTIONS.filter((a) => {
        const needs = ACTION_PERMISSION[a.id];
        return !needs || user?.permissions.includes(needs);
      }).map((a) => ({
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
            initialTab={shown.at.tab ?? 'enrolled'}
          />
        )}
        {contest && shown.id === 'warm' && (
          <PrewarmDialog
            contestId={contest.id}
            open={isOpen('warm')}
            onOpenChange={onOpenChange}
          />
        )}
        {contest && shown.id === 'copy' && (
          <CopyContestDialog
            key={copies}
            contest={contest}
            open={isOpen('copy')}
            onOpenChange={onOpenChange}
          />
        )}
        {contest && shown.id === 'settings' && (
          <ResourceConfigDialog
            scope={{ scope: 'contest', contestId: contest.id }}
            resourceLabel={contest.title}
            title={t('sidebar.contestSettings')}
            focus={shown.at.settings}
            contestType={contest.contest_type}
            leading={{
              label: t('admin.contestDetails'),
              content: <ContestDetailsPanel contest={contest} />,
            }}
            open={isOpen('settings')}
            onOpenChange={(next) => {
              if (!next) close();
            }}
          />
        )}
        {deleteDialog}
      </>
    ),
  };
}
