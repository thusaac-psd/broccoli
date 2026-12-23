import { useErrorMessage } from '@broccoli/web-sdk/api';
import { useQueryState } from '@broccoli/web-sdk/hooks';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { useLiveQuery } from '@broccoli/web-sdk/live';
import {
  Button,
  Input,
  Label,
  QueryView,
  Switch,
  toast,
  useConfirmDialog,
} from '@broccoli/web-sdk/ui';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { Check } from 'lucide-react';
import { type ReactNode, useId, useState } from 'react';

import { useStudioApi } from '../console/api.ts';
import { LIMITS } from '../contract.gen.ts';
import type { FeedSettings, RelayFeed, RelayStatus } from '../feed/types.ts';
import { RecordingsButton } from './Playback.tsx';

/** How often the relay's table is read: as often as the relay reports. */
const RELAY_POLL_MS = 2_000;

/** A relay silent this long has stopped: it reports every 2 seconds. */
export const QUIET_AFTER_SECS = LIMITS.RELAY_QUIET_SECS;

/** The relay as it last reported, read as often as it reports. */
export function useRelayStatus(contestId: number) {
  const studio = useStudioApi(contestId);
  return useLiveQuery({
    queryKey: ['studio', String(contestId), 'relay'],
    queryFn: studio.relayFeeds,
    pace: RELAY_POLL_MS,
    live: {
      pollOnly: 'the relay reports its feeds every 2 seconds, with no event',
    },
  });
}

/**
 * Where the overlays play each team's screen and webcam from: the media
 * relay's address on the lab network. Without one, team scenes show the
 * team photo and the split stays off the console's feed controls.
 */
export function TeamFeeds({
  contestId,
  relayKey,
}: {
  contestId: number;
  /** The control that makes a relay key. */
  relayKey: ReactNode;
}) {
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
          <>
            <RelayForm
              // A relay saved elsewhere resets the draft.
              key={feeds.relay_url ?? ''}
              contestId={contestId}
              saved={feeds.relay_url}
              enforced={feeds.tokens_enforced}
              justSaved={justSaved === feeds.relay_url}
              onSaved={setJustSaved}
            />
            <ScreensWhileHeld
              contestId={contestId}
              on={feeds.screens_while_held}
            />
          </>
        )}
      </QueryView>
      <Relay contestId={contestId} relayKey={relayKey} />
    </section>
  );
}

/**
 * Whether team screens may go on air while results are hidden. Off unless
 * staff turn it on, after a confirm naming what it reveals: a team's
 * screen can show its own verdicts.
 */
function ScreensWhileHeld({
  contestId,
  on,
}: {
  contestId: number;
  on: boolean;
}) {
  const { t } = useTranslation();
  const errorMessage = useErrorMessage();
  const studio = useStudioApi(contestId);
  const queryClient = useQueryClient();
  const id = useId();
  const [confirm, confirmDialog] = useConfirmDialog();
  const change = useMutation({
    mutationFn: studio.setScreensWhileHeld,
    onSuccess: (saved: FeedSettings) =>
      queryClient.setQueryData(['studio', String(contestId), 'feeds'], saved),
    onError: (error) =>
      toast.error(errorMessage(error, t('studio.setup.feeds.heldFailed'))),
  });
  return (
    <div
      className={
        on
          ? 'flex flex-col gap-1 rounded-md border border-amber-500/60 p-3'
          : 'flex flex-col gap-1 rounded-md border p-3'
      }
    >
      <div className="flex items-center gap-2">
        <Switch
          id={id}
          checked={on}
          disabled={change.isPending}
          onCheckedChange={(next) =>
            next
              ? confirm({
                  title: t('studio.setup.feeds.heldConfirmTitle'),
                  description: t('studio.setup.feeds.heldConfirmBody'),
                  confirmLabel: t('studio.setup.feeds.heldConfirm'),
                  destructive: true,
                  onConfirm: () => change.mutate(true),
                })
              : change.mutate(false)
          }
          data-testid="screens-while-held"
        />
        <Label htmlFor={id} className="text-sm font-semibold">
          {t('studio.setup.feeds.held')}
        </Label>
      </div>
      <p
        className={
          on
            ? 'text-xs text-amber-700 dark:text-amber-400'
            : 'text-xs text-muted-foreground'
        }
      >
        {on ? t('studio.setup.feeds.heldOn') : t('studio.setup.feeds.heldOff')}
      </p>
      {confirmDialog}
    </div>
  );
}

/** The relay as it last reported, and every team's two feeds. */
function Relay({
  contestId,
  relayKey,
}: {
  contestId: number;
  relayKey: ReactNode;
}) {
  const { t } = useTranslation();
  const relayQuery = useRelayStatus(contestId);
  return (
    <section
      className="flex flex-col gap-2"
      aria-labelledby="studio-relay"
      data-testid="relay"
    >
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h3 id="studio-relay" className="text-sm font-semibold">
          {t('studio.setup.relay.title')}
        </h3>
        {relayKey}
      </div>
      <QueryView query={relayQuery}>
        {(status) => <RelayTable contestId={contestId} status={status} />}
      </QueryView>
    </section>
  );
}

