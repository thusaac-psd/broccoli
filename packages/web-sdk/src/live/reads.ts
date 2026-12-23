import { type QueryClient, useQueryClient } from '@tanstack/react-query';
import { useCallback } from 'react';

/**
 * What can change on the host, as a page says it: a fact, never the queries
 * it touches. A plugin's own are `<plugin_id>.<name>`, as its live topics.
 * `contest-list` and `problem-list` are one made or deleted: what lists them
 * changes, while no page of a deleted one asks for it again.
 */
export const HOST_CHANGES = [
  'alert-channels',
  'archives',
  'attachments',
  'clarification-judges',
  'clarification-templates',
  'clarifications',
  'configs',
  'contest-attachments',
  'contest-list',
  'contest-problems',
  'contests',
  'disqualifications',
  'dlq',
  'holds',
  'issues',
  'judgements',
  'live-updates',
  'participants',
  'plugins',
  'prewarm',
  'problem-list',
  'problems',
  'registration',
  'registries',
  'role-permissions',
  'sources',
  'submission-visibility',
  'submissions',
  'test-cases',
  'users',
  'workers',
] as const;

export type HostChange = (typeof HOST_CHANGES)[number];

export type Change = HostChange | `${string}.${string}`;

/**
 * The live topics the host publishes, as the server names them
 * (`services::live_events::topics`); pinned by `reads.test.ts`.
 */
export const HOST_TOPICS = [
  'clarifications',
  'contest',
  'dlq',
  'ops.issues',
  'plugins',
  'registries',
  'submission',
  'submissions',
] as const;

/** A topic of the host's, or a plugin's own as `<plugin_id>.<name>`. */
export type Topic = (typeof HOST_TOPICS)[number] | `${string}.${string}`;

/** The records a change or a read can be about. */
export type ChangeScope = 'contest' | 'problem' | 'submission' | 'user';

/** Which records changed; one not named may be any. */
export type ChangedIds = Partial<Record<ChangeScope, number | string>>;

/** What changes the data one read shows. */
export type Read =
  | {
      /**
       * The ids that follow the read's name in its query key, in order: a
       * change that names another contest leaves a contest's read alone.
       */
      scope?: readonly ChangeScope[];
      changedBy: readonly Change[];
      /** The live topics that tell of a change made elsewhere, if any do. */
      heardOn?: readonly Topic[];
    }
  /** No page changes it; `fixed` says why, for the reader. */
  | { fixed: string };

/**
 * Every read an app or a plugin makes, by the start of its query key:
 * `'admin-users'`, or `'ops/queue'` for `['ops', 'queue', ...]`.
 */
export type Reads = Readonly<Record<string, Read>>;

/**
 * The query keys `R` declares, to register as react-query's own key type, so
 * a query whose data nobody said the changes of does not compile.
 */
export type ReadKey<R extends Reads> = NamedKey<keyof R & string>;

type NamedKey<Name extends string> = Name extends string
  ? readonly [...Segments<Name>, ...unknown[]]
  : never;

type Segments<Name extends string> = Name extends `${infer Head}/${infer Rest}`
  ? [Head, ...Segments<Rest>]
  : [Name];

/** The reads the SDK itself makes. */
const SDK_READS = {
  'contest-disqualification': {
    scope: ['contest', 'user'],
    changedBy: ['disqualifications', 'participants', 'users'],
  },
  i18n: { changedBy: ['plugins'] },
  'plugin-registries': {
    changedBy: ['plugins', 'registries'],
    heardOn: ['registries'],
  },
  'submission-views/detail': {
    scope: ['submission'],
    changedBy: ['judgements', 'submission-visibility'],
    heardOn: ['submission'],
  },
  'submission-views/judgements': {
    scope: ['submission'],
    changedBy: ['judgements', 'submission-visibility'],
  },
  'submission-views/judgement': {
    scope: ['submission'],
    changedBy: ['judgements', 'submission-visibility'],
  },
  'submission-views/list': {
    changedBy: ['submissions', 'judgements', 'submission-visibility'],
  },
  'submission-views/plugin': { changedBy: ['submission-visibility'] },
  'submission-views/test-cases': {
    scope: ['submission'],
    changedBy: ['judgements', 'submission-visibility'],
  },
  'text-preview': { fixed: 'its key names the content it shows' },
} as const satisfies Reads;

