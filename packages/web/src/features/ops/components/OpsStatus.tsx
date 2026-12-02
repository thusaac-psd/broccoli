import { useAuth } from '@broccoli/web-sdk/auth';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Button } from '@broccoli/web-sdk/ui';
import {
  AlertOctagon,
  AlertTriangle,
  ArrowRight,
  CheckCircle2,
} from 'lucide-react';
import { Link } from 'react-router';

import type { OpsAlert } from '@/features/system/types';

import { alertPresentation, type OpsTab } from '../alerts';
import { useDuration } from '../use-duration';

/**
 * The answer to "is everything all right?" at a glance: all clear, or each
 * thing that needs an admin, worst first, with what it means and where to
 * act on it.
 */
export function OpsStatus({
  alerts,
  onOpenTab,
}: {
  alerts: readonly OpsAlert[];
  onOpenTab: (tab: OpsTab) => void;
}) {
  const { t } = useTranslation();
  const duration = useDuration();
  const { user } = useAuth();
  const may = (permission: string) => !!user?.permissions.includes(permission);

  if (alerts.length === 0) {
    return (
      <section
        role="status"
        className="flex items-center gap-3 rounded-lg border border-emerald-600/30 bg-emerald-50 px-4 py-3 dark:bg-emerald-950/30"
      >
        <CheckCircle2
          className="h-6 w-6 shrink-0 text-emerald-600 dark:text-emerald-400"
          aria-hidden
        />
        <div>
          <p className="font-semibold text-emerald-900 dark:text-emerald-100">
            {t('ops.status.clear')}
          </p>
          <p className="text-sm text-emerald-900/80 dark:text-emerald-100/80">
            {t('ops.status.clearHint')}
          </p>
        </div>
      </section>
    );
  }

  const critical = alerts.some((a) => a.severity === 'critical');
  return (
    <section
      aria-label={t('ops.status.attention', { count: alerts.length })}
      className={`overflow-hidden rounded-lg border ${
        critical ? 'border-destructive/50' : 'border-amber-500/50'
      }`}
    >
      {/* Only the headline is announced: the list's figures change every
          refresh and would keep a screen reader talking. */}
      <h2
        role="status"
        className={`px-4 py-2 text-sm font-semibold ${
          critical
            ? 'bg-destructive text-destructive-foreground'
            : 'bg-amber-100 text-amber-950 dark:bg-amber-900/60 dark:text-amber-50'
        }`}
      >
        {t('ops.status.attention', { count: alerts.length })}
      </h2>
      <ul className="divide-y">
        {alerts.map((alert) => {
          const presented = alertPresentation(alert.kind);
          const { title, hint } = presented;
          const action =
            presented.action &&
            ('tab' in presented.action || may(presented.action.permission))
              ? presented.action
              : undefined;
          const params = {
            count: alert.count ?? 0,
            duration: duration(alert.seconds ?? 0),
          };
          const isCritical = alert.severity === 'critical';
          const Icon = isCritical ? AlertOctagon : AlertTriangle;
          return (
            <li
              key={alert.kind}
              className="flex flex-wrap items-start gap-x-3 gap-y-2 bg-card px-4 py-3"
            >
              <Icon
                className={`mt-0.5 h-5 w-5 shrink-0 ${
                  isCritical
                    ? 'text-destructive'
                    : 'text-amber-600 dark:text-amber-400'
                }`}
                aria-label={t(
                  isCritical ? 'ops.severity.critical' : 'ops.severity.warning',
                )}
              />
              <div className="min-w-0 flex-1">
                <p className="font-medium">{t(title, params)}</p>
                <p className="text-sm text-muted-foreground">
                  {t(hint, params)}
                </p>
              </div>
              {action && (
                <div className="w-full pl-8 sm:w-auto sm:pl-0">
                  {'tab' in action ? (
                    <Button
                      variant="outline"
                      size="sm"
                      onClick={() => onOpenTab(action.tab)}
                    >
                      {t(action.label)}
                      <ArrowRight className="ml-1 h-3.5 w-3.5" aria-hidden />
                    </Button>
                  ) : (
                    <Button variant="outline" size="sm" asChild>
                      <Link to={action.to}>
                        {t(action.label)}
                        <ArrowRight className="ml-1 h-3.5 w-3.5" aria-hidden />
                      </Link>
                    </Button>
                  )}
                </div>
              )}
            </li>
          );
        })}
      </ul>
    </section>
  );
}
