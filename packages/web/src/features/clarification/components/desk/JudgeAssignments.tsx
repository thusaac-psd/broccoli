import { useAuth } from '@broccoli/web-sdk/auth';
import type {
  ClarificationJudge,
  ClarificationJudges,
} from '@broccoli/web-sdk/clarification';
import { useFormat, useTranslation } from '@broccoli/web-sdk/i18n';
import { SYSTEM_ADMIN } from '@broccoli/web-sdk/permissions';
import {
  Button,
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
  DropdownMenu,
  DropdownMenuCheckboxItem,
  DropdownMenuContent,
  DropdownMenuLabel,
  DropdownMenuTrigger,
  QueryView,
} from '@broccoli/web-sdk/ui';
import { cn } from '@broccoli/web-sdk/utils';
import { ChevronDown, UserCog } from 'lucide-react';
import { useState } from 'react';

import {
  useClarificationJudges,
  useSetProblemJudges,
} from '../../hooks/use-clarifications';
import type { ProblemChoice } from '../problem-tags';

function judgeName(judge: ClarificationJudge): string {
  return judge.display_name && judge.display_name !== judge.username
    ? `${judge.display_name} (${judge.username})`
    : judge.username;
}

/**
 * Which judges answer the questions about each problem. A judge assigned to
 * any problem sees and answers only those and the general questions; a
 * judge assigned to none answers every question.
 */
export function JudgeAssignments({
  contestId,
  choices,
}: {
  contestId: number;
  choices: readonly ProblemChoice[];
}) {
  const { t } = useTranslation();
  const [open, setOpen] = useState(false);
  const query = useClarificationJudges(contestId);

  // Only a judge who answers everything may change who answers what.
  if (!query.data?.can_assign) return null;

  return (
    <Dialog open={open} onOpenChange={setOpen}>
      <Button
        variant="outline"
        size="sm"
        className="h-8 gap-1.5"
        onClick={() => setOpen(true)}
      >
        <UserCog className="h-3.5 w-3.5" />
        {t('clarification.judges.trigger')}
      </Button>
      <DialogContent className="max-h-[85dvh] overflow-y-auto sm:max-w-xl">
        <DialogHeader>
          <DialogTitle>{t('clarification.judges.title')}</DialogTitle>
          <DialogDescription>
            {t('clarification.judges.description')}
          </DialogDescription>
        </DialogHeader>
        <QueryView query={query} failure={t('clarification.judges.loadFailed')}>
          {(judges) => (
            <ul className="divide-y rounded-md border">
              {choices.map((problem) => (
                <ProblemJudgesRow
                  key={problem.id}
                  contestId={contestId}
                  problem={problem}
                  judges={judges}
                />
              ))}
            </ul>
          )}
        </QueryView>
      </DialogContent>
    </Dialog>
  );
}

function ProblemJudgesRow({
  contestId,
  problem,
  judges,
}: {
  contestId: number;
  problem: ProblemChoice;
  judges: ClarificationJudges;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  const save = useSetProblemJudges(contestId);
  const assigned =
    judges.problems.find((p) => p.problem_id === problem.id)?.judges ?? [];
  const ids = new Set(assigned.map((j) => j.user_id));
  // Nobody assigned here: the judges assigned nowhere answer it, and once
  // every judge has problems of their own, nobody does.
  const busy = new Set(
    judges.problems.flatMap((p) => p.judges.map((j) => j.user_id)),
  );
  const free = judges.candidates.filter((j) => !busy.has(j.user_id));
  const { user } = useAuth();
  // An assigned judge no longer changes assignments, so only an
  // administrator, who always does, can pick themself.
  const locksOut = (userId: number) =>
    userId === user?.id && !user.permissions.includes(SYSTEM_ADMIN);

  const toggle = (userId: number) => {
    const next = new Set(ids);
    if (next.has(userId)) next.delete(userId);
    else next.add(userId);
    save.mutate({ problemId: problem.id, userIds: [...next] });
  };

  return (
    <li className="flex items-center gap-3 px-3 py-2.5">
      <div className="min-w-0 flex-1">
        <p className="truncate text-sm font-medium">{problem.long}</p>
        <p
          className={cn(
            'truncate text-xs text-muted-foreground',
            assigned.length === 0 && free.length === 0 && 'text-destructive',
          )}
        >
          {assigned.length > 0
            ? format.list(assigned.map(judgeName))
            : busy.size === 0
              ? t('clarification.judges.everyJudge')
              : free.length > 0
                ? t('clarification.judges.freeJudges', {
                    names: format.list(free.map(judgeName)),
                  })
                : t('clarification.judges.nobody')}
        </p>
      </div>
      <DropdownMenu>
        <DropdownMenuTrigger asChild>
          <Button
            variant="ghost"
            size="sm"
            className="h-8 shrink-0 gap-1"
            disabled={save.isPending}
            aria-label={t('clarification.judges.edit', {
              problem: problem.long,
            })}
          >
            {t('clarification.judges.change')}
            <ChevronDown className="h-3.5 w-3.5" />
          </Button>
        </DropdownMenuTrigger>
        <DropdownMenuContent
          align="end"
          className="max-h-[min(60vh,24rem)] w-72 overflow-y-auto"
        >
          <DropdownMenuLabel className="text-xs text-muted-foreground">
            {t('clarification.judges.pick')}
          </DropdownMenuLabel>
          {judges.candidates.length === 0 && (
            <p className="px-2 py-3 text-center text-xs text-muted-foreground">
              {t('clarification.judges.noCandidates')}
            </p>
          )}
          {judges.candidates.map((judge) => (
            <DropdownMenuCheckboxItem
              key={judge.user_id}
              checked={ids.has(judge.user_id)}
              disabled={locksOut(judge.user_id)}
              // Stay open, so several judges can be picked in one go.
              onSelect={(e) => e.preventDefault()}
              onCheckedChange={() => toggle(judge.user_id)}
            >
              <span className="min-w-0">
                <span className="block truncate">{judgeName(judge)}</span>
                {locksOut(judge.user_id) && (
                  <span className="block text-xs text-muted-foreground">
                    {t('clarification.judges.notYourself')}
                  </span>
                )}
              </span>
            </DropdownMenuCheckboxItem>
          ))}
        </DropdownMenuContent>
      </DropdownMenu>
    </li>
  );
}