/** The query keys of the SDK's own reads, which every app's cache holds. */
export type SdkReadKey = ReadKey<typeof SDK_READS>;

/**
 * Where a client keeps its reads: on itself, so a plugin that bundled its own
 * copy of this module still reaches the app's.
 */
const REGISTERED = Symbol.for('broccoli.web-sdk.reads');

type WithReads = QueryClient & { [REGISTERED]?: Set<Reads> };

/**
 * Tell `queryClient` what changes `reads`. The app registers its own once;
 * a plugin registers its own on the client it shares with the app, and may
 * name the host's changes as well as its own.
 */
export function registerReads(queryClient: QueryClient, reads: Reads): void {
  const client: WithReads = queryClient;
  (client[REGISTERED] ??= new Set<Reads>([SDK_READS])).add(reads);
}

function readsOf(queryClient: QueryClient): Iterable<Reads> {
  return (queryClient as WithReads)[REGISTERED] ?? [SDK_READS];
}

interface FoundRead {
  read: Read;
  /** How many parts of the key the read's name takes. */
  named: number;
  /** The rest of the key: the ids its scope names, then what filters it. */
  ids: readonly unknown[];
}

/** The line of `reads` that `key` falls under: the longest name it starts with. */
function readOf(reads: Reads, key: readonly unknown[]): FoundRead | null {
  let name = '';
  let found: FoundRead | null = null;
  for (const [i, part] of key.entries()) {
    if (typeof part !== 'string') break;
    name = i === 0 ? part : `${name}/${part}`;
    if (Object.hasOwn(reads, name)) {
      found = { read: reads[name]!, named: i + 1, ids: key.slice(i + 1) };
    }
  }
  return found;
}

/** Whether `change` to the records `ids` names changes what `key` reads. */
export function isChanged(
  reads: Reads,
  key: readonly unknown[],
  change: Change,
  ids: ChangedIds = {},
): boolean {
  const found = readOf(reads, key);
  if (!found || 'fixed' in found.read) return false;
  if (!found.read.changedBy.includes(change)) return false;
  return (found.read.scope ?? []).every((scope, i) => {
    const changed = ids[scope];
    const shown = found.ids[i];
    return (
      changed == null || shown == null || String(shown) === String(changed)
    );
  });
}

/**
 * Say that `change` happened (to the records `ids` names): every read it
 * changes is read again, now if a view shows it, else when one next does.
 * Resolves once those shown now were read. The one way a page refreshes
 * what it changed: which queries that is, each read says itself.
 */
export async function announceChange(
  queryClient: QueryClient,
  change: Change,
  ids?: ChangedIds,
): Promise<void> {
  const all = readsOf(queryClient);
  await queryClient.invalidateQueries({
    predicate: ({ queryKey }) =>
      [...all].some((reads) => isChanged(reads, queryKey, change, ids)),
  });
}

/**
 * Where a change to what `key` reads is heard, and the start of the key that
 * every page and filter of the same records shares, which is read again.
 * `null` for a read no line of the map gives a topic.
 */
export function heardRead(
  queryClient: QueryClient,
  key: readonly unknown[],
): { topics: readonly Topic[]; invalidates: readonly unknown[] } | null {
  let found: FoundRead | null = null;
  for (const reads of readsOf(queryClient)) {
    const here = readOf(reads, key);
    if (here && here.named > (found?.named ?? 0)) found = here;
  }
  if (!found || 'fixed' in found.read || !found.read.heardOn) return null;
  return {
    topics: found.read.heardOn,
    invalidates: key.slice(0, found.named + (found.read.scope?.length ?? 0)),
  };
}

/** `announceChange` on the page's own client. */
export function useAnnounceChange(): (
  change: Change,
  ids?: ChangedIds,
) => Promise<void> {
  const queryClient = useQueryClient();
  return useCallback(
    (change, ids) => announceChange(queryClient, change, ids),
    [queryClient],
  );
}
