import { useErrorMessage } from '@broccoli/web-sdk/api';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Button, Input, Label, QueryView, toast } from '@broccoli/web-sdk/ui';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { Check } from 'lucide-react';
import { useId, useState } from 'react';

import { useStudioApi } from '../console/api.ts';

/**
 * Where the overlays play each team's screen and webcam from: the media
 * relay's address on the lab network. Without one, team scenes show the
 * team photo and the split stays off the console's feed controls.
 */
export function TeamFeeds({ contestId }: { contestId: number }) {
  const { t } = useTranslation();
  const studio = useStudioApi(contestId);
  const feedsQuery = useQuery({
    queryKey: ['studio', String(contestId), 'feeds'],
    queryFn: studio.feeds,
  });
  // The address this page saved last, so the form it remounts says so.
  const [justSaved, setJustSaved] = useState<string | null | undefined>();
  return (
    <section className="flex flex-col gap-2" aria-labelledby="studio-feeds">
      <h2 id="studio-feeds" className="sr-only">
        {t('studio.setup.feeds.title')}
      </h2>
      <p className="text-xs text-muted-foreground">
        {t('studio.setup.feeds.hint')}
      </p>
      <QueryView query={feedsQuery}>
        {(feeds) => (
          <RelayForm
            // A relay saved elsewhere resets the draft.
            key={feeds.relay_url ?? ''}
            contestId={contestId}
            saved={feeds.relay_url}
            enforced={feeds.tokens_enforced}
            justSaved={justSaved === feeds.relay_url}
            onSaved={setJustSaved}
          />
        )}
      </QueryView>
    </section>
  );
}

function RelayForm({
  contestId,
  saved,
  enforced,
  justSaved,
  onSaved,
}: {
  contestId: number;
  saved: string | null;
  enforced: boolean;
  justSaved: boolean;
  onSaved: (relay: string | null) => void;
}) {
  const { t } = useTranslation();
  const errorMessage = useErrorMessage();
  const studio = useStudioApi(contestId);
  const queryClient = useQueryClient();
  const id = useId();
  const [relay, setRelay] = useState(saved ?? '');
  const changed = relay.trim() !== (saved ?? '');

  const save = useMutation({
    mutationFn: (relay_url: string | null) => studio.saveFeeds({ relay_url }),
    onSuccess: (feeds) => {
      onSaved(feeds.relay_url);
      queryClient.setQueryData(['studio', String(contestId), 'feeds'], feeds);
    },
    onError: (error) =>
      toast.error(errorMessage(error, t('studio.setup.feeds.failed'))),
  });

  return (
    <form
      className="flex flex-col gap-2 rounded-md border p-3"
      onSubmit={(event) => {
        event.preventDefault();
        if (changed) save.mutate(relay.trim() || null);
      }}
    >
      <Label htmlFor={`${id}-relay`}>{t('studio.setup.feeds.relay')}</Label>
      <div className="flex flex-wrap gap-2">
        <Input
          id={`${id}-relay`}
          className="min-w-0 flex-1 font-mono"
          value={relay}
          maxLength={300}
          inputMode="url"
          spellCheck={false}
          placeholder={t('studio.setup.feeds.example')}
          onChange={(event) => {
            setRelay(event.target.value);
          }}
        />
        <Button
          type="submit"
          variant="outline"
          disabled={!changed || save.isPending}
        >
          {justSaved && !changed ? <Check /> : null}
          {justSaved && !changed
            ? t('studio.setup.feeds.saved')
            : t('studio.setup.feeds.save')}
        </Button>
        {saved ? (
          <Button
            type="button"
            variant="ghost"
            disabled={save.isPending}
            onClick={() => save.mutate(null)}
          >
            {t('studio.setup.feeds.off')}
          </Button>
        ) : null}
      </div>
      <p className="text-xs text-muted-foreground">
        {saved ? t('studio.setup.feeds.on') : t('studio.setup.feeds.none')}
      </p>
      {saved && !enforced ? (
        <p
          className="text-sm text-amber-700 dark:text-amber-400"
          role="status"
          data-testid="feeds-open"
        >
          {t('studio.setup.feeds.open')}
        </p>
      ) : null}
    </form>
  );
}
