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
        className="flex flex-wrap items-center gap-x-2 gap-y-1 text-sm"
      >
        <CheckCircle2
          className="h-4 w-4 shrink-0 text-emerald-600 dark:text-emerald-400"
          aria-hidden
        />
        <span className="font-medium">{t('ops.status.clear')}</span>
        <span className="text-muted-foreground">
          {t('ops.status.clearHint')}
        </span>
      </section>
    );
  }

  return (
    <section
      aria-label={t('ops.status.attention', { count: alerts.length })}
      className="space-y-2"
    >
      {/* Only the headline is announced: the list's figures change every
          refresh and would keep a screen reader talking. */}
      <h2 role="status" className="text-sm font-semibold">
        {t('ops.status.attention', { count: alerts.length })}
      </h2>
      <ul className="divide-y overflow-hidden rounded-lg border bg-card">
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
              className={`flex flex-wrap items-center gap-x-3 gap-y-2 border-l-2 px-4 py-2.5 ${
                isCritical ? 'border-l-destructive' : 'border-l-amber-500'
              }`}
            >
              <Icon
                className={`h-4 w-4 shrink-0 ${
                  isCritical
                    ? 'text-destructive'
                    : 'text-amber-600 dark:text-amber-400'
                }`}
                aria-label={t(
                  isCritical ? 'ops.severity.critical' : 'ops.severity.warning',
                )}
              />
              <div className="min-w-0 flex-1">
                <p className="text-sm font-medium">{t(title, params)}</p>
                <p className="text-xs text-muted-foreground">
                  {t(hint, params)}
                </p>
              </div>
              {action && (
                <div className="w-full pl-7 sm:w-auto sm:pl-0">
                  {'tab' in action ? (
                    <Button
                      variant="ghost"
                      size="sm"
                      onClick={() => onOpenTab(action.tab)}
                    >
                      {t(action.label)}
                      <ArrowRight className="ml-1 h-3.5 w-3.5" aria-hidden />
                    </Button>
                  ) : (
                    <Button variant="ghost" size="sm" asChild>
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
