import type { ApiSchemas } from '@broccoli/web-sdk/api';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Slot } from '@broccoli/web-sdk/slot';
import {
  Badge,
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
  EmptyState,
  QueryView,
  Skeleton,
} from '@broccoli/web-sdk/ui';
import { cn } from '@broccoli/web-sdk/utils';
import { ChevronRight, Network, ShieldCheck, Sparkles } from 'lucide-react';
import { useMemo, useState } from 'react';
import { Link, useNavigate, useParams } from 'react-router';

import { PageLayout } from '@/components/PageLayout';
import { Unauthorized } from '@/components/Unauthorized';
import { FlagLine } from '@/features/integrity/components/FlagLine';
import { ParticipantSearch } from '@/features/integrity/components/ParticipantSearch';
import {
  type ActivityUser,
  AddressChip,
  PersonLink,
  ShowMore,
} from '@/features/integrity/components/parts';
import {
  flagKey,
  type FlagKind,
  flagLabel,
  flagTone,
} from '@/features/integrity/display';
import {
  useActivityReview,
  useCanReviewActivity,
} from '@/features/integrity/hooks';
import { useShowMore } from '@/features/integrity/show-more';
import { contestPageTitle, type RouteHandle } from '@/lib/route-title';

export const handle: RouteHandle = contestPageTitle('integrity.title');

const FLAG_KINDS: FlagKind[] = [
  'concurrent_addresses',
  'shared_address',
  'failed_sign_ins',
  'session_revoked',
];

const SKELETON_ROWS = ['a', 'b', 'c'];

