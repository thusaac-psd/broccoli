import { formatList, pluginName, useTranslation } from '@broccoli/web-sdk/i18n';
import { Badge, ShowMoreList } from '@broccoli/web-sdk/ui';
import { CircleDot, TriangleAlert } from 'lucide-react';
import { Link } from 'react-router';

import type { ServerReadiness } from '@/features/system/types';

interface Props {
  servers: ServerReadiness[];
  /** The servers serve different plugins: a misconfigured fleet. */
  mixed: boolean;
  /** Where a server's recent log is read; no link without it. */
  logsHref?: (serverId: string) => string;
}

/**
 * Each live server: whether the gateway sends it browsers (`GET /readyz`),
 * and the plugins it lacks while another server serves them, which
 * `/readyz` itself never names. A fleet whose servers serve different
 * plugins is shown as misconfigured.
 */
export function ServerReadinessList({ servers, mixed, logsHref }: Props) {
  const { t, lookup, locale } = useTranslation();

  if (servers.length === 0) {
    return (
      <p className="text-sm text-muted-foreground">
        {t('system.servers.empty')}
      </p>
    );
  }

  return (
    <div className="space-y-3">
      {mixed && (
        <p
          role="alert"
          className="flex items-start gap-2 rounded-md border border-destructive/40 bg-destructive/5 p-3 text-sm text-destructive"
        >
          <TriangleAlert className="mt-0.5 h-4 w-4 shrink-0" />
          {t('system.servers.mixed')}
        </p>
      )}
      <ShowMoreList items={servers} limit={20}>
        {(shown) => (
          <ul className="divide-y rounded-lg border bg-card">
            {shown.map((server) => (
              <li key={server.server_id} className="space-y-1 p-3">
                <div className="flex items-center justify-between gap-3">
                  <span
                    className="font-mono text-xs truncate"
                    title={server.server_id}
                  >
                    {server.server_id}
                  </span>
                  <span className="flex shrink-0 items-center gap-2">
                    {logsHref && (
                      <Link
                        to={logsHref(server.server_id)}
                        aria-label={t('system.servers.logsFor', {
                          server: server.server_id,
                        })}
                        className="text-xs font-medium text-primary hover:underline"
                      >
                        {t('system.servers.logs')}
                      </Link>
                    )}
                    {server.ready ? (
                      <Badge
                        variant="outline"
                        className="gap-1 border-emerald-500/40"
                      >
                        <CircleDot className="h-3 w-3 text-emerald-500" />
                        {t('system.servers.ready')}
                      </Badge>
                    ) : (
                      <Badge
                        variant="outline"
                        className="gap-1 border-destructive/40 text-destructive"
                      >
                        <CircleDot className="h-3 w-3" />
                        {t('system.servers.notReady')}
                      </Badge>
                    )}
                  </span>
                </div>
                {server.missing.length > 0 && (
                  <p className="text-xs text-muted-foreground">
                    {t('system.servers.missing', {
                      plugins: formatList(
                        server.missing.map((id) => pluginName(lookup, id)),
                        locale,
                      ),
                    })}
                  </p>
                )}
              </li>
            ))}
          </ul>
        )}
      </ShowMoreList>
    </div>
  );
}
