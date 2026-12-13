import { useErrorMessage } from '@broccoli/web-sdk/api';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import {
  Button,
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
  Input,
  Label,
  PaginatedList,
  QueryView,
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
  ShowMoreList,
  Textarea,
  toast,
  useConfirmDialog,
} from '@broccoli/web-sdk/ui';
import { useQuery, useQueryClient } from '@tanstack/react-query';
import {
  Bot,
  ChevronDown,
  ChevronRight,
  Download,
  Eye,
  Plus,
  Trash2,
  Upload,
} from 'lucide-react';
import { useRef, useState } from 'react';

import { keys, useSimilarityApi } from '../api';
import { ADD_BATCH, batches, parseReferences } from '../lib/references';
import { settled } from '../lib/settle';
import type { NewReference, Overview, ProblemStatus } from '../types';
import { ProblemLabel } from './CompareDialog';

const PROBLEMS_PER_PAGE = 20;

/**
 * Reference solutions by problem: download the problems for the generator,
 * upload what it wrote, add one by hand, and look through or delete them.
 */
export function ReferencesPanel({
  contestId,
  overview,
}: {
  contestId: number;
  overview: Overview;
}) {
  const { t } = useTranslation();
  const errorMessage = useErrorMessage();
  const api = useSimilarityApi(contestId);
  const queryClient = useQueryClient();
  const fileInput = useRef<HTMLInputElement>(null);
  const [busy, setBusy] = useState(false);
  const [adding, setAdding] = useState(false);

  const total = overview.problems.reduce((n, p) => n + p.reference_count, 0);

  const download = async () => {
    setBusy(true);
    try {
      const brief = await api.referenceBrief();
      const blob = new Blob([JSON.stringify(brief, null, 2)], {
        type: 'application/json',
      });
      const url = URL.createObjectURL(blob);
      const a = document.createElement('a');
      a.href = url;
      a.download = `contest-${contestId}-problems.json`;
      a.click();
      URL.revokeObjectURL(url);
    } catch (error) {
      toast.error(errorMessage(error, t('dolos.references.downloadFailed')));
    } finally {
      setBusy(false);
    }
  };

  const add = async (references: NewReference[]) => {
    let added = 0;
    try {
      for (const batch of batches(references, ADD_BATCH)) {
        const data = await settled(api.addReferences(batch), t);
        added += data?.data.added ?? batch.length;
      }
      toast.success(t('dolos.references.added', { count: added }));
      return true;
    } catch (error) {
      toast.error(errorMessage(error, t('dolos.references.addFailed')));
      return false;
    } finally {
      void queryClient.invalidateQueries({ queryKey: keys.all(contestId) });
    }
  };

  const upload = async (files: FileList | null) => {
    if (!files || files.length === 0) return;
    setBusy(true);
    try {
      const all: NewReference[] = [];
      for (const file of Array.from(files)) {
        const parsed = parseReferences(await file.text());
        if (!parsed.ok) {
          const { error } = parsed;
          toast.error(
            error.kind === 'entry'
              ? t('dolos.references.badEntry', {
                  file: file.name,
                  index: error.index + 1,
                })
              : t('dolos.references.badFile', { file: file.name }),
          );
          return;
        }
        all.push(...parsed.references);
      }
      if (all.length > 0) await add(all);
    } finally {
      setBusy(false);
      if (fileInput.current) fileInput.current.value = '';
    }
  };

  return (
    <div className="space-y-3">
      <div className="flex flex-wrap items-center gap-x-4 gap-y-2 rounded-lg border px-4 py-2.5">
        <p className="min-w-0 grow basis-80 text-xs text-muted-foreground">
          {t('dolos.references.intro', { count: total })}
        </p>
        <div className="flex flex-wrap gap-2">
          <Button
            variant="outline"
            size="sm"
            className="gap-1.5"
            disabled={busy}
            onClick={() => void download()}
          >
            <Download className="h-4 w-4" />
            {t('dolos.references.download')}
          </Button>
          <Button
            variant="outline"
            size="sm"
            className="gap-1.5"
            disabled={busy}
            onClick={() => fileInput.current?.click()}
          >
            <Upload className="h-4 w-4" />
            {t('dolos.references.upload')}
          </Button>
          <input
            ref={fileInput}
            type="file"
            accept="application/json,.json"
            multiple
            hidden
            aria-label={t('dolos.references.upload')}
            onChange={(e) => void upload(e.target.files)}
          />
          <Button
            size="sm"
            className="gap-1.5"
            disabled={busy}
            onClick={() => setAdding(true)}
          >
            <Plus className="h-4 w-4" />
            {t('dolos.references.add')}
          </Button>
        </div>
      </div>

      <PaginatedList items={overview.problems} pageSize={PROBLEMS_PER_PAGE}>
        {(problems) => (
          <ul className="divide-y rounded-lg border">
            {problems.map((problem) => (
              <ProblemReferences
                key={problem.problem_id}
                contestId={contestId}
                problem={problem}
              />
            ))}
          </ul>
        )}
      </PaginatedList>

      <AddReferenceDialog
        open={adding}
        overview={overview}
        onClose={() => setAdding(false)}
        onAdd={add}
      />
    </div>
  );
}

