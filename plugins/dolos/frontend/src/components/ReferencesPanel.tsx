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
  WithTooltip,
} from '@broccoli/web-sdk/ui';
import { saveBlob } from '@broccoli/web-sdk/utils';
import { useQuery, useQueryClient } from '@tanstack/react-query';
import {
  Bot,
  Check,
  ChevronDown,
  ChevronRight,
  Copy,
  Download,
  Eye,
  FileArchive,
  Pencil,
  Plus,
  Sparkles,
  Trash2,
  Upload,
} from 'lucide-react';
import { useRef, useState } from 'react';

import { keys, useSimilarityApi } from '../api';
import { LIMITS } from '../contract.gen';
import {
  batches,
  generatorCommands,
  languageForFile,
  parseReferences,
} from '../lib/references';
import { settled } from '../lib/settle';
import type {
  NewReference,
  Overview,
  ProblemStatus,
  ReferenceSource,
} from '../types';
import { ProblemLabel } from './CompareDialog';
import { ArchiveDialog } from './ReferenceEditor';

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
  const [editing, setEditing] = useState<ReferenceSource | null>(null);
  const [zipping, setZipping] = useState(false);
  const [adding, setAdding] = useState(false);
  const [generating, setGenerating] = useState(false);

  const total = overview.problems.reduce((n, p) => n + p.reference_count, 0);

  const download = async () => {
    setBusy(true);
    try {
      const brief = await api.referenceBrief();
      const blob = new Blob([JSON.stringify(brief, null, 2)], {
        type: 'application/json',
      });
      saveBlob(blob, `contest-${contestId}-problems.json`);
    } catch (error) {
      toast.error(errorMessage(error, t('dolos.references.downloadFailed')));
    } finally {
      setBusy(false);
    }
  };

  const add = async (references: NewReference[]) => {
    let added = 0;
    let skipped = 0;
    try {
      for (const batch of batches(references, LIMITS.MAX_ADD)) {
        const data = await settled(api.addReferences(batch), t);
        added += data?.data.added ?? batch.length;
        skipped += data?.data.skipped ?? 0;
      }
      toast.success(
        skipped > 0
          ? t('dolos.references.addedSkipped', { added, skipped })
          : t('dolos.references.added', { count: added }),
      );
      return true;
    } catch (error) {
      toast.error(errorMessage(error, t('dolos.references.addFailed')));
      return false;
    } finally {
      void queryClient.invalidateQueries({ queryKey: keys.all(contestId) });
    }
  };

  const save = async (items: NewReference[]) => {
    if (!editing) return add(items);
    try {
      await settled(api.editReference(editing.id, items[0]), t);
      toast.success(t('dolos.library.saved'));
      return true;
    } catch (error) {
      toast.error(errorMessage(error, t('dolos.library.failed')));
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
            onClick={() => setGenerating(true)}
          >
            <Sparkles className="h-4 w-4" />
            {t('dolos.references.generate')}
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
          <Button
            variant="outline"
            size="sm"
            className="gap-1.5"
            disabled={busy}
            onClick={() => setZipping(true)}
          >
            <FileArchive className="h-4 w-4" />
            {t('dolos.library.zip')}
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
                edit={setEditing}
              />
            ))}
          </ul>
        )}
      </PaginatedList>

      <GenerateDialog
        open={generating}
        contestId={contestId}
        busy={busy}
        onClose={() => setGenerating(false)}
        onDownload={() => void download()}
        onUpload={() => {
          setGenerating(false);
          fileInput.current?.click();
        }}
      />

      {(adding || editing) && (
        <AddReferenceDialog
          initial={editing}
          overview={overview}
          onClose={() => {
            setAdding(false);
            setEditing(null);
          }}
          onAdd={save}
        />
      )}
      {zipping && (
        <ArchiveDialog
          contestId={contestId}
          overview={overview}
          onClose={() => setZipping(false)}
        />
      )}
    </div>
  );
}

function ProblemReferences({
  contestId,
  problem,
  edit,
}: {
  edit: (r: ReferenceSource) => void;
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
                        <WithTooltip content={t('dolos.references.view')}>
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
                        </WithTooltip>
                        <WithTooltip content={t('dolos.references.delete')}>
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
                        </WithTooltip>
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
        edit={edit}
        onClose={() => setViewing(null)}
      />
      {confirmDialog}
    </li>
  );
}

function ReferenceSourceDialog({
  contestId,
  referenceId,
  edit,
  onClose,
}: {
  edit: (r: ReferenceSource) => void;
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
            <>
              <Button
                variant="outline"
                size="sm"
                className="self-start"
                onClick={() => {
                  onClose();
                  edit(reference);
                }}
              >
                <Pencil className="h-4 w-4" />
                {t('dolos.library.edit')}
              </Button>
              <pre className="min-h-0 flex-1 overflow-auto rounded-md border bg-muted/30 p-3 font-mono text-xs leading-5">
                {reference.source}
              </pre>
            </>
          )}
        </QueryView>
      </DialogContent>
    </Dialog>
  );
}

