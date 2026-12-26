import type { ApiSchemas } from '@broccoli/web-sdk/api';
import { ShowMoreList, Timestamp } from '@broccoli/web-sdk/ui';

/** The running contests a change to a plugin affects, each with its end. */
export function RunningContests({
  contests,
}: {
  contests: readonly ApiSchemas['RunningContestRef'][];
}) {
  return (
    <ShowMoreList items={contests}>
      {(shown) => (
        <ul className="mt-2 list-disc pl-5">
          {shown.map((contest) => (
            <li key={contest.id}>
              {contest.title}{' '}
              <span className="text-muted-foreground">
                (<Timestamp value={contest.end_time} />)
              </span>
            </li>
          ))}
        </ul>
      )}
    </ShowMoreList>
  );
}
