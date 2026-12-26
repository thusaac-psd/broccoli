import { useQueryState } from '@broccoli/web-sdk/hooks';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Button, Input, QueryErrorState } from '@broccoli/web-sdk/ui';
import { Check, Mail, Search } from 'lucide-react';
import { useMemo, useState } from 'react';

import { ComposeMessageDialog } from '@/features/clarification/components/ComposeMessageDialog';
import { AccountName } from '@/features/clarification/components/desk/AccountName';
import {
  useContestParticipants,
  usePlaceText,
} from '@/features/clarification/hooks/use-participants';

interface Recipient {
  user_id: number;
  username: string;
  display_name?: string | null;
  room?: string | null;
  seat?: string | null;
}

export function SendDirectMessageDialog({
  contestId,
  onSubmit,
}: {
  contestId: number;
  onSubmit: (content: string, recipientId: number) => Promise<unknown>;
}) {
  const { t } = useTranslation();
  const [recipient, setRecipient] = useState<Recipient | null>(null);

  return (
    <ComposeMessageDialog
      trigger={
        <Button variant="outline" size="sm">
          <Mail className="mr-1.5 h-3.5 w-3.5" />
          {t('clarification.dm.trigger')}
        </Button>
      }
      title={t('clarification.dm.title')}
      placeholder={t('clarification.dm.placeholder')}
      hint={t('clarification.dm.hint')}
      submitLabel={t('clarification.send')}
      ready={recipient !== null}
      onSubmit={(content) => onSubmit(content, recipient!.user_id)}
      onSent={() => setRecipient(null)}
    >
      <RecipientPicker
        contestId={contestId}
        recipient={recipient}
        onChange={setRecipient}
      />
    </ComposeMessageDialog>
  );
}

function RecipientPicker({
  contestId,
  recipient,
  onChange,
}: {
  contestId: number;
  recipient: Recipient | null;
  onChange: (recipient: Recipient | null) => void;
}) {
  const { t } = useTranslation();
  const [search, setSearch] = useState('');
  const placeText = usePlaceText();

  const participantsQuery = useContestParticipants(contestId);
  const participantsState = useQueryState(participantsQuery);

  const filtered = useMemo(() => {
    const term = search.trim().toLowerCase();
    return (participantsQuery.data ?? []).filter(
      (p) =>
        !p.is_deleted &&
        (!term ||
          [p.username, p.display_name, p.room, p.seat].some((text) =>
            text?.toLowerCase().includes(term),
          )),
    );
  }, [participantsQuery.data, search]);

  return (
    <div className="space-y-2">
      <span className="text-sm font-medium">
        {t('clarification.dm.recipient')}
      </span>
      {recipient ? (
        <div className="flex items-center gap-2 p-2 border rounded-md bg-muted/50">
          <Check className="h-4 w-4 text-green-600" />
          <AccountName
            username={recipient.username}
            displayName={recipient.display_name}
          />
          <span className="shrink-0 text-xs text-muted-foreground">
            {placeText(recipient)}
          </span>
          <Button
            variant="ghost"
            size="sm"
            className="ml-auto h-6 text-xs"
            onClick={() => onChange(null)}
          >
            {t('clarification.dm.change')}
          </Button>
        </div>
      ) : (
        <>
          <div className="relative">
            <Search
              className="pointer-events-none absolute top-2.5 h-4 w-4 text-muted-foreground"
              style={{ insetInlineStart: '0.625rem' }}
            />
            <Input
              aria-label={t('clarification.dm.searchPlaceholder')}
              placeholder={t('clarification.dm.searchPlaceholder')}
              value={search}
              onChange={(e) => setSearch(e.target.value)}
              style={{ paddingInlineStart: '2.25rem' }}
            />
          </div>
          <div className="max-h-36 overflow-y-auto border rounded-md">
            {participantsState.status === 'error' ? (
              <QueryErrorState
                className="py-4"
                state={participantsState}
                failure={t('admin.participants.loadFailed')}
              />
            ) : participantsState.status === 'loading' ? (
              <div className="p-3 text-sm text-muted-foreground text-center">
                {t('common.loading')}
              </div>
            ) : filtered.length === 0 ? (
              <div className="p-3 text-sm text-muted-foreground text-center">
                {t('clarification.dm.noParticipants')}
              </div>
            ) : (
              filtered.map((p) => (
                <button
                  key={p.user_id}
                  type="button"
                  className="w-full px-3 py-2 text-left text-sm hover:bg-muted flex items-center justify-between gap-3"
                  onClick={() => onChange(p)}
                >
                  <AccountName
                    username={p.username}
                    displayName={p.display_name}
                  />
                  <span className="shrink-0 text-xs text-muted-foreground">
                    {placeText(p)}
                  </span>
                </button>
              ))
            )}
          </div>
        </>
      )}
    </div>
  );
}
