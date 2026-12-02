import { useApiClient } from '@broccoli/web-sdk/api';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { type RecordOption, RecordPicker } from '@broccoli/web-sdk/ui';
import { useQuery, useQueryClient } from '@tanstack/react-query';
import { BookOpen, Trophy, User } from 'lucide-react';

import { matchContestProblems, matchUsers } from '@/lib/record-match';

/** How many matches a picker offers at once. */
const MATCHES = 20;

interface PickerProps {
  /** The picked record's id; `null` for none. */
  value: number | null;
  onChange: (id: number | null) => void;
  className?: string;
}

function idDetail(id: number) {
  return `#${id}`;
}

/**
 * Picks a contest by its title or id.
 */
export function ContestPicker({ value, onChange, className }: PickerProps) {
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
  className,
}: PickerProps & { contestId?: number | null }) {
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
      placeholder={t('picker.anyProblem')}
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
      className={className}
    />
  );
}

/**
 * Picks a user by username, display name or id.
 */
export function UserPicker({ value, onChange, className }: PickerProps) {
  const { t } = useTranslation();
  const apiClient = useApiClient();
  const queryClient = useQueryClient();
  const allUsers = {
    queryKey: ['users', 'picker'],
    queryFn: async () => {
      const { data, error } = await apiClient.GET('/users');
      if (error) throw error;
      return data;
    },
  };
  const users = useQuery({ ...allUsers, enabled: value !== null });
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
  const found = users.data?.find((u) => u.id === value);

  return (
    <RecordPicker
      label={t('picker.user')}
      icon={<User className="h-4 w-4" />}
      placeholder={t('picker.anyUser')}
      searchPlaceholder={t('picker.searchUsers')}
      queryKey={['users']}
      load={async (search) => {
        const all = await queryClient.fetchQuery(allUsers);
        return matchUsers(all, search).slice(0, MATCHES).map(option);
      }}
      selected={selectedOption(value, found && option(found))}
      onChange={(next) => onChange(next ? Number(next.value) : null)}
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
  loaded: RecordOption | undefined,
): RecordOption | null {
  if (value === null) return null;
  return loaded ?? { value, label: idDetail(value) };
}
