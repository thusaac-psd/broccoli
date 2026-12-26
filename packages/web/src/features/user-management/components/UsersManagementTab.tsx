import { useApiClient } from '@broccoli/web-sdk/api';
import { useAuth } from '@broccoli/web-sdk/auth';
import { useSelection } from '@broccoli/web-sdk/hooks';
import { useIdentifierLabel, useTranslation } from '@broccoli/web-sdk/i18n';
import { useAnnounceChange } from '@broccoli/web-sdk/live';
import {
  Badge,
  Button,
  DataTable,
  type DataTableColumn,
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
  FilterDropdown,
  Timestamp,
  useConfirmDialog,
} from '@broccoli/web-sdk/ui';
import { useQuery, useQueryClient } from '@tanstack/react-query';
import {
  MoreHorizontal,
  Pencil,
  Shield,
  ShieldCheck,
  Trash2,
  UserPlus,
} from 'lucide-react';
import { useMemo, useState } from 'react';
import { useSearchParams } from 'react-router';
import { toast } from 'sonner';

import { fetchUsersTable } from '@/features/user-management/api/fetch-users-table';
import { CreateUsersDialog } from '@/features/user-management/components/CreateUsersDialog';
import { EditUserDialog } from '@/features/user-management/components/EditUserDialog';
import { ManageUserRolesDialog } from '@/features/user-management/components/ManageUserRolesDialog';
import { RegistrationSwitch } from '@/features/user-management/components/RegistrationSwitch';
import { UserBulkActions } from '@/features/user-management/components/UserBulkActions';
import type { ManagedUserRow } from '@/features/user-management/types';
import { useTableSearchParams } from '@/hooks/use-table-search-params';

function useUserColumns({
  ownId,
  onEdit,
  onManageRoles,
  onDelete,
}: {
  /** The signed-in admin, who is not offered to delete their own account. */
  ownId: number | undefined;
  onEdit: (user: ManagedUserRow) => void;
  onManageRoles: (user: ManagedUserRow) => void;
  onDelete: (user: ManagedUserRow) => void;
}): DataTableColumn<ManagedUserRow>[] {
  const { t } = useTranslation();
  const label = useIdentifierLabel();

  return useMemo(
    () => [
      {
        accessorKey: 'id',
        header: '#',
        size: 72,
        sortKey: 'id',
      },
      {
        accessorKey: 'username',
        header: t('users.users.username'),
        sortKey: 'username',
        cell: ({ row }) => (
          <span className="flex flex-wrap items-center gap-2">
            <span className="font-medium text-foreground">
              {row.original.username}
            </span>
            {!row.original.has_password && (
              <Badge variant="secondary">{t('users.users.noPassword')}</Badge>
            )}
          </span>
        ),
      },
      {
        accessorKey: 'display_name',
        header: t('auth.displayName'),
        sortKey: 'display_name',
        cell: ({ row }) => (
          <span
            className="block max-w-40 truncate sm:max-w-72"
            title={row.original.display_name ?? undefined}
          >
            {row.original.display_name}
          </span>
        ),
      },
      {
        accessorKey: 'roles',
        header: t('users.users.roles'),
        cell: ({ row }) => {
          const roles = row.original.roles;
          if (roles.length === 0) {
            return (
              <span className="text-xs text-muted-foreground">
                {t('users.users.noRoles')}
              </span>
            );
          }

          return (
            <div className="flex flex-wrap gap-1">
              {roles.slice(0, 3).map((role) => (
                <Badge key={role} variant="outline">
                  {label('role', role)}
                </Badge>
              ))}
              {roles.length > 3 && (
                <Badge variant="secondary">+{roles.length - 3}</Badge>
              )}
            </div>
          );
        },
      },
      {
        accessorKey: 'created_at',
        header: t('admin.field.createdAt'),
        sortKey: 'created_at',
        cell: ({ row }) => <Timestamp value={row.original.created_at} />,
      },
      {
        id: 'actions',
        pinEnd: true,
        header: '',
        size: 80,
        cell: ({ row }) => (
          <div className="flex justify-end">
            <DropdownMenu>
              <DropdownMenuTrigger asChild>
                <Button
                  aria-label={t('admin.actions')}
                  variant="ghost"
                  size="icon"
                  className="h-7 w-7"
                >
                  <MoreHorizontal className="h-4 w-4" />
                </Button>
              </DropdownMenuTrigger>
              <DropdownMenuContent align="end">
                <DropdownMenuItem onClick={() => onManageRoles(row.original)}>
                  <ShieldCheck className="h-4 w-4" />
                  {t('users.users.manageRoles')}
                </DropdownMenuItem>
                <DropdownMenuItem onClick={() => onEdit(row.original)}>
                  <Pencil className="h-4 w-4" />
                  {t('users.users.editUser')}
                </DropdownMenuItem>
                {row.original.id !== ownId && (
                  <>
                    <DropdownMenuSeparator />
                    <DropdownMenuItem
                      className="text-destructive focus:text-destructive"
                      onClick={() => onDelete(row.original)}
                    >
                      <Trash2 className="h-4 w-4" />
                      {t('admin.delete')}
                    </DropdownMenuItem>
                  </>
                )}
              </DropdownMenuContent>
            </DropdownMenu>
          </div>
        ),
      },
    ],
    [label, onDelete, onEdit, onManageRoles, ownId, t],
  );
}