function AddReferenceDialog({
  initial,
  overview,
  onClose,
  onAdd,
}: {
  initial: ReferenceSource | null;
  overview: Overview;
  onClose: () => void;
  onAdd: (references: NewReference[]) => Promise<boolean>;
}) {
  const { t } = useTranslation();
  const [problemId, setProblemId] = useState<string>(
    initial ? String(initial.problem_id) : '',
  );
  const [language, setLanguage] = useState(initial?.language ?? 'cpp');
  const [label, setLabel] = useState(initial?.label ?? '');
  const [source, setSource] = useState(initial?.source ?? '');
  const [files, setFiles] = useState<CodeFile[]>([]);
  const [saving, setSaving] = useState(false);
  const filePicker = useRef<HTMLInputElement>(null);

  const ready =
    problemId !== '' &&
    language.trim() !== '' &&
    (files.length > 0 || source.trim() !== '');

  const pick = async (list: FileList | null) => {
    if (!list || list.length === 0) return;
    if (
      Array.from(list).some(
        (f) => f.size > overview.import_options.source_bytes,
      )
    ) {
      toast.error(
        t('dolos.library.sourceLimit', {
          kib: overview.import_options.source_bytes / 1024,
        }),
      );
      if (filePicker.current) filePicker.current.value = '';
      return;
    }
    const read = await Promise.all(
      Array.from(list, async (file) => ({
        name: file.name,
        language: languageForFile(file.name, overview.import_options.languages),
        source: await file.text(),
      })),
    );
    if (filePicker.current) filePicker.current.value = '';
    if (read.some((f) => !f.language)) {
      toast.error(t('dolos.apiError.INVALID_REFERENCE'));
      return;
    }
    const usable = read.filter((f) => f.source.trim() !== '');
    if (usable.length === 1 && files.length === 0) {
      // One file reads like a paste, so its language and code can be checked.
      setSource(usable[0].source);
      if (usable[0].language) setLanguage(usable[0].language);
      if (!label.trim()) setLabel(usable[0].name);
    } else {
      setFiles((held) => [...held, ...usable]);
    }
  };

  const submit = async () => {
    if (!ready) return;
    setSaving(true);
    const problem_id = Number(problemId);
    const done = await onAdd(
      files.length > 0
        ? files.map((f) => ({
            problem_id,
            language: f.language ?? language.trim(),
            label: label.trim() || f.name,
            source: f.source,
          }))
        : [
            {
              problem_id,
              language: language.trim(),
              label: label.trim(),
              source,
            },
          ],
    );
    setSaving(false);
    if (done) {
      setSource('');
      setLabel('');
      setFiles([]);
      onClose();
    }
  };

  return (
    <Dialog open onOpenChange={(o) => !o && onClose()}>
      <DialogContent className="max-h-[92vh] overflow-auto sm:max-w-3xl">
        <DialogHeader>
          <DialogTitle>
            {t(initial ? 'dolos.library.edit' : 'dolos.references.addTitle')}
          </DialogTitle>
          <DialogDescription>
            {t('dolos.analysis.referencesHint')}
          </DialogDescription>
        </DialogHeader>
        <div className="grid gap-3 sm:grid-cols-3">
          <div className="space-y-1.5">
            <Label htmlFor="dolos-ref-problem">
              {t('dolos.pairs.col.problem')}
            </Label>
            <Select
              disabled={initial != null}
              value={problemId}
              onValueChange={setProblemId}
            >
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
            <Select value={language} onValueChange={setLanguage}>
              <SelectTrigger
                id="dolos-ref-language"
                aria-label={t('dolos.references.language')}
              >
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                {overview.import_options.languages.map((lang) => (
                  <SelectItem key={lang.id} value={lang.id}>
                    {lang.name}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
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
          <div className="flex items-center justify-between gap-2">
            <Label htmlFor="dolos-ref-source">
              {files.length > 0
                ? t('dolos.references.files', { count: files.length })
                : t('dolos.references.source')}
            </Label>
            <div className="flex gap-2">
              {files.length > 0 && (
                <Button variant="ghost" size="sm" onClick={() => setFiles([])}>
                  {t('dolos.references.clearFiles')}
                </Button>
              )}
              <Button
                variant="outline"
                size="sm"
                className="gap-1.5"
                onClick={() => filePicker.current?.click()}
              >
                <Upload className="h-4 w-4" />
                {t('dolos.references.chooseFiles')}
              </Button>
              <input
                ref={filePicker}
                type="file"
                multiple={initial == null}
                hidden
                aria-label={t('dolos.references.chooseFiles')}
                onChange={(e) => void pick(e.target.files)}
              />
            </div>
          </div>
          {files.length > 0 ? (
            <>
              <ul
                id="dolos-ref-source"
                className="max-h-72 divide-y overflow-y-auto rounded-md border"
              >
                {files.map((f, i) => (
                  <li
                    key={`${f.name}-${i}`}
                    className="flex items-center justify-between gap-3 px-3 py-2 text-sm"
                  >
                    <span className="min-w-0 truncate">{f.name}</span>
                    <span className="shrink-0 font-mono text-xs text-muted-foreground">
                      {f.language ?? language.trim()}
                    </span>
                  </li>
                ))}
              </ul>
              <p className="text-xs text-muted-foreground">
                {t('dolos.references.filesHint')}
              </p>
            </>
          ) : (
            <Textarea
              id="dolos-ref-source"
              value={source}
              onChange={(e) => setSource(e.target.value)}
              rows={14}
              className="font-mono text-xs"
            />
          )}
        </div>
        <DialogFooter>
          <Button variant="outline" onClick={onClose}>
            {t('dolos.references.cancel')}
          </Button>
          <Button disabled={!ready || saving} onClick={() => void submit()}>
            {t(initial ? 'dolos.library.save' : 'dolos.references.add')}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

interface CodeFile {
  name: string;
  /** From the extension; the dialog's language when it names none. */
  language: string | undefined;
  source: string;
}

const SHELLS = ['posix', 'powershell'] as const;

/** The key variables the generator's shipped providers file reads. */
const GENERATOR_KEYS = [
  'ANTHROPIC_API_KEY',
  'OPENAI_API_KEY',
  'DEEPSEEK_API_KEY',
  'DASHSCOPE_API_KEY',
  'MOONSHOT_API_KEY',
  'ZHIPU_API_KEY',
  'GEMINI_API_KEY',
  'HUNYUAN_API_KEY',
  'ARK_API_KEY',
];

/** The three steps of generating references, with the commands to copy. */
function GenerateDialog({
  open,
  contestId,
  busy,
  onClose,
  onDownload,
  onUpload,
}: {
  open: boolean;
  contestId: number;
  busy: boolean;
  onClose: () => void;
  onDownload: () => void;
  onUpload: () => void;
}) {
  const { t } = useTranslation();
  const [shell, setShell] = useState<'posix' | 'powershell'>('posix');
  const [copied, setCopied] = useState(false);
  const commands = generatorCommands(contestId, shell);

  const copy = async () => {
    try {
      await navigator.clipboard.writeText(commands);
      setCopied(true);
      toast.success(t('dolos.references.copied'));
    } catch {
      setCopied(false);
    }
  };

  const step = (n: number) => (
    <span className="flex h-5 w-5 shrink-0 items-center justify-center rounded-full bg-muted text-xs font-semibold">
      {n}
    </span>
  );

  return (
    <Dialog open={open} onOpenChange={(o) => !o && onClose()}>
      <DialogContent className="max-w-3xl">
        <DialogHeader>
          <DialogTitle>{t('dolos.references.generateTitle')}</DialogTitle>
        </DialogHeader>
        <ol className="space-y-4 text-sm">
          <li className="flex items-center gap-3">
            {step(1)}
            <span className="grow">{t('dolos.references.generateStep1')}</span>
            <Button
              variant="outline"
              size="sm"
              className="gap-1.5"
              disabled={busy}
              onClick={onDownload}
            >
              <Download className="h-4 w-4" />
              {t('dolos.references.download')}
            </Button>
          </li>
          <li className="flex gap-3">
            {step(2)}
            <div className="min-w-0 grow space-y-2">
              <p>{t('dolos.references.generateStep2')}</p>
              <div className="flex items-center justify-between gap-2">
                <div className="flex gap-1">
                  {SHELLS.map((s) => (
                    <Button
                      key={s}
                      variant={shell === s ? 'secondary' : 'ghost'}
                      size="sm"
                      onClick={() => {
                        setShell(s);
                        setCopied(false);
                      }}
                    >
                      {t(`dolos.references.shell.${s}`)}
                    </Button>
                  ))}
                </div>
                <Button
                  variant="outline"
                  size="sm"
                  className="gap-1.5"
                  onClick={() => void copy()}
                >
                  {copied ? (
                    <Check className="h-4 w-4" />
                  ) : (
                    <Copy className="h-4 w-4" />
                  )}
                  {t('dolos.references.copy')}
                </Button>
              </div>
              <pre className="overflow-x-auto rounded-md border bg-muted/40 p-3 font-mono text-xs leading-relaxed">
                {commands}
              </pre>
              <div className="flex flex-wrap items-center gap-1.5 text-xs text-muted-foreground">
                <span>{t('dolos.references.generateKeys')}</span>
                {GENERATOR_KEYS.map((key) => (
                  <code key={key} className="rounded bg-muted px-1 font-mono">
                    {key}
                  </code>
                ))}
              </div>
            </div>
          </li>
          <li className="flex items-center gap-3">
            {step(3)}
            <span className="grow">{t('dolos.references.generateStep3')}</span>
            <Button size="sm" className="gap-1.5" onClick={onUpload}>
              <Upload className="h-4 w-4" />
              {t('dolos.references.upload')}
            </Button>
          </li>
        </ol>
      </DialogContent>
    </Dialog>
  );
}
