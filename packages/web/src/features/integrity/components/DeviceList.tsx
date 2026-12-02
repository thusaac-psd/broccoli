import { useTranslation } from '@broccoli/web-sdk/i18n';
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from '@broccoli/web-sdk/ui';
import { cn } from '@broccoli/web-sdk/utils';
import { MonitorSmartphone } from 'lucide-react';

import { clientText, deviceLabel, PERSON_TONES } from '../display';
import { useShowMore } from '../show-more';
import { type Device, summarizeClient } from '../timeline-model';
import {
  AddressChip,
  ClientIcon,
  ClockTime,
  DeviceDot,
  ShowMore,
} from './parts';

/**
 * Every sign-in session the timeline covers, as the devices a reviewer
 * thinks in: how it signed in, what client it was, where it was seen, and
 * whether it is still open. Each has the colour its timeline entries carry.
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
  onJump: (at: number) => void;
}) {
  const { t } = useTranslation();
  const page = useShowMore(devices, 6);
  return (
    <Card>
      <CardHeader className="pb-3">
        <CardTitle className="flex items-center gap-2 text-base">
          <MonitorSmartphone className="size-4" aria-hidden />
          {t('integrity.device.title')}
        </CardTitle>
        <CardDescription>{t('integrity.device.description')}</CardDescription>
      </CardHeader>
      <CardContent>
        {devices.length === 0 ? (
          <p className="text-sm text-muted-foreground">
            {t('integrity.device.none')}
          </p>
        ) : (
          <ul className="grid gap-2 md:grid-cols-2">
            {page.visible.map((device) => {
              const client = summarizeClient(device.userAgent);
              return (
                <li
                  key={`${device.person}-${device.sessionId ?? 'none'}`}
                  className={cn(
                    'rounded-md border p-3 text-sm',
                    names && 'ring-1 ring-inset',
                    names && PERSON_TONES[device.person].ring,
                  )}
                >
                  <div className="flex items-center gap-2">
                    <DeviceDot device={device} />
                    <span className="font-medium">
                      {deviceLabel(t, device)}
                    </span>
                    {names && (
                      <span
                        className={cn(
                          'text-xs font-medium',
                          PERSON_TONES[device.person].text,
                        )}
                      >
                        {names[device.person]}
                      </span>
                    )}
                    <span className="ml-auto text-xs text-muted-foreground">
                      {device.ended
                        ? device.ended.how === 'signed_out'
                          ? t('integrity.device.signedOut')
                          : t('integrity.device.revoked')
                        : device.sessionId === null
                          ? t('integrity.device.noSession')
                          : t('integrity.device.open')}
                    </span>
                  </div>
                  <div className="mt-2 flex items-center gap-1.5 text-muted-foreground">
                    <ClientIcon userAgent={device.userAgent} />
                    <span className="text-foreground">
                      {clientText(t, client)}
                    </span>
                    {device.via && (
                      <span>
                        ·{' '}
                        {device.via === 'device'
                          ? t('integrity.device.viaDevice')
                          : t('integrity.device.viaPassword')}
                      </span>
                    )}
                  </div>
                  <div className="mt-1.5 flex flex-wrap items-center gap-1">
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
                  <div className="mt-2 flex flex-wrap gap-x-3 gap-y-1 text-xs text-muted-foreground">
                    {device.signedInAt !== null ? (
                      <button
                        type="button"
                        className="hover:text-foreground hover:underline"
                        onClick={() => onJump(device.signedInAt!)}
                      >
                        {t('integrity.device.signedInAt')}{' '}
                        <ClockTime at={device.signedInAt} />
                      </button>
                    ) : device.sessionId !== null ? (
                      <span>{t('integrity.device.signedInBefore')}</span>
                    ) : null}
                    {device.ended && (
                      <button
                        type="button"
                        className="hover:text-foreground hover:underline"
                        onClick={() => onJump(device.ended!.at)}
                      >
                        {t('integrity.device.endedAt')}{' '}
                        <ClockTime at={device.ended.at} />
                      </button>
                    )}
                    <span>
                      {t('integrity.device.submissions', {
                        count: device.submissions,
                      })}
                    </span>
                  </div>
                </li>
              );
            })}
          </ul>
        )}
        <ShowMore state={page} className="mt-3" />
      </CardContent>
    </Card>
  );
}
