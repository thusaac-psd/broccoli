import type { ErrorReply, MockRoute } from '../../../../packages/web/e2e/api';
import type { Routes } from '../src/contract.gen';

type Contest = '/api/plugins/studio/contests/{contest_id}';

/** The contest's routes of the plugin, named by what follows the contest. */
type ContestRoutes = {
  [Route in keyof Routes as Route extends `${infer Method} ${Contest}${infer Path}`
    ? `${Method} ${Path}`
    : never]: Routes[Route];
};

/**
 * A mocked answer of the studio's `route` under contest 1, such as
 * `studio('GET /show', () => show('board'))`: one its contract says the
 * server gives, or a refusal. A name in braces stands for any value unless
 * `values` gives it one.
 */
export function studio<Route extends keyof ContestRoutes>(
  route: Route,
  answer: (
    ...asked: Parameters<MockRoute[2]>
  ) =>
    | ContestRoutes[Route]['answer']
    | ErrorReply
    | Promise<ContestRoutes[Route]['answer'] | ErrorReply>,
  values: Record<string, string | number> = {},
): MockRoute {
  const [method, path] = route.split(' ') as [string, string];
  const pattern = path
    .replace(/[/.]/g, '\\$&')
    .replace(/\{(\w+)\}/g, (_, name: string) => `${values[name] ?? '[^/]+'}`);
  return [
    method,
    new RegExp(
      `^\\/p\\/studio\\/api\\/plugins\\/studio\\/contests\\/1${pattern}$`,
    ),
    answer,
  ];
}
