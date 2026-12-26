import {
  errorKind,
  useApiClient,
  useErrorMessage,
} from '@broccoli/web-sdk/api';
import { useAuth } from '@broccoli/web-sdk/auth';
import type { ContestProblem } from '@broccoli/web-sdk/contest';
import {
  idempotencyOutcome,
  loadedData,
  unsettledMessageKey,
  useIdempotentRequest,
  useIsMobile,
  useQueryState,
  useRegistries,
} from '@broccoli/web-sdk/hooks';
import {
  useFormat,
  useIdentifierLabel,
  useTranslation,
} from '@broccoli/web-sdk/i18n';
import { useAnnounceChange } from '@broccoli/web-sdk/live';
import { CONTEST_MANAGE, PROBLEM_CREATE } from '@broccoli/web-sdk/permissions';
import {
  Button,
  FileDropZone,
  FilterDropdown,
  Input,
  Label,
  PaginatedList,
  QueryErrorState,
  QueryLoading,
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
  Sheet,
  SheetContent,
  SheetDescription,
  SheetTitle,
} from '@broccoli/web-sdk/ui';
import { useQuery } from '@tanstack/react-query';
import { Filter, Search, Upload } from 'lucide-react';
import { useCallback, useMemo, useRef, useState } from 'react';
import { Link, useNavigate } from 'react-router';
import { toast } from 'sonner';

import { LeaveDialog } from '@/components/LeaveDialog';
import { PageLayout } from '@/components/PageLayout';
import { Unauthorized } from '@/components/Unauthorized';
import { useAttachToContest } from '@/features/admin/hooks/use-attach-to-contest';
import { problemEditorPath } from '@/features/problem/editor-sections';
import {
  formatName,
  type PackageFormatRef,
  type PackagePreview,
  previewPackage,
  stagePackage,
  usePackageFormats,
} from '@/features/problem-import/api';
import {
  useFormatTitle,
  useLanguageName,
} from '@/features/problem-import/format-text';
import { FormatGuide } from '@/features/problem-import/FormatGuide';
import {
  batchLabels,
  clashingLabels,
  packageMatches,
  type PackageShelf,
  packageShelf,
  type PackageStage,
  packageTitle,
  readiness,
  statementLanguage,
} from '@/features/problem-import/package-import';
import { PackageDetail } from '@/features/problem-import/PackageDetail';
import { PackageTable } from '@/features/problem-import/PackageTable';
import { useLeaveGuard } from '@/hooks/use-leave-guard';
import { awaitImportJob } from '@/lib/import-job';

/** One package the setter added, and what has happened to it. */
export interface PackageEntry {
  id: number;
  file: File;
  stage: PackageStage;
  preview?: PackagePreview;
  /** Left out of the import by the setter. */
  skipped: boolean;
  /** The statement language the setter picked for this package. */
  language?: string;
  /** Its label in the contest. */
  label: string;
}

/** How the import of one package ended, as far as this page knows. */
type ImportEnd =
  | { kind: 'imported'; problemId: number; warning?: string }
  | { kind: 'failed' | 'unknown' };

function isZip(file: File) {
  return (
    file.name.toLowerCase().endsWith('.zip') ||
    file.type === 'application/zip' ||
    file.type === 'application/x-zip-compressed'
  );
}

/** A batch this long gets a search and a filter. */
const FILTER_FROM = 6;
/** Cards on one page of a long batch. */
const PAGE_SIZE = 20;

/**
 * Whether the next import takes this package: included, importable, and
 * reviewed or failed in a way a retry cannot duplicate.
 */
function willImport(e: PackageEntry): boolean {
  return (
    !e.skipped &&
    !!e.preview?.importable &&
    (e.stage.kind === 'reviewing' || e.stage.kind === 'importFailed')
  );
}

/** Where the setter came from: the contest's problems or all problems. */
function listPath(contestId?: number) {
  return contestId ? `/contests/${contestId}/problems` : '/problems';
}

