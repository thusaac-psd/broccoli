import { cn } from '@broccoli/web-sdk/utils';

/**
 * An account as the desk names it: the display name (a contestant's team
 * name) beside the username (the account id). A long team name truncates and
 * the id stays whole, so judges can always tell accounts apart. An account
 * whose display name is empty or its username shows the username alone.
 */
export function AccountName({
  username,
  displayName,
  className,
}: {
  username: string;
  displayName?: string | null;
  className?: string;
}) {
  const team = displayName?.trim();
  if (!team || team === username) {
    return (
      <span className={cn('truncate font-medium', className)}>{username}</span>
    );
  }
  return (
    <span
      className={cn('flex min-w-0 items-baseline gap-1.5', className)}
      title={`${team} (${username})`}
    >
      <span className="truncate font-medium">{team}</span>
      <span className="shrink-0 text-xs font-normal text-muted-foreground">
        {username}
      </span>
    </span>
  );
}
