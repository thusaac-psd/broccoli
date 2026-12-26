import { useIdentifierLabel, useTranslation } from '@broccoli/web-sdk/i18n';
import {
  Badge,
  Button,
  Label,
  PaginatedList,
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
  Tabs,
  TabsContent,
  TabsList,
  TabsTrigger,
} from '@broccoli/web-sdk/ui';
import { cn, formatBytes, formatKibibytes } from '@broccoli/web-sdk/utils';
import {
  AlertCircle,
  AlertTriangle,
  ArrowRight,
  CheckCircle2,
  Info,
  Loader2,
  RotateCcw,
} from 'lucide-react';
import { useState } from 'react';
import { Link } from 'react-router';

import {
  NEW_PROBLEM_MEMORY_LIMIT_KB,
  NEW_PROBLEM_TIME_LIMIT_MS,
} from '@/features/admin/problem-form-values';
import { problemEditorPath } from '@/features/problem/editor-sections';
import {
  formatName,
  type PackageFormatRef,
  type PackageNote,
  type PackagePreview,
} from '@/features/problem-import/api';
import {
  useFormatTitle,
  useLanguageName,
} from '@/features/problem-import/format-text';
import {
  groupNotes,
  packageTitle,
  readiness,
} from '@/features/problem-import/package-import';
import type { PackageEntry } from '@/features/problem-import/ProblemImportView';

function useNoteText(): (note: PackageNote) => string {
  const { lookup } = useTranslation();
  return (note) => lookup(note.key, note.params) ?? note.message;
}

const NOTE_STYLE = {
  error: {
    icon: AlertCircle,
    className: 'text-destructive',
  },
  warning: {
    icon: AlertTriangle,
    className: 'text-amber-700 dark:text-amber-400',
  },
  info: {
    icon: Info,
    className: 'text-muted-foreground',
  },
} as const;

/** Kinds of note on one page of a package's notes. */
const NOTE_PAGE = 5;
/** Notes of one kind on one page, once the setter opens them. */
const ALIKE_PAGE = 10;
/** Rows on one page of the test groups and files tables. */
const TABLE_PAGE = 20;

const LEVEL_ORDER = { error: 0, warning: 1, info: 2 } as const;

/** A note, and the others of its kind behind a toggle. */
function NoteGroup({ notes }: { notes: readonly PackageNote[] }) {
  const { t } = useTranslation();
  const text = useNoteText();
  const [open, setOpen] = useState(false);
  const [first, ...rest] = notes;
  const style = NOTE_STYLE[first.level];
  const Icon = style.icon;
  return (
    <li className={cn('flex gap-2', style.className)}>
      <Icon className="mt-0.5 h-4 w-4 shrink-0" aria-hidden />
      <div className="min-w-0 flex-1">
        <span className="break-words">{text(first)}</span>
        {rest.length > 0 && (
          <>
            {' '}
            <button
              type="button"
              onClick={() => setOpen((v) => !v)}
              aria-expanded={open}
              className="font-medium underline-offset-2 hover:underline"
            >
              {open
                ? t('packageImport.hideAlike')
                : t('packageImport.moreAlike', { count: rest.length })}
            </button>
            {open && (
              <div className="mt-1 border-l pl-3">
                <PaginatedList items={rest} pageSize={ALIKE_PAGE}>
                  {(page, offset) => (
                    <ul className="space-y-1">
                      {page.map((note, i) => (
                        // Notes of one kind can repeat word for word (two
                        // pairs of tests under one label), so their place
                        // in the list is what tells them apart.
                        // eslint-disable-next-line react-x/no-array-index-key
                        <li key={offset + i} className="break-words">
                          {text(note)}
                        </li>
                      ))}
                    </ul>
                  )}
                </PaginatedList>
              </div>
            )}
          </>
        )}
      </div>
    </li>
  );
}

/**
 * Notes grouped by kind, errors first, a page at a time: a package with
 * hundreds of problems still reads in a few lines.
 */
