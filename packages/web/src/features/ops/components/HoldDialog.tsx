import {
  API_LIMITS,
  useApiClient,
  useErrorMessage,
} from '@broccoli/web-sdk/api';
import { useAsyncDialog } from '@broccoli/web-sdk/hooks';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { useAnnounceChange } from '@broccoli/web-sdk/live';
import {
  Button,
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
  Label,
  QueryView,
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
  Skeleton,
  Textarea,
} from '@broccoli/web-sdk/ui';
import { useQuery } from '@tanstack/react-query';
import { Info, Layers, PauseCircle, Target } from 'lucide-react';
import { useState } from 'react';
import { toast } from 'sonner';

import { useContestProblems } from '@/features/contest/hooks/use-contest-problems';
import type { JudgingHold } from '@/features/system/types';

type Scope = 'everything' | 'problem';

/**
 * Holds judging, of everything or of one problem, with a reason every admin
 * sees. The problem is picked the way an organizer thinks of it on contest
 * day: a contest, then its problem by label and title. Opened from a contest,
 * it starts on one of that contest's problems.
 */
export function HoldDialog({
  open,
  onOpenChange,
  holds,
  contest,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  holds: readonly JudgingHold[];
  /** The contest it is opened from. */
  contest?: { id: number };
}) {
  const { t } = useTranslation();
  const apiClient = useApiClient();
  const announceChange = useAnnounceChange();
  const errorMessage = useErrorMessage();
  const dialog = useAsyncDialog({ open, onOpenChange });
  const everythingHeld = holds.some((h) => h.problem_id == null);
  const [chosenScope, setScope] = useState<Scope>(
    contest ? 'problem' : 'everything',
  );
  // A hold placed meanwhile (by anyone) takes its scope off the table: placing
  // it again would only overwrite that hold's reason.
  const scope: Scope = everythingHeld ? 'problem' : chosenScope;
  const [contestId, setContestId] = useState<number | null>(
    contest?.id ?? null,
  );
  const [problemId, setProblemId] = useState<number | null>(null);
  const [reason, setReason] = useState('');

  const contests = useQuery({
    queryKey: ['ops-hold-contests'],
    enabled: open,
    queryFn: async () => {
      const { data, error } = await apiClient.GET('/contests', {
        params: {
          query: {
            page: 1,
            per_page: 100,
            sort_by: 'start_time',
            sort_order: 'desc',
          },
        },
      });
      if (error) throw error;
      // The contest running now is the one an organizer means.
      return [...data.data].sort(
        (a, b) => Number(b.phase === 'running') - Number(a.phase === 'running'),
      );
    },
  });
  const problems = useContestProblems(open ? contestId : null);
  const heldProblems = new Set(holds.map((h) => h.problem_id));

  const ready =
    reason.trim().length > 0 &&
    (scope === 'everything' ||
      (problemId !== null && !heldProblems.has(problemId)));

  async function hold() {
    const { error } = await apiClient.POST('/admin/system/holds', {
      body: {
        problem_id: scope === 'problem' ? problemId : null,
        reason: reason.trim(),
      },
    });
    if (error) {
      toast.error(errorMessage(error, t('ops.hold.failed')));
      throw error;
    }
    await announceChange('holds');
    toast.success(t('ops.hold.held'));
    setReason('');
    setProblemId(null);
  }

  return (
    <Dialog open={dialog.open} onOpenChange={dialog.onOpenChange}>
      <DialogContent className="sm:max-w-lg">
        <form
          className="space-y-5"
          onSubmit={(e) => {
            e.preventDefault();
            if (ready) void dialog.submit(hold);
          }}
        >
          <DialogHeader>
            <DialogTitle className="flex items-center gap-2">
              <PauseCircle className="h-5 w-5 text-amber-600" aria-hidden />
              {t('ops.hold.dialog.title')}
            </DialogTitle>
            <DialogDescription>
              {t('ops.hold.dialog.description')}
            </DialogDescription>
          </DialogHeader>

          <fieldset disabled={dialog.submitting} className="space-y-5">
            <div
              role="group"
              aria-label={t('ops.hold.scope.label')}
              className="grid gap-2 sm:grid-cols-2"
            >
              <ScopeOption
                selected={scope === 'everything'}
                disabled={everythingHeld}
                onSelect={() => setScope('everything')}
                icon={<Layers className="h-4 w-4" aria-hidden />}
                title={t('ops.hold.scope.everything')}
                hint={t('ops.hold.scope.everythingHint')}
              />
              <ScopeOption
                selected={scope === 'problem'}
                onSelect={() => setScope('problem')}
                icon={<Target className="h-4 w-4" aria-hidden />}
                title={t('ops.hold.scope.problem')}
                hint={t('ops.hold.scope.problemHint')}
              />
            </div>

            {scope === 'problem' && (
              <div className="grid gap-3 sm:grid-cols-2">
                <div className="space-y-1.5">
                  <Label htmlFor="hold-contest">
                    {t('ops.hold.contest.label')}
                  </Label>
                  <Select
                    value={contestId === null ? '' : String(contestId)}
                    onValueChange={(v) => {
                      setContestId(Number(v));
                      setProblemId(null);
                    }}
                  >
                    <SelectTrigger id="hold-contest">
                      <SelectValue
                        placeholder={t('ops.hold.contest.placeholder')}
                      />
                    </SelectTrigger>
                    <SelectContent>
                      <QueryView
                        query={contests}
                        loading={<Skeleton className="m-1 h-7" />}
                      >
                        {(list) =>
                          list.map((c) => (
                            <SelectItem key={c.id} value={String(c.id)}>
                              {c.title}
                            </SelectItem>
                          ))
                        }
                      </QueryView>
                    </SelectContent>
                  </Select>
                </div>
                <div className="space-y-1.5">
                  <Label htmlFor="hold-problem">
                    {t('ops.hold.problem.label')}
                  </Label>
                  <Select
                    value={problemId === null ? '' : String(problemId)}
                    onValueChange={(v) => setProblemId(Number(v))}
                    disabled={contestId === null}
                  >
                    <SelectTrigger id="hold-problem">
                      <SelectValue
                        placeholder={t('ops.hold.problem.placeholder')}
                      />
                    </SelectTrigger>
                    <SelectContent>
                      <QueryView
                        query={problems}
                        loading={<Skeleton className="m-1 h-7" />}
                      >
                        {(list) =>
                          list.map((p) => (
                            <SelectItem
                              key={p.problem_id}
                              value={String(p.problem_id)}
                              disabled={heldProblems.has(p.problem_id)}
                            >
                              <span className="font-semibold">{p.label}</span>
                              {' · '}
                              {p.problem_title ?? `#${p.problem_id}`}
                              {heldProblems.has(p.problem_id) &&
                                ` (${t('ops.hold.problem.alreadyHeld')})`}
                            </SelectItem>
                          ))
                        }
                      </QueryView>
                    </SelectContent>
                  </Select>
                </div>
              </div>
            )}

            <div className="space-y-1.5">
              <Label htmlFor="hold-reason">{t('ops.hold.reason.label')}</Label>
              <Textarea
                id="hold-reason"
                value={reason}
                maxLength={API_LIMITS.holdReasonMaxChars}
                rows={2}
                placeholder={t('ops.hold.reason.placeholder')}
                onChange={(e) => setReason(e.target.value)}
              />
              <p className="text-xs text-muted-foreground">
                {t('ops.hold.reason.hint')}
              </p>
            </div>
          </fieldset>

          <p className="flex items-start gap-2 rounded-md bg-muted px-3 py-2 text-xs text-muted-foreground">
            <Info className="mt-0.5 h-3.5 w-3.5 shrink-0" aria-hidden />
            {t('ops.hold.contestantsHint')}
          </p>

          <DialogFooter>
            <Button type="submit" disabled={!ready || dialog.submitting}>
              {t('ops.hold.submit')}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}

function ScopeOption({
  selected,
  disabled,
  onSelect,
  icon,
  title,
  hint,
}: {
  selected: boolean;
  disabled?: boolean;
  onSelect: () => void;
  icon: React.ReactNode;
  title: string;
  hint: string;
}) {
  return (
    <button
      type="button"
      aria-pressed={selected}
      disabled={disabled}
      onClick={onSelect}
      className={`rounded-lg border p-3 text-left transition-colors focus-visible:outline-hidden focus-visible:ring-2 focus-visible:ring-ring disabled:cursor-not-allowed disabled:opacity-50 ${
        selected
          ? 'border-primary bg-primary/5 ring-1 ring-primary'
          : 'hover:bg-muted'
      }`}
    >
      <span className="flex items-center gap-2 text-sm font-medium">
        {icon}
        {title}
      </span>
      <span className="mt-1 block text-xs text-muted-foreground">{hint}</span>
    </button>
  );
}