function RelayTable({
  contestId,
  status,
}: {
  contestId: number;
  status: RelayStatus;
}) {
  const { t } = useTranslation();
  const heard = status.heard_secs_ago;
  const quiet = heard !== null && heard >= QUIET_AFTER_SECS;
  return (
    <div className="flex flex-col gap-2">
      <p
        className={
          heard === null || quiet
            ? 'text-sm text-amber-700 dark:text-amber-400'
            : 'text-sm'
        }
        role="status"
        data-testid="relay-state"
      >
        {heard === null
          ? t('studio.setup.relay.none')
          : [
              quiet
                ? t('studio.setup.relay.quiet', { secs: Math.round(heard) })
                : t('studio.setup.relay.heard', { secs: Math.round(heard) }),
              t('studio.setup.relay.up', {
                up: status.up,
                expected: status.expected,
              }),
            ].join(' · ')}
      </p>
      {status.teams.length === 0 ? (
        <p className="text-sm text-muted-foreground">
          {t('studio.setup.relay.noTeams')}
        </p>
      ) : (
        <div className="max-h-[28rem] overflow-auto rounded-md border">
          <table
            className="w-full table-fixed text-sm"
            data-testid="relay-teams"
          >
            <colgroup>
              <col />
              <col className="w-28" />
              <col className="w-36" />
              <col className="w-36" />
              <col className="w-32" />
            </colgroup>
            <thead className="sticky top-0 bg-background text-left text-xs text-muted-foreground">
              <tr className="border-b">
                <th className="px-3 py-2 font-normal">
                  {t('studio.setup.relay.team')}
                </th>
                <th className="px-3 py-2 font-normal">
                  {t('studio.setup.relay.seat')}
                </th>
                <th className="px-3 py-2 font-normal">
                  {t('studio.setup.relay.cam')}
                </th>
                <th className="px-3 py-2 font-normal">
                  {t('studio.setup.relay.screen')}
                </th>
                <th className="px-3 py-2 font-normal">
                  <span className="sr-only">{t('studio.playback.column')}</span>
                </th>
              </tr>
            </thead>
            <tbody className="divide-y">
              {status.teams.map((team) => (
                <tr key={team.user_id} data-testid="relay-team">
                  <td className="px-3 py-2">
                    <div className="flex min-w-0 items-baseline gap-2">
                      <span className="truncate">{team.display_name}</span>
                      <span className="shrink-0 text-xs text-muted-foreground">
                        {team.username}
                      </span>
                    </div>
                  </td>
                  <td className="truncate px-3 py-2 tabular-nums text-muted-foreground">
                    {[team.room, team.seat].filter(Boolean).join(' ')}
                  </td>
                  <td className="whitespace-nowrap px-3 py-2">
                    <FeedCell feed={team.cam} />
                  </td>
                  <td className="whitespace-nowrap px-3 py-2">
                    <FeedCell feed={team.screen} />
                  </td>
                  <td className="px-1 py-1 text-right">
                    <RecordingsButton contestId={contestId} team={team} />
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </div>
  );
}

const STATE_CLASS: Record<RelayFeed['state'], string> = {
  up: 'text-emerald-700 dark:text-emerald-400',
  down: 'font-semibold text-red-700 dark:text-red-400',
  never: 'text-muted-foreground',
  cold: 'text-sky-700 dark:text-sky-400',
};

function FeedCell({ feed }: { feed: RelayFeed }) {
  const { t } = useTranslation();
  return (
    <span className="flex items-baseline gap-2" data-state={feed.state}>
      <span className={STATE_CLASS[feed.state]}>
        {t(`studio.setup.relay.state.${feed.state}`)}
      </span>
      {feed.kbps !== null ? (
        <span className="text-xs tabular-nums text-muted-foreground">
          {t('studio.setup.relay.kbps', { kbps: feed.kbps })}
        </span>
      ) : null}
    </span>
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
  // The addresses the relay machine reported for itself, one click each.
  const relayState = useQueryState(useRelayStatus(contestId));
  const offered =
    relayState.status === 'data'
      ? relayState.data.addresses.filter((address) => address !== saved)
      : [];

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
          maxLength={LIMITS.RELAY_URL_MAX}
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
      {offered.length > 0 ? (
        <div
          className="flex flex-wrap items-center gap-2"
          data-testid="relay-offered"
        >
          <span className="text-xs text-muted-foreground">
            {t('studio.setup.feeds.offered')}
          </span>
          {offered.map((address) => (
            <Button
              key={address}
              type="button"
              variant="secondary"
              size="sm"
              className="font-mono"
              disabled={save.isPending}
              onClick={() => {
                setRelay(address);
                save.mutate(address);
              }}
            >
              {t('studio.setup.feeds.use', { address })}
            </Button>
          ))}
        </div>
      ) : null}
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
