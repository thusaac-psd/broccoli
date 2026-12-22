import { useLocation } from 'react-router';

import { useContest } from '@/features/contest/contexts/contest-context';

/**
 * The contest the viewer is working in. The page's own contest wins: the
 * context holds the contest the home page last opened, which is a different
 * one once the viewer picks another.
 */
export function useCurrentContestId(): number | null {
  const { contestId } = useContest();
  const { pathname } = useLocation();
  const inUrl = pathname.match(/^\/contests\/(\d+)/);
  return inUrl ? Number(inUrl[1]) : contestId;
}
