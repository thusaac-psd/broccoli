import { useApiClient } from '@broccoli/web-sdk/api';
import { useAuth } from '@broccoli/web-sdk/auth';
import { contestProblemTitle } from '@broccoli/web-sdk/contest';
import { loadedData, useQueryState } from '@broccoli/web-sdk/hooks';
import {
  pluginKeys,
  pluginName,
  usePluginText,
  useTranslation,
} from '@broccoli/web-sdk/i18n';
import {
  CONTEST_CREATE,
  CONTEST_MANAGE,
  PLUGIN_MANAGE,
  PROBLEM_CREATE,
  PROBLEM_EDIT,
  SUBMISSION_VIEW_ALL,
  USER_MANAGE,
} from '@broccoli/web-sdk/permissions';
import type { NavPage } from '@broccoli/web-sdk/ui';
import { useQuery } from '@tanstack/react-query';
import {
  Armchair,
  Code2,
  MessageCircle,
  Puzzle,
  Settings,
  Trophy,
  User,
  Users,
} from 'lucide-react';
import { type ComponentType, useMemo } from 'react';

import { useConfigList } from '@/components/config/queries';
import type { JsonSchema } from '@/components/config/types';
import { useClarifications } from '@/features/clarification/hooks/use-clarifications';
import { CONTEST_ACTIONS } from '@/features/contest/components/contest-actions';
import { useContestInfo } from '@/features/contest/hooks/use-contest-info';
import { useContestProblems } from '@/features/contest/hooks/use-contest-problems';
import { useCurrentContestId } from '@/features/contest/hooks/use-current-contest-id';
import {
  contestManagePath,
  contestPluginSettingsPath,
} from '@/features/contest/utils/manage-link';
import {
  type Name,
  nameOf,
  proseOf,
  type Readings,
} from '@/features/search/match';

/** One thing the search opens. */
export interface SearchRecord {
  key: string;
  label: string;
  /** What tells it apart: a seat, a contest, an id. */
  detail?: string;
  icon: ComponentType<{ className?: string }>;
  to: string;
  names: readonly Name[];
  /** Names worth showing when they are why the record was found. */
  aliases?: readonly { text: string; name: Name }[];
}

/** The groups, in the order equally good ones are listed. */
export const SEARCH_GROUPS = [
  'contestPages',
  'pages',
  'problems',
  'contestants',
  'contests',
  'otherProblems',
  'library',
  'users',
  'questions',
  'actions',
  'settings',
  'plugins',
] as const;
export type SearchGroupId = (typeof SEARCH_GROUPS)[number];
export type SearchRecords = Record<SearchGroupId, SearchRecord[]>;

const NO_READINGS: Readings = () => [];
const NONE: never[] = [];

/** How much of a question is searched and shown. */
const EXCERPT = 400;

function present(texts: (string | null | undefined)[]): string[] {
  return texts.filter((text) => !!text) as string[];
}

/**
 * Everything the signed-in staff member may jump to, with its names ready to
 * match: nothing is asked of the server while they type. `pages` are the
 * sidebar's.
 */