function ProblemReferences({
  contestId,
  problem,
}: {
  contestId: number;
  problem: ProblemStatus;
}) {
  const { t } = useTranslation();
  const api = useSimilarityApi(contestId);
  const queryClient = useQueryClient();
  const [open, setOpen] = useState(false);
  const [viewing, setViewing] = useState<number | null>(null);
  const [confirm, confirmDialog] = useConfirmDialog();
  const query = useQuery({
    queryKey: keys.references(contestId, problem.problem_id),
    queryFn: () => api.references(problem.problem_id),
    enabled: open,
  });

  const remove = (target: { ids?: number[]; problemId?: number }) =>
    confirm({
      title: t('dolos.references.deleteTitle'),
      description: t('dolos.references.deleteConfirm', {
        count: target.ids?.length ?? problem.reference_count,
      }),
      confirmLabel: t('dolos.references.delete'),
      destructive: true,
      failureMessage: t('dolos.references.deleteFailed'),
      onConfirm: async () => {
        try {
          await settled(api.deleteReferences(target), t);
        } finally {
          void queryClient.invalidateQueries({
            queryKey: keys.all(contestId),
          });
        }
      },
    });

  const Chevron = open ? ChevronDown : ChevronRight;
  return (
    <li className="px-4 py-1.5">
      <div className="flex flex-wrap items-center gap-x-4 gap-y-1">
        <button
          type="button"
          onClick={() => setOpen(!open)}
          aria-expanded={open}
          disabled={problem.reference_count === 0}
          className="flex min-w-0 flex-1 items-center gap-3 text-left disabled:cursor-default"
        >
          <Chevron
            className={
              problem.reference_count === 0
                ? 'h-4 w-4 shrink-0 text-transparent'
                : 'h-4 w-4 shrink-0 text-muted-foreground'
            }
          />
          <ProblemLabel label={problem.label} />
          <span className="truncate text-sm font-medium">{problem.title}</span>
          <span className="whitespace-nowrap text-xs text-muted-foreground">
            {t('dolos.references.count', { count: problem.reference_count })}
          </span>
        </button>
        {problem.reference_flagged_unreviewed > 0 && (
          <span className="inline-flex items-center gap-1 rounded-full bg-amber-500/15 px-2 py-0.5 text-xs font-medium text-amber-800 dark:text-amber-300">
            <Bot className="h-3 w-3" />
            {t('dolos.problems.toReview', {
              count: problem.reference_flagged_unreviewed,
            })}
          </span>
        )}
        {problem.reference_count > 0 && (
          <Button
            variant="ghost"
            size="sm"
            className="h-7 gap-1 text-xs text-muted-foreground"
            onClick={() => remove({ problemId: problem.problem_id })}
          >
            <Trash2 className="h-3.5 w-3.5" />
            {t('dolos.references.deleteAll')}
          </Button>
        )}
      </div>
      {open && (
        <div className="pb-2 pl-11 pt-1">
          <QueryView query={query} failure={t('dolos.references.loadFailed')}>
            {(references) => (
              <ShowMoreList items={references} limit={10} step={50}>
                {(shown) => (
                  <ul className="divide-y rounded-md border text-sm">
                    {shown.map((r) => (
                      <li
                        key={r.id}
                        className="flex items-center gap-3 px-3 py-1.5"
                      >
                        <span className="min-w-0 flex-1 truncate">
                          {r.label || t('dolos.references.unlabelled')}
                        </span>
                        <span className="whitespace-nowrap font-mono text-xs text-muted-foreground">
                          {r.language}
                        </span>
                        <span className="whitespace-nowrap text-xs text-muted-foreground tabular-nums">
                          {t('dolos.references.lines', { count: r.lines })}
                        </span>
                        <Button
                          variant="ghost"
                          size="sm"
                          className="h-7 w-7 p-0"
                          aria-label={t('dolos.references.view')}
                          title={t('dolos.references.view')}
                          onClick={() => setViewing(r.id)}
                        >
                          <Eye className="h-3.5 w-3.5" />
                        </Button>
                        <Button
                          variant="ghost"
                          size="sm"
                          className="h-7 w-7 p-0 text-muted-foreground"
                          aria-label={t('dolos.references.delete')}
                          title={t('dolos.references.delete')}
                          onClick={() => remove({ ids: [r.id] })}
                        >
                          <Trash2 className="h-3.5 w-3.5" />
                        </Button>
                      </li>
                    ))}
                  </ul>
                )}
              </ShowMoreList>
            )}
          </QueryView>
        </div>
      )}
      <ReferenceSourceDialog
        contestId={contestId}
        referenceId={viewing}
        onClose={() => setViewing(null)}
      />
      {confirmDialog}
    </li>
  );
}

