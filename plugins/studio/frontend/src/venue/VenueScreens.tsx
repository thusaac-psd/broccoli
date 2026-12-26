import { useErrorMessage, useServerNow } from '@broccoli/web-sdk/api';
import { useQueryState } from '@broccoli/web-sdk/hooks';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { useLiveQuery } from '@broccoli/web-sdk/live';
import {
  Badge,
  Button,
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
  EmptyState,
  Input,
  Label,
  PageLayout,
  QueryView,
  Select,
  SelectContent,
  SelectGroup,
  SelectItem,
  SelectLabel,
  SelectTrigger,
  SelectValue,
  Switch,
  Timestamp,
  toast,
  useConfirmDialog,
} from '@broccoli/web-sdk/ui';
import { copyText } from '@broccoli/web-sdk/utils';
import { useQuery, useQueryClient } from '@tanstack/react-query';
import { MoreHorizontal } from 'lucide-react';
import { type FormEvent, useEffect, useId, useMemo, useState } from 'react';
import { Link, useLocation } from 'react-router';

import { type BroadcastKey, useBroadcastApi } from '../console/api.ts';
import type { Source } from '../console/model.ts';
import { LIMITS } from '../contract.gen.ts';
import { Qr } from '../setup/Qr.tsx';
import { useSlatesApi } from '../slate/editor/api.ts';
import type { SlateSummary } from '../slate/model.ts';
import { StaffOnly } from '../StaffOnly.tsx';
import { StudioLinks } from '../StudioLinks.tsx';
import {
  useVenue,
  useVenueApi,
  type Venue,
  type VenueGroup,
  type VenuePlan,
  type VenueScreenRow,
  venueSource,
} from './api.ts';
import type { VenueItem } from './hello.ts';
import { SILENT_MS, slateOf } from './usage.ts';

/** How often the page reads the screens: their health moves with time. */
const POLL_MS = 5_000;
/** A display key no screen holds, made this long ago, is revoked: longer
    than a pairing takes to be picked up. */
const STRAY_KEY_MS = 10 * 60_000;
/** The scenes a screen shows with nothing more to pick. */
const SCENES = ['board', 'stats', 'hold', 'paused', 'blank'] as const;

/**
 * The venue's screens: each paired here once by the code it shows, put in
 * a group, and shown what its group, or the screen itself, is set to,
 * beside how it last reported. A screen never shows an error; this page
 * says what is wrong with it.
 */
