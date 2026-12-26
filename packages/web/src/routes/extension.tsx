import {
  pluginName,
  usePluginText,
  useTranslation,
} from '@broccoli/web-sdk/i18n';
import {
  type ActivePluginManifest,
  PluginErrorBoundary,
  type RouteConfig,
  usePluginRegistry,
} from '@broccoli/web-sdk/plugin';
import { Button, Skeleton } from '@broccoli/web-sdk/ui';
import { isChunkLoadError } from '@broccoli/web-sdk/utils';
import { Loader2, RotateCcw } from 'lucide-react';
import { useState } from 'react';
import { matchPath, Route, Routes, useLocation } from 'react-router';

import { ErrorCatcher } from '@/components/ErrorCatcher';
import { ContestFrame } from '@/features/contest/components/ContestFrame';
import type { RouteHandle } from '@/lib/route-title';

interface PluginPage {
  route: RouteConfig;
  pluginId: string;
}

/** The page among `plugins` that `pathname` matches, if any. */
function matchPage(
  plugins: Iterable<ActivePluginManifest>,
  pathname: string,
): PluginPage | undefined {
  for (const plugin of plugins) {
    const route = plugin.routes?.find((candidate) =>
      matchPath(
        { path: candidate.path, caseSensitive: false, end: true },
        pathname,
      ),
    );
    if (route) return { route, pluginId: plugin.id };
  }
  return undefined;
}

/**
 * The plugin page the current URL matches: of a loaded plugin (`page`), or
 * of one whose bundle did not load (`failed`).
 */
function useMatchedPluginPage() {
  const { plugins, failedPlugins } = usePluginRegistry();
  const { pathname } = useLocation();
  const page = matchPage(plugins.values(), pathname);
  return {
    page,
    failed: page ? undefined : matchPage(failedPlugins, pathname),
  };
}

/**
 * The contest a plugin page sits under: its route's `:contestId`, the same
 * parameter the host's contest pages take.
 */
function useRouteContestId(path: string | undefined): number | null {
  const { pathname } = useLocation();
  if (!path) return null;
  const raw = matchPath({ path, caseSensitive: false, end: true }, pathname)
    ?.params.contestId;
  const id = Number(raw);
  return raw !== undefined && Number.isSafeInteger(id) && id > 0 ? id : null;
}

/**
 * A plugin page is named by the title key its manifest declares, looked up
 * in the plugin's language pack.
 */
export const handle: RouteHandle = {
  useTitle: function usePluginPageTitle() {
    const pluginText = usePluginText();
    const { page, failed } = useMatchedPluginPage();
    const route = (page ?? failed)?.route;
    return route ? pluginText(route.title, route.title) : undefined;
  },
};

/** What stands in a plugin page's place when the plugin broke. */
function BrokenPluginPage({
  pluginId,
  problem,
  retry,
}: {
  pluginId: string;
  problem: 'crashed' | 'loadFailed';
  retry: () => unknown;
}) {
  const { t, lookup } = useTranslation();
  const [retrying, setRetrying] = useState(false);
  return (
    <div className="flex min-h-[50vh] flex-col items-center justify-center gap-4 px-4 text-center">
      <div role="alert" className="space-y-2">
        <h1 className="text-xl font-semibold tracking-tight">
          {t(`extension.${problem}.title`)}
        </h1>
        <p className="max-w-[600px] text-sm text-muted-foreground">
          {t(`extension.${problem}.description`, {
            plugin: pluginName(lookup, pluginId),
          })}
        </p>
      </div>
      <Button
        disabled={retrying}
        onClick={async () => {
          setRetrying(true);
          await retry();
          setRetrying(false);
        }}
      >
        {retrying ? (
          <Loader2 className="mr-2 h-4 w-4 animate-spin" />
        ) : (
          <RotateCcw className="mr-2 h-4 w-4" />
        )}
        {t('error.action.retry')}
      </Button>
    </div>
  );
}

/**
 * Renders the plugin page whose registered route matches the current URL,
 * what went wrong with it when its plugin did not load or it crashed, or a
 * 404 when no plugin has it.
 */
export default function ExtensionPage() {
  const { t } = useTranslation();
  const { components, isLoading, loadAllPlugins } = usePluginRegistry();
  const { pathname } = useLocation();
  const { page, failed } = useMatchedPluginPage();
  const contestId = useRouteContestId(page?.route.path);

  if (failed) {
    return (
      <BrokenPluginPage
        pluginId={failed.pluginId}
        problem="loadFailed"
        retry={loadAllPlugins}
      />
    );
  }

  // A plugin still loading may have the page; one already here stays while
  // another loads.
  if (!page && isLoading) {
    return (
      <div className="flex flex-col gap-6 p-6">
        <Skeleton className="h-8 w-48" />
        <Skeleton className="h-64 w-full" />
      </div>
    );
  }

  if (!page) {
    return <ErrorCatcher code="404" />;
  }

  const Component = components[page.route.component];

  if (!Component) {
    return (
      <div className="p-8 text-center text-destructive">
        <h1 className="text-xl font-bold">{t('extension.componentError')}</h1>
        <p>
          {t('extension.componentMissing', {
            component: page.route.component,
          })}
        </p>
      </div>
    );
  }

  // The host's own route matches any path, so the page is drawn under the
  // route it registered: `useParams` then gives it that route's parameters.
  //
  // A page that crashes leaves the app around it standing. Code that did not
  // load is the app's error page's to recover from: it waits for the server
  // and reloads.
  const content = (
    <PluginErrorBoundary
      pluginName={page.pluginId}
      componentName={page.route.component}
      resetKey={pathname}
      passOn={isChunkLoadError}
      fallback={(retry) => (
        <BrokenPluginPage
          pluginId={page.pluginId}
          problem="crashed"
          retry={retry}
        />
      )}
    >
      <Routes>
        <Route path={page.route.path} element={<Component />} />
      </Routes>
    </PluginErrorBoundary>
  );

  // A page under a contest gets what every contest page gets: its banners,
  // and the not-found page when the contest is gone.
  if (contestId !== null) {
    return (
      <ContestFrame contestId={contestId} pluginPage>
        {content}
      </ContestFrame>
    );
  }
  return content;
}
