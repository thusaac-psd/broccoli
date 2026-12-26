import { useApiClient } from '@broccoli/web-sdk/api';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { type RecordOption, RecordPicker } from '@broccoli/web-sdk/ui';
import { useQuery } from '@tanstack/react-query';
import { BookOpen, Trophy, User } from 'lucide-react';

import { matchContestProblems } from '@/lib/record-match';

/** How many matches a picker offers at once. */
const MATCHES = 20;

interface PickerProps {
  /** The picked record's id; `null` for none. */
  value: number | null;
  onChange: (id: number | null) => void;
  /** `filter` in a list's filter row; see `RecordPicker`. */
  variant?: 'field' | 'filter';
  className?: string;
}

function idDetail(id: number) {
  return `#${id}`;
}

/**
 * Picks a contest by its title or id.
 */
export function ContestPicker({
  value,
  onChange,
  variant,
  className,
}: PickerProps) {
  const { t } = useTranslation();
  const apiClient = useApiClient();
  const picked = useQuery({
    queryKey: ['contest', value, 'picker-label'],
    enabled: value !== null,
    queryFn: async (): Promise<RecordOption> => {
      const { data, error } = await apiClient.GET('/contests/{id}', {
        params: { path: { id: value! } },
      });
      if (error) throw error;
      return { value: data.id, label: data.title, detail: idDetail(data.id) };
    },
  });

  return (
    <RecordPicker
      label={t('picker.contest')}
      icon={<Trophy className="h-4 w-4" />}
      placeholder={t('picker.anyContest')}
      searchPlaceholder={t('picker.searchContests')}
      queryKey={['contests']}
      load={async (search) => {
        const { data, error } = await apiClient.GET('/contests', {
          params: {
            query: {
              search: search || undefined,
              per_page: MATCHES,
              sort_by: 'start_time',
              sort_order: 'desc',
            },
          },
        });
        if (error) throw error;
        return data.data.map((c) => ({
          value: c.id,
          label: c.title,
          detail: idDetail(c.id),
        }));
      }}
      selected={selectedOption(value, picked.data)}
      onChange={(option) => onChange(option ? Number(option.value) : null)}
      variant={variant}
      className={className}
    />
  );
}

/**
 * Picks a problem by its title or id; within a contest (`contestId`), by its
 * label there too, and the problems are offered in the contest's order.
 */
export function ProblemPicker({
  value,
  onChange,
  contestId = null,
  variant,
  className,
  placeholder,
}: PickerProps & {
  contestId?: number | null;
  /** What the empty picker says, in place of "any problem". */
  placeholder?: string;
}) {
  const { t } = useTranslation();
  const apiClient = useApiClient();

  const contestProblems = async () => {
    const { data, error } = await apiClient.GET('/contests/{id}/problems', {
      params: { path: { id: contestId! } },
    });
    if (error) throw error;
    return data.map((p) => ({
      value: p.problem_id,
      label: p.problem_title ?? idDetail(p.problem_id),
      detail: p.label,
    }));
  };

  const picked = useQuery({
    queryKey: ['problem', value, 'picker-label', contestId],
    enabled: value !== null,
    queryFn: async (): Promise<RecordOption> => {
      if (contestId !== null) {
        const found = (await contestProblems()).find((p) => p.value === value);
        if (found) return found;
      }
      const { data, error } = await apiClient.GET('/problems/{id}', {
        params: { path: { id: value! } },
      });
      if (error) throw error;
      return { value: data.id, label: data.title, detail: idDetail(data.id) };
    },
  });

  return (
    <RecordPicker
      label={t('picker.problem')}
      icon={<BookOpen className="h-4 w-4" />}
      placeholder={placeholder ?? t('picker.anyProblem')}
      searchPlaceholder={
        contestId !== null
          ? t('picker.searchContestProblems')
          : t('picker.searchProblems')
      }
      queryKey={['problems', { contestId }]}
      load={async (search) => {
        if (contestId !== null) {
          return matchContestProblems(await contestProblems(), search);
        }
        const { data, error } = await apiClient.GET('/problems', {
          params: {
            query: { search: search || undefined, per_page: MATCHES },
          },
        });
        if (error) throw error;
        return data.data.map((p) => ({
          value: p.id,
          label: p.title,
          detail: idDetail(p.id),
        }));
      }}
      selected={selectedOption(value, picked.data)}
      onChange={(option) => onChange(option ? Number(option.value) : null)}
      variant={variant}
      className={className}
    />
  );
}

/**
 * Picks a user by username, display name or id, found on the server.
 */
export function UserPicker({
  value,
  onChange,
  variant,
  className,
}: PickerProps) {
  const { t } = useTranslation();
  const apiClient = useApiClient();
  const lookUp = async (search: string) => {
    const { data, error } = await apiClient.GET('/users/lookup', {
      params: { query: { search, per_page: MATCHES } },
    });
    if (error) throw error;
    return data;
  };
  const option = (u: {
    id: number;
    username: string;
    display_name: string;
  }): RecordOption => ({
    value: u.id,
    label: u.username,
    detail:
      u.display_name && u.display_name !== u.username
        ? u.display_name
        : idDetail(u.id),
  });
  // The picked user's name, by their id.
  const picked = useQuery({
    queryKey: ['users', 'lookup', value, 'picker-label'],
    enabled: value !== null,
    queryFn: async () => {
      const user = (await lookUp(`#${value}`)).find((u) => u.id === value);
      return user ? option(user) : null;
    },
  });

  return (
    <RecordPicker
      label={t('picker.user')}
      icon={<User className="h-4 w-4" />}
      placeholder={t('picker.anyUser')}
      searchPlaceholder={t('picker.searchUsers')}
      queryKey={['users', 'lookup']}
      load={async (search) => (await lookUp(search)).map(option)}
      selected={selectedOption(value, picked.data)}
      onChange={(next) => onChange(next ? Number(next.value) : null)}
      variant={variant}
      className={className}
    />
  );
}

/**
 * What the trigger shows for the picked id: its record once loaded, its id
 * until then.
 */
function selectedOption(
  value: number | null,
  loaded: RecordOption | null | undefined,
): RecordOption | null {
  if (value === null) return null;
  return loaded ?? { value, label: idDetail(value) };
}
