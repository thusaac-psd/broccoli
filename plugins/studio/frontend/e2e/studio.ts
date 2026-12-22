import {
  ErrorReply,
  type MockRoute,
  RUNNING,
  type Viewer,
} from '../../../../packages/web/e2e/api';
import {
  type Asked,
  type Less,
  servedTo,
} from '../../../../packages/web/e2e/viewers';
import type { BroadcastScope } from '../src/console/api';
import type { Routes } from '../src/contract.gen';
import VIEWERS from './viewers.gen.json' with { type: 'json' };

type Contest = '/api/plugins/studio/contests/{contest_id}';

/** The contest's routes of the plugin, named by what follows the contest. */
type ContestRoutes = {
  [Route in keyof Routes as Route extends `${infer Method} ${Contest}${infer Path}`
    ? `${Method} ${Path}`
    : never]: Routes[Route];
};

type Reader = BroadcastScope | 'staff' | 'contestant' | 'guest';
type Recorded = Partial<
  Record<'always' | 'before' | 'running', Partial<Record<Reader, Less>>>
>;

/** A broadcast key of `scope`, as the checks name them; `name` tells two apart. */
export const keyOf = (scope: BroadcastScope, name = 'e2e') =>
  `bk_${scope}_${name}`;

/** Whose answer the server gives: the key's, when the request carries one. */
function readerOf(viewer: Viewer, { headers }: Asked): Reader | null {
  const key = headers['x-broadcast-key'];
  if (key !== undefined) {
    const scope = /^bk_(overlay|desk|relay|display|director)_/.exec(key)?.[1];
    return (scope as BroadcastScope | undefined) ?? null;
  }
  if (!headers['authorization'] || viewer === 'guest') return 'guest';
  return viewer === 'admin' ? 'staff' : viewer;
}

/** What `reader` is served less of `route`, as recorded from the server. */
function lessOf(route: string, reader: Reader, at: number): Less | undefined {
  const recorded = (VIEWERS as Record<string, Recorded>)[route];
  if (!recorded) return undefined;
  const phase = at < Date.parse(RUNNING.start_time) ? 'before' : 'running';
  return (recorded.always ?? recorded[phase])?.[reader];
}

/**
 * A mocked answer of the studio's `route` under contest 1, such as
 * `studio('GET /show', () => show('board'))`: one its contract says the
 * server gives, or a refusal. The check writes the fullest answer; who asks
 * decides how much of it is served, as recorded from the real server
 * (`viewers.gen.json`). A name in braces stands for any value unless `values`
 * gives it one.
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
    (...asked) => {
      const reader = readerOf(asked[1], asked[4]);
      if (!reader) {
        return new ErrorReply(401, {
          code: 'BROADCAST_KEY_INVALID',
          message: '',
        });
      }
      return servedTo(lessOf(route, reader, asked[4].at), () =>
        answer(...asked),
      );
    },
  ];
}