function NoteList({ notes }: { notes: readonly PackageNote[] }) {
  const { t } = useTranslation();
  if (notes.length === 0) {
    return (
      <p className="text-sm text-muted-foreground">
        {t('packageImport.noNotes')}
      </p>
    );
  }
  const groups = groupNotes(
    [...notes].sort((a, b) => LEVEL_ORDER[a.level] - LEVEL_ORDER[b.level]),
  );
  return (
    <PaginatedList items={groups} pageSize={NOTE_PAGE}>
      {(page) => (
        <ul className="space-y-1.5 text-sm">
          {page.map((group) => (
            <NoteGroup
              key={`${group[0].level}:${group[0].key}`}
              notes={group}
            />
          ))}
        </ul>
      )}
    </PaginatedList>
  );
}

/** What the problem will be: its limits, tests, type and statement. */
function Facts({
  preview,
  language,
}: {
  preview: PackagePreview;
  language?: string;
}) {
  const { t } = useTranslation();
  const label = useIdentifierLabel();
  const languageName = useLanguageName();
  const subtasks = preview.test_groups.filter(
    (g) => g.name && g.score > 0,
  ).length;
  const facts: { term: string; text: string; muted?: boolean }[] = [
    {
      term: t('packageImport.fact.time'),
      text: t('result.timeValue', {
        value: preview.time_limit_ms ?? NEW_PROBLEM_TIME_LIMIT_MS,
      }),
      muted: preview.time_limit_ms == null,
    },
    {
      term: t('packageImport.fact.memory'),
      text: formatKibibytes(
        preview.memory_limit_kb ?? NEW_PROBLEM_MEMORY_LIMIT_KB,
      ),
      muted: preview.memory_limit_kb == null,
    },
    {
      term: t('packageImport.fact.tests'),
      text: t('packageImport.tests', {
        count: preview.test_count,
        samples: preview.sample_count,
      }),
    },
  ];
  if (subtasks > 0)
    facts.push({
      term: t('packageImport.fact.subtasks'),
      text: `${subtasks}`,
    });
  if (preview.problem_type)
    facts.push({
      term: t('packageImport.fact.type'),
      text: label('problemType', preview.problem_type),
    });
  if (preview.checker_format)
    facts.push({
      term: t('packageImport.fact.checker'),
      text: label('checker', preview.checker_format),
    });
  if (language)
    facts.push({
      term: t('packageImport.fact.statement'),
      text: languageName(language),
    });
  return (
    <dl className="grid grid-cols-[auto_1fr] gap-x-4 gap-y-1 text-sm">
      {facts.map((fact) => (
        <div key={fact.term} className="contents">
          <dt className="text-muted-foreground">{fact.term}</dt>
          <dd
            className={cn(fact.muted && 'italic text-muted-foreground')}
            title={fact.muted ? t('packageImport.defaultLimit') : undefined}
          >
            {fact.text}
            {fact.muted && (
              <span className="sr-only">
                {' '}
                ({t('packageImport.defaultLimit')})
              </span>
            )}
          </dd>
        </div>
      ))}
    </dl>
  );
}

/**
 * A package's most pressing note on one line, so a row says why it needs a
 * look without being opened.
 */
export function TopNote({ notes }: { notes: readonly PackageNote[] }) {
  const { t } = useTranslation();
  const text = useNoteText();
  const pressing = notes
    .filter((n) => n.level !== 'info')
    .sort((a, b) => LEVEL_ORDER[a.level] - LEVEL_ORDER[b.level]);
  if (pressing.length === 0) return null;
  const top = pressing[0];
  const style = NOTE_STYLE[top.level];
  const Icon = style.icon;
  return (
    <p
      className={cn('flex min-w-0 items-center gap-1 text-xs', style.className)}
    >
      <Icon className="h-3.5 w-3.5 shrink-0" aria-hidden />
      <span className="truncate">{text(top)}</span>
      {pressing.length > 1 && (
        <span className="shrink-0 text-muted-foreground">
          {t('packageImport.moreIssues', { count: pressing.length - 1 })}
        </span>
      )}
    </p>
  );
}

