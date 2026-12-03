import { useApiClient } from '@broccoli/web-sdk/api';
import {
  useFormat,
  useIdentifierLabel,
  useTranslation,
} from '@broccoli/web-sdk/i18n';
import {
  Button,
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
  useConfirmDialog,
} from '@broccoli/web-sdk/ui';
import { useQueryClient } from '@tanstack/react-query';
import { ChevronDown, ShieldMinus, ShieldPlus, Trash2 } from 'lucide-react';
import { toast } from 'sonner';

import {
  type BulkOutcome,
  keptLine,
  keptRecords,
} from '@/features/admin/bulk-outcome';

/**
 * The actions on users picked in the user list: give them a role, take one
 * from them, or delete them.
 */
export function UserBulkActions({
  selected,
  roles,
  nameOf,
  onDone,
}: {
  selected: ReadonlySet<number>;
  /** The roles there are to give or take. */
  roles: readonly string[];
  nameOf: (id: number) => string;
  onDone: (changed: number[]) => void;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  const label = useIdentifierLabel();
  const apiClient = useApiClient();
  const queryClient = useQueryClient();
  const [confirm, confirmDialog] = useConfirmDialog();
  const ids = [...selected];
  const count = ids.length;

  // Giving a role is refused when the role grants what you don't hold;
  // anything else, when the user holds it.
  const reasonOf = (code: string, action?: 'add' | 'remove') =>
    code === 'NOT_FOUND'
      ? t('admin.bulk.reason.gone')
      : code === 'CONFLICT'
        ? t('users.bulk.reason.conflict')
        : code === 'PERMISSION_DENIED'
          ? action === 'add'
            ? t('users.bulk.reason.roleAboveYou')
            : t('users.bulk.reason.aboveYou')
          : t('admin.bulk.reason.refused');

  const announce = (
    outcome: BulkOutcome,
    done: string,
    action?: 'add' | 'remove',
  ) => {
    if (outcome.done.length > 0) toast.success(done);
    if (outcome.refused.length > 0) {
      toast.warning(
        t('admin.bulk.kept', {
          count: outcome.refused.length,
          names: keptLine(
            keptRecords(outcome, nameOf, (code) => reasonOf(code, action)),
            (k) => t('admin.bulk.keptItem', { name: k.name, reason: k.reason }),
            format.list,
            (count) => t('admin.bulk.keptMore', { count }),
          ),
        }),
      );
    }
  };

  const changeRole = (role: string, action: 'add' | 'remove') => {
    const name = label('role', role);
    confirm({
      title:
        action === 'add'
          ? t('users.bulk.addRoleTitle', { count, role: name })
          : t('users.bulk.removeRoleTitle', { count, role: name }),
      description: t('users.bulk.roleDesc'),
      confirmLabel:
        action === 'add'
          ? t('users.bulk.addRoleAction', { role: name })
          : t('users.bulk.removeRoleAction', { role: name }),
      failureMessage: t('users.bulk.roleError'),
      onConfirm: async () => {
        // Refreshed however the request ended, a dropped one included: one
        // the server failed partway may have changed records before it stopped.
        const { data, error } = await apiClient
          .POST('/users/bulk/roles', {
            body: { user_ids: ids, role, action },
          })
          .finally(() =>
            queryClient.invalidateQueries({ queryKey: ['admin-users'] }),
          );
        if (error) throw error;
        announce(
          data,
          action === 'add'
            ? t('users.bulk.roleAdded', { count: data.done.length, role: name })
            : t('users.bulk.roleRemoved', {
                count: data.done.length,
                role: name,
              }),
          action,
        );
        onDone(data.done);
      },
    });
  };

  const remove = () =>
    confirm({
      title: t('users.bulk.deleteTitle', { count }),
      description: t('users.bulk.deleteDesc'),
      confirmLabel: t('users.bulk.deleteAction', { count }),
      destructive: true,
      failureMessage: t('users.users.deleteUserError'),
      onConfirm: async () => {
        // Refreshed however the request ended, a dropped one included: one
        // the server failed partway may have changed records before it stopped.
        const { data, error } = await apiClient
          .DELETE('/users/bulk', { body: { user_ids: ids } })
          .finally(() =>
            queryClient.invalidateQueries({ queryKey: ['admin-users'] }),
          );
        if (error) throw error;
        announce(data, t('users.bulk.deleted', { count: data.done.length }));
        onDone(data.done);
      },
    });

  const roleMenu = (action: 'add' | 'remove') => (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <Button
          variant="outline"
          className="h-8 gap-1"
          disabled={roles.length === 0}
        >
          {action === 'add' ? (
            <ShieldPlus className="h-3.5 w-3.5" />
          ) : (
            <ShieldMinus className="h-3.5 w-3.5" />
          )}
          {action === 'add'
            ? t('users.bulk.addRole')
            : t('users.bulk.removeRole')}
          <ChevronDown className="h-3.5 w-3.5 text-muted-foreground" />
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end">
        {roles.map((role) => (
          <DropdownMenuItem key={role} onClick={() => changeRole(role, action)}>
            {label('role', role)}
          </DropdownMenuItem>
        ))}
      </DropdownMenuContent>
    </DropdownMenu>
  );

  return (
    <>
      {roleMenu('add')}
      {roleMenu('remove')}
      <Button
        variant="outline"
        className="h-8 gap-1 text-destructive hover:text-destructive"
        onClick={remove}
      >
        <Trash2 className="h-3.5 w-3.5" />
        {t('admin.delete')}
      </Button>
      {confirmDialog}
    </>
  );
}
