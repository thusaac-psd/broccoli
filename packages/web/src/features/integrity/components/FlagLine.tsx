import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Button } from '@broccoli/web-sdk/ui';
import {
  GitCompareArrows,
  KeyRound,
  MonitorSmartphone,
  ShieldAlert,
  Users,
} from 'lucide-react';
import { Fragment, type ReactNode } from 'react';
import { Link } from 'react-router';

import { type FlagKind, flagTone } from '../display';
import type { ActivityFlag } from '../timeline-model';
import { type ActivityUser, AddressChip, ClockTime, PersonLink } from './parts';

const ICONS: Record<FlagKind, typeof Users> = {
  concurrent_addresses: MonitorSmartphone,
  shared_address: Users,
  failed_sign_ins: KeyRound,
  session_revoked: ShieldAlert,
};

/**
 * One flag as a sentence with its evidence: the addresses (which narrow the
 * timeline when `onAddress` is given), the people (linked, with a
 * side-by-side comparison), and when it happened (`onJump` scrolls the
 * timeline there).
 */
export function FlagLine({
  flag,
  contestId,
  subjectId,
  people,
  onAddress,
  activeAddress,
  onJump,
  compact,
}: {
  flag: ActivityFlag;
  contestId: number;
  /** Whose flag this is, for the comparison links. */
  subjectId: number;
  people: ReadonlyMap<number, ActivityUser>;
  onAddress?: (address: string) => void;
  activeAddress?: string | null;
  onJump?: (at: number) => void;
  /** One line, for a list of many contestants. */
  compact?: boolean;
}) {
  const { t } = useTranslation();
  const Icon = ICONS[flag.kind];

  let body: ReactNode;
  let jumpTo: number | null = null;
  switch (flag.kind) {
    case 'concurrent_addresses': {
      jumpTo = new Date(flag.from).getTime();
      body = (
        <>
          <span>
            {t('integrity.flag.concurrent.text', {
              count: flag.addresses.length,
            })}
          </span>{' '}
          <span className="text-muted-foreground">
            <ClockTime at={new Date(flag.from).getTime()} />
            {' – '}
            <ClockTime at={new Date(flag.to).getTime()} />
          </span>
          <span className="inline-flex flex-wrap gap-1 align-middle">
            {flag.addresses.map((address) => (
              <AddressChip
                key={address}
                address={address}
                onSelect={onAddress}
                active={activeAddress === address}
              />
            ))}
          </span>
        </>
      );
      break;
    }
    case 'shared_address': {
      const others = flag.others.map((id) => people.get(id));
      body = (
        <>
          <span>{t('integrity.flag.shared.text')}</span>{' '}
          <AddressChip
            address={flag.address}
            onSelect={onAddress}
            active={activeAddress === flag.address}
          />{' '}
          <span>{t('integrity.flag.shared.with')}</span>{' '}
          {others.map((person, i) => (
            <Fragment key={flag.others[i]}>
              {i > 0 && ', '}
              <PersonLink contestId={contestId} person={person} />
              {!compact && person && (
                <Button
                  asChild
                  variant="ghost"
                  size="sm"
                  className="ml-1 h-6 px-1.5 text-xs"
                >
                  <Link
                    to={`/contests/${contestId}/integrity/${subjectId}?with=${person.id}`}
                  >
                    <GitCompareArrows className="size-3" aria-hidden />
                    {t('integrity.compare.short')}
                  </Link>
                </Button>
              )}
            </Fragment>
          ))}
        </>
      );
      break;
    }
    case 'failed_sign_ins':
      jumpTo = new Date(flag.last_at).getTime();
      body = (
        <>
          <span>{t('integrity.flag.failed.text', { count: flag.count })}</span>{' '}
          <span className="text-muted-foreground">
            {t('integrity.flag.failed.last')}{' '}
            <ClockTime at={new Date(flag.last_at).getTime()} />
          </span>
        </>
      );
      break;
    case 'session_revoked':
      jumpTo = new Date(flag.at).getTime();
      body = (
        <>
          <span>{t('integrity.flag.revoked.text')}</span>{' '}
          <span className="text-muted-foreground">
            <ClockTime at={new Date(flag.at).getTime()} />
          </span>
        </>
      );
      break;
    default:
      flag satisfies never;
  }

  return (
    <div className="flex items-start gap-2 text-sm">
      <Icon
        className={`mt-0.5 size-4 shrink-0 ${flagTone(flag.kind)}`}
        aria-hidden
      />
      <div className="min-w-0 flex-1 space-x-1 leading-6">{body}</div>
      {onJump && jumpTo !== null && (
        <Button
          variant="ghost"
          size="sm"
          className="h-6 shrink-0 px-2 text-xs"
          onClick={() => onJump(jumpTo)}
        >
          {t('integrity.flag.showOnTimeline')}
        </Button>
      )}
    </div>
  );
}
