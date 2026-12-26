// Typed calls of a plugin's routes. `Routes` comes from the plugin's contract
// file, which `testing::Contract` of the server SDK writes from the types its
// Rust handlers compile with.

import type { IdempotentResult } from '@/hooks/idempotency';

import type { PluginApi, PluginSendMethod } from './plugin-api.ts';

/** The paths of `Routes` called with `Method`. */
type PathOf<Routes, Method extends string> =
  Extract<keyof Routes, `${Method} ${string}`> extends `${Method} ${infer Path}`
    ? Path
    : never;

/** The names in braces of a route's path. */
type Param<Path extends string> =
  Path extends `${string}{${infer Name}}${infer Rest}`
    ? Name | Param<Rest>
    : never;

type RouteOf<Routes, Key> = Key extends keyof Routes ? Routes[Key] : never;
type AnswerOf<Route> = Route extends { answer: infer Answer } ? Answer : never;
/** A route that reads no body is sent none. */
type Body<Route> = Route extends { body: infer Body }
  ? { body: Body }
  : { body?: undefined };

/** The query string; an empty or undefined value is left out. */
type Query = Record<string, string | number | boolean | undefined>;

/** What stands for each name in braces of the path, and the query string. */
type Address<Path extends string> = { query?: Query } & ([Param<Path>] extends [
  never,
]
  ? { path?: undefined }
  : { path: Record<Param<Path>, string | number> });

/** `T`, left out altogether when nothing in it is required. */
type Given<T> = object extends T ? [given?: T] : [given: T];

export interface PluginRoutes<Routes> {
  /** `PluginApi.get` of one of the plugin's routes. */
  get<Path extends PathOf<Routes, 'GET'>>(
    path: Path,
    ...given: Given<Address<Path>>
  ): Promise<AnswerOf<RouteOf<Routes, `GET ${Path}`>>>;
  /** `PluginApi.post` of one of the plugin's routes. */
  post<Path extends PathOf<Routes, 'POST'>>(
    path: Path,
    ...given: Given<
      Address<Path> &
        Body<RouteOf<Routes, `POST ${Path}`>> & { signal?: AbortSignal }
    >
  ): Promise<IdempotentResult<AnswerOf<RouteOf<Routes, `POST ${Path}`>>>>;
  /** `PluginApi.send` to one of the plugin's routes. */
  send<Method extends PluginSendMethod, Path extends PathOf<Routes, Method>>(
    method: Method,
    path: Path,
    ...given: Given<Address<Path> & Body<RouteOf<Routes, `${Method} ${Path}`>>>
  ): Promise<AnswerOf<RouteOf<Routes, `${Method} ${Path}`>>>;
}

interface AnyGiven {
  path?: Record<string, string | number>;
  query?: Query;
  body?: object;
  signal?: AbortSignal;
}

/** `path` with its names in braces filled in, and its query string. */
function addressed(
  path: string,
  { path: values = {}, query = {} }: AnyGiven,
): string {
  const filled = path.replace(/\{([^}]+)\}/g, (_, name: string) => {
    const value = values[name];
    if (value === undefined) throw new Error(`${path} needs ${name}`);
    return encodeURIComponent(value);
  });
  const search = new URLSearchParams();
  for (const [key, value] of Object.entries(query)) {
    if (value !== undefined && value !== '') search.set(key, String(value));
  }
  const text = search.toString();
  return text ? `${filled}?${text}` : filled;
}

export function createPluginRoutes<Routes>(
  api: PluginApi,
): PluginRoutes<Routes> {
  const routes = {
    get: (path: string, given: AnyGiven = {}) =>
      api.get(addressed(path, given)),
    post: (path: string, given: AnyGiven = {}) =>
      api.post(addressed(path, given), given.body, given.signal),
    send: (method: PluginSendMethod, path: string, given: AnyGiven = {}) =>
      api.send(method, addressed(path, given), given.body),
  };
  // The calls above take any path; the interface narrows them to `Routes`.
  return routes as unknown as PluginRoutes<Routes>;
}
