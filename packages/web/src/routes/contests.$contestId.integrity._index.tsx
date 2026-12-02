import type { ApiSchemas } from '@broccoli/web-sdk/api';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Slot } from '@broccoli/web-sdk/slot';
import {
  Badge,
  EmptyState,
  PaginatedList,
  Popover,
  PopoverContent,
  PopoverTrigger,
  QueryView,
  Skeleton,
  Tabs,
  TabsContent,
  TabsList,
  TabsTrigger,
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
} from '@/features/integrity/components/parts';
import {
  flagKey,
  type FlagKind,
  flagLabel,
  flagTone,
} from '@/features/integrity/display';
import {
  useActivitySummary,
  useAddressPeople,
  useCanReviewActivity,
  useFlaggedPage,
  useSharedAddressPage,
} from '@/features/integrity/hooks';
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
  const summary = useActivitySummary(contestId);
  const [kind, setKind] = useState<FlagKind | null>(null);

  if (!allowed) return <Unauthorized />;

  return (
    <PageLayout
      pageId="contest-integrity"
      title={t('integrity.title')}
      subtitle={t('integrity.subtitle')}
      icon={<ShieldCheck className="h-6 w-6 text-primary" />}
    >
      {/* A reviewer arrives with a name (an appeal, a report) or to triage:
          the search comes first, the leads right under it. */}
      <div className="flex flex-wrap items-center gap-x-4 gap-y-2">
        <div className="w-full sm:max-w-md">
          <ParticipantSearch
            contestId={contestId}
            autoFocus
            placeholder={t('integrity.search.placeholder')}
            onSelect={(person) =>
              navigate(`/contests/${contestId}/integrity/${person.id}`)
            }
          />
        </div>
        {summary.data && (
          <span className="text-xs text-muted-foreground sm:ml-auto">
            {t('integrity.leads.ofParticipants', {
              count: summary.data.participant_count,
            })}
          </span>
        )}
      </div>

      <QueryView
        query={summary}
        loading={
          <div className="space-y-3">
            {SKELETON_ROWS.map((k) => (
              <Skeleton key={k} className="h-10 w-full" />
            ))}
          </div>
        }
      >
        {(data) => (
          <Tabs defaultValue="leads" className="space-y-3">
            <TabsList>
              <TabsTrigger value="leads" className="gap-1.5">
                {t('integrity.leads.title')}
                <Badge variant="secondary">{data.flagged_count}</Badge>
              </TabsTrigger>
              <TabsTrigger value="shared" className="gap-1.5">
                <Network className="size-3.5" aria-hidden />
                {t('integrity.shared.title')}
                <Badge variant="secondary">{data.shared_address_count}</Badge>
              </TabsTrigger>
              {data.shared_network_count > 0 && (
                <TabsTrigger value="networks" className="gap-1.5">
                  {t('integrity.shared.networksTab')}
                  <Badge variant="secondary">{data.shared_network_count}</Badge>
                </TabsTrigger>
              )}
            </TabsList>

            <TabsContent value="leads" className="mt-0 space-y-3">
              {data.flagged_count === 0 ? (
                <EmptyState icon={<Sparkles className="size-5" />}>
                  {t('integrity.leads.none')}
                </EmptyState>
              ) : (
                <>
                  <div
                    className="flex flex-wrap gap-1.5"
                    role="group"
                    aria-label={t('integrity.leads.filter')}
                  >
                    <FilterChip
                      active={kind === null}
                      onClick={() => setKind(null)}
                      label={t('integrity.leads.all')}
                      count={data.flagged_count}
                    />
                    {FLAG_KINDS.filter((k) => data.flag_counts[k] > 0).map(
                      (k) => (
                        <FilterChip
                          key={k}
                          active={kind === k}
                          onClick={() => setKind(kind === k ? null : k)}
                          label={flagLabel(t, k)}
                          count={data.flag_counts[k]}
                          tone={flagTone(k)}
                        />
                      ),
                    )}
                  </div>
                  <FlaggedList
                    key={kind ?? 'all'}
                    contestId={contestId}
                    kind={kind}
                  />
                </>
              )}
            </TabsContent>

            <TabsContent value="shared" className="mt-0 space-y-3">
              <p className="text-sm text-muted-foreground">
                {t('integrity.shared.description', {
                  max: data.small_group_max,
                })}
              </p>
              {data.shared_address_count === 0 ? (
                <p className="text-sm text-muted-foreground">
                  {t('integrity.shared.none')}
                </p>
              ) : (
                <AddressList contestId={contestId} networks={false} />
              )}
            </TabsContent>

            {data.shared_network_count > 0 && (
              <TabsContent value="networks" className="mt-0 space-y-3">
                <p className="text-sm text-muted-foreground">
                  {t('integrity.shared.networksHint', {
                    max: data.small_group_max,
                  })}
                </p>
                <AddressList contestId={contestId} networks />
              </TabsContent>
            )}
          </Tabs>
        )}
      </QueryView>

      <Slot
        name="contest.integrity.sections"
        className="flex flex-col gap-4"
        slotProps={{ contestId }}
      />

      <p className="text-xs text-muted-foreground">{t('integrity.privacy')}</p>
    </PageLayout>
  );
}

