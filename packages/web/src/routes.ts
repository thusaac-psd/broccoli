import { layout, route, type RouteConfig } from '@react-router/dev/routes';
import { flatRoutes } from '@react-router/fs-routes';

export default [
  // Screen pages (a plugin page with `frame = "none"`) stand outside the
  // app's frame: the address alone decides, before any plugin has loaded.
  route('screen/*', 'routes/screen.tsx'),
  layout('routes/_app.tsx', [
    ...(await flatRoutes({
      // Unit tests sit beside the routes they check; they are not pages.
      ignoredRouteFiles: [
        'routes/extension.tsx',
        'routes/screen.tsx',
        'routes/_app.tsx',
        '**/*.test.ts',
      ],
    })),
    route('*', 'routes/extension.tsx'),
  ]),
] satisfies RouteConfig;
