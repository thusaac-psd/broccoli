import { serverNow, useServerNow } from '@broccoli/web-sdk/api';
import { useFormat, useTranslation } from '@broccoli/web-sdk/i18n';
import { contestChannel, useLiveQuery } from '@broccoli/web-sdk/live';
import { useContestSlotContext } from '@broccoli/web-sdk/slot';
import { AttentionItem } from '@broccoli/web-sdk/ui';
import {
  ArrowLeftRight,
  MonitorX,
  RadioTower,
  ShieldQuestion,
  Tv,
} from 'lucide-react';
import { useMemo } from 'react';
import { Link } from 'react-router';

import { useStudioApi } from '../console/api.ts';
import { useVenue } from '../venue/api.ts';
import {
  machineTrouble,
  relayTrouble,
  silentScreens,
  watched,
} from './attention.ts';

/** How often the overview asks: every member of staff has it open. */
const POLL_MS = 30_000;
/** The machines and screens a line names before it only counts them. */
const NAMED = 3;

/**
 * The broadcast's gear that needs a person, among what needs attention in
 * the contest: a relay, a team machine or a venue screen gone quiet, a
 * machine held until staff confirm it, or one filming a team that moved. A contest with no relay and no paired
 * screen has no line, nor has one more than half an hour from its start.
 */
export function BroadcastAttention({ contestId }: { contestId: number }) {
  const contest = useContestSlotContext()?.contest;
  const now = useServerNow(POLL_MS);
  if (!contest || !watched(contest, now)) return null;
  return <Lines contestId={contestId} />;
}

function Lines({ contestId }: { contestId: number }) {
  const { t } = useTranslation();
  const format = useFormat();
  const studio = useStudioApi(contestId);
  const { data: feeds } = useLiveQuery({
    queryKey: ['studio', String(contestId), 'feeds'],
    queryFn: studio.feeds,
    pace: POLL_MS,
    live: { channel: contestChannel(contestId), topics: 'studio.feeds' },
  });
  // Only a relay carries machines' feeds: with none set, nothing is read of
  // either.
  const relayed = Boolean(feeds?.relay_url);
  const { data: relay } = useLiveQuery({
    queryKey: ['studio', String(contestId), 'relay'],
    queryFn: studio.relayFeeds,
    enabled: relayed,
    pace: POLL_MS,
    live: { pollOnly: 'the relay reports by beating, with no event' },
  });
  const { data: capture } = useLiveQuery({
    queryKey: ['studio', String(contestId), 'capture'],
    queryFn: studio.capture,
    enabled: relayed,
    pace: POLL_MS,
    live: { pollOnly: 'machines report by beating, with no event' },
  });
  const { data: venue, dataUpdatedAt } = useVenue(contestId, {
    pace: POLL_MS,
  });
  // A screen is silent as of the read that says when it was last heard, so a
  // read that fails never makes every screen look silent.
  const readAt = useMemo(() => serverNow(), [dataUpdatedAt]);

  const trouble = relayed && relay ? relayTrouble(relay.heard_secs_ago) : null;
  const machines =
    relayed && capture
      ? machineTrouble(capture)
      : { silent: [], held: [], moved: [] };
  const screens = venue && silentScreens(venue, readAt);
  const named = (names: string[]) =>
    names.length <= NAMED ? format.list(names) : undefined;
  const setup = `/contests/${contestId}/studio/setup`;

  return (
    <>
      {trouble ? (
        <AttentionItem
          icon={RadioTower}
          label={t(`studio.attention.relay.${trouble}`)}
          urgent
        >
          <Link to={`${setup}?tab=feeds`} />
        </AttentionItem>
      ) : null}
      {machines.silent.length > 0 ? (
        <AttentionItem
          icon={MonitorX}
          label={t('studio.attention.machinesSilent', {
            count: machines.silent.length,
          })}
          detail={named(machines.silent)}
          urgent
        >
          <Link to={`${setup}?tab=machines`} />
        </AttentionItem>
      ) : null}
      {machines.held.length > 0 ? (
        <AttentionItem
          icon={ShieldQuestion}
          label={t('studio.attention.machinesHeld', {
            count: machines.held.length,
          })}
          detail={named(machines.held)}
        >
          <Link to={`${setup}?tab=machines`} />
        </AttentionItem>
      ) : null}
      {machines.moved.length > 0 ? (
        <AttentionItem
          icon={ArrowLeftRight}
          label={t('studio.attention.machinesMoved', {
            count: machines.moved.length,
          })}
          detail={named(machines.moved)}
          urgent
        >
          <Link to={`${setup}?tab=machines`} />
        </AttentionItem>
      ) : null}
      {screens && screens.length > 0 ? (
        <AttentionItem
          icon={Tv}
          label={t('studio.attention.screensSilent', {
            count: screens.length,
          })}
          detail={named(screens)}
          urgent
        >
          <Link to={`/contests/${contestId}/studio/screens`} />
        </AttentionItem>
      ) : null}
    </>
  );
}