function ReferenceSourceDialog({
  contestId,
  referenceId,
  onClose,
}: {
  contestId: number;
  referenceId: number | null;
  onClose: () => void;
}) {
  const { t } = useTranslation();
  const api = useSimilarityApi(contestId);
  const query = useQuery({
    queryKey: keys.reference(contestId, referenceId ?? 0),
    queryFn: () => api.reference(referenceId ?? 0),
    enabled: referenceId != null,
  });
  return (
    <Dialog open={referenceId != null} onOpenChange={(o) => !o && onClose()}>
      <DialogContent className="flex max-h-[90vh] max-w-4xl flex-col gap-3">
        <DialogHeader>
          <DialogTitle>
            {query.data?.label || t('dolos.references.unlabelled')}
          </DialogTitle>
          <DialogDescription>{query.data?.language ?? ''}</DialogDescription>
        </DialogHeader>
        <QueryView query={query} failure={t('dolos.references.loadFailed')}>
          {(reference) => (
            <pre className="min-h-0 flex-1 overflow-auto rounded-md border bg-muted/30 p-3 font-mono text-xs leading-5">
              {reference.source}
            </pre>
          )}
        </QueryView>
      </DialogContent>
    </Dialog>
  );
}

function AddReferenceDialog({
  open,
  overview,
  onClose,
  onAdd,
}: {
  open: boolean;
  overview: Overview;
  onClose: () => void;
  onAdd: (references: NewReference[]) => Promise<boolean>;
}) {
  const { t } = useTranslation();
  const [problemId, setProblemId] = useState<string>('');
  const [language, setLanguage] = useState('cpp');
  const [label, setLabel] = useState('');
  const [source, setSource] = useState('');
  const [saving, setSaving] = useState(false);

  const ready = problemId !== '' && language.trim() !== '' && source.trim();

  const submit = async () => {
    if (!ready) return;
    setSaving(true);
    const done = await onAdd([
      {
        problem_id: Number(problemId),
        language: language.trim(),
        label: label.trim(),
        source,
      },
    ]);
    setSaving(false);
    if (done) {
      setSource('');
      setLabel('');
      onClose();
    }
  };

  return (
    <Dialog open={open} onOpenChange={(o) => !o && onClose()}>
      <DialogContent className="max-w-3xl">
        <DialogHeader>
          <DialogTitle>{t('dolos.references.addTitle')}</DialogTitle>
          <DialogDescription>{t('dolos.references.addHint')}</DialogDescription>
        </DialogHeader>
        <div className="grid gap-3 sm:grid-cols-3">
          <div className="space-y-1.5">
            <Label htmlFor="dolos-ref-problem">
              {t('dolos.pairs.col.problem')}
            </Label>
            <Select value={problemId} onValueChange={setProblemId}>
              <SelectTrigger id="dolos-ref-problem">
                <SelectValue placeholder={t('dolos.references.pickProblem')} />
              </SelectTrigger>
              <SelectContent>
                {overview.problems.map((p) => (
                  <SelectItem key={p.problem_id} value={String(p.problem_id)}>
                    {p.label} · {p.title}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
          </div>
          <div className="space-y-1.5">
            <Label htmlFor="dolos-ref-language">
              {t('dolos.references.language')}
            </Label>
            <Input
              id="dolos-ref-language"
              value={language}
              onChange={(e) => setLanguage(e.target.value)}
              maxLength={64}
            />
          </div>
          <div className="space-y-1.5">
            <Label htmlFor="dolos-ref-label">
              {t('dolos.references.label')}
            </Label>
            <Input
              id="dolos-ref-label"
              value={label}
              placeholder={t('dolos.references.labelPlaceholder')}
              onChange={(e) => setLabel(e.target.value)}
              maxLength={200}
            />
          </div>
        </div>
        <div className="space-y-1.5">
          <Label htmlFor="dolos-ref-source">
            {t('dolos.references.source')}
          </Label>
          <Textarea
            id="dolos-ref-source"
            value={source}
            onChange={(e) => setSource(e.target.value)}
            rows={14}
            className="font-mono text-xs"
          />
        </div>
        <DialogFooter>
          <Button variant="outline" onClick={onClose}>
            {t('dolos.references.cancel')}
          </Button>
          <Button disabled={!ready || saving} onClick={() => void submit()}>
            {t('dolos.references.add')}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
