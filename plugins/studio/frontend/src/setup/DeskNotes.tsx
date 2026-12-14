import { useErrorMessage } from '@broccoli/web-sdk/api';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import {
  Button,
  EmptyState,
  Input,
  Label,
  QueryView,
  Textarea,
  toast,
} from '@broccoli/web-sdk/ui';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { Check } from 'lucide-react';
import { useId, useState } from 'react';

import { useStudioApi } from '../console/api.ts';
import type { Crib } from '../feed/types.ts';

type Problem = Crib['problems'][number];

/**
 * The desk's notes on each problem, which the MC's tablet shows beside the
 * problem on air: a one-line idea to say and a longer note for the desk.
 */
export function DeskNotes({ contestId }: { contestId: number }) {
  const { t } = useTranslation();
  const studio = useStudioApi(contestId);
  const cribQuery = useQuery({
    queryKey: ['studio', String(contestId), 'crib'],
    queryFn: studio.crib,
  });
  return (
    <section className="flex flex-col gap-2" aria-labelledby="studio-notes">
      <h2 id="studio-notes" className="sr-only">
        {t('studio.setup.notes.title')}
      </h2>
      <p className="text-xs text-muted-foreground">
        {t('studio.setup.notes.hint')}
      </p>
      <QueryView query={cribQuery}>
        {(crib) =>
          crib.problems.length === 0 ? (
            <EmptyState>{t('studio.setup.notes.none')}</EmptyState>
          ) : (
            <ul className="flex flex-col divide-y rounded-md border">
              {crib.problems.map((problem) => (
                <li key={problem.problem_id}>
                  <NoteRow
                    // A note saved elsewhere resets the row's draft.
                    key={`${problem.idea}\u0000${problem.note}`}
                    contestId={contestId}
                    problem={problem}
                    limits={crib.limits}
                  />
                </li>
              ))}
            </ul>
          )
        }
      </QueryView>
    </section>
  );
}

function NoteRow({
  contestId,
  problem,
  limits,
}: {
  contestId: number;
  problem: Problem;
  limits: Crib['limits'];
}) {
  const { t } = useTranslation();
  const errorMessage = useErrorMessage();
  const studio = useStudioApi(contestId);
  const queryClient = useQueryClient();
  const id = useId();
  const [idea, setIdea] = useState(problem.idea);
  const [note, setNote] = useState(problem.note);
  const [saved, setSaved] = useState(false);
  const changed = idea !== problem.idea || note !== problem.note;

  const save = useMutation({
    mutationFn: () => studio.saveNote(problem.problem_id, { idea, note }),
    onSuccess: () => {
      setSaved(true);
      return queryClient.invalidateQueries({
        queryKey: ['studio', String(contestId), 'crib'],
      });
    },
    onError: (error) =>
      toast.error(errorMessage(error, t('studio.setup.notes.failed'))),
  });

  const name = problem.title
    ? `${problem.label}. ${problem.title}`
    : problem.label;

  return (
    <form
      className="grid gap-2 p-3 sm:grid-cols-[8rem_minmax(0,1fr)_auto] sm:items-start"
      data-testid={`note-${problem.label}`}
      onSubmit={(event) => {
        event.preventDefault();
        if (changed) save.mutate();
      }}
    >
      <p className="truncate pt-1.5 text-sm font-medium" title={name}>
        {name}
      </p>
      <div className="flex min-w-0 flex-col gap-2">
        <Label htmlFor={`${id}-idea`} className="sr-only">
          {t('studio.setup.notes.idea', { problem: problem.label })}
        </Label>
        <Input
          id={`${id}-idea`}
          value={idea}
          maxLength={limits.idea}
          placeholder={t('studio.setup.notes.ideaPlaceholder')}
          onChange={(event) => {
            setIdea(event.target.value);
            setSaved(false);
          }}
        />
        <Label htmlFor={`${id}-note`} className="sr-only">
          {t('studio.setup.notes.note', { problem: problem.label })}
        </Label>
        <Textarea
          id={`${id}-note`}
          value={note}
          maxLength={limits.note}
          rows={1}
          className="field-sizing-content min-h-9"
          placeholder={t('studio.setup.notes.notePlaceholder')}
          onChange={(event) => {
            setNote(event.target.value);
            setSaved(false);
          }}
        />
      </div>
      <Button
        type="submit"
        variant="outline"
        size="sm"
        disabled={!changed || save.isPending}
        aria-label={t('studio.setup.notes.save', { problem: problem.label })}
      >
        {saved && !changed ? <Check /> : null}
        {saved && !changed
          ? t('studio.setup.notes.saved')
          : t('studio.setup.notes.saveShort')}
      </Button>
    </form>
  );
}
