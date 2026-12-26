import { useCallback, useState } from 'react';

/**
 * The room a runner works, which this browser remembers for each contest;
 * empty for every room.
 */
export function useRememberedRoom(
  contestId: number,
): [string, (room: string) => void] {
  const key = `print.room.${contestId}`;
  const [room, setRoom] = useState(() => {
    try {
      return window.localStorage.getItem(key) ?? '';
    } catch {
      // Storage may be blocked (a private window): the choice lasts the visit.
      return '';
    }
  });
  const remember = useCallback(
    (next: string) => {
      setRoom(next);
      try {
        window.localStorage.setItem(key, next);
      } catch {
        // Not remembered; the page still uses it.
      }
    },
    [key],
  );
  return [room, remember];
}
