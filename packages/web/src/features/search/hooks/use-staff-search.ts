import { useApiClient } from '@broccoli/web-sdk/api';
import { useAuth } from '@broccoli/web-sdk/auth';
import { contestProblemTitle } from '@broccoli/web-sdk/contest';
import { loadedData, useQueryState } from '@broccoli/web-sdk/hooks';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import {
  CONTEST_MANAGE,
  PROBLEM_CREATE,
  PROBLEM_DELETE,
  PROBLEM_EDIT,
  SUBMISSION_VIEW_ALL,
  USER_MANAGE,
} from '@broccoli/web-sdk/permissions';
import type { NavPage } from '@broccoli/web-sdk/ui';
import { keepPreviousData, useQuery } from '@tanstack/react-query';
import { Code2, Trophy, User, Users } from 'lucide-react';
import { type ComponentType, useEffect, useState } from 'react';

import { useContestInfo } from '@/features/contest/hooks/use-contest-info';
import { useContestProblems } from '@/features/contest/hooks/use-contest-problems';
import { useCurrentContestId } from '@/features/contest/hooks/use-current-contest-id';
import { matchContestProblems } from '@/lib/record-match';

/** How many matches each group offers. */
const MATCHES = 6;

export interface SearchResult {
  key: string;
  label: string;
  /** What tells it apart: a seat, a contest, an id. */
  detail?: string;
  icon: ComponentType<{ className?: string }>;
  to: string;
}

export interface SearchGroup {
  id:
    | 'contestPages'
    | 'pages'
    | 'problems'
    | 'contestants'
    | 'contests'
    | 'library'
    | 'users';
  /** Names the group instead of its kind: the contest whose pages it lists. */
  title?: string;
  results: SearchResult[];
}

/** One kind of record the server finds for `sent`, once anything is typed. */
function useMatches<T>(
  kind: string,
  sent: string,
  enabled: boolean,
  load: (query: { search: string; per_page: number }) => Promise<T[]>,
) {
  const query = useQuery({
    queryKey: ['staff-search', kind, sent],
    enabled: enabled && sent !== '',
    queryFn: () => load({ search: sent, per_page: MATCHES }),
    placeholderData: keepPreviousData,
    staleTime: 10_000,
  });
  const state = useQueryState(query);
  return {
    found: loadedData(state) ?? [],
    failed: enabled && query.isError,
    /** What was found answers an earlier text, or nothing yet. */
    stale: query.isFetching && (query.isPending || query.isPlaceholderData),
  };
}

/**
 * What `text` finds for the signed-in staff member: their pages, and in the
 * contest they are in its problems and contestants, then the site's contests,
 * problems and users. Each group is there only for whoever may open it.
 */