export function useSearchRecords(pages: NavPage[]) {
  const { t, lookup } = useTranslation();
  const pluginText = usePluginText();
  const { user } = useAuth();
  const apiClient = useApiClient();
  const contestId = useCurrentContestId();
  const { contest } = useContestInfo(contestId ?? Number.NaN);
  const may = (...any: string[]) =>
    any.some((p) => user?.permissions.includes(p));
  const manages = may(CONTEST_MANAGE);
  const inContest = contestId !== null && manages;
  const seesUsers = may(USER_MANAGE, SUBMISSION_VIEW_ALL);
  const managesUsers = may(USER_MANAGE);
  const seesLibrary = may(PROBLEM_CREATE, PROBLEM_EDIT);
  const creates = may(CONTEST_CREATE);
  const managesPlugins = may(PLUGIN_MANAGE);

  const index = useQuery({
    queryKey: ['search-index', user?.id, inContest ? contestId : null],
    enabled: manages || seesUsers || seesLibrary,
    staleTime: 30_000,
    queryFn: async () => {
      const { data, error } = await apiClient.GET('/search/index', {
        params: { query: { contest_id: inContest ? contestId : undefined } },
      });
      if (error) throw error;
      return data;
    },
  });
  // Whoever does not manage contests reads the ones open to them.
  const openContests = useQuery({
    queryKey: ['search-contests', user?.id],
    enabled: !!user && !manages,
    staleTime: 30_000,
    queryFn: async () => {
      const { data, error } = await apiClient.GET('/contests', {
        params: { query: { per_page: 100, sort_by: 'phase' } },
      });
      if (error) throw error;
      return data.data;
    },
  });
  const pinyin = useQuery({
    queryKey: ['search-pinyin'],
    staleTime: Infinity,
    queryFn: async () => (await import('@/features/search/pinyin')).readingsOf,
  });
  const contestProblems = useContestProblems(contestId);
  const clarifications = useClarifications(
    contestId ?? Number.NaN,
    inContest,
    false,
  );
  const settings = useConfigList(
    apiClient,
    { scope: 'contest', contestId: contestId ?? Number.NaN },
    inContest,
  );
  const plugins = useQuery({
    queryKey: ['admin-plugins'],
    enabled: managesPlugins,
    queryFn: async () => {
      const { data, error } = await apiClient.GET('/admin/plugins');
      if (error) throw error;
      return data;
    },
  });

  // Without the readings a name is still found by its characters.
  const readings = loadedData(useQueryState(pinyin)) ?? NO_READINGS;
  const names = loadedData(useQueryState(index));
  const listedContests =
    loadedData(useQueryState(openContests)) ?? names?.contests ?? NONE;
  const listedProblems = loadedData(useQueryState(contestProblems)) ?? NONE;
  const questions = loadedData(useQueryState(clarifications)) ?? NONE;
  const configs = loadedData(useQueryState(settings)) ?? NONE;
  const listedPlugins = loadedData(useQueryState(plugins)) ?? NONE;

  // The accounts and contests are many: their names are prepared once per
  // answer, apart from what changes with the language or the page.
  const fromIndex = useMemo(() => {
    const called = (texts: (string | null | undefined)[]) =>
      present(texts).map((text) => nameOf(text, readings));
    const numbered = (id: number) => [`#${id}`, String(id)];
    const person = (p: { username: string; display_name: string }) =>
      p.display_name && p.display_name !== p.username
        ? `${p.display_name} (${p.username})`
        : p.username;
    const titles = new Map(listedContests.map((c) => [c.id, c.title]));
    const enrolled = new Set(names?.contestants.map((c) => c.id));
    return {
      contestants: (names?.contestants ?? NONE).map((c): SearchRecord => {
        const seat = present([c.room, c.seat]).join(' ');
        const aliases = present([
          c.organization,
          c.short_name,
          c.machine,
          ...c.members,
        ]).map((text) => ({ text, name: nameOf(text, readings) }));
        return {
          key: `contestant:${c.id}`,
          label: person(c),
          detail: seat || undefined,
          icon: Users,
          to: `/contests/${contestId}/submissions?user=${c.id}`,
          names: called([c.username, c.display_name, seat, c.seat]),
          aliases,
        };
      }),
      contests: listedContests.map(
        (c): SearchRecord => ({
          key: `contest:${c.id}`,
          label: c.title,
          detail: `#${c.id}`,
          icon: Trophy,
          to: `/contests/${c.id}`,
          names: called([c.title, ...numbered(c.id)]),
        }),
      ),
      otherProblems: (names?.contest_problems ?? NONE)
        .filter((p) => p.contest_id !== contestId)
        .map((p): SearchRecord => {
          const title = titles.get(p.contest_id) ?? `#${p.contest_id}`;
          return {
            key: `placed:${p.contest_id}:${p.problem_id}`,
            label: `${p.label}. ${p.title}`,
            detail: title,
            icon: Code2,
            to: `/contests/${p.contest_id}/problems/${p.problem_id}`,
            names: called([p.label, p.title, title]),
          };
        }),
      library: (names?.problems ?? NONE).map(
        (p): SearchRecord => ({
          key: `library:${p.id}`,
          label: p.title,
          detail: `#${p.id}`,
          icon: Code2,
          to: `/problems/${p.id}`,
          names: called([p.title, ...numbered(p.id)]),
        }),
      ),
      users: (names?.users ?? NONE)
        .filter((u) => !enrolled.has(u.id))
        .map(
          (u): SearchRecord => ({
            key: `user:${u.id}`,
            label: person(u),
            detail: `#${u.id}`,
            icon: User,
            to: managesUsers
              ? `/admin/users?query=${encodeURIComponent(u.username)}`
              : `/admin/submissions?user=${u.id}`,
            names: called([u.username, u.display_name, ...numbered(u.id)]),
          }),
        ),
    };
  }, [names, listedContests, readings, contestId, managesUsers]);

  const records = useMemo((): SearchRecords => {
    const called = (texts: (string | null | undefined)[]) =>
      present(texts).map((text) => nameOf(text, readings));
    const home = `/contests/${contestId}`;
    const ofContest = (to: string) => to.split(/[/?]/, 3).join('/') === home;
    const page = (p: NavPage): SearchRecord => ({
      key: `page:${p.to}`,
      label: p.label,
      icon: p.icon,
      to: p.to,
      names: called([p.label]),
    });
    return {
      ...fromIndex,
      contestPages: pages.filter((p) => ofContest(p.to)).map(page),
      pages: pages.filter((p) => !ofContest(p.to)).map(page),
      problems: listedProblems.map((p) => {
        const title = contestProblemTitle(p, t);
        return {
          key: `problem:${p.problem_id}`,
          label: `${p.label}. ${title}`,
          icon: Code2,
          to: `${home}/problems/${p.problem_id}`,
          names: called([p.label, title, `#${p.problem_id}`]),
        };
      }),
      questions: questions.map((c) => ({
        key: `question:${c.id}`,
        label: c.content.slice(0, EXCERPT),
        detail: c.author_name ?? undefined,
        icon: MessageCircle,
        to: `${home}/qa?view=all&id=${c.id}`,
        names: [
          proseOf(c.content.slice(0, EXCERPT)),
          ...c.replies.map((r) => proseOf(r.content.slice(0, EXCERPT))),
          nameOf(c.author_name ?? '', readings),
        ],
      })),
      actions: inContest
        ? [
            ...CONTEST_ACTIONS.flatMap(({ id, label, icon }) =>
              // The settings are a page of the sidebar; deleting is never one
              // key press away.
              id === 'delete' ||
              id === 'settings' ||
              (id === 'copy' && !creates)
                ? []
                : [{ id, label: t(label), icon }],
            ),
            {
              id: 'seats' as const,
              label: t('search.seatPlan'),
              icon: Armchair,
            },
          ].map(({ id, label, icon }) => ({
            key: `action:${id}`,
            label,
            icon,
            to: contestManagePath(contestId, id),
            names: called([label]),
          }))
        : NONE,
      settings: configs.flatMap((config) => {
        const { plugin_id: plugin, namespace } = config;
        const schema = config.json_schema as JsonSchema | null | undefined;
        const owner = pluginName(lookup, plugin);
        const title = pluginText(
          pluginKeys.configTitle(plugin, namespace),
          schema?.title ?? namespace,
        );
        const at = {
          icon: Settings,
          to: contestPluginSettingsPath(contestId!, plugin, namespace),
        };
        return [
          {
            ...at,
            key: `settings:${plugin}:${namespace}`,
            label: title,
            detail: owner,
            names: called([title, owner]),
          },
          ...Object.entries(schema?.properties ?? {}).map(([field, spec]) => {
            const label = pluginText(
              pluginKeys.configField(plugin, namespace, [field], 'title'),
              spec.title ?? field,
            );
            return {
              ...at,
              key: `setting:${plugin}:${namespace}:${field}`,
              label,
              detail: `${owner} › ${title}`,
              names: called([label]),
            };
          }),
        ];
      }),
      plugins: listedPlugins.map((p) => ({
        key: `plugin:${p.id}`,
        label: pluginName(lookup, p.id),
        detail: p.id,
        icon: Puzzle,
        to: `/admin/plugins?plugin=${encodeURIComponent(p.id)}`,
        names: called([pluginName(lookup, p.id), p.id]),
      })),
    };
  }, [
    fromIndex,
    pages,
    listedProblems,
    questions,
    configs,
    listedPlugins,
    readings,
    contestId,
    inContest,
    creates,
    t,
    lookup,
    pluginText,
  ]);

  const asked = [
    index,
    openContests,
    contestProblems,
    clarifications,
    settings,
    plugins,
  ];
  return {
    records,
    contestTitle: contest?.title,
    /** Contestants and their seats are searched too. */
    seesSeats: inContest,
    seesLibrary,
    seesSubmissions: may(SUBMISSION_VIEW_ALL),
    truncated: names?.truncated ?? false,
    loading: [...asked, pinyin].some((q) => q.isLoading),
    failed: asked.some((q) => q.isError),
  };
}
