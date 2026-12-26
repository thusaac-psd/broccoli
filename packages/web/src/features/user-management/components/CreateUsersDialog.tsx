import {
  API_LIMITS,
  useApiClient,
  useErrorMessage,
} from '@broccoli/web-sdk/api';
import type { CreatedUser } from '@broccoli/web-sdk/auth';
import { isAlreadyDone, useIdempotentRequest } from '@broccoli/web-sdk/hooks';
import { useFormat, useTranslation } from '@broccoli/web-sdk/i18n';
import { useAnnounceChange } from '@broccoli/web-sdk/live';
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
  TABLE_HEAD_CELL,
  TABLE_HEAD_ROW,
  Tabs,
  TabsContent,
  TabsList,
  TabsPanels,
  TabsTrigger,
  Textarea,
  useConfirmDialog,
} from '@broccoli/web-sdk/ui';
import { Download, Loader2, RotateCcw } from 'lucide-react';
import { useId, useState } from 'react';
import { toast } from 'sonner';

import { DisplayNameField } from '@/components/DisplayNameField';
import { PasswordsLeaveGuard } from '@/features/user-management/components/PasswordsLeaveGuard';
import {
  createdUsers,
  type ImportBatch,
  importSucceeded,
  planImport,
  sendImport,
  unsettledBatches,
} from '@/features/user-management/lib/bulk-import';
import {
  bulkUsersProblem,
  normalizeBulkUsers,
  type ParsedBulkUser,
  readUserList,
} from '@/features/user-management/lib/bulk-users';
import { downloadUserCredentials } from '@/features/user-management/lib/user-credentials';
import { unsettledMessage } from '@/lib/idempotency-feedback';
import { readUtf8File } from '@/lib/utf8';

/** The largest roster file or text the bulk import reads: 10,000 rows. */
const MAX_ROSTER_BYTES = 2_000_000;

