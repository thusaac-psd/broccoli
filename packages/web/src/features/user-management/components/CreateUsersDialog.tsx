import { useApiClient, useErrorMessage } from '@broccoli/web-sdk/api';
import type { CreatedUser } from '@broccoli/web-sdk/auth';
import { isAlreadyDone, useIdempotentRequest } from '@broccoli/web-sdk/hooks';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import {
  Button,
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
  Input,
  Label,
  Tabs,
  TabsContent,
  TabsList,
  TabsTrigger,
  Textarea,
} from '@broccoli/web-sdk/ui';
import { useQueryClient } from '@tanstack/react-query';
import { Download, Loader2 } from 'lucide-react';
import { useId, useState } from 'react';
import { toast } from 'sonner';

import { DisplayNameField } from '@/components/DisplayNameField';
import {
  bulkUsersProblem,
  importBatches,
  normalizeBulkUsers,
  type ParsedBulkUser,
  parseUserList,
} from '@/features/user-management/lib/bulk-users';
import { downloadUserCredentials } from '@/features/user-management/lib/user-credentials';
import { unsettledMessage } from '@/lib/idempotency-feedback';

/** The largest roster file or text the bulk import reads: 10,000 rows. */
const MAX_ROSTER_BYTES = 2_000_000;

export function CreateUsersDialog({
  onOpenChange,
}: {
  onOpenChange: (open: boolean) => void;
}) {
  const { t } = useTranslation();
  const errorMessage = useErrorMessage();
  const apiClient = useApiClient();
  const queryClient = useQueryClient();
  const sendIdempotent = useIdempotentRequest();
  const formId = useId();
  const [tab, setTab] = useState('single');
  const [username, setUsername] = useState('');
  const [displayName, setDisplayName] = useState('');
  const [password, setPassword] = useState('');
  const [jsonText, setJsonText] = useState('');
  const [preview, setPreview] = useState<ParsedBulkUser[] | null>(null);
  const [created, setCreated] = useState<CreatedUser[] | null>(null);
  // An earlier attempt created the users, but its response (with their
  // passwords) was lost and the server does not keep passwords to replay.
  const [alreadyCreated, setAlreadyCreated] = useState(false);
  const [busy, setBusy] = useState(false);
  // How many users of a bulk import the server has created so far.
  const [progress, setProgress] = useState<{
    done: number;
    total: number;
  } | null>(null);
  const [errorMsg, setErrorMsg] = useState('');

  function clearRequest() {
    setErrorMsg('');
    setPreview(null);
  }

  function showValidation(error: unknown) {
    setErrorMsg(t(bulkUsersProblem(error)));
  }

  function refreshUserLists() {
    queryClient.invalidateQueries({ queryKey: ['admin-users'] });
    // A new user can be added to any contest.
    queryClient.invalidateQueries({ queryKey: ['contest-participants'] });
  }

  /**
   * Sends a bulk import one batch per request, in order, each its own
   * idempotent operation. Null when every batch was created by an earlier
   * attempt whose answer was lost. A batch that fails stops the import: the
   * users created before it are shown with their credentials, and the
   * failure says how many of the import those are.
   */
  async function submitBatches(
    users: ParsedBulkUser[],
  ): Promise<CreatedUser[] | null> {
    const created: CreatedUser[] = [];
    let answered = false;
    setProgress({ done: 0, total: users.length });
    for (const batch of importBatches(users)) {
      const body = { users: batch };
      try {
        const { data, error } = await sendIdempotent(
          { path: '/users/bulk', body },
          (key) =>
            apiClient.POST('/users/bulk', {
              headers: { 'Idempotency-Key': key },
              body,
            }),
        );
        if (error && !isAlreadyDone(error)) throw error;
        if (data) {
          answered = true;
          created.push(...data);
        }
      } catch (error) {
        if (created.length === 0) throw error;
        refreshUserLists();
        setCreated(created);
        setErrorMsg(
          `${t('users.create.partial', {
            created: String(created.length),
            total: String(users.length),
          })} ${errorMessage(error, t('users.create.error'))}`,
        );
        return created;
      }
      setProgress({ done: created.length, total: users.length });
    }
    return answered ? created : null;
  }

  async function submit(users: ParsedBulkUser[]) {
    if (busy || created || alreadyCreated) return;
    setBusy(true);
    setErrorMsg('');
    try {
      let result: CreatedUser[] | null;
      if (tab === 'single') {
        const body = users[0];
        const { data, error } = await sendIdempotent(
          { path: '/users', body },
          (key) =>
            apiClient.POST('/users', {
              headers: { 'Idempotency-Key': key },
              body,
            }),
        );
        if (error && !isAlreadyDone(error)) throw error;
        result = data ? [data] : null;
      } else {
        result = await submitBatches(users);
      }
      refreshUserLists();
      if (!result) {
        setAlreadyCreated(true);
        toast.success(t('users.create.alreadyCreatedTitle'));
        return;
      }
      setCreated(result);
      toast.success(
        t('users.create.success', { count: String(result.length) }),
      );
    } catch (error) {
      // An unknown outcome keeps the form as it is: if the users are not in
      // the refetched list, it can be sent again (as a new operation).
      setErrorMsg(
        unsettledMessage(error, t, {
          refetch: refreshUserLists,
          outcomeUnknownKey: 'users.create.outcomeUnknown',
        }) ?? errorMessage(error, t('users.create.error')),
      );
    } finally {
      setBusy(false);
      setProgress(null);
    }
  }

  async function readFile(event: React.ChangeEvent<HTMLInputElement>) {
    const file = event.target.files?.[0];
    event.target.value = '';
    if (!file) return;
    clearRequest();
    if (file.size > MAX_ROSTER_BYTES) {
      setErrorMsg(t('users.create.fileTooLarge'));
      return;
    }
    try {
      setJsonText(await file.text());
    } catch {
      setErrorMsg(t('users.create.error'));
    }
  }

  return (
    <Dialog
      open
      onOpenChange={(open) => {
        if (!busy) onOpenChange(open);
      }}
    >
      <DialogContent className="max-w-xl max-h-[90vh] overflow-y-auto">
        <DialogHeader>
          <DialogTitle>{t('users.create.title')}</DialogTitle>
          <DialogDescription>
            {t(
              created
                ? 'users.create.credentialsHint'
                : 'users.create.description',
            )}
          </DialogDescription>
        </DialogHeader>
        {alreadyCreated ? (
          <div className="space-y-4">
            <div role="status" className="space-y-2">
              <p className="font-medium">
                {t('users.create.alreadyCreatedTitle')}
              </p>
              <p className="text-sm text-muted-foreground">
                {t('users.create.alreadyCreatedDesc')}
              </p>
            </div>
            <DialogFooter>
              <Button onClick={() => onOpenChange(false)}>
                {t('users.create.done')}
              </Button>
            </DialogFooter>
          </div>
        ) : created ? (
          <div className="space-y-4">
            <p role="status">
              {t('users.create.success', { count: String(created.length) })}
            </p>
            <div className="max-h-64 overflow-auto rounded-md border">
              <table className="w-full text-sm">
                <thead>
                  <tr className="border-b bg-muted/40">
                    <th className="p-2 text-start">{t('auth.username')}</th>
                    <th className="p-2 text-start">{t('auth.displayName')}</th>
                    <th className="p-2 text-start">
                      {t('admin.field.password')}
                    </th>
                  </tr>
                </thead>
                <tbody>
                  {created.map((user) => (
                    <tr key={user.id} className="border-b last:border-0">
                      <td className="p-2">{user.username}</td>
                      <td className="p-2">{user.display_name}</td>
                      <td className="p-2 font-mono select-all">
                        {user.password}
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
            <DialogFooter>
              <Button
                variant="outline"
                onClick={() => downloadUserCredentials(created)}
              >
                <Download className="h-4 w-4 mr-2" />
                {t('users.create.download')}
              </Button>
              <Button onClick={() => onOpenChange(false)}>
                {t('users.create.done')}
              </Button>
            </DialogFooter>
          </div>
        ) : (
          <Tabs
            value={tab}
            onValueChange={(value) => {
              if (!busy) {
                setTab(value);
                clearRequest();
              }
            }}
          >
            <TabsList className="grid w-full grid-cols-2">
              <TabsTrigger value="single" disabled={busy}>
                {t('users.create.single')}
              </TabsTrigger>
              <TabsTrigger value="bulk" disabled={busy}>
                {t('users.create.bulk')}
              </TabsTrigger>
            </TabsList>
            <TabsContent value="single">
              <form
                className="space-y-4"
                onSubmit={(event) => {
                  event.preventDefault();
                  try {
                    void submit(
                      normalizeBulkUsers([
                        {
                          username,
                          display_name: displayName,
                          password: password || undefined,
                        },
                      ]),
                    );
                  } catch (error) {
                    showValidation(error);
                  }
                }}
              >
                <div className="space-y-2">
                  <Label htmlFor={`${formId}-username`}>
                    {t('auth.username')}
                  </Label>
                  <Input
                    id={`${formId}-username`}
                    required
                    maxLength={32}
                    pattern="[A-Za-z0-9_]+"
                    autoComplete="off"
                    value={username}
                    disabled={busy}
                    onChange={(e) => {
                      setUsername(e.target.value);
                      clearRequest();
                    }}
                  />
                </div>
                <DisplayNameField
                  id={`${formId}-display-name`}
                  value={displayName}
                  disabled={busy}
                  onChange={(e) => {
                    setDisplayName(e.target.value);
                    clearRequest();
                  }}
                />
                <div className="space-y-2">
                  <Label htmlFor={`${formId}-password`}>
                    {t('users.users.passwordOptional')}
                  </Label>
                  <Input
                    id={`${formId}-password`}
                    type="password"
                    autoComplete="new-password"
                    maxLength={128}
                    value={password}
                    disabled={busy}
                    onChange={(e) => {
                      setPassword(e.target.value);
                      clearRequest();
                    }}
                  />
                  <p className="text-xs text-muted-foreground">
                    {t('users.create.passwordHint')}
                  </p>
                </div>
                <DialogFooter>
                  <Button
                    variant="outline"
                    type="button"
                    disabled={busy}
                    onClick={() => onOpenChange(false)}
                  >
                    {t('users.common.cancel')}
                  </Button>
                  <Button type="submit" disabled={busy}>
                    {busy && <Loader2 className="mr-2 h-4 w-4 animate-spin" />}
                    {t('users.create.single')}
                  </Button>
                </DialogFooter>
              </form>
            </TabsContent>
            <TabsContent value="bulk" className="space-y-3">
              <Label htmlFor={`${formId}-file`}>
                {t('users.create.fileLabel')}
              </Label>
              <Input
                id={`${formId}-file`}
                type="file"
                accept=".csv,.json,text/csv,application/json"
                disabled={busy}
                onChange={readFile}
              />
              <Label htmlFor={`${formId}-json`}>
                {t('users.create.bulkHint')}
              </Label>
              <Textarea
                id={`${formId}-json`}
                value={jsonText}
                rows={6}
                maxLength={MAX_ROSTER_BYTES}
                disabled={busy}
                placeholder={t('users.create.bulkPlaceholder')}
                onChange={(e) => {
                  setJsonText(e.target.value);
                  clearRequest();
                }}
              />
              <Button
                variant="outline"
                disabled={busy || !jsonText.trim()}
                onClick={() => {
                  clearRequest();
                  try {
                    setPreview(parseUserList(jsonText));
                  } catch (error) {
                    showValidation(error);
                  }
                }}
              >
                {t('admin.bulkParticipantsPreview')}
              </Button>
              {preview && (
                <div className="space-y-3 rounded-md border p-3">
                  <p>
                    {t('users.create.preview', {
                      count: String(preview.length),
                    })}
                  </p>
                  <div className="max-h-48 overflow-auto text-sm">
                    {preview.map((entry) => (
                      <div
                        key={entry.username}
                        className="flex justify-between gap-4 py-1"
                      >
                        <span>
                          {entry.display_name}{' '}
                          <span className="text-muted-foreground">
                            ({entry.username})
                          </span>
                        </span>
                        <span className="text-muted-foreground">
                          {t(
                            entry.password
                              ? 'users.create.suppliedPassword'
                              : 'admin.bulkParticipantsAutoPassword',
                          )}
                        </span>
                      </div>
                    ))}
                  </div>
                  <Button disabled={busy} onClick={() => void submit(preview)}>
                    {busy && <Loader2 className="mr-2 h-4 w-4 animate-spin" />}
                    {progress
                      ? t('users.create.progress', {
                          done: String(progress.done),
                          total: String(progress.total),
                        })
                      : t('users.create.confirm')}
                  </Button>
                </div>
              )}
            </TabsContent>
          </Tabs>
        )}
        {errorMsg && (
          <p role="alert" className="text-sm text-destructive">
            {errorMsg}
          </p>
        )}
      </DialogContent>
    </Dialog>
  );
}