const NO_ROLES: string[] = [];
const ANY_ROLE = '';

export function UsersManagementTab() {
  const { t } = useTranslation();
  const label = useIdentifierLabel();
  const { user: viewer } = useAuth();
  const apiClient = useApiClient();
  const queryClient = useQueryClient();
  const announceChange = useAnnounceChange();
  const [confirm, confirmDialog] = useConfirmDialog();
  const table = useTableSearchParams({
    defaultSortBy: 'created_at',
    defaultSortOrder: 'desc',
  });

  const [createDialogOpen, setCreateDialogOpen] = useState(false);
  const [editingUser, setEditingUser] = useState<ManagedUserRow>();
  const [editDialogOpen, setEditDialogOpen] = useState(false);
  const [roleUser, setRoleUser] = useState<ManagedUserRow>();
  const [rolesDialogOpen, setRolesDialogOpen] = useState(false);

  function handleEditUser(user: ManagedUserRow) {
    setEditingUser(user);
    setEditDialogOpen(true);
  }

  function handleManageRoles(user: ManagedUserRow) {
    setRoleUser(user);
    setRolesDialogOpen(true);
  }

  function handleDeleteUser(user: ManagedUserRow) {
    confirm({
      title: t('users.users.deleteUserConfirm', { username: user.username }),
      confirmLabel: t('admin.delete'),
      destructive: true,
      failureMessage: t('users.users.deleteUserError'),
      onConfirm: async () => {
        const { error } = await apiClient.DELETE('/users/{id}', {
          params: { path: { id: user.id } },
        });
        if (error) throw error;
        toast.success(t('users.users.deleteUserSuccess'));
        void announceChange('users');
      },
    });
  }

  const [searchParams, setSearchParams] = useSearchParams();
  const role = searchParams.get('role') ?? ANY_ROLE;
  const setRole = (next: string) => {
    const params = new URLSearchParams(searchParams);
    params.delete('page');
    if (next === ANY_ROLE) params.delete('role');
    else params.set('role', next);
    setSearchParams(params, { replace: true });
  };
  const rolesQuery = useQuery({
    queryKey: ['admin-role-options'],
    staleTime: 60_000,
    queryFn: async () => {
      const { data, error } = await apiClient.GET('/roles');
      if (error) throw error;
      return data;
    },
  });
  const roles = rolesQuery.isSuccess ? rolesQuery.data : NO_ROLES;
  const usersQueryKey = ['admin-users', role] as const;
  const [selected, setSelected] = useSelection<number>([
    role,
    searchParams.get('query'),
  ]);
  const nameOf = (id: number) => {
    for (const [, page] of queryClient.getQueriesData<{
      data: ManagedUserRow[];
    }>({ queryKey: usersQueryKey })) {
      const found = page?.data.find((u) => u.id === id);
      if (found) return found.username;
    }
    return `#${id}`;
  };

  const columns = useUserColumns({
    ownId: viewer?.id,
    onEdit: handleEditUser,
    onManageRoles: handleManageRoles,
    onDelete: handleDeleteUser,
  });

  return (
    <div className="space-y-4">
      <RegistrationSwitch />
      <DataTable
        columns={columns}
        queryKey={usersQueryKey}
        fetchFn={(api, params) =>
          fetchUsersTable(api, { ...params, role: role || undefined })
        }
        searchable
        toolbar={
          <>
            <FilterDropdown
              icon={<Shield className="h-4 w-4" />}
              value={role}
              options={[
                { value: ANY_ROLE, label: t('users.filter.anyRole') },
                ...roles.map((r) => ({ value: r, label: label('role', r) })),
              ]}
              onChange={setRole}
            />
          </>
        }
        filtersActive={role !== ANY_ROLE}
        onClearFilters={() => setRole(ANY_ROLE)}
        actions={
          <Button size="sm" onClick={() => setCreateDialogOpen(true)}>
            <UserPlus className="h-4 w-4" />
            {t('users.create.title')}
          </Button>
        }
        selection={{
          getRowId: (row) => row.id,
          selected,
          onSelectedChange: (next) => setSelected(next as Set<number>),
          // An admin never acts on their own account in bulk.
          isSelectable: (row) => row.id !== viewer?.id,
        }}
        rowLabel={(row) => row.username}
        bulkActions={
          <UserBulkActions
            selected={selected}
            roles={roles}
            nameOf={nameOf}
            onDone={(ids) =>
              setSelected((prev) => {
                const next = new Set(prev);
                for (const id of ids) next.delete(id);
                return next;
              })
            }
          />
        }
        searchPlaceholder={t('users.users.searchPlaceholder')}
        defaultPerPage={20}
        defaultSortBy="created_at"
        defaultSortOrder="desc"
        emptyMessage={t('users.users.empty')}
        state={table.state}
        onPageChange={table.setPage}
        onSearchChange={table.setSearch}
        onSortChange={table.setSort}
      />

      {createDialogOpen && (
        <CreateUsersDialog onOpenChange={setCreateDialogOpen} />
      )}

      <EditUserDialog
        user={editingUser}
        open={editDialogOpen}
        onOpenChange={setEditDialogOpen}
      />

      <ManageUserRolesDialog
        user={roleUser}
        open={rolesDialogOpen}
        onOpenChange={setRolesDialogOpen}
      />
      {confirmDialog}
    </div>
  );
}