/** One file the import creates, and what it becomes. */
interface ImportedFile {
  name: string;
  role: string;
}

/** The package's test groups, as a table a page at a time. */
function TestGroups({ preview }: { preview: PackagePreview }) {
  const { t } = useTranslation();
  if (preview.test_groups.length === 0) {
    return (
      <p className="text-sm text-muted-foreground">
        {t('packageImport.tests', {
          count: preview.test_count,
          samples: preview.sample_count,
        })}
      </p>
    );
  }
  return (
    <PaginatedList items={preview.test_groups} pageSize={TABLE_PAGE}>
      {(page, offset) => (
        <table className="w-full text-left text-sm">
          <thead className="text-xs text-muted-foreground">
            <tr>
              <th className="py-1 font-normal">{t('packageImport.group')}</th>
              <th className="py-1 font-normal">
                {t('packageImport.groupTests')}
              </th>
              <th className="py-1 text-right font-normal">
                {t('packageImport.groupScore')}
              </th>
            </tr>
          </thead>
          <tbody>
            {page.map((group, i) => (
              <tr
                key={group.name ?? `ungrouped-${offset + i}`}
                className="border-t"
              >
                <td className="py-1 break-all">
                  {group.name ?? t('packageImport.ungrouped')}
                </td>
                <td className="py-1">
                  {t('packageImport.tests', {
                    count: group.tests,
                    samples: group.samples,
                  })}
                </td>
                <td className="py-1 text-right tabular-nums">{group.score}</td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </PaginatedList>
  );
}

/**
 * Every file and setting the import creates besides tests, in one table a
 * page at a time.
 */
function ImportedFiles({ files }: { files: readonly ImportedFile[] }) {
  const { t } = useTranslation();
  if (files.length === 0) {
    return (
      <p className="text-sm text-muted-foreground">
        {t('packageImport.noFiles')}
      </p>
    );
  }
  return (
    <PaginatedList items={files} pageSize={TABLE_PAGE}>
      {(page) => (
        <table className="w-full table-fixed text-left text-sm">
          <thead className="text-xs text-muted-foreground">
            <tr>
              <th className="py-1 font-normal">{t('packageImport.file')}</th>
              <th className="w-2/5 py-1 font-normal">
                {t('packageImport.fileRole')}
              </th>
            </tr>
          </thead>
          <tbody>
            {page.map((file) => (
              <tr key={`${file.role}:${file.name}`} className="border-t">
                <td className="py-1 pr-2 break-all">{file.name}</td>
                <td className="py-1 text-muted-foreground">{file.role}</td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </PaginatedList>
  );
}

/** What the import creates besides tests, each with its role. */
function useImportedFiles(preview?: PackagePreview): ImportedFile[] {
  const { t } = useTranslation();
  if (!preview) return [];
  return [
    ...preview.checker_files.map((name) => ({
      name,
      role: t('packageImport.checkerFiles'),
    })),
    ...preview.additional_files.map((f) => ({
      name: f.filename,
      role: t('packageImport.additionalFiles'),
    })),
    ...preview.attachments.map((name) => ({
      name,
      role: t('packageImport.attachments'),
    })),
    ...preview.configs
      .filter((c) => c.applied)
      .map((c) => ({
        name: `${c.plugin_id}/${c.namespace}`,
        role: t('packageImport.settings'),
      })),
  ];
}

export function StageBadge({ entry }: { entry: PackageEntry }) {
  const { t } = useTranslation();
  switch (entry.stage.kind) {
    case 'uploading':
      return (
        <Badge variant="outline" className="gap-1">
          <Loader2 className="h-3 w-3 animate-spin" aria-hidden />
          {t('packageImport.stage.reading')}
        </Badge>
      );
    case 'unreadable':
    case 'importFailed':
      return (
        <Badge variant="destructive">{t('packageImport.stage.failed')}</Badge>
      );
    case 'unsettled':
      return (
        <Badge
          variant="outline"
          className="border-amber-500/50 text-amber-700 dark:text-amber-400"
        >
          {t('packageImport.stage.unknown')}
        </Badge>
      );
    case 'importing':
      return (
        <Badge variant="outline" className="gap-1">
          <Loader2 className="h-3 w-3 animate-spin" aria-hidden />
          {t('packageImport.stage.importing')}
        </Badge>
      );
    case 'imported':
      return (
        <Badge className="gap-1 bg-emerald-600 hover:bg-emerald-600">
          <CheckCircle2 className="h-3 w-3" aria-hidden />
          {t('packageImport.stage.imported')}
        </Badge>
      );
    case 'reviewing': {
      if (entry.skipped) {
        return (
          <Badge variant="secondary">{t('packageImport.stage.skipped')}</Badge>
        );
      }
      const state = readiness(
        entry.preview?.importable ?? false,
        entry.preview?.notes ?? [],
      );
      switch (state) {
        case 'blocked':
          return (
            <Badge variant="destructive">
              {t('packageImport.stage.blocked')}
            </Badge>
          );
        case 'attention':
          return (
            <Badge
              variant="outline"
              className="border-amber-500/50 text-amber-700 dark:text-amber-400"
            >
              {t('packageImport.stage.attention')}
            </Badge>
          );
        case 'clean':
          return (
            <Badge variant="outline">{t('packageImport.stage.ready')}</Badge>
          );
      }
    }
  }
}

/**
 * Everything about one package: what it becomes, what the setter should
 * read, and the choices only it has. Beside the table on wide screens, in a
 * sheet on narrow ones.
 */
export function PackageDetail({
  entry,
  language,
  locked,
  onLanguage,
  onFormat,
  onRetry,
  tab,
  onTab,
}: {
  entry: PackageEntry;
  /** The tab shown, kept by the page so it survives moving between packages
   *  and between the pane and the sheet. */
  tab: string;
  onTab: (tab: string) => void;
  /** The statement it imports. */
  language?: string;
  /** An import is running: nothing changes until it ends. */
  locked: boolean;
  onLanguage: (language: string) => void;
  onFormat: (format: PackageFormatRef) => void;
  onRetry: () => void;
}) {
  const { t } = useTranslation();
  const formatTitle = useFormatTitle();
  const languageName = useLanguageName();
  const { preview, stage } = entry;
  const imported = stage.kind === 'imported';
  const editable = !locked && stage.kind === 'reviewing';
  const title = packageTitle(preview, language, entry.file.name);
  const languageId = `package-language-${entry.id}`;
  const formatId = `package-format-${entry.id}`;
  const files = useImportedFiles(preview);

  return (
    <section aria-label={title} className="space-y-4">
      <header className="space-y-1">
        <div className="flex flex-wrap items-center gap-2 pr-8">
          <h3 className="min-w-0 break-words text-base font-semibold">
            {title}
          </h3>
          <StageBadge entry={entry} />
        </div>
        <p className="break-all text-xs text-muted-foreground">
          {entry.file.name} · {formatBytes(entry.file.size)}
          {preview?.format && ` · ${formatTitle(preview.format)}`}
        </p>
      </header>

      {stage.kind === 'imported' && (
        <div className="space-y-2">
          {stage.warning && (
            <p className="flex gap-2 text-sm text-amber-700 dark:text-amber-400">
              <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0" aria-hidden />
              {stage.warning}
            </p>
          )}
          <Button size="sm" asChild>
            {/* In a new tab: this page holds the batch and its warnings. */}
            <Link to={problemEditorPath(stage.problemId)} target="_blank">
              {t('packageImport.openEditor')}
              <ArrowRight className="ml-1 h-3.5 w-3.5" />
            </Link>
          </Button>
        </div>
      )}
      {(stage.kind === 'unreadable' || stage.kind === 'importFailed') && (
        <div className="space-y-2">
          <p role="alert" className="flex gap-2 text-sm text-destructive">
            <AlertCircle className="mt-0.5 h-4 w-4 shrink-0" aria-hidden />
            {stage.message}
          </p>
          <Button
            size="sm"
            variant="outline"
            onClick={onRetry}
            disabled={locked}
          >
            <RotateCcw className="mr-1 h-3.5 w-3.5" />
            {t('packageImport.retry')}
          </Button>
        </div>
      )}
      {stage.kind === 'unsettled' && (
        <p
          role="alert"
          className="flex gap-2 text-sm text-amber-700 dark:text-amber-400"
        >
          <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0" aria-hidden />
          {stage.message}
        </p>
      )}
      {stage.kind === 'uploading' && (
        <p className="flex items-center gap-2 text-sm text-muted-foreground">
          <Loader2 className="h-4 w-4 animate-spin" aria-hidden />
          {t('packageImport.stage.reading')}
        </p>
      )}

      {preview && (
        <Tabs value={tab} onValueChange={onTab} className="gap-3">
          <TabsList className="w-full">
            <TabsTrigger value="overview" className="flex-1">
              {t('packageImport.tab.overview')}
            </TabsTrigger>
            <TabsTrigger value="tests" className="flex-1">
              {t('packageImport.tab.tests', { count: preview.test_count })}
            </TabsTrigger>
            <TabsTrigger value="files" className="flex-1">
              {t('packageImport.tab.files', { count: files.length })}
            </TabsTrigger>
          </TabsList>
          <TabsContent value="overview" className="space-y-4">
            <Facts preview={preview} language={language} />
            {!imported &&
              (preview.candidates.length > 1 ||
                preview.statements.length > 1) && (
                <div className="flex flex-wrap gap-4">
                  {preview.candidates.length > 1 && (
                    <div className="space-y-1">
                      <Label
                        htmlFor={formatId}
                        className="text-xs text-muted-foreground"
                      >
                        {t('packageImport.readAs')}
                      </Label>
                      <Select
                        value={preview.format ? formatName(preview.format) : ''}
                        onValueChange={(value) => {
                          const format = preview.candidates.find(
                            (c) => formatName(c) === value,
                          );
                          if (format) onFormat(format);
                        }}
                        disabled={!editable}
                      >
                        <SelectTrigger id={formatId} className="h-8 w-52">
                          <SelectValue />
                        </SelectTrigger>
                        <SelectContent>
                          {preview.candidates.map((c) => (
                            <SelectItem
                              key={formatName(c)}
                              value={formatName(c)}
                            >
                              {formatTitle(c)}
                            </SelectItem>
                          ))}
                        </SelectContent>
                      </Select>
                    </div>
                  )}
                  {preview.statements.length > 1 && (
                    <div className="space-y-1">
                      <Label
                        htmlFor={languageId}
                        className="text-xs text-muted-foreground"
                      >
                        {t('packageImport.statementLanguage')}
                      </Label>
                      <Select
                        value={language ?? ''}
                        onValueChange={onLanguage}
                        disabled={!editable}
                      >
                        <SelectTrigger id={languageId} className="h-8 w-44">
                          <SelectValue />
                        </SelectTrigger>
                        <SelectContent>
                          {preview.statements.map((s) => (
                            <SelectItem key={s.language} value={s.language}>
                              {languageName(s.language)}
                            </SelectItem>
                          ))}
                        </SelectContent>
                      </Select>
                    </div>
                  )}
                </div>
              )}
            <NoteList notes={preview.notes} />
          </TabsContent>
          <TabsContent value="tests">
            <TestGroups preview={preview} />
          </TabsContent>
          <TabsContent value="files">
            <ImportedFiles files={files} />
          </TabsContent>
        </Tabs>
      )}
    </section>
  );
}
