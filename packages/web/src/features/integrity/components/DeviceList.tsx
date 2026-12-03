import { useTranslation } from '@broccoli/web-sdk/i18n';
import { ShowMoreList } from '@broccoli/web-sdk/ui';
import { cn } from '@broccoli/web-sdk/utils';

import { clientText, deviceLabel, PERSON_TONES } from '../display';
import { type Device, summarizeClient } from '../timeline-model';
import { AddressChip, ClientIcon, ClockTime, DeviceDot } from './parts';

/**
 * Each login session as a compact row: its colour on the timeline, client,
 * how it logged in, the IPs it used, and whether it is still open.
 */
export function DeviceList({
  devices,
  names,
  sharedAddresses,
  activeAddress,
  onAddress,
  onJump,
}: {
  devices: Device[];
  /** The two people's names when comparing, else `null`. */
  names: string[] | null;
  sharedAddresses: ReadonlySet<string>;
  activeAddress: string | null;
  onAddress: (address: string) => void;
  onJump: (at: string) => void;
}) {
  const { t } = useTranslation();
  if (devices.length === 0) {
    return (
      <p className="text-sm text-muted-foreground">
        {t('integrity.device.none')}
      </p>
    );
  }
  return (
    <ShowMoreList items={devices} limit={6} step={20}>
      {(shown) => (
        <ul className="divide-y">
          {shown.map((device) => (
            <li
              key={`${device.person}-${device.session_id ?? 'none'}`}
              className="space-y-1 py-2 text-sm first:pt-0"
            >
              <div className="flex items-center gap-2">
                <DeviceDot device={device} />
                <span className="font-medium">{deviceLabel(t, device)}</span>
                {names && (
                  <span
                    className={cn(
                      'truncate text-xs font-medium',
                      PERSON_TONES[device.person].text,
                    )}
                  >
                    {names[device.person]}
                  </span>
                )}
                <span className="ml-auto shrink-0 text-xs text-muted-foreground">
                  {status(t, device)}
                </span>
              </div>
              <div className="flex items-center gap-1.5 text-xs text-muted-foreground">
                <ClientIcon userAgent={device.user_agent} />
                <span className="truncate text-foreground">
                  {clientText(t, summarizeClient(device.user_agent))}
                </span>
                {device.via && (
                  <span className="shrink-0">
                    ·{' '}
                    {device.via === 'device'
                      ? t('integrity.device.viaDevice')
                      : t('integrity.device.viaPassword')}
                  </span>
                )}
              </div>
              {device.addresses.length > 0 && (
                <div className="flex flex-wrap gap-1">
                  {device.addresses.map((address) => (
                    <AddressChip
                      key={address}
                      address={address}
                      shared={sharedAddresses.has(address)}
                      active={activeAddress === address}
                      onSelect={onAddress}
                    />
                  ))}
                </div>
              )}
              <div className="flex flex-wrap gap-x-3 text-xs text-muted-foreground">
                {device.signed_in_at ? (
                  <button
                    type="button"
                    className="hover:text-foreground hover:underline"
                    onClick={() => onJump(device.signed_in_at!)}
                  >
                    {t('integrity.device.signedInAt')}{' '}
                    <ClockTime at={new Date(device.signed_in_at).getTime()} />
                  </button>
                ) : device.session_id !== null ? (
                  <span>{t('integrity.device.signedInBefore')}</span>
                ) : null}
                {device.ended_at && (
                  <button
                    type="button"
                    className="hover:text-foreground hover:underline"
                    onClick={() => onJump(device.ended_at!)}
                  >
                    {t('integrity.device.endedAt')}{' '}
                    <ClockTime at={new Date(device.ended_at).getTime()} />
                  </button>
                )}
                <span>
                  {t('integrity.device.submissions', {
                    count: device.submissions,
                  })}
                </span>
              </div>
            </li>
          ))}
        </ul>
      )}
    </ShowMoreList>
  );
}

function status(
  t: ReturnType<typeof useTranslation>['t'],
  device: Device,
): string {
  if (device.session_id === null) return t('integrity.device.noSession');
  switch (device.ended_how) {
    case 'signed_out':
      return t('integrity.device.signedOut');
    case 'session_revoked':
      return t('integrity.device.revoked');
    case null:
    case undefined:
      return t('integrity.device.open');
    default:
      return device.ended_how satisfies never;
  }
}
