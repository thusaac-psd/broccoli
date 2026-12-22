/**
 * When a copy of a contest that starts at `start` starts by default: the same
 * weekday and local time, on the first week after both `start` and `now`.
 */
export function nextSameWeekday(start: Date, now: number): Date {
  const next = new Date(start);
  const week = 7 * 24 * 60 * 60 * 1000;
  const weeks = Math.max(1, Math.floor((now - start.getTime()) / week));
  // By calendar days, so a change to summer time keeps the local time.
  next.setDate(next.getDate() + 7 * weeks);
  while (next.getTime() <= now) next.setDate(next.getDate() + 7);
  return next;
}