export function VenueScreens() {
  const { t } = useTranslation();
  const { pathname } = useLocation();
  const contestId = Number(/\/contests\/(\d+)\//.exec(`${pathname}/`)?.[1]);
  if (!Number.isInteger(contestId)) {
    return (
      <EmptyState className="p-8">{t('studio.console.noContest')}</EmptyState>
    );
  }
  return (
    <StaffOnly>
      <Screens key={contestId} contestId={contestId} />
    </StaffOnly>
  );
}

function Screens({ contestId }: { contestId: number }) {
  const { t } = useTranslation();
  const broadcast = useBroadcastApi(contestId);
  const slatesApi = useSlatesApi(contestId);
  const venueQuery = useVenue(contestId, { pace: POLL_MS });
  const sourcesState = useQueryState(
    useLiveQuery<Source[]>({
      queryKey: ['studio', String(contestId), 'sources'],
      queryFn: broadcast.sources,
      pace: POLL_MS,
      live: {
        pollOnly:
          'screens report by beating, with no event: their health moves with time',
      },
    }),
  );
  const slatesState = useQueryState(
    useQuery<{ slates: SlateSummary[]; max: number }>({
      queryKey: ['studio', String(contestId), 'slates'],
      queryFn: slatesApi.list,
    }),
  );
  const keysState = useQueryState(
    useQuery<BroadcastKey[]>({
      queryKey: ['studio', String(contestId), 'keys'],
      queryFn: broadcast.keys,
    }),
  );
  const sources = sourcesState.status === 'data' ? sourcesState.data : null;
  const slates = slatesState.status === 'data' ? slatesState.data.slates : null;
  const keys = keysState.status === 'data' ? keysState.data : null;
  const [linkOpen, setLinkOpen] = useState(false);
  const [groupsOpen, setGroupsOpen] = useState(false);

  return (
    <PageLayout
      pageId="studio-venue"
      title={t('studio.venue.screensTitle')}
      back={{
        label: t('studio.setup.back'),
        link: <Link to={`/contests/${contestId}/studio`} />,
      }}
      subtitle={<StudioLinks contestId={contestId} />}
      actions={
        <div className="flex flex-wrap gap-2">
          <Button
            type="button"
            variant="outline"
            onClick={() => setGroupsOpen(true)}
          >
            {t('studio.venue.groupsTitle')}
          </Button>
          <Button type="button" onClick={() => setLinkOpen(true)}>
            {t('studio.venue.link')}
          </Button>
        </div>
      }
    >
      <QueryView query={venueQuery}>
        {(venue) => (
          <>
            <Sweep
              contestId={contestId}
              venue={venue}
              keys={keys}
              sources={sources}
            />
            <Body
              contestId={contestId}
              venue={venue}
              sources={sources}
              slates={slates}
            />
            {groupsOpen ? (
              <GroupsDialog
                contestId={contestId}
                venue={venue}
                slates={slates}
                onClose={() => setGroupsOpen(false)}
              />
            ) : null}
          </>
        )}
      </QueryView>
      {linkOpen ? (
        <LinkDialog contestId={contestId} onClose={() => setLinkOpen(false)} />
      ) : null}
    </PageLayout>
  );
}

/**
 * Tidies what screens leave behind: a display key no screen holds (a
 * pairing never picked up, or a screen forgotten while the revoke failed)
 * is revoked, and a forgotten screen's source leaves the source list, so
 * it never alerts Operations.
 */
function Sweep({
  contestId,
  venue,
  keys,
  sources,
}: {
  contestId: number;
  venue: Venue;
  keys: BroadcastKey[] | null;
  sources: Source[] | null;
}) {
  const broadcast = useBroadcastApi(contestId);
  const queryClient = useQueryClient();
  const now = useServerNow(60_000);
  useEffect(() => {
    if (!keys) return;
    const held = new Set(venue.screens.map((screen) => screen.key_id));
    const stray = keys.filter(
      (key) =>
        key.scope === 'display' &&
        !key.revoked_at &&
        !held.has(key.id) &&
        now - Date.parse(key.created_at) > STRAY_KEY_MS,
    );
    if (stray.length === 0) return;
    void Promise.allSettled(
      stray.map((key) => broadcast.revokeKey(key.id)),
    ).then(() =>
      queryClient.invalidateQueries({
        queryKey: ['studio', String(contestId), 'keys'],
      }),
    );
  }, [broadcast, contestId, keys, now, queryClient, venue]);
  useEffect(() => {
    if (!sources) return;
    const paired = new Set(
      venue.screens.filter((s) => s.name).map((s) => venueSource(s.id)),
    );
    const gone = sources.filter(
      (source) => source.kind === 'venue' && !paired.has(source.source),
    );
    if (gone.length === 0) return;
    void Promise.allSettled(
      gone.map((source) => broadcast.forgetSource(source.source)),
    );
  }, [broadcast, sources, venue]);
  return null;
}

function Body({
  contestId,
  venue,
  sources,
  slates,
}: {
  contestId: number;
  venue: Venue;
  sources: Source[] | null;
  /** Null while not read. */
  slates: SlateSummary[] | null;
}) {
  const { t } = useTranslation();
  const errorMessage = useErrorMessage();
  const api = useVenueApi(contestId);
  const queryClient = useQueryClient();
  const switchId = useId();
  const [showWaiting, setShowWaiting] = useState(false);
  const waiting = venue.screens.filter((screen) => !screen.name);
  const paired = venue.screens.filter((screen) => screen.name);
  const rows = showWaiting ? [...paired, ...waiting] : paired;
  const bySource = useMemo(
    () => new Map((sources ?? []).map((source) => [source.source, source])),
    [sources],
  );
  const refresh = () =>
    queryClient.invalidateQueries({
      queryKey: ['studio', String(contestId), 'venue'],
    });
  const clearWaiting = async () => {
    try {
      await api.clearWaiting();
    } catch (error) {
      toast.error(errorMessage(error, t('studio.venue.clearFailed')));
    }
    await refresh();
  };

  return (
    <div className="flex flex-col gap-4" data-testid="venue-screens">
      <PairForm contestId={contestId} venue={venue} />
      <div className="flex flex-wrap items-center gap-x-4 gap-y-2 text-sm">
        <span className="text-muted-foreground">
          {t('studio.venue.pairedCount', { count: paired.length })}
        </span>
        <span
          className={
            waiting.length >= LIMITS.SCREENS_WAITING_MAX
              ? 'font-medium text-amber-700 dark:text-amber-400'
              : 'text-muted-foreground'
          }
          data-testid="venue-waiting-count"
        >
          {waiting.length >= LIMITS.SCREENS_WAITING_MAX
            ? t('studio.venue.manyWaiting', { count: waiting.length })
            : t('studio.venue.waitingCount', { count: waiting.length })}
        </span>
        <div className="flex items-center gap-2">
          <Switch
            id={switchId}
            checked={showWaiting}
            onCheckedChange={setShowWaiting}
          />
          <Label htmlFor={switchId}>{t('studio.venue.showWaiting')}</Label>
        </div>
        <Button
          type="button"
          variant="outline"
          size="sm"
          disabled={waiting.length === 0}
          onClick={() => void clearWaiting()}
        >
          {t('studio.venue.clearWaiting')}
        </Button>
      </div>
      {rows.length === 0 ? (
        <p className="rounded-md border px-3 py-6 text-center text-sm text-muted-foreground">
          {t('studio.venue.none')}
        </p>
      ) : (
        <div className="overflow-x-auto rounded-md border">
          <table className="w-full text-sm">
            <thead className="border-b bg-muted/40 text-left text-xs text-muted-foreground">
              <tr>
                <th className="px-3 py-2 font-medium">
                  {t('studio.venue.col.name')}
                </th>
                <th className="px-3 py-2 font-medium">
                  {t('studio.venue.col.group')}
                </th>
                <th className="px-3 py-2 font-medium">
                  {t('studio.venue.col.shows')}
                </th>
                <th className="px-3 py-2 font-medium">
                  {t('studio.venue.col.status')}
                </th>
                <th className="px-3 py-2 font-medium">
                  {t('studio.venue.col.screen')}
                </th>
                <th className="px-3 py-2">
                  <span className="sr-only">{t('studio.venue.col.more')}</span>
                </th>
              </tr>
            </thead>
            <tbody className="divide-y">
              {rows.map((screen) => (
                <ScreenRow
                  key={screen.id}
                  contestId={contestId}
                  venue={venue}
                  screen={screen}
                  source={bySource.get(venueSource(screen.id)) ?? null}
                  slates={slates}
                />
              ))}
            </tbody>
          </table>
        </div>
      )}
    </div>
  );
}

/** A group's name for people: a starting group's in their language. */
function useGroupName() {
  const { t } = useTranslation();
  return (group: VenueGroup) =>
    group.name ||
    (group.id === 'hall' || group.id === 'lobby' || group.id === 'teams'
      ? t(`studio.venue.groups.${group.id}`)
      : group.id);
}

/** A code as the studio keeps it: upper case, with O, I and L read as
    0, 1 and 1, and the dash after three. */
function normalizeCode(typed: string): string {
  const plain = typed
    .toUpperCase()
    .replace(/[\s-]/g, '')
    .replace(/O/g, '0')
    .replace(/[IL]/g, '1');
  return plain.length === 6 ? `${plain.slice(0, 3)}-${plain.slice(3)}` : plain;
}

/** Pairs a waiting screen by the code it shows: it gets a display key of
    its own, and shows its name large so staff see which one it was. */
function PairForm({ contestId, venue }: { contestId: number; venue: Venue }) {
  const { t } = useTranslation();
  const errorMessage = useErrorMessage();
  const api = useVenueApi(contestId);
  const broadcast = useBroadcastApi(contestId);
  const queryClient = useQueryClient();
  const groupName = useGroupName();
  const codeId = useId();
  const nameId = useId();
  const groupId = useId();
  const { search } = useLocation();
  const [code, setCode] = useState(
    () => new URLSearchParams(search).get('code') ?? '',
  );
  const [name, setName] = useState('');
  const [group, setGroup] = useState(venue.plan.groups[0]?.id ?? '');
  const [busy, setBusy] = useState(false);
  const typed = normalizeCode(code);
  const match = venue.screens.find(
    (screen) => !screen.name && screen.code === typed,
  );

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    if (busy) return;
    setBusy(true);
    let made: { key: string; id: number } | null = null;
    try {
      made = await broadcast.makeScreenKey(
        t('studio.venue.keyLabel', { name: name.trim() }),
      );
      await api.pair({
        code: typed,
        name,
        group,
        key: made.key,
        key_id: made.id,
      });
      toast.success(t('studio.venue.paired', { name: name.trim() }));
      setCode('');
      setName('');
    } catch (error) {
      if (made) await broadcast.revokeKey(made.id).catch(() => {});
      toast.error(errorMessage(error, t('studio.venue.pairFailed')));
    } finally {
      setBusy(false);
      await queryClient.invalidateQueries({
        queryKey: ['studio', String(contestId)],
      });
    }
  };

  return (
    <form
      className="flex flex-col gap-2 rounded-md border p-3"
      onSubmit={(event) => void submit(event)}
      aria-label={t('studio.venue.pairTitle')}
    >
      <div className="flex flex-wrap items-end gap-3">
        <div className="flex flex-col gap-1">
          <Label htmlFor={codeId}>{t('studio.venue.code')}</Label>
          <Input
            id={codeId}
            value={code}
            onChange={(event) => setCode(event.target.value)}
            placeholder={t('studio.venue.codePlaceholder')}
            autoComplete="off"
            className="w-32 font-mono"
          />
        </div>
        <div className="flex min-w-48 flex-1 flex-col gap-1">
          <Label htmlFor={nameId}>{t('studio.venue.name')}</Label>
          <Input
            id={nameId}
            value={name}
            maxLength={LIMITS.SCREEN_NAME_MAX}
            onChange={(event) => setName(event.target.value)}
            placeholder={t('studio.venue.namePlaceholder')}
          />
        </div>
        <div className="flex flex-col gap-1">
          <Label htmlFor={groupId}>{t('studio.venue.col.group')}</Label>
          <Select value={group} onValueChange={setGroup}>
            <SelectTrigger id={groupId} className="w-40">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {venue.plan.groups.map((g) => (
                <SelectItem key={g.id} value={g.id}>
                  {groupName(g)}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        </div>
        <Button
          type="submit"
          disabled={busy || !match || !name.trim() || !group}
        >
          {t('studio.venue.pair')}
        </Button>
      </div>
      <p className="text-sm text-muted-foreground" data-testid="venue-match">
        {typed.length < 7
          ? t('studio.venue.pairHelp')
          : match
            ? t('studio.venue.match', {
                agent: browserOf(match.agent) ?? t('studio.venue.unknown'),
                size: sizeOf(match) ?? t('studio.venue.unknown'),
              })
            : t('studio.venue.noMatch')}
      </p>
    </form>
  );
}

/** A browser's name and system, from what it calls itself. */
function browserOf(agent: string | null): string | null {
  if (!agent) return null;
  const browser =
    /(Edg|Firefox|Chrome|Safari)\/(\d+)/.exec(agent) ??
    /(\w+)\/(\d+)/.exec(agent);
  const system = /Windows|Mac OS X|Android|Linux|CrOS|iPhone|iPad/.exec(
    agent,
  )?.[0];
  const name = browser ? `${browser[1]} ${browser[2]}` : agent.slice(0, 40);
  return system ? `${name}, ${system}` : name;
}

function sizeOf(screen: VenueScreenRow): string | null {
  const report = screen.report;
  return report && report.width > 0 ? `${report.width}×${report.height}` : null;
}

/** How a screen stands, worst first. */
type Standing =
  | 'waiting'
  | 'picking-up'
  | 'no-key'
  | 'silent'
  | 'offline'
  | 'polling'
  | 'live';

function standingOf(
  screen: VenueScreenRow,
  source: Source | null,
  now: number,
): Standing {
  if (!screen.name) return 'waiting';
  if (screen.key_waiting) return 'picking-up';
  if (screen.report?.fault === 'no-key') return 'no-key';
  if (now - screen.seen_at_ms > SILENT_MS || source?.health === 'silent') {
    return 'silent';
  }
  if (screen.report?.fault === 'offline') return 'offline';
  return screen.report?.live ? 'live' : 'polling';
}

const STANDING_TONE: Record<Standing, string> = {
  waiting: 'bg-muted-foreground/40',
  'picking-up': 'bg-sky-500',
  'no-key': 'bg-red-500',
  silent: 'bg-red-500',
  offline: 'bg-amber-500',
  polling: 'bg-amber-500',
  live: 'bg-emerald-500',
};

function ScreenRow({
  contestId,
  venue,
  screen,
  source,
  slates,
}: {
  contestId: number;
  venue: Venue;
  screen: VenueScreenRow;
  source: Source | null;
  /** Null while not read. */
  slates: SlateSummary[] | null;
}) {
  const { t } = useTranslation();
  const errorMessage = useErrorMessage();
  const api = useVenueApi(contestId);
  const broadcast = useBroadcastApi(contestId);
  const queryClient = useQueryClient();
  const groupName = useGroupName();
  const now = useServerNow(5_000);
  const [confirm, confirmDialog] = useConfirmDialog();
  const [editing, setEditing] = useState(false);
  const standing = standingOf(screen, source, now);
  const group = venue.plan.groups.find((g) => g.id === screen.group);
  const refresh = () =>
    queryClient.invalidateQueries({
      queryKey: ['studio', String(contestId), 'venue'],
    });
  const act = async (run: () => Promise<unknown>, failed: string) => {
    try {
      await run();
    } catch (error) {
      toast.error(errorMessage(error, failed));
    }
    await refresh();
  };
  const forget = () =>
    confirm({
      title: t('studio.venue.forgetTitle', {
        name: screen.name ?? screen.code ?? '',
      }),
      description: t('studio.venue.forgetHint'),
      confirmLabel: t('studio.venue.forget'),
      destructive: true,
      onConfirm: () =>
        act(async () => {
          const { key_id } = await api.forget(screen.id);
          if (key_id !== null) await broadcast.revokeKey(key_id);
          if (screen.name) {
            await broadcast
              .forgetSource(venueSource(screen.id))
              .catch(() => {});
          }
        }, t('studio.venue.forgetFailed')),
    });

  return (
    <tr data-screen-id={screen.id}>
      <td className="px-3 py-2 font-medium">
        {screen.name ?? (
          <span className="font-mono text-muted-foreground">
            {screen.code ?? '—'}
          </span>
        )}
      </td>
      <td className="px-3 py-2">{group ? groupName(group) : '—'}</td>
      <td className="px-3 py-2">
        {screen.name ? (
          <ItemPicker
            value={screen.item}
            fallback={group?.item ?? { kind: 'program' }}
            slates={slates}
            label={t('studio.venue.screenShows', { name: screen.name })}
            onChange={(item) =>
              void act(
                () =>
                  api.update(
                    screen.id,
                    screen.name ?? '',
                    screen.group ?? '',
                    item,
                  ),
                t('studio.venue.saveFailed'),
              )
            }
          />
        ) : (
          '—'
        )}
      </td>
      <td className="px-3 py-2">
        <div className="flex items-center gap-2">
          <span
            className={`size-2 shrink-0 rounded-full ${STANDING_TONE[standing]}`}
            aria-hidden
          />
          <span data-testid="venue-standing">
            {t(`studio.venue.standing.${standing}`)}
          </span>
        </div>
        <div className="text-xs text-muted-foreground">
          {t('studio.venue.seen')}{' '}
          <Timestamp value={screen.seen_at_ms} format="relative" />
        </div>
      </td>
      <td className="px-3 py-2 text-xs text-muted-foreground">
        <div>{sizeOf(screen) ?? '—'}</div>
        <div>
          {[browserOf(screen.agent), source?.address]
            .filter(Boolean)
            .join(' · ')}
        </div>
      </td>
      <td className="px-3 py-2 text-right">
        <DropdownMenu>
          <DropdownMenuTrigger asChild>
            <Button
              type="button"
              variant="ghost"
              size="icon"
              aria-label={t('studio.venue.more', {
                name: screen.name ?? screen.code ?? '',
              })}
            >
              <MoreHorizontal />
            </Button>
          </DropdownMenuTrigger>
          <DropdownMenuContent align="end">
            {screen.name ? (
              <>
                <DropdownMenuItem
                  onSelect={() =>
                    void act(
                      () => api.identify(screen.id),
                      t('studio.venue.identifyFailed'),
                    )
                  }
                >
                  {t('studio.venue.identify')}
                </DropdownMenuItem>
                <DropdownMenuItem onSelect={() => setEditing(true)}>
                  {t('studio.venue.edit')}
                </DropdownMenuItem>
              </>
            ) : null}
            <DropdownMenuItem onSelect={forget}>
              {t('studio.venue.forget')}
            </DropdownMenuItem>
          </DropdownMenuContent>
        </DropdownMenu>
        {editing ? (
          <EditDialog
            contestId={contestId}
            venue={venue}
            screen={screen}
            onClose={() => setEditing(false)}
          />
        ) : null}
        {confirmDialog}
      </td>
    </tr>
  );
}

/** Picks what a screen or group shows. With `fallback`, the first choice
    is to follow it (the screen's group). */
function ItemPicker({
  value,
  fallback,
  slates,
  label,
  onChange,
}: {
  value: VenueItem | null;
  fallback?: VenueItem;
  /** Null while not read. */
  slates: SlateSummary[] | null;
  label: string;
  onChange: (item: VenueItem | null) => void;
}) {
  const { t } = useTranslation();
  const itemName = useItemName(slates);
  const encode = (item: VenueItem | null) =>
    item === null
      ? 'group'
      : item.kind === 'program'
        ? 'program'
        : item.shot.scene === 'slate'
          ? `slate:${slateOf(item)}`
          : `scene:${item.shot.scene}`;
  const decode = (value: string): VenueItem | null => {
    if (value === 'group') return null;
    if (value === 'program') return { kind: 'program' };
    const [kind, rest] = value.split(':') as [string, string];
    return kind === 'slate'
      ? {
          kind: 'shot',
          shot: { scene: 'slate', params: { slate: Number(rest) } },
        }
      : { kind: 'shot', shot: { scene: rest, params: {} } };
  };
  const chosen = value && slateOf(value);
  // A slate deleted since, or a list not read yet: listed by itself, so the
  // picker never reads as empty.
  const lost = chosen !== null && !slates?.some((slate) => slate.id === chosen);
  return (
    <Select
      value={encode(value)}
      onValueChange={(next) => onChange(decode(next))}
    >
      <SelectTrigger className="h-8 w-56" aria-label={label}>
        <SelectValue />
      </SelectTrigger>
      <SelectContent>
        {fallback ? (
          <SelectItem value="group">
            {t('studio.venue.followGroup', { item: itemName(fallback) })}
          </SelectItem>
        ) : null}
        <SelectItem value="program">{t('studio.venue.program')}</SelectItem>
        {SCENES.map((scene) => (
          <SelectItem key={scene} value={`scene:${scene}`}>
            {t(`studio.console.scenes.${scene}`)}
          </SelectItem>
        ))}
        {lost && value ? (
          <SelectItem value={encode(value)}>{itemName(value)}</SelectItem>
        ) : null}
        {slates && slates.length > 0 ? (
          <SelectGroup>
            <SelectLabel>{t('studio.slates.title')}</SelectLabel>
            {slates.map((slate) => (
              <SelectItem key={slate.id} value={`slate:${slate.id}`}>
                {slate.name}
              </SelectItem>
            ))}
          </SelectGroup>
        ) : null}
      </SelectContent>
    </Select>
  );
}

/** An item's name for people. */
function useItemName(slates: SlateSummary[] | null) {
  const { t } = useTranslation();
  return (item: VenueItem) => {
    if (item.kind === 'program') return t('studio.venue.program');
    if (item.shot.scene === 'slate') {
      if (!slates) return t('studio.console.scenes.slate');
      const id = slateOf(item);
      return (
        slates.find((slate) => slate.id === id)?.name ??
        t('studio.venue.deletedSlate')
      );
    }
    return (SCENES as readonly string[]).includes(item.shot.scene)
      ? t(`studio.console.scenes.${item.shot.scene as (typeof SCENES)[number]}`)
      : item.shot.scene;
  };
}

/** Renames a screen or moves it to another group. */
function EditDialog({
  contestId,
  venue,
  screen,
  onClose,
}: {
  contestId: number;
  venue: Venue;
  screen: VenueScreenRow;
  onClose: () => void;
}) {
  const { t } = useTranslation();
  const errorMessage = useErrorMessage();
  const api = useVenueApi(contestId);
  const queryClient = useQueryClient();
  const groupName = useGroupName();
  const nameId = useId();
  const groupId = useId();
  const [name, setName] = useState(screen.name ?? '');
  const [group, setGroup] = useState(screen.group ?? '');
  const save = async (event: FormEvent) => {
    event.preventDefault();
    try {
      await api.update(screen.id, name, group, screen.item);
      onClose();
    } catch (error) {
      toast.error(errorMessage(error, t('studio.venue.saveFailed')));
    }
    await queryClient.invalidateQueries({
      queryKey: ['studio', String(contestId), 'venue'],
    });
  };
  return (
    <Dialog open onOpenChange={(open) => !open && onClose()}>
      <DialogContent>
        <form onSubmit={(event) => void save(event)}>
          <DialogHeader>
            <DialogTitle>{t('studio.venue.edit')}</DialogTitle>
            <DialogDescription>{t('studio.venue.editHint')}</DialogDescription>
          </DialogHeader>
          <div className="my-4 flex flex-col gap-3">
            <div className="flex flex-col gap-1">
              <Label htmlFor={nameId}>{t('studio.venue.name')}</Label>
              <Input
                id={nameId}
                value={name}
                maxLength={LIMITS.SCREEN_NAME_MAX}
                onChange={(event) => setName(event.target.value)}
              />
            </div>
            <div className="flex flex-col gap-1">
              <Label htmlFor={groupId}>{t('studio.venue.col.group')}</Label>
              <Select value={group} onValueChange={setGroup}>
                <SelectTrigger id={groupId}>
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  {venue.plan.groups.map((g) => (
                    <SelectItem key={g.id} value={g.id}>
                      {groupName(g)}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            </div>
          </div>
          <DialogFooter>
            <Button type="button" variant="ghost" onClick={onClose}>
              {t('studio.venue.cancel')}
            </Button>
            <Button type="submit" disabled={!name.trim()}>
              {t('studio.venue.save')}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}

/** What each group shows, and the groups themselves. */
function GroupsDialog({
  contestId,
  venue,
  slates,
  onClose,
}: {
  contestId: number;
  venue: Venue;
  /** Null while not read. */
  slates: SlateSummary[] | null;
  onClose: () => void;
}) {
  const { t } = useTranslation();
  const errorMessage = useErrorMessage();
  const api = useVenueApi(contestId);
  const queryClient = useQueryClient();
  const groupName = useGroupName();
  const newId = useId();
  const [draft, setDraft] = useState<VenuePlan>(venue.plan);
  const [added, setAdded] = useState('');
  const add = () => {
    const name = added.trim();
    if (!name) return;
    const used = new Set(draft.groups.map((g) => g.id));
    let n = draft.groups.length + 1;
    while (used.has(`group-${n}`)) n += 1;
    setDraft({
      groups: [
        ...draft.groups,
        { id: `group-${n}`, name, item: { kind: 'program' } },
      ],
    });
    setAdded('');
  };
  const save = async () => {
    try {
      await api.savePlan(venue.version, draft);
      onClose();
    } catch (error) {
      toast.error(errorMessage(error, t('studio.venue.saveFailed')));
    }
    await queryClient.invalidateQueries({
      queryKey: ['studio', String(contestId), 'venue'],
    });
  };
  return (
    <Dialog open onOpenChange={(open) => !open && onClose()}>
      <DialogContent className="max-w-xl">
        <DialogHeader>
          <DialogTitle>{t('studio.venue.groupsTitle')}</DialogTitle>
          <DialogDescription>{t('studio.venue.groupsHint')}</DialogDescription>
        </DialogHeader>
        <ul className="flex max-h-96 flex-col divide-y overflow-y-auto">
          {draft.groups.map((group) => {
            const used = venue.screens.some((s) => s.group === group.id);
            return (
              <li key={group.id} className="flex items-center gap-2 py-2">
                <span className="min-w-0 flex-1 truncate font-medium">
                  {groupName(group)}
                </span>
                <ItemPicker
                  value={group.item}
                  slates={slates}
                  label={t('studio.venue.groupShows', {
                    group: groupName(group),
                  })}
                  onChange={(item) =>
                    setDraft({
                      groups: draft.groups.map((g) =>
                        g.id === group.id
                          ? { ...g, item: item ?? { kind: 'program' } }
                          : g,
                      ),
                    })
                  }
                />
                <Button
                  type="button"
                  variant="ghost"
                  size="sm"
                  disabled={used || draft.groups.length === 1}
                  title={used ? t('studio.venue.groupInUse') : undefined}
                  onClick={() =>
                    setDraft({
                      groups: draft.groups.filter((g) => g.id !== group.id),
                    })
                  }
                >
                  {t('studio.venue.removeGroup')}
                </Button>
              </li>
            );
          })}
        </ul>
        <div className="flex items-end gap-2">
          <div className="flex flex-1 flex-col gap-1">
            <Label htmlFor={newId}>{t('studio.venue.newGroup')}</Label>
            <Input
              id={newId}
              value={added}
              maxLength={LIMITS.SCREEN_NAME_MAX}
              onChange={(event) => setAdded(event.target.value)}
            />
          </div>
          <Button
            type="button"
            variant="outline"
            disabled={!added.trim() || draft.groups.length >= 24}
            onClick={add}
          >
            {t('studio.venue.addGroup')}
          </Button>
        </div>
        <DialogFooter>
          <Button type="button" variant="ghost" onClick={onClose}>
            {t('studio.venue.cancel')}
          </Button>
          <Button type="button" onClick={() => void save()}>
            {t('studio.venue.save')}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

/** The address every venue screen opens, with a code to scan into a
    kiosk's browser. */
function LinkDialog({
  contestId,
  onClose,
}: {
  contestId: number;
  onClose: () => void;
}) {
  const { t } = useTranslation();
  const url = `${location.origin}/screen/contests/${contestId}/venue`;
  return (
    <Dialog open onOpenChange={(open) => !open && onClose()}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>{t('studio.venue.link')}</DialogTitle>
          <DialogDescription>{t('studio.venue.linkHint')}</DialogDescription>
        </DialogHeader>
        <div className="flex flex-col items-center gap-3">
          <Qr text={url} label={t('studio.venue.link')} />
          <code className="break-all rounded bg-muted px-2 py-1 text-sm">
            {url}
          </code>
          <Badge variant="secondary">{t('studio.venue.linkNote')}</Badge>
        </div>
        <DialogFooter>
          <Button
            type="button"
            variant="outline"
            onClick={() =>
              void copyText(url).then((copied) =>
                copied
                  ? toast.success(t('studio.venue.copied'))
                  : toast.error(t('studio.venue.copyFailed')),
              )
            }
          >
            {t('studio.venue.copy')}
          </Button>
          <Button type="button" onClick={onClose}>
            {t('studio.venue.done')}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