export default function IntegrityReviewPage() {
  const { t } = useTranslation();
  const navigate = useNavigate();
  const contestId = Number(useParams().contestId);
  const allowed = useCanReviewActivity();
  const review = useActivityReview(contestId);
  const [kind, setKind] = useState<FlagKind | null>(null);

  const people = useMemo(
    () =>
      new Map<number, ActivityUser>(
        (review.data?.people ?? []).map((p) => [p.id, p]),
      ),
    [review.data],
  );

  if (!allowed) return <Unauthorized />;

  return (
    <PageLayout
      pageId="contest-integrity"
      title={t('integrity.title')}
      subtitle={t('integrity.subtitle')}
      icon={<ShieldCheck className="h-6 w-6 text-primary" />}
    >
      <Card>
        <CardHeader className="pb-3">
          <CardTitle className="text-base">
            {t('integrity.search.title')}
          </CardTitle>
          <CardDescription>{t('integrity.search.description')}</CardDescription>
        </CardHeader>
        <CardContent>
          <ParticipantSearch
            contestId={contestId}
            autoFocus
            placeholder={t('integrity.search.placeholder')}
            onSelect={(person) =>
              navigate(`/contests/${contestId}/integrity/${person.id}`)
            }
          />
        </CardContent>
      </Card>

      <QueryView
        query={review}
        loading={
          <Card>
            <CardContent className="space-y-3 pt-6">
              {SKELETON_ROWS.map((k) => (
                <Skeleton key={k} className="h-10 w-full" />
              ))}
            </CardContent>
          </Card>
        }
      >
        {(data) => {
          const counts = new Map<FlagKind, number>();
          for (const p of data.flagged) {
            for (const k of new Set(p.flags.map((f) => f.kind))) {
              counts.set(k, (counts.get(k) ?? 0) + 1);
            }
          }
          const shown = kind
            ? data.flagged.filter((p) => p.flags.some((f) => f.kind === kind))
            : data.flagged;
          const small = data.shared_addresses.filter((a) => !a.shared_network);
          const networks = data.shared_addresses.filter(
            (a) => a.shared_network,
          );
          return (
            <>
              <Card>
                <CardHeader className="pb-3">
                  <div className="flex flex-wrap items-center gap-2">
                    <CardTitle className="text-base">
                      {t('integrity.leads.title')}
                    </CardTitle>
                    <Badge variant="secondary">{data.flagged.length}</Badge>
                    <span className="ml-auto text-xs text-muted-foreground">
                      {t('integrity.leads.ofParticipants', {
                        count: data.participant_count,
                      })}
                    </span>
                  </div>
                  <CardDescription>
                    {t('integrity.leads.description')}
                  </CardDescription>
                </CardHeader>
                <CardContent className="space-y-3">
                  {data.flagged.length > 0 && (
                    <div
                      className="flex flex-wrap gap-1.5"
                      role="group"
                      aria-label={t('integrity.leads.filter')}
                    >
                      <FilterChip
                        active={kind === null}
                        onClick={() => setKind(null)}
                        label={t('integrity.leads.all')}
                        count={data.flagged.length}
                      />
                      {FLAG_KINDS.filter((k) => counts.has(k)).map((k) => (
                        <FilterChip
                          key={k}
                          active={kind === k}
                          onClick={() => setKind(kind === k ? null : k)}
                          label={flagLabel(t, k)}
                          count={counts.get(k) ?? 0}
                          tone={flagTone(k)}
                        />
                      ))}
                    </div>
                  )}
                  {data.flagged.length === 0 ? (
                    <EmptyState icon={<Sparkles className="size-5" />}>
                      {t('integrity.leads.none', {
                        count: data.participant_count,
                      })}
                    </EmptyState>
                  ) : (
                    <FlaggedList
                      key={kind ?? 'all'}
                      contestId={contestId}
                      flagged={shown}
                      people={people}
                    />
                  )}
                </CardContent>
              </Card>

              <Slot
                name="contest.integrity.sections"
                className="flex flex-col gap-4"
                slotProps={{ contestId }}
              />

              <Card>
                <CardHeader className="pb-3">
                  <CardTitle className="flex items-center gap-2 text-base">
                    <Network className="size-4" aria-hidden />
                    {t('integrity.shared.title')}
                  </CardTitle>
                  <CardDescription>
                    {t('integrity.shared.description', {
                      max: data.small_group_max,
                    })}
                  </CardDescription>
                </CardHeader>
                <CardContent className="space-y-4">
                  {data.shared_addresses.length === 0 ? (
                    <p className="text-sm text-muted-foreground">
                      {t('integrity.shared.none')}
                    </p>
                  ) : (
                    <>
                      {small.length > 0 && (
                        <AddressList
                          contestId={contestId}
                          groups={small}
                          people={people}
                          className="rounded-md border"
                        />
                      )}
                      {networks.length > 0 && (
                        <details className="rounded-md border">
                          <summary className="cursor-pointer select-none px-3 py-2 text-sm font-medium">
                            {t('integrity.shared.networks', {
                              count: networks.length,
                            })}
                            <span className="ml-2 font-normal text-muted-foreground">
                              {t('integrity.shared.networksHint', {
                                max: data.small_group_max,
                              })}
                            </span>
                          </summary>
                          <AddressList
                            contestId={contestId}
                            groups={networks}
                            people={people}
                            className="max-h-96 overflow-y-auto border-t"
                          />
                        </details>
                      )}
                    </>
                  )}
                </CardContent>
              </Card>
            </>
          );
        }}
      </QueryView>

      <p className="text-xs text-muted-foreground">{t('integrity.privacy')}</p>
    </PageLayout>
  );
}

/** Flags shown on one row of the leads list before "N more leads". */
const ROW_FLAGS = 3;

/**
 * The participants with leads, a page at a time: a contest with thousands of
 * participants can have hundreds, and the filter chips and the search above
 * narrow it further.
 */
function FlaggedList({
  contestId,
  flagged,
  people,
}: {
  contestId: number;
  flagged: ApiSchemas['ContestActivityReview']['flagged'];
  people: ReadonlyMap<number, ActivityUser>;
}) {
  const { t } = useTranslation();
  const page = useShowMore(flagged, 25);
  return (
    <div className="space-y-2">
      <ul className="divide-y rounded-md border">
        {page.visible.map((p) => {
          const person = people.get(p.user_id);
          const extra = p.flags.length - ROW_FLAGS;
          return (
            <li
              key={p.user_id}
              className="group flex flex-col gap-2 p-3 sm:flex-row sm:items-start"
            >
              <div className="min-w-0 sm:w-48 sm:shrink-0">
                <PersonLink contestId={contestId} person={person} />
                {person && (
                  <p className="truncate text-xs text-muted-foreground">
                    @{person.username}
                  </p>
                )}
              </div>
              <div className="min-w-0 flex-1 space-y-1.5">
                {p.flags.slice(0, ROW_FLAGS).map((flag) => (
                  <FlagLine
                    key={flagKey(flag)}
                    flag={flag}
                    contestId={contestId}
                    subjectId={p.user_id}
                    people={people}
                    compact
                  />
                ))}
                {extra > 0 && (
                  <Link
                    to={`/contests/${contestId}/integrity/${p.user_id}`}
                    className="block text-xs text-muted-foreground hover:text-foreground hover:underline"
                  >
                    {t('integrity.leads.moreFlags', { count: extra })}
                  </Link>
                )}
              </div>
              <Link
                to={`/contests/${contestId}/integrity/${p.user_id}`}
                className="inline-flex shrink-0 items-center gap-1 self-start text-xs font-medium text-primary hover:underline"
              >
                {t('integrity.leads.open')}
                <ChevronRight className="size-3" aria-hidden />
              </Link>
            </li>
          );
        })}
      </ul>
      <ShowMore state={page} />
    </div>
  );
}

