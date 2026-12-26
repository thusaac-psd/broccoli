import { useApiClient } from '@broccoli/web-sdk/api';
import { useAuth } from '@broccoli/web-sdk/auth';
import { loadedData, useQueryState } from '@broccoli/web-sdk/hooks';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { useLiveQuery } from '@broccoli/web-sdk/live';
import { CONTEST_MANAGE, SYSTEM_VIEW } from '@broccoli/web-sdk/permissions';
import { useEffect, useRef } from 'react';
import { useLocation, useNavigate } from 'react-router';

import {
  OPS_WATCH_POLL_MS,
  useSystemOverview,
} from '@/features/system/hooks/useSystemOverview';
import type { JudgingHold, OpsAlert } from '@/features/system/types';

import {
  alertPresentation,
  alertTarget,
  newAlerts,
  type SeenAlerts,
  seenAlerts,
} from '../alerts';
import { activeAlertCount, notifyPrefs } from '../browser-store';
import { playAlertTone, showDesktopNotification } from '../notify';
import { type StaffAlerts, staffAlertsQuery } from '../staff-alerts';
import { useDuration } from '../use-duration';
import { HoldBanners } from './HoldBanner';

export const OPS_PATH = '/admin/system';

/**
 * The alerts that need the viewer, as the server decides them for their
 * permissions, and the judging holds in force: an operator's from the
 * overview, a judge's from `GET /alerts`. `undefined` until the first answer,
 * and for a viewer no alert is for.
 */
function useStaffAlerts(
  notifying: boolean,
): { alerts: OpsAlert[]; holds: JudgingHold[] } | undefined {
  const { user } = useAuth();
  const apiClient = useApiClient();
  const operator = !!user?.permissions.includes(SYSTEM_VIEW);
  const judge = !operator && !!user?.permissions.includes(CONTEST_MANAGE);
  // A failed refresh keeps the last figures: the badge and banners stay
  // until the server says otherwise.
  const overview = loadedData(
    useQueryState(
      useSystemOverview({
        enabled: operator,
        every: OPS_WATCH_POLL_MS,
        inBackground: notifying,
      }),
    ),
  );
  const own = loadedData(
    useQueryState(
      useLiveQuery<StaffAlerts>({
        ...staffAlertsQuery(apiClient),
        enabled: judge,
        pace: OPS_WATCH_POLL_MS,
        live: {
          pollOnly:
            "a question's alert turns on how long it has waited, which grows with time",
        },
        refetchIntervalInBackground: notifying,
      }),
    ),
  );
  if (operator) return overview;
  return judge ? own : undefined;
}

/**
 * What a staff member keeps in sight on every page: the alerts their
 * permissions cover (an operator's on the platform, a judge's questions
 * waiting) in the tab title and the sidebar, a tone or desktop
 * notification for each piece of news when they asked for it, and, for who
 * may release them, the judging holds in force. Renders the hold banners; nothing
 * for anyone else.
 */
export function OpsWatch() {
  const { t } = useTranslation();
  const duration = useDuration();
  const navigate = useNavigate();
  const { pathname } = useLocation();
  const prefs = notifyPrefs.use();
  const notifying = prefs.sound || prefs.desktop;
  const data = useStaffAlerts(notifying);
  const seen = useRef<SeenAlerts | null>(null);
  const onOpsPage = pathname.startsWith(OPS_PATH);

  useEffect(() => {
    activeAlertCount.set(data ? data.alerts.length : 0);
  }, [data]);
  useEffect(() => () => activeAlertCount.set(0), []);

  useEffect(() => {
    if (!data) return;
    const fresh = seen.current ? newAlerts(seen.current, data.alerts) : [];
    // What was already wrong when the app opened is on screen, not news.
    seen.current = seenAlerts(data.alerts);
    if (fresh.length === 0 || !notifying) return;
    const critical = fresh.some((a) => a.severity === 'critical');
    if (prefs.sound) playAlertTone(critical);
    if (prefs.desktop) {
      for (const alert of fresh) {
        const { title, hint } = alertPresentation(alert);
        const params = {
          count: alert.count ?? 0,
          duration: duration(alert.seconds ?? 0),
        };
        showDesktopNotification(
          alert.kind,
          t(title, params),
          t(hint, params),
          () => navigate(alertTarget(alert, OPS_PATH)),
        );
      }
    }
  }, [data, notifying, prefs.sound, prefs.desktop, t, duration, navigate]);

  if (!data || onOpsPage || data.holds.length === 0) return null;
  return (
    <div className="px-4 pt-4 md:px-6">
      <HoldBanners holds={data.holds} showOpsLink />
    </div>
  );
}
