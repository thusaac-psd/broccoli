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
                    <ul className="divide-y rounded-md border">
                      {shown.map((p) => {
                        const person = people.get(p.user_id);
                        return (
                          <li
                            key={p.user_id}
                            className="group flex flex-col gap-2 p-3 sm:flex-row sm:items-start"
                          >
                            <div className="min-w-0 sm:w-48 sm:shrink-0">
                              <PersonLink
                                contestId={contestId}
                                person={person}
                              />
                              {person && (
                                <p className="truncate text-xs text-muted-foreground">
                                  @{person.username}
                                </p>
                              )}
                            </div>
                            <div className="min-w-0 flex-1 space-y-1.5">
                              {p.flags.map((flag) => (
                                <FlagLine
                                  key={flagKey(flag)}
                                  flag={flag}
                                  contestId={contestId}
                                  subjectId={p.user_id}
                                  people={people}
                                  compact
                                />
                              ))}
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
                        <ul className="divide-y rounded-md border">
                          {small.map((group) => (
                            <AddressRow
                              key={group.address}
                              contestId={contestId}
                              group={group}
                              people={people}
                            />
                          ))}
                        </ul>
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
                          <ul className="divide-y border-t">
                            {networks.map((group) => (
                              <AddressRow
                                key={group.address}
                                contestId={contestId}
                                group={group}
                                people={people}
                              />
                            ))}
                          </ul>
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
  group: {
    address: string;
    user_ids: number[];
    user_count: number;
  };
  people: ReadonlyMap<number, ActivityUser>;
}) {
  const { t } = useTranslation();
  const [a, b] = group.user_ids;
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
        {group.user_ids.map((id, i) => (
          <span key={id}>
            {i > 0 && ', '}
            <PersonLink contestId={contestId} person={people.get(id)} />
          </span>
        ))}
        {hidden > 0 && (
          <span className="text-muted-foreground">
            {' '}
            {t('integrity.shared.more', { count: hidden })}
          </span>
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
