// Typed calls of a plugin's routes. `Routes` comes from the plugin's contract
// file, which `testing::Contract` of the server SDK writes from the types its
// Rust handlers compile with.

import type { IdempotentResult } from '@/hooks/idempotency';

import type { PluginApi } from './plugin-api.ts';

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
type BodyOf<Route> = Route extends { body: infer Body } ? Body : never;

interface Address<Path extends string> {
  /** What stands for each name in braces of the path. */
  path: Record<Param<Path>, string | number>;
  /** The query string; an empty or undefined value is left out. */
  query?: Record<string, string | number | boolean | undefined>;
}

export interface PluginRoutes<Routes> {
  /** `PluginApi.get` of one of the plugin's routes. */
  get<Path extends PathOf<Routes, 'GET'>>(
    path: Path,
    address: Address<Path>,
  ): Promise<AnswerOf<RouteOf<Routes, `GET ${Path}`>>>;
  /** `PluginApi.post` of one of the plugin's routes. */
  post<Path extends PathOf<Routes, 'POST'>>(
    path: Path,
    request: Address<Path> & { body: BodyOf<RouteOf<Routes, `POST ${Path}`>> },
  ): Promise<IdempotentResult<AnswerOf<RouteOf<Routes, `POST ${Path}`>>>>;
}

/** `path` with its names in braces filled in, and its query string. */
function addressed(
  path: string,
  { path: params, query }: Address<string>,
): string {
  const values: Record<string, string | number> = params;
  const filled = path.replace(/\{([^}]+)\}/g, (_, name: string) => {
    const value = values[name];
    if (value === undefined) throw new Error(`${path} needs ${name}`);
    return encodeURIComponent(value);
  });
  const search = new URLSearchParams();
  for (const [key, value] of Object.entries(query ?? {})) {
    if (value !== undefined && value !== '') search.set(key, String(value));
  }
  const text = search.toString();
  return text ? `${filled}?${text}` : filled;
}

export function createPluginRoutes<Routes>(
  api: PluginApi,
): PluginRoutes<Routes> {
  return {
    get: (path, address) => api.get(addressed(path, address)),
    post: (path, { body, ...address }) =>
      api.post(addressed(path, address), body as object),
  };
}