export function ProblemImportView({ contestId }: { contestId?: number }) {
  const { t } = useTranslation();
  const { user } = useAuth();

  // Importing into a contest also adds each problem to it.
  if (
    !user ||
    !user.permissions.includes(PROBLEM_CREATE) ||
    (contestId && !user.permissions.includes(CONTEST_MANAGE))
  ) {
    return <Unauthorized />;
  }

  return (
    <PageLayout
      pageId="problem-import"
      title={t('packageImport.title')}
      subtitle={
        contestId
          ? t('packageImport.subtitleContest')
          : t('packageImport.subtitle')
      }
      back={{
        label: contestId
          ? t('packageImport.backToContestProblems')
          : t('packageImport.backToProblems'),
        link: <Link to={listPath(contestId)} />,
      }}
    >
      <ImportWorkspace contestId={contestId} />
    </PageLayout>
  );
}

function ImportWorkspace({ contestId }: { contestId?: number }) {
  const { t, locale } = useTranslation();
  const apiClient = useApiClient();
  const errorMessage = useErrorMessage();
  const announceChange = useAnnounceChange();
  const navigate = useNavigate();
  const sendIdempotent = useIdempotentRequest();
  const attachToContest = useAttachToContest();
  const label = useIdentifierLabel();
  const languageName = useLanguageName();
  const formatTitle = useFormatTitle();
  const { list } = useFormat();

  const formatsQuery = usePackageFormats();
  const formats = useQueryState(formatsQuery);
  const registries = loadedData(useQueryState(useRegistries()));
  const practiceTypes = registries?.practice_contest_types;

  const contest = useQuery({
    queryKey: ['contest', contestId],
    enabled: !!contestId,
    queryFn: async () => {
      const { data, error } = await apiClient.GET('/contests/{id}', {
        params: { path: { id: contestId! } },
      });
      if (error) throw error;
      return data;
    },
  });
  const contestLabels = useQuery({
    queryKey: ['contest-problems', contestId, 'labels'],
    enabled: !!contestId,
    queryFn: async () => {
      const { data, error } = await apiClient.GET('/contests/{id}/problems', {
        params: { path: { id: contestId! } },
      });
      if (error) throw error;
      return new Set(data.map((p: ContestProblem) => p.label));
    },
  });
  // In a contest the page waits for the contest and its labels, so the
  // batch's labels are picked and checked against the labels it holds.
  const contestState = useQueryState(contest);
  const contestLabelsState = useQueryState(contestLabels);
  const loadedLabels = loadedData(contestLabelsState);
  const usedLabels = useMemo(
    () => loadedLabels ?? new Set<string>(),
    [loadedLabels],
  );

  const [entries, setEntries] = useState<PackageEntry[]>([]);
  const [chosenContestType, setChosenContestType] = useState<string>();
  const [chosenLanguage, setChosenLanguage] = useState<string>();
  const [importing, setImporting] = useState(false);
  // Whether an import runs, as of now rather than of the last render.
  const runningRef = useRef(false);
  const blocker = useLeaveGuard(importing, () => !runningRef.current);
  const [query, setQuery] = useState('');
  const [shelf, setShelf] = useState<PackageShelf | 'all'>('all');
  const [selectedId, setSelectedId] = useState<number>();
  const [sheetOpen, setSheetOpen] = useState(false);
  const [detailTab, setDetailTab] = useState('overview');
  const isMobile = useIsMobile();
  const nextId = useRef(1);
  const uploads = useRef<Promise<void>>(Promise.resolve());
  // The entries as last rendered, for work that runs between renders.
  const entriesRef = useRef(entries);
  entriesRef.current = entries;
  // The latest format request of each package: an answer to an earlier one
  // is dropped.
  const formatRequests = useRef(new Map<number, number>());

  // A problem's practice rules: the setter's pick, else the contest's own
  // type when it judges practice, else the first that does.
  const contestType =
    chosenContestType ??
    (contestState.status === 'data' &&
    contestState.data.contest_type &&
    practiceTypes?.includes(contestState.data.contest_type)
      ? contestState.data.contest_type
      : practiceTypes?.[0]);

  const update = useCallback(
    (id: number, change: (entry: PackageEntry) => PackageEntry) =>
      setEntries((all) => all.map((e) => (e.id === id ? change(e) : e))),
    [],
  );

  const upload = useCallback(
    async (entry: PackageEntry) => {
      try {
        const preview = await stagePackage(apiClient, entry.file);
        // Uploads run one at a time, so the entries read here are current
        // for every package staged before this one.
        const twin = entriesRef.current.some(
          (e) => e.id !== entry.id && e.preview?.package === preview.package,
        );
        if (twin) {
          toast.info(t('packageImport.duplicate', { file: entry.file.name }));
          setEntries((all) => all.filter((e) => e.id !== entry.id));
          return;
        }
        update(entry.id, (e) => ({
          ...e,
          preview,
          stage: { kind: 'reviewing' },
        }));
      } catch (error) {
        update(entry.id, (e) => ({
          ...e,
          stage: {
            kind: 'unreadable',
            message: errorMessage(error, t('packageImport.uploadFailed')),
          },
        }));
      }
    },
    [apiClient, errorMessage, t, update],
  );

  function addFiles(files: File[]) {
    const zips = files.filter(isZip);
    const others = files.filter((f) => !isZip(f));
    if (others.length > 0) {
      toast.error(
        t('packageImport.notZip', { files: list(others.map((f) => f.name)) }),
      );
    }
    if (zips.length === 0) return;
    const labels = batchLabels(
      new Set([...usedLabels, ...entriesRef.current.map((e) => e.label)]),
      zips.length,
    );
    const added = zips.map(
      (file, i): PackageEntry => ({
        id: nextId.current++,
        file,
        stage: { kind: 'uploading' },
        skipped: false,
        label: labels[i],
      }),
    );
    entriesRef.current = [...entriesRef.current, ...added];
    setEntries((all) => [...all, ...added]);
    // Packages upload one at a time, in the order they were added, so a
    // large one does not starve the rest of the connection.
    for (const entry of added) {
      uploads.current = uploads.current.then(() => upload(entry));
    }
  }

  async function changeFormat(entry: PackageEntry, format: PackageFormatRef) {
    if (!entry.preview || entry.stage.kind !== 'reviewing') return;
    const request = (formatRequests.current.get(entry.id) ?? 0) + 1;
    formatRequests.current.set(entry.id, request);
    update(entry.id, (e) => ({ ...e, stage: { kind: 'uploading' } }));
    // Only the latest request's answer lands, and only on a package still
    // waiting for it.
    const settle = (change: (e: PackageEntry) => PackageEntry) =>
      update(entry.id, (e) =>
        formatRequests.current.get(entry.id) === request &&
        e.stage.kind === 'uploading'
          ? change(e)
          : e,
      );
    try {
      const preview = await previewPackage(
        apiClient,
        entry.preview.package,
        formatName(format),
      );
      settle((e) => ({ ...e, preview, stage: { kind: 'reviewing' } }));
    } catch (error) {
      if (formatRequests.current.get(entry.id) === request) {
        toast.error(errorMessage(error, t('packageImport.uploadFailed')));
      }
      settle((e) => ({ ...e, stage: { kind: 'reviewing' } }));
    }
  }

  // One language for the batch is worth offering only when several
  // packages have statements to choose among; a single package's card
  // offers its own.
  const languages = useMemo(() => {
    const all = new Set<string>();
    const withStatements = entries.filter(
      (e) => (e.preview?.statements.length ?? 0) > 0,
    );
    if (withStatements.length < 2) return [];
    for (const e of withStatements) {
      for (const s of e.preview?.statements ?? []) all.add(s.language);
    }
    return [...all];
  }, [entries]);

  const languageOf = (entry: PackageEntry) =>
    statementLanguage(
      entry.preview?.statements.map((s) => s.language) ?? [],
      entry.language ?? chosenLanguage,
      locale,
    );

  const clashes = contestId
    ? clashingLabels(
        usedLabels,
        entries.filter((e) => willImport(e)).map((e) => e.label),
      )
    : new Set<string>();

  const toImport = entries.filter(willImport);
  const blocked = entries.filter(
    (e) => e.stage.kind === 'reviewing' && !e.preview?.importable,
  ).length;
  const busy = entries.some((e) => e.stage.kind === 'uploading');
  const missingLabel =
    !!contestId &&
    toImport.some((e) => !e.label.trim() || clashes.has(e.label.trim()));
  const canImport =
    toImport.length > 0 &&
    !!contestType &&
    !busy &&
    !importing &&
    !missingLabel;

  const refetchLists = () => {
    void announceChange('problem-list');
    if (contestId) {
      void announceChange('contest-problems', { contest: contestId });
    }
  };

  async function importOne(entry: PackageEntry): Promise<ImportEnd> {
    const preview = entry.preview!;
    update(entry.id, (e) => ({ ...e, stage: { kind: 'importing' } }));
    const body = {
      format: preview.format ? formatName(preview.format) : undefined,
      statement_language: languageOf(entry),
      default_contest_type: contestType!,
    };
    const started = await sendIdempotent(
      { package: preview.package, body },
      (key) =>
        apiClient.POST('/problem-packages/{package}/import', {
          headers: { 'Idempotency-Key': key },
          params: { path: { package: preview.package } },
          body,
        }),
    );
    // The import runs as a job; its answer is the job's once it ends. A
    // replayed request answers the same job, so a retry never imports twice.
    const result = await awaitImportJob(apiClient, started, 'problem');
    const outcome = result.error ? idempotencyOutcome(result.error) : null;
    if (
      result.lost ||
      outcome === 'outcome-unknown' ||
      (!result.data && (outcome === 'already-done' || !result.error))
    ) {
      // An earlier attempt may have created the problem, and a retry would
      // run under a fresh key and create it again: the package leaves the
      // import, and the setter checks the problem list.
      refetchLists();
      update(entry.id, (e) => ({
        ...e,
        stage: { kind: 'unsettled', message: t('packageImport.importUnknown') },
      }));
      return { kind: 'unknown' };
    }
    if (result.error && outcome !== 'already-done') {
      // A plain failure created nothing, and one still in progress keeps
      // its key, so a retry is safe in both.
      update(entry.id, (e) => ({
        ...e,
        stage: {
          kind: 'importFailed',
          message:
            outcome === 'in-progress'
              ? t(unsettledMessageKey('in-progress'))
              : errorMessage(result.error, t('packageImport.importFailed')),
        },
      }));
      return { kind: 'failed' };
    }
    if (!result.data) return { kind: 'unknown' };
    const problemId = result.data.problem.id;
    let warning: string | undefined;
    if (contestId) {
      const attached = await attachToContest(
        contestId,
        problemId,
        entry.label.trim(),
      );
      if (attached === 'failed')
        warning = t('toast.problem.createdNotAttached');
      if (attached === 'unsettled')
        warning = t('toast.problem.createdAttachUnknown');
    }
    update(entry.id, (e) => ({
      ...e,
      stage: { kind: 'imported', problemId, warning },
    }));
    return { kind: 'imported', problemId, warning };
  }

  async function importAll(queued: PackageEntry[] = toImport) {
    runningRef.current = true;
    setImporting(true);
    const ends: ImportEnd[] = [];
    try {
      for (const entry of queued) {
        // A package that fails, however it does, leaves the rest to import.
        const end = await importOne(entry).catch((error: unknown) => {
          update(entry.id, (e) => ({
            ...e,
            stage: {
              kind: 'importFailed',
              // The request got no answer, so the import may be running. Its
              // idempotency key is kept: importing the package again picks
              // that import up instead of starting a second one.
              message:
                errorKind(error) === 'network'
                  ? t('packageImport.importUnanswered')
                  : errorMessage(error, t('packageImport.importFailed')),
            },
          }));
          return { kind: 'failed' } as const;
        });
        ends.push(end);
      }
    } finally {
      runningRef.current = false;
      setImporting(false);
      refetchLists();
    }
    const imported = ends.filter((end) => end.kind === 'imported');
    const unknown = ends.filter((end) => end.kind === 'unknown').length;
    const failed = queued.length - imported.length - unknown;
    // A lone package opens its editor, unless it came with a warning, its
    // own or the import's, that the setter must read here first.
    if (
      imported.length === 1 &&
      failed + unknown === 0 &&
      entries.length === 1 &&
      !imported[0].warning &&
      readiness(true, entries[0].preview?.notes ?? []) === 'clean'
    ) {
      toast.success(t('packageImport.importedOne'));
      navigate(problemEditorPath(imported[0].problemId, { contestId }));
      return;
    }
    if (failed + unknown === 0) {
      toast.success(
        t('packageImport.importedMany', { count: imported.length }),
      );
    } else {
      toast.error(
        t('packageImport.importedSome', {
          count: imported.length,
          failed,
          unknown,
        }),
      );
    }
  }

  if (formats.status === 'loading') return <QueryLoading />;
  if (formats.status === 'error') return <QueryErrorState state={formats} />;
  if (contestId) {
    if (
      contestState.status === 'loading' ||
      contestLabelsState.status === 'loading'
    )
      return <QueryLoading />;
    if (contestState.status === 'error')
      return <QueryErrorState state={contestState} />;
    if (contestLabelsState.status === 'error')
      return <QueryErrorState state={contestLabelsState} />;
  }
  const formatList = formats.status === 'data' ? formats.data : [];
  if (formatList.length === 0) {
    return (
      <div className="rounded-lg border border-dashed p-8 text-center text-sm text-muted-foreground">
        {t('packageImport.noFormats')}
      </div>
    );
  }

  const settled = entries.filter((e) => e.stage.kind === 'imported').length;
  const allDone = entries.length > 0 && settled === entries.length;

  const shelfOf = (e: PackageEntry) =>
    packageShelf(
      e.stage,
      e.preview?.importable,
      e.preview?.notes ?? [],
      e.skipped,
    );
  const shelfCount = (wanted: PackageShelf) =>
    entries.filter((e) => shelfOf(e) === wanted).length;
  const filtering = entries.length >= FILTER_FROM;
  const shown = filtering
    ? entries.filter(
        (e) =>
          (shelf === 'all' || shelfOf(e) === shelf) &&
          packageMatches(
            query,
            packageTitle(e.preview, languageOf(e), e.file.name),
            e.file.name,
          ),
      )
    : entries;

  // The package the detail pane shows: the setter's pick, else the first
  // that needs a look, else the first.
  const selected =
    entries.find((e) => e.id === selectedId) ??
    shown.find((e) => shelfOf(e) === 'needsLook') ??
    shown[0];
  const select = (id: number) => {
    // A newly opened package starts on its overview, where its warnings are.
    if (id !== selected?.id) setDetailTab('overview');
    setSelectedId(id);
    if (isMobile) setSheetOpen(true);
  };
  // A package that could not be read is read again; one whose import
  // failed is imported again, as it was read.
  const retry = (entry: PackageEntry) => {
    if (entry.stage.kind === 'importFailed') {
      if (willImport(entry) && contestType && !importing && !busy) {
        void importAll([entry]);
      }
      return;
    }
    update(entry.id, (e) => ({ ...e, stage: { kind: 'uploading' } }));
    uploads.current = uploads.current.then(() => upload(entry));
  };
  const detail = selected && (
    <PackageDetail
      key={selected.id}
      entry={selected}
      language={languageOf(selected)}
      locked={importing}
      onLanguage={(language) =>
        update(selected.id, (e) => ({ ...e, language }))
      }
      onFormat={(format) => void changeFormat(selected, format)}
      onRetry={() => retry(selected)}
      tab={detailTab}
      onTab={setDetailTab}
    />
  );

  if (entries.length === 0) {
    return (
      <div className="flex flex-col gap-4">
        <FileDropZone
          multiple
          accept=".zip,application/zip"
          onFilesSelected={addFiles}
          aria-label={t('packageImport.dropLabel')}
          className="py-10"
        >
          <Upload className="h-5 w-5" />
          <span className="font-medium text-foreground">
            {t('packageImport.dropPrompt')}
          </span>
          <span className="text-xs">
            {t('packageImport.reads', {
              formats: list(formatList.map(formatTitle)),
            })}
          </span>
        </FileDropZone>
        <FormatGuide formats={formatList} />
      </div>
    );
  }

  return (
    <div className="flex flex-col gap-4">
      <LeaveDialog
        blocker={blocker}
        title={t('packageImport.leave.title')}
        description={t('packageImport.leave.description')}
        stay={t('packageImport.leave.stay')}
        leave={t('admin.editor.unsaved.leave')}
      />
      <div className="flex flex-wrap items-start gap-x-4 gap-y-3">
        <div className="min-w-56 flex-1 space-y-1">
          <Label htmlFor="import-contest-type">
            {t('packageImport.practiceType')}
          </Label>
          <Select
            value={contestType ?? ''}
            onValueChange={setChosenContestType}
            disabled={!practiceTypes || practiceTypes.length === 0 || importing}
          >
            <SelectTrigger id="import-contest-type" className="h-9">
              <SelectValue placeholder={t('admin.field.selectPlaceholder')} />
            </SelectTrigger>
            <SelectContent>
              {(practiceTypes ?? []).map((type) => (
                <SelectItem key={type} value={type}>
                  {label('contestType', type)}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
          <p className="text-xs text-muted-foreground">
            {t('packageImport.practiceTypeHint')}
          </p>
        </div>
        {languages.length > 1 && (
          <div className="min-w-56 flex-1 space-y-1">
            <Label htmlFor="import-language">
              {t('packageImport.statementLanguage')}
            </Label>
            <Select
              value={statementLanguage(languages, chosenLanguage, locale) ?? ''}
              onValueChange={(value) => {
                setChosenLanguage(value);
                // The batch's language replaces the picks made one by one.
                setEntries((all) =>
                  all.map((e) => ({ ...e, language: undefined })),
                );
              }}
              disabled={importing}
            >
              <SelectTrigger id="import-language" className="h-9">
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                {languages.map((language) => (
                  <SelectItem key={language} value={language}>
                    {languageName(language)}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
          </div>
        )}
        <FileDropZone
          multiple
          accept=".zip,application/zip"
          onFilesSelected={addFiles}
          aria-label={t('packageImport.dropLabel')}
          className="w-full flex-row gap-2 py-2 sm:mt-6 sm:w-auto sm:px-6"
        >
          <Upload className="h-4 w-4" />
          <span className="font-medium text-foreground">
            {t('packageImport.dropMore')}
          </span>
        </FileDropZone>
      </div>

      <div className="grid items-start gap-4 md:grid-cols-[minmax(0,1fr)_20rem] xl:grid-cols-[minmax(0,1fr)_26rem]">
        <div className="min-w-0 space-y-3">
          {filtering && (
            <div className="flex flex-wrap gap-2">
              <div className="relative min-w-48 flex-1">
                <Search
                  className="pointer-events-none absolute left-2.5 top-1/2 h-4 w-4 -translate-y-1/2 text-muted-foreground"
                  aria-hidden
                />
                <Input
                  type="search"
                  value={query}
                  onChange={(e) => setQuery(e.target.value)}
                  placeholder={t('packageImport.search')}
                  aria-label={t('packageImport.search')}
                  className="h-9 pl-8"
                />
              </div>
              <FilterDropdown
                icon={<Filter className="h-4 w-4" />}
                value={shelf}
                onChange={(value) => setShelf(value as PackageShelf | 'all')}
                className="w-full sm:w-56"
                options={[
                  {
                    value: 'all',
                    label: t('packageImport.shelf.all', {
                      count: entries.length,
                    }),
                  },
                  {
                    value: 'needsLook',
                    label: t('packageImport.shelf.needsLook', {
                      count: shelfCount('needsLook'),
                    }),
                  },
                  {
                    value: 'ready',
                    label: t('packageImport.shelf.ready', {
                      count: shelfCount('ready'),
                    }),
                  },
                  {
                    value: 'imported',
                    label: t('packageImport.shelf.imported', {
                      count: shelfCount('imported'),
                    }),
                  },
                ]}
              />
            </div>
          )}

          {filtering && shown.length === 0 ? (
            <div className="rounded-lg border border-dashed p-6 text-center text-sm text-muted-foreground">
              <p>{t('packageImport.noMatch')}</p>
              <Button
                variant="link"
                size="sm"
                onClick={() => {
                  setQuery('');
                  setShelf('all');
                }}
              >
                {t('packageImport.clearFilter')}
              </Button>
            </div>
          ) : (
            <PaginatedList
              // A new search or filter starts on its first page.
              key={`${shelf}\n${query}`}
              items={shown}
              pageSize={PAGE_SIZE}
            >
              {(page) => (
                <PackageTable
                  entries={page}
                  selected={selected?.id}
                  contestId={contestId}
                  languageOf={languageOf}
                  clashes={clashes}
                  locked={importing}
                  onSelect={select}
                  onSkip={(id, skipped) =>
                    update(id, (e) => ({ ...e, skipped }))
                  }
                  onRemove={(id) =>
                    setEntries((all) => all.filter((e) => e.id !== id))
                  }
                  onLabel={(id, value) =>
                    update(id, (e) => ({ ...e, label: value }))
                  }
                />
              )}
            </PaginatedList>
          )}
        </div>

        {!isMobile && detail && (
          <aside
            aria-label={t('packageImport.detailPane')}
            className="sticky top-4 max-h-[calc(100dvh-10rem)] overflow-y-auto rounded-lg border bg-card p-4"
          >
            {detail}
          </aside>
        )}
      </div>

      {isMobile && (
        <Sheet open={sheetOpen && !!detail} onOpenChange={setSheetOpen}>
          <SheetContent
            side="bottom"
            className="max-h-[85dvh] overflow-y-auto rounded-t-xl p-4"
          >
            <SheetTitle className="sr-only">
              {t('packageImport.detailPane')}
            </SheetTitle>
            <SheetDescription className="sr-only">
              {t('packageImport.detailPaneHint')}
            </SheetDescription>
            {detail}
          </SheetContent>
        </Sheet>
      )}

      {entries.length > 0 && (
        <div className="sticky bottom-0 z-20 -mx-4 -mb-4 border-t bg-background/95 backdrop-blur md:-mx-6 md:-mb-6">
          <div className="flex flex-wrap items-center gap-3 px-4 py-3 md:px-6">
            <p className="text-sm text-muted-foreground" role="status">
              {allDone
                ? t('packageImport.footerDone', { count: settled })
                : busy
                  ? t('packageImport.footerReading')
                  : t('packageImport.footerSummary', {
                      ready: toImport.length,
                      blocked,
                    })}
            </p>
            {missingLabel && (
              <p className="text-sm text-destructive">
                {t('packageImport.labelsNeeded')}
              </p>
            )}
            <div className="ml-auto flex gap-2">
              {allDone ? (
                <Button asChild>
                  <Link to={listPath(contestId)}>
                    {contestId
                      ? t('packageImport.backToContestProblems')
                      : t('packageImport.backToProblems')}
                  </Link>
                </Button>
              ) : (
                <Button onClick={() => void importAll()} disabled={!canImport}>
                  {importing
                    ? t('packageImport.importing')
                    : t('packageImport.importCount', {
                        count: toImport.length,
                      })}
                </Button>
              )}
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