export function CreateUsersDialog({
  onOpenChange,
}: {
  onOpenChange: (open: boolean) => void;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  const errorMessage = useErrorMessage();
  const apiClient = useApiClient();
  const announceChange = useAnnounceChange();
  const sendIdempotent = useIdempotentRequest();
  const formId = useId();
  const [confirm, confirmDialog] = useConfirmDialog();
  // Whether the shown credentials were downloaded: passwords are shown only
  // here, so closing before then asks first.
  const [downloaded, setDownloaded] = useState(false);
  const [tab, setTab] = useState('single');
  const [username, setUsername] = useState('');
  const [displayName, setDisplayName] = useState('');
  const [password, setPassword] = useState('');
  const [jsonText, setJsonText] = useState('');
  const [preview, setPreview] = useState<ParsedBulkUser[] | null>(null);
  // The roster's columns the import does not read: a contest's, such as a
  // room or a seat, in the one sheet a venue keeps.
  const [ignoredColumns, setIgnoredColumns] = useState<string[]>([]);
  // The user the single form created.
  const [created, setCreated] = useState<CreatedUser[] | null>(null);
  // The batches of a bulk import once any of them may have created users.
  const [batches, setBatches] = useState<ImportBatch[] | null>(null);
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

  // The credentials on screen: the single user's, or every user the bulk
  // import created so far.
  const credentials = created ?? (batches ? createdUsers(batches) : null);
  const unsaved = !!credentials?.length && !downloaded;
  function close() {
    if (busy) return;
    if (!unsaved) {
      onOpenChange(false);
      return;
    }
    confirm({
      title: t('users.create.closeUnsavedTitle'),
      description: t('users.create.closeUnsavedDesc'),
      confirmLabel: t('users.create.closeUnsaved'),
      destructive: true,
      onConfirm: () => onOpenChange(false),
    });
  }
  const succeeded =
    created !== null || (batches !== null && importSucceeded(batches));

  function clearRequest() {
    setErrorMsg('');
    setPreview(null);
    setIgnoredColumns([]);
  }

  function showValidation(error: unknown) {
    setErrorMsg(t(bulkUsersProblem(error)));
  }

  function refreshUserLists() {
    void announceChange('users');
  }

  /** Sends one batch of a bulk import; a failed send throws its error. */
  async function sendBatch(users: ParsedBulkUser[]): Promise<CreatedUser[]> {
    const body = { users };
    const { data, error } = await sendIdempotent(
      { path: '/users/bulk', body },
      (key) =>
        apiClient.POST('/users/bulk', {
          headers: { 'Idempotency-Key': key },
          body,
        }),
    );
    if (!data) throw error;
    return data;
  }

  /**
   * Sends the batches of a bulk import not yet created (see `sendImport`).
   * Success is reported only when every batch created its users; otherwise
   * the users created so far are shown with their credentials, and the
   * batches left over are listed, to be retried exactly as they were sent.
   * A first import whose first batch is refused keeps the form, to be fixed.
   */
  async function runImport(planned: ImportBatch[]) {
    if (busy) return;
    setBusy(true);
    setErrorMsg('');
    const total = planned.reduce((sum, batch) => sum + batch.users.length, 0);
    const done = (now: ImportBatch[]) =>
      now.reduce(
        (sum, batch) =>
          sum +
          (batch.state.kind === 'created' ||
          batch.state.kind === 'createdEarlier'
            ? batch.users.length
            : 0),
        0,
      );
    setProgress({ done: done(planned), total });
    try {
      const result = await sendImport(planned, sendBatch, (now) =>
        setProgress({ done: done(now), total }),
      );
      refreshUserLists();
      const refusedFirst = result.find(
        (batch) => batch.state.kind !== 'notSent',
      );
      if (batches === null && refusedFirst?.state.kind === 'refused') {
        setErrorMsg(
          errorMessage(refusedFirst.state.error, t('users.create.error')),
        );
        return;
      }
      setBatches(result);
      if (importSucceeded(result)) {
        toast.success(t('users.create.success', { count: String(total) }));
      }
    } finally {
      setBusy(false);
      setProgress(null);
    }
  }

  async function submit(users: ParsedBulkUser[]) {
    if (busy || created || alreadyCreated) return;
    setBusy(true);
    setErrorMsg('');
    try {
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
      refreshUserLists();
      if (!data) {
        setAlreadyCreated(true);
        toast.success(t('users.create.alreadyCreatedTitle'));
        return;
      }
      setCreated([data]);
      toast.success(t('users.create.success', { count: '1' }));
    } catch (error) {
      // An unknown outcome keeps the form as it is: if the user is not in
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
      const text = await readUtf8File(file);
      if (text === null) setErrorMsg(t('users.create.notUtf8'));
      else setJsonText(text);
    } catch {
      setErrorMsg(t('users.create.error'));
    }
  }

  return (
    <Dialog
      open
      onOpenChange={(open) => {
        if (open) onOpenChange(true);
        else close();
      }}
    >
      <DialogContent className="max-w-xl max-h-[90vh] overflow-y-auto">
        <DialogHeader>
          <DialogTitle>{t('users.create.title')}</DialogTitle>
          <DialogDescription>
            {t(
              credentials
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
        ) : credentials ? (
          <div className="space-y-4">
            {succeeded ? (
              <p role="status">
                {t('users.create.success', {
                  count: String(credentials.length),
                })}
              </p>
            ) : (
              <p role="alert" className="text-sm text-destructive">
                {t('users.create.partial', {
                  created: String(credentials.length),
                  total: String(
                    (batches ?? []).reduce(
                      (sum, batch) => sum + batch.users.length,
                      0,
                    ),
                  ),
                })}
              </p>
            )}
            {credentials.length > 0 && (
              <div className="max-h-64 overflow-auto rounded-md border">
                <table className="w-full text-sm">
                  <thead>
                    <tr className={TABLE_HEAD_ROW}>
                      <th className={TABLE_HEAD_CELL}>{t('auth.username')}</th>
                      <th className={TABLE_HEAD_CELL}>
                        {t('auth.displayName')}
                      </th>
                      <th className={TABLE_HEAD_CELL}>
                        {t('admin.field.password')}
                      </th>
                    </tr>
                  </thead>
                  <tbody>
                    {credentials.map((user) => (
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
            )}
            {batches && !succeeded && <LeftoverBatches batches={batches} />}
            <DialogFooter>
              {batches && unsettledBatches(batches).length > 0 && (
                <Button
                  variant="outline"
                  disabled={busy}
                  onClick={() => void runImport(batches)}
                >
                  {busy ? (
                    <Loader2 className="mr-2 h-4 w-4 animate-spin" />
                  ) : (
                    <RotateCcw className="mr-2 h-4 w-4" />
                  )}
                  {progress
                    ? t('users.create.progress', {
                        done: String(progress.done),
                        total: String(progress.total),
                      })
                    : t('users.create.retry')}
                </Button>
              )}
              {credentials.length > 0 && (
                <Button
                  variant="outline"
                  disabled={busy}
                  onClick={() => {
                    downloadUserCredentials(credentials);
                    setDownloaded(true);
                  }}
                >
                  <Download className="h-4 w-4 mr-2" />
                  {t('users.create.download')}
                </Button>
              )}
              <Button disabled={busy} onClick={close}>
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
            {/* Both forms stay laid out, so the dialog is as tall as the
                taller one and switching never resizes it. */}
            <TabsPanels>
              <TabsContent value="single" forceMount>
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
                      maxLength={API_LIMITS.usernameMaxChars}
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
                      maxLength={API_LIMITS.passwordMaxBytes}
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
                      {busy && (
                        <Loader2 className="mr-2 h-4 w-4 animate-spin" />
                      )}
                      {t('users.create.single')}
                    </Button>
                  </DialogFooter>
                </form>
              </TabsContent>
              <TabsContent value="bulk" forceMount className="space-y-3">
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
                      const roster = readUserList(jsonText);
                      setPreview(roster.users);
                      setIgnoredColumns(roster.ignoredColumns);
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
                    {ignoredColumns.length > 0 && (
                      <p className="text-sm text-muted-foreground">
                        {t('users.create.ignoredColumns', {
                          columns: format.list(ignoredColumns),
                        })}
                      </p>
                    )}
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
                    <Button
                      disabled={busy}
                      onClick={() => void runImport(planImport(preview))}
                    >
                      {busy && (
                        <Loader2 className="mr-2 h-4 w-4 animate-spin" />
                      )}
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
            </TabsPanels>
          </Tabs>
        )}
        {errorMsg && (
          <p role="alert" className="text-sm text-destructive">
            {errorMsg}
          </p>
        )}
      </DialogContent>
      {confirmDialog}
      <PasswordsLeaveGuard
        hold={busy ? 'running' : unsaved ? 'unsaved' : null}
      />
    </Dialog>
  );
}

/**
 * The batches of a bulk import that did not hand back their users'
 * credentials, each by its users' place in the roster and what became of it,
 * so the organizer knows exactly which users to retry or to reset.
 */
function LeftoverBatches({ batches }: { batches: ImportBatch[] }) {
  const { t } = useTranslation();
  const errorMessage = useErrorMessage();
  const leftover = batches.filter((batch) => batch.state.kind !== 'created');
  const describe = (state: ImportBatch['state']): string => {
    switch (state.kind) {
      case 'created':
        return '';
      case 'createdEarlier':
        return t('users.create.batchCreatedEarlier');
      case 'refused':
        return t('users.create.batchRefused', {
          reason: errorMessage(state.error, t('users.create.error')),
        });
      case 'unknown':
        return t('users.create.batchUnknown');
      case 'notSent':
        return t('users.create.batchNotSent');
    }
  };
  return (
    <div className="space-y-2">
      <ul className="space-y-1 rounded-md border p-3 text-sm">
        {leftover.map((batch) => (
          <li key={batch.start}>
            <span className="font-medium">
              {t('users.create.batchRows', {
                from: String(batch.start + 1),
                to: String(batch.start + batch.users.length),
                first: batch.users[0].username,
                last: batch.users[batch.users.length - 1].username,
              })}
            </span>{' '}
            {describe(batch.state)}
          </li>
        ))}
      </ul>
      {/* Only a batch whose answer was lost can have been created behind a
          retry's "username already taken". */}
      {leftover.some((batch) => batch.state.kind === 'unknown') && (
        <p className="text-sm text-muted-foreground">
          {t('users.create.retryHint')}
        </p>
      )}
    </div>
  );
}
