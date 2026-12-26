import { useTranslation } from '@broccoli/web-sdk/i18n';
import {
  Button,
  Label,
  Popover,
  PopoverContent,
  PopoverTrigger,
  Switch,
} from '@broccoli/web-sdk/ui';
import { Bell, BellRing } from 'lucide-react';
import { useState } from 'react';

import { notifyPrefs } from '../browser-store';
import {
  desktopSupport,
  playAlertTone,
  requestDesktopPermission,
  showDesktopNotification,
} from '../notify';

/** How this browser tells its admin about a new alert, chosen per browser:
 * the laptop on the ops desk beeps, a phone in a pocket does not. */
export function NotifyMenu() {
  const { t } = useTranslation();
  const prefs = notifyPrefs.use();
  const [support, setSupport] = useState(desktopSupport);
  const on = prefs.sound || prefs.desktop;
  const Icon = on ? BellRing : Bell;

  async function setDesktop(desktop: boolean) {
    if (desktop && !(await requestDesktopPermission())) {
      setSupport(desktopSupport());
      return;
    }
    notifyPrefs.set({ ...notifyPrefs.get(), desktop });
  }

  return (
    <Popover onOpenChange={(open) => open && setSupport(desktopSupport())}>
      <PopoverTrigger asChild>
        <Button variant={on ? 'secondary' : 'outline'} size="sm">
          <Icon className="mr-1.5 h-4 w-4" aria-hidden />
          {t('ops.notify.button')}
        </Button>
      </PopoverTrigger>
      <PopoverContent align="end" className="w-80 space-y-4">
        <div>
          <p className="text-sm font-semibold">{t('ops.notify.title')}</p>
          <p className="mt-1 text-xs text-muted-foreground">
            {t('ops.notify.hint')}
          </p>
        </div>
        <div className="flex items-center justify-between gap-3">
          <Label htmlFor="ops-notify-sound">{t('ops.notify.sound')}</Label>
          <Switch
            id="ops-notify-sound"
            checked={prefs.sound}
            onCheckedChange={(sound) => {
              notifyPrefs.set({ ...notifyPrefs.get(), sound });
              // Turning it on is a click: the one moment a browser lets a
              // page start audio, so the tone is ready for the next alert.
              if (sound) playAlertTone(false);
            }}
          />
        </div>
        <div className="space-y-1">
          <div className="flex items-center justify-between gap-3">
            <Label htmlFor="ops-notify-desktop">
              {t('ops.notify.desktop')}
            </Label>
            <Switch
              id="ops-notify-desktop"
              checked={prefs.desktop && support === 'available'}
              disabled={support !== 'available'}
              onCheckedChange={(desktop) => void setDesktop(desktop)}
            />
          </div>
          {support !== 'available' && (
            <p className="text-xs text-muted-foreground">
              {support === 'blocked'
                ? t('ops.notify.desktopBlocked')
                : t('ops.notify.desktopUnavailable')}
            </p>
          )}
        </div>
        <Button
          variant="outline"
          size="sm"
          className="w-full"
          disabled={!on}
          onClick={() => {
            if (prefs.sound) playAlertTone(true);
            if (prefs.desktop) {
              showDesktopNotification(
                'test',
                t('ops.notify.title'),
                t('ops.notify.testBody'),
                () => undefined,
              );
            }
          }}
        >
          {t('ops.notify.test')}
        </Button>
      </PopoverContent>
    </Popover>
  );
}