export function useStaffSearch(text: string, pages: NavPage[]) {
  const { t } = useTranslation();
  const { user } = useAuth();
  const apiClient = useApiClient();
  const contestId = useCurrentContestId();
  const { contest } = useContestInfo(contestId ?? Number.NaN);
  const contestProblems =
    loadedData(useQueryState(useContestProblems(contestId))) ?? [];
  const may = (...any: string[]) =>
    any.some((p) => user?.permissions.includes(p));

  const search = text.trim();
  const [sent, setSent] = useState('');
  useEffect(() => {
    const timer = setTimeout(() => setSent(search), 200);
    return () => clearTimeout(timer);
  }, [search]);

  const seeRoster = contestId !== null && may(CONTEST_MANAGE);
  const contestants = useMatches(
    `contestants-${contestId}`,
    sent,
    seeRoster,
    async (query) => {
      const { data, error } = await apiClient.GET(
        '/contests/{id}/participants/roster',
        {
          params: {
            path: { id: contestId! },
            query: { ...query, sort_by: 'match' },
          },
        },
      );
      if (error) throw error;
      return data.data;
    },
  );
  const contests = useMatches('contests', sent, true, async (query) => {
    const { data, error } = await apiClient.GET('/contests', {
      params: {
        query: {
          ...query,
          sort_by: 'start_time',
          sort_order: 'desc',
        },
      },
    });
    if (error) throw error;
    return data.data;
  });
  const seeLibrary = may(PROBLEM_CREATE, PROBLEM_EDIT, PROBLEM_DELETE);
  const library = useMatches('library', sent, seeLibrary, async (query) => {
    const { data, error } = await apiClient.GET('/problems', {
      params: { query },
    });
    if (error) throw error;
    return data.data;
  });
  const manageUsers = may(USER_MANAGE);
  const seeUsers = manageUsers || may(SUBMISSION_VIEW_ALL);
  const users = useMatches('users', sent, seeUsers, async (query) => {
    const { data, error } = await apiClient.GET('/users/lookup', {
      params: { query },
    });
    if (error) throw error;
    return data;
  });

  const wanted = search.toLowerCase();
  const inContest = `/contests/${contestId}`;
  const problems = contestProblems.map((p) => ({
    value: p.problem_id,
    label: contestProblemTitle(p, t),
    detail: p.label,
  }));
  const named = (name: string | null | undefined, username: string) =>
    name && name !== username ? name : undefined;

  const ofContest = (to: string) => to.split(/[/?]/, 3).join('/') === inContest;
  const matching = pages
    .filter((p) => p.label.toLowerCase().includes(wanted))
    .map((p) => ({ ...p, contest: ofContest(p.to) }));
  const pageResults = (contest: boolean) =>
    matching
      .filter((p) => p.contest === contest)
      .map(({ to, label, icon }) => ({ key: `page:${to}`, label, icon, to }));
  const groups: SearchGroup[] = [
    { id: 'contestPages', title: contest?.title, results: pageResults(true) },
    { id: 'pages', results: pageResults(false) },
  ];
  if (search !== '') {
    const enrolled = seeRoster ? contestants.found : [];
    groups.push(
      {
        id: 'problems',
        results: matchContestProblems(problems, search)
          .slice(0, MATCHES)
          .map((p) => ({
            key: `problem:${p.value}`,
            label: `${p.detail}. ${p.label}`,
            icon: Code2,
            to: `${inContest}/problems/${p.value}`,
          })),
      },
      {
        id: 'contestants',
        results: enrolled.map((c) => ({
          key: `contestant:${c.user_id}`,
          label: named(c.display_name, c.username)
            ? `${c.display_name} (${c.username})`
            : c.username,
          detail: [c.room, c.seat].filter(Boolean).join(' ') || undefined,
          icon: Users,
          to: `${inContest}/submissions?user=${c.user_id}`,
        })),
      },
      {
        id: 'contests',
        results: contests.found.map((c) => ({
          key: `contest:${c.id}`,
          label: c.title,
          detail: `#${c.id}`,
          icon: Trophy,
          to: `/contests/${c.id}`,
        })),
      },
      {
        id: 'library',
        results: library.found.map((p) => ({
          key: `library:${p.id}`,
          label: p.title,
          detail: `#${p.id}`,
          icon: Code2,
          to: `/problems/${p.id}`,
        })),
      },
      {
        id: 'users',
        results: users.found
          .filter((u) => !enrolled.some((c) => c.user_id === u.id))
          .map((u) => ({
            key: `user:${u.id}`,
            label: u.username,
            detail: named(u.display_name, u.username),
            icon: User,
            to: manageUsers
              ? `/admin/users?query=${encodeURIComponent(u.username)}`
              : `/admin/submissions?user=${u.id}`,
          })),
      },
    );
  }

  const asked = [contestants, contests, library, users];
  return {
    groups: groups.filter((g) => g.results.length > 0),
    /** Contestants and their seats are searched too. */
    seeRoster,
    /** The groups from the server answer an earlier text, or none yet. */
    pending: search !== '' && (search !== sent || asked.some((q) => q.stale)),
    failed: search !== '' && asked.some((q) => q.failed),
  };
}