/** Flags shown on one row of the leads list before "N more leads". */
const ROW_FLAGS = 3;

/** The participants with leads of `kind` (or any), a page at a time. */
function FlaggedList({
  contestId,
  kind,
}: {
  contestId: number;
  kind: FlagKind | null;
}) {
  const { t } = useTranslation();
  const [page, setPage] = useState(1);
  const query = useFlaggedPage(contestId, kind, page);
  const people = usePeople(query.data?.people);
  return (
    <QueryView query={query} loading={<ListSkeleton />}>
      {(data) => (
        <PaginatedList
          items={data.data}
          pagination={data.pagination}
          onPageChange={setPage}
          loading={query.isFetching}
        >
          {(rows) => (
            <ul className="divide-y rounded-md border">
              {rows.map((p) => {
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
          )}
        </PaginatedList>
      )}
    </QueryView>
  );
}

/** The people a page names, by id. */
function usePeople(
  list: readonly ActivityUser[] | undefined,
): ReadonlyMap<number, ActivityUser> {
  return useMemo(() => new Map((list ?? []).map((p) => [p.id, p])), [list]);
}

function ListSkeleton() {
  return (
    <div className="space-y-2">
      {SKELETON_ROWS.map((k) => (
        <Skeleton key={k} className="h-12 w-full" />
      ))}
    </div>
  );
}

type AddressGroup = ApiSchemas['SharedAddress'];

/** Shared IPs (or shared networks), a page at a time. */
function AddressList({
  contestId,
  networks,
}: {
  contestId: number;
  networks: boolean;
}) {
  const [page, setPage] = useState(1);
  const query = useSharedAddressPage(contestId, networks, page);
  const people = usePeople(query.data?.people);
  return (
    <QueryView query={query} loading={<ListSkeleton />}>
      {(data) => (
        <PaginatedList
          items={data.data}
          pagination={data.pagination}
          onPageChange={setPage}
          loading={query.isFetching}
        >
          {(rows) => (
            <ul className="divide-y rounded-md border">
              {rows.map((group) => (
                <AddressRow
                  key={group.address}
                  contestId={contestId}
                  group={group}
                  people={people}
                />
              ))}
            </ul>
          )}
        </PaginatedList>
      )}
    </QueryView>
  );
}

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
  const rest = group.user_count - group.user_ids.length;
  return (
    <li className="flex flex-col gap-2 p-3 sm:flex-row sm:items-center">
      <div className="flex items-center gap-2 sm:w-56 sm:shrink-0">
        <AddressChip address={group.address} />
        <span className="text-xs text-muted-foreground">
          {t('integrity.shared.accounts', { count: group.user_count })}
        </span>
      </div>
      <div className="min-w-0 flex-1 text-sm leading-6">
        {group.user_ids.map((id, i) => (
          <span key={id}>
            {i > 0 && t('integrity.list.separator')}
            <PersonLink contestId={contestId} person={people.get(id)} />
          </span>
        ))}
        {rest > 0 && (
          <AddressPeople
            contestId={contestId}
            address={group.address}
            label={t('integrity.shared.more', { count: rest })}
          />
        )}
      </div>
      {group.user_count === 2 && b !== undefined && (
        <Link
          to={`/contests/${contestId}/integrity/${a}?with=${b}`}
          className="shrink-0 text-xs font-medium text-primary hover:underline"
        >
          {t('integrity.compare.short')}
        </Link>
      )}
    </li>
  );
}

/** Everyone seen at an address, a page at a time, behind "and N more". */
function AddressPeople({
  contestId,
  address,
  label,
}: {
  contestId: number;
  address: string;
  label: string;
}) {
  const [open, setOpen] = useState(false);
  const [page, setPage] = useState(1);
  const query = useAddressPeople(contestId, address, page, open);
  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverTrigger asChild>
        <button
          type="button"
          className="ml-1 text-muted-foreground hover:text-foreground hover:underline"
        >
          {label}
        </button>
      </PopoverTrigger>
      <PopoverContent align="start" className="w-80">
        <div className="mb-2">
          <AddressChip address={address} />
        </div>
        <QueryView query={query} loading={<ListSkeleton />}>
          {(data) => (
            <PaginatedList
              items={data.data}
              pagination={data.pagination}
              onPageChange={setPage}
              loading={query.isFetching}
            >
              {(rows) => (
                <ul className="max-h-80 space-y-1 overflow-y-auto text-sm">
                  {rows.map((person) => (
                    <li key={person.id} className="flex items-baseline gap-2">
                      <PersonLink contestId={contestId} person={person} />
                      <span className="truncate text-xs text-muted-foreground">
                        @{person.username}
                      </span>
                    </li>
                  ))}
                </ul>
              )}
            </PaginatedList>
          )}
        </QueryView>
      </PopoverContent>
    </Popover>
  );
}
