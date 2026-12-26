import { ApiClientProvider } from '@broccoli/web-sdk/api';
import { I18nProvider, usePluginText } from '@broccoli/web-sdk/i18n';
import {
  PluginRegistryProvider,
  usePluginRegistry,
} from '@broccoli/web-sdk/plugin';
import { screenLocale } from '@broccoli/web-sdk/screen';
import { sleep } from '@broccoli/web-sdk/utils';
import { QueryClientProvider } from '@tanstack/react-query';
import { useEffect, useState } from 'react';
import {
  matchPath,
  Route,
  Routes,
  useLocation,
  useRouteError,
} from 'react-router';

import { DocumentTitle } from '@/components/DocumentTitle';
import { appConfig } from '@/config';
import { reloadForFreshChunks, waitUntilReachable } from '@/lib/chunk-reload';
import { embeddedCatalogs } from '@/lib/i18n/packs.gen';
import { reportPluginFailure } from '@/lib/plugin-failures';
import { queryClient } from '@/lib/query-client';
import type { RouteHandle } from '@/lib/route-title';
import { reportError } from '@/lib/telemetry';

// A screen page: a plugin page with `frame = "none"`, which streaming
// software or a venue display shows on its own. The host draws nothing
// around it: no sidebar, no sign-in, no banners, a transparent background
// and no theme (the boot script in `root.tsx` marks the document before the
// first frame and gives it neither light nor dark, so not even a white flash
// reaches a browser source, and the page sets its own colours). Whatever goes wrong,
// the host shows nothing of its own on screen: no loading skeleton, no error
// page. The page itself decides what a screen shows while it waits.

/** How long a crashed screen waits before it tries a reload again. */
const RECOVERY_RETRY_MS = 15_000;

/** The registered screen page the current URL matches, if any. */
function useMatchedScreenRoute() {
  const { routes } = usePluginRegistry();
  const { pathname } = useLocation();
  return routes.find(
    (route) =>
      route.frame === 'none' &&
      matchPath(
        { path: route.path, caseSensitive: false, end: true },
        pathname,
      ),
  );
}

/**
 * A screen is named by its page's title key, as any plugin page is: the
 * name an operator finds its window or browser source by.
 */
export const handle: RouteHandle = {
  useTitle: function useScreenTitle() {
    const pluginText = usePluginText();
    const route = useMatchedScreenRoute();
    return route ? pluginText(route.title, route.title) : undefined;
  },
};

function ScreenPage() {
  const { components, isLoading } = usePluginRegistry();
  const route = useMatchedScreenRoute();
  const Component = route ? components[route.component] : undefined;
  const missing = !isLoading && !Component;
  const { pathname } = useLocation();
  useEffect(() => {
    if (missing) {
      console.warn(`No screen page is registered at ${pathname}`);
    }
  }, [missing, pathname]);
  if (!route || !Component) return null;
  // Under its own route, as any plugin page (`extension.tsx`), so `useParams`
  // gives the page its parameters. The host's `screen/*` has matched the start
  // of the address, and routes inside it match the rest.
  return (
    <Routes>
      <Route
        path={route.path.replace(/^\/screen\//i, '')}
        element={<Component />}
      />
    </Routes>
  );
}

function useScreenDocument() {
  useEffect(() => {
    document.documentElement.classList.add('screen');
  }, []);
}

export default function Screen() {
  useScreenDocument();
  // Read once: a screen's language is part of the address it was set up with.
  const [locale] = useState(() => screenLocale());
  return (
    <QueryClientProvider client={queryClient}>
      <ApiClientProvider baseUrl={appConfig.api.baseUrl}>
        <I18nProvider
          defaultLocale="en"
          embeddedCatalogs={embeddedCatalogs}
          locale={locale}
        >
          <PluginRegistryProvider
            backendUrl={appConfig.plugin.backendUrl}
            onPluginFailure={reportPluginFailure}
          >
            <DocumentTitle />
            <ScreenPage />
          </PluginRegistryProvider>
        </I18nProvider>
      </ApiClientProvider>
    </QueryClientProvider>
  );
}

/**
 * A screen that crashed shows nothing, never an error page, and reloads by
 * itself once the server answers: at most once a minute, so a page that
 * crashes on load does not reload in a loop. The crash is logged on the
 * server, without the address's fragment (`telemetry.ts`); with nobody signed
 * in it reaches no operator's page, so a screen's health is the page's own to
 * report (a broadcast overlay's heartbeat).
 */
export function ErrorBoundary() {
  useScreenDocument();
  const error = useRouteError();
  useEffect(() => {
    reportError(
      error instanceof Error
        ? { message: error.message, stack: error.stack }
        : { message: String(error) },
    );
    const controller = new AbortController();
    void (async () => {
      while (!controller.signal.aborted) {
        if (!(await waitUntilReachable(controller.signal))) return;
        if (reloadForFreshChunks()) return;
        await sleep(RECOVERY_RETRY_MS, controller.signal);
      }
    })();
    return () => controller.abort();
  }, [error]);
  return null;
}
