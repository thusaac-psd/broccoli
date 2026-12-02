import { useAuth } from '@broccoli/web-sdk/auth';
import { loadedData, useQueryState } from '@broccoli/web-sdk/hooks';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { SYSTEM_VIEW } from '@broccoli/web-sdk/permissions';
import { useEffect, useRef } from 'react';
import { useLocation, useNavigate } from 'react-router';

import {
  OPS_WATCH_POLL_MS,
  useSystemOverview,
} from '@/features/system/hooks/useSystemOverview';

import { alertKey, alertPresentation, newAlerts } from '../alerts';
import { activeAlertCount, notifyPrefs } from '../browser-store';
import { playAlertTone, showDesktopNotification } from '../notify';
import { useDuration } from '../use-duration';
import { HoldBanners } from './HoldBanner';

export const OPS_PATH = '/admin/system';

/**
 * What an admin who can see the operations view keeps in sight on every
 * page: the judging holds in force, the alert count in the tab title and
 * the sidebar, and (when they asked for it) a tone or desktop notification
 * for each new alert. Renders the hold banners; nothing for anyone else.
 */
export function OpsWatch() {
  const { user } = useAuth();
  const canView = !!user?.permissions.includes(SYSTEM_VIEW);
  return canView ? <Watching /> : null;
}

function Watching() {
  const { t } = useTranslation();
  const duration = useDuration();
  const navigate = useNavigate();
  const { pathname } = useLocation();
  const prefs = notifyPrefs.use();
  const notifying = prefs.sound || prefs.desktop;
  // A failed refresh keeps the last figures: the badge and banners stay
  // until the server says otherwise.
  const data = loadedData(
    useQueryState(
      useSystemOverview({ every: OPS_WATCH_POLL_MS, inBackground: notifying }),
    ),
  );
  const seen = useRef<Set<string> | null>(null);
  const onOpsPage = pathname.startsWith(OPS_PATH);

  useEffect(() => {
    activeAlertCount.set(data ? data.alerts.length : 0);
  }, [data]);
  useEffect(() => () => activeAlertCount.set(0), []);

  useEffect(() => {
    if (!data) return;
    const fresh = seen.current ? newAlerts(seen.current, data.alerts) : [];
    // What was already wrong when the app opened is on screen, not news.
    seen.current = new Set(data.alerts.map(alertKey));
    if (fresh.length === 0 || !notifying) return;
    const critical = fresh.some((a) => a.severity === 'critical');
    if (prefs.sound) playAlertTone(critical);
    if (prefs.desktop) {
      const first = fresh[0]!;
      const { title, hint } = alertPresentation(first.kind);
      const params = {
        count: first.count ?? 0,
        duration: duration(first.seconds ?? 0),
      };
      showDesktopNotification(t(title, params), t(hint, params), () =>
        navigate(OPS_PATH),
      );
    }
  }, [data, notifying, prefs.sound, prefs.desktop, t, duration, navigate]);

  if (!data || onOpsPage || data.holds.length === 0) return null;
  return (
    <div className="px-4 pt-4 md:px-6">
      <HoldBanners holds={data.holds} showOpsLink />
    </div>
  );
}