type AddressGroup =
  ApiSchemas['ContestActivityReview']['shared_addresses'][number];

/** Shared addresses, ten at a time. */
function AddressList({
  contestId,
  groups,
  people,
  className,
}: {
  contestId: number;
  groups: AddressGroup[];
  people: ReadonlyMap<number, ActivityUser>;
  className?: string;
}) {
  const page = useShowMore(groups, 10);
  return (
    <div className={className}>
      <ul className="divide-y">
        {page.visible.map((group) => (
          <AddressRow
            key={group.address}
            contestId={contestId}
            group={group}
            people={people}
          />
        ))}
      </ul>
      <ShowMore state={page} className="border-t px-3 py-2" />
    </div>
  );
}

/** Names an address row lists before "and N more". */
const ROW_NAMES = 6;

function FilterChip({
  active,
  onClick,
  label,
  count,
  tone,
}: {
  active: boolean;
  onClick: () => void;
  label: string;
  count: number;
  tone?: string;
}) {
  return (
    <button
      type="button"
      aria-pressed={active}
      onClick={onClick}
      className={cn(
        'inline-flex items-center gap-1.5 rounded-full border px-3 py-1 text-xs font-medium transition-colors',
        active
          ? 'border-primary bg-primary text-primary-foreground'
          : 'hover:bg-accent',
      )}
    >
      {tone && !active && (
        <span className={cn('size-1.5 rounded-full bg-current', tone)} />
      )}
      {label}
      <span className={cn('tabular-nums', !active && 'text-muted-foreground')}>
        {count}
      </span>
    </button>
  );
}

function AddressRow({
  contestId,
  group,
  people,
}: {
  contestId: number;
  group: AddressGroup;
  people: ReadonlyMap<number, ActivityUser>;
}) {
  const { t } = useTranslation();
  const [a, b] = group.user_ids;
  const [open, setOpen] = useState(false);
  const listed = open ? group.user_ids : group.user_ids.slice(0, ROW_NAMES);
  const folded = group.user_ids.length - listed.length;
  const hidden = group.user_count - group.user_ids.length;
  return (
    <li className="flex flex-col gap-2 p-3 sm:flex-row sm:items-center">
      <div className="flex items-center gap-2 sm:w-56 sm:shrink-0">
        <AddressChip address={group.address} />
        <span className="text-xs text-muted-foreground">
          {t('integrity.shared.accounts', { count: group.user_count })}
        </span>
      </div>
      <div className="min-w-0 flex-1 text-sm leading-6">
        {listed.map((id, i) => (
          <span key={id}>
            {i > 0 && ', '}
            <PersonLink contestId={contestId} person={people.get(id)} />
          </span>
        ))}
        {folded > 0 ? (
          <button
            type="button"
            className="ml-1 text-muted-foreground hover:text-foreground hover:underline"
            onClick={() => setOpen(true)}
          >
            {t('integrity.shared.more', { count: folded + hidden })}
          </button>
        ) : (
          hidden > 0 && (
            <span className="text-muted-foreground">
              {' '}
              {t('integrity.shared.more', { count: hidden })}
            </span>
          )
        )}
      </div>
      {group.user_ids.length === 2 && (
        <Link
          to={`/contests/${contestId}/integrity/${a}?with=${b}`}
          className="shrink-0 text-xs font-medium text-primary hover:underline"
        >
          {t('integrity.compare.pair')}
        </Link>
      )}
    </li>
  );
}
