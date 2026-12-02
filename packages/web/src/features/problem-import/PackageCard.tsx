import {
  useFormat,
  useIdentifierLabel,
  useTranslation,
} from '@broccoli/web-sdk/i18n';
import {
  Badge,
  Button,
  Input,
  Label,
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
  Switch,
} from '@broccoli/web-sdk/ui';
import { cn, formatKibibytes } from '@broccoli/web-sdk/utils';
import {
  AlertCircle,
  AlertTriangle,
  ArrowRight,
  CheckCircle2,
  ChevronDown,
  Info,
  Loader2,
  RotateCcw,
  X,
} from 'lucide-react';
import { useState } from 'react';
import { Link } from 'react-router';

import type {
  PackageFormatRef,
  PackageNote,
  PackagePreview,
} from '@/features/problem-import/api';
import {
  useFormatTitle,
  useLanguageName,
} from '@/features/problem-import/format-text';
import {
  fileSize,
  groupNotes,
  packageTitle,
  readiness,
} from '@/features/problem-import/package-import';
import type { PackageEntry } from '@/features/problem-import/ProblemImportView';

/** The host's limits when a package sets none. */
const DEFAULT_TIME_LIMIT_MS = 1000;
const DEFAULT_MEMORY_LIMIT_KB = 262144;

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

/** Note groups shown before the setter asks for the rest. */
const VISIBLE_NOTE_GROUPS = 4;
/** Items of a file list shown before the setter asks for the rest. */
const VISIBLE_FILES = 8;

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
              <ul className="mt-1 max-h-48 space-y-1 overflow-y-auto border-l pl-3">
                {rest.map((note) => (
                  <li key={JSON.stringify(note.params)} className="break-words">
                    {text(note)}
                  </li>
                ))}
              </ul>
            )}
          </>
        )}
      </div>
    </li>
  );
}

/**
 * Notes grouped by kind, the first few groups shown: a package with
 * hundreds of problems still reads in a few lines.
 */
function NoteList({ notes }: { notes: readonly PackageNote[] }) {
  const { t } = useTranslation();
  const [all, setAll] = useState(false);
  if (notes.length === 0) return null;
  // Errors first: they decide whether the package imports at all.
  const order = { error: 0, warning: 1, info: 2 } as const;
  const groups = groupNotes(
    [...notes].sort((a, b) => order[a.level] - order[b.level]),
  );
  const shown = all ? groups : groups.slice(0, VISIBLE_NOTE_GROUPS);
  const hidden = groups.length - shown.length;
  return (
    <div className="space-y-1.5 text-sm">
      <ul className="space-y-1.5">
        {shown.map((group) => (
          <NoteGroup key={`${group[0].level}:${group[0].key}`} notes={group} />
        ))}
      </ul>
      {(hidden > 0 || (all && groups.length > VISIBLE_NOTE_GROUPS)) && (
        <button
          type="button"
          onClick={() => setAll((v) => !v)}
          aria-expanded={all}
          className="text-sm font-medium text-muted-foreground hover:text-foreground"
        >
          {all
            ? t('packageImport.fewerNotes')
            : t('packageImport.moreNotes', { count: hidden })}
        </button>
      )}
    </div>
  );
}

/** A list of names, the first few shown and the rest behind a toggle. */
function FileList({ names }: { names: readonly string[] }) {
  const { t } = useTranslation();
  const { list } = useFormat();
  const [open, setOpen] = useState(false);
  const hidden = names.length - VISIBLE_FILES;
  if (hidden <= 0) return <>{list(names)}</>;
  if (open) {
    return (
      <>
        <ul className="max-h-40 overflow-y-auto break-all">
          {names.map((name) => (
            <li key={name}>{name}</li>
          ))}
        </ul>
        <button
          type="button"
          onClick={() => setOpen(false)}
          aria-expanded
          className="font-medium hover:text-foreground"
        >
          {t('packageImport.fewerFiles')}
        </button>
      </>
    );
  }
  return (
    <>
      {list(names.slice(0, VISIBLE_FILES))}{' '}
      <button
        type="button"
        onClick={() => setOpen(true)}
        aria-expanded={false}
        className="font-medium hover:text-foreground"
      >
        {t('packageImport.moreFiles', { count: hidden })}
      </button>
    </>
  );
}

/** What the problem will be, in one line of facts. */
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
  const facts: { text: string; muted?: boolean }[] = [
    {
      text: t('result.timeValue', {
        value: preview.time_limit_ms ?? DEFAULT_TIME_LIMIT_MS,
      }),
      muted: preview.time_limit_ms == null,
    },
    {
      text: formatKibibytes(preview.memory_limit_kb ?? DEFAULT_MEMORY_LIMIT_KB),
      muted: preview.memory_limit_kb == null,
    },
    {
      text: t('packageImport.tests', {
        count: preview.test_count,
        samples: preview.sample_count,
      }),
    },
  ];
  if (subtasks > 0)
    facts.push({ text: t('packageImport.subtasks', { count: subtasks }) });
  if (preview.problem_type)
    facts.push({ text: label('problemType', preview.problem_type) });
  if (preview.checker_format)
    facts.push({ text: label('checker', preview.checker_format) });
  if (language) facts.push({ text: languageName(language) });
  return (
    <ul className="flex flex-wrap gap-x-3 gap-y-1 text-sm text-muted-foreground">
      {facts.map((fact) => (
        <li
          key={fact.text}
          className={cn(fact.muted && 'italic')}
          title={fact.muted ? t('packageImport.defaultLimit') : undefined}
        >
          {fact.text}
        </li>
      ))}
    </ul>
  );
}

/** The package's tests, files and settings, for a setter who wants to check. */
function Details({ preview }: { preview: PackagePreview }) {
  const { t } = useTranslation();
  return (
    <div className="grid gap-4 text-sm sm:grid-cols-2">
      {preview.test_groups.length > 0 && (
        <div>
          <h4 className="mb-1 font-medium">{t('packageImport.testGroups')}</h4>
          {/* A package may hold dozens of groups: the table scrolls, its
              header stays. */}
          <div className="max-h-64 overflow-y-auto">
            <table className="w-full text-left">
              <thead className="sticky top-0 bg-card text-xs text-muted-foreground">
                <tr>
                  <th className="py-1 font-normal">
                    {t('packageImport.group')}
                  </th>
                  <th className="py-1 font-normal">
                    {t('packageImport.groupTests')}
                  </th>
                  <th className="py-1 font-normal text-right">
                    {t('packageImport.groupScore')}
                  </th>
                </tr>
              </thead>
              <tbody>
                {preview.test_groups.map((group, i) => (
                  <tr key={group.name ?? `ungrouped-${i}`} className="border-t">
                    <td className="py-1">
                      {group.name ?? t('packageImport.ungrouped')}
                    </td>
                    <td className="py-1">
                      {t('packageImport.tests', {
                        count: group.tests,
                        samples: group.samples,
                      })}
                    </td>
                    <td className="py-1 text-right tabular-nums">
                      {group.score}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </div>
      )}
      <dl className="space-y-2">
        {preview.checker_files.length > 0 && (
          <div>
            <dt className="font-medium">{t('packageImport.checkerFiles')}</dt>
            <dd className="text-muted-foreground">
              <FileList names={preview.checker_files} />
            </dd>
          </div>
        )}
        {preview.additional_files.length > 0 && (
          <div>
            <dt className="font-medium">
              {t('packageImport.additionalFiles')}
            </dt>
            <dd className="text-muted-foreground">
              <FileList
                names={preview.additional_files.map((f) => f.filename)}
              />
            </dd>
          </div>
        )}
        {preview.attachments.length > 0 && (
          <div>
            <dt className="font-medium">{t('packageImport.attachments')}</dt>
            <dd className="text-muted-foreground">
              <FileList names={preview.attachments} />
            </dd>
          </div>
        )}
        {preview.configs.filter((c) => c.applied).length > 0 && (
          <div>
            <dt className="font-medium">{t('packageImport.settings')}</dt>
            <dd className="text-muted-foreground">
              <FileList
                names={preview.configs
                  .filter((c) => c.applied)
                  .map((c) => `${c.plugin_id}/${c.namespace}`)}
              />
            </dd>
          </div>
        )}
      </dl>
    </div>
  );
}

function StageBadge({ entry }: { entry: PackageEntry }) {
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

export function PackageCard({
  entry,
  contestId,
  language,
  labelClash,
  locked,
  onSkip,
  onRemove,
  onLanguage,
  onLabel,
  onFormat,
  onRetry,
}: {
  entry: PackageEntry;
  contestId?: number;
  /** The statement it imports. */
  language?: string;
  labelClash: boolean;
  /** An import is running: nothing changes until it ends. */
  locked: boolean;
  onSkip: (skipped: boolean) => void;
  onRemove: () => void;
  onLanguage: (language: string) => void;
  onLabel: (label: string) => void;
  onFormat: (format: PackageFormatRef) => void;
  onRetry: () => void;
}) {
  const { t } = useTranslation();
  const formatTitle = useFormatTitle();
  const languageName = useLanguageName();
  const [open, setOpen] = useState(false);
  const { preview, stage } = entry;
  const imported = stage.kind === 'imported';
  const editable = !locked && !imported && stage.kind !== 'importing';
  const title = packageTitle(preview, language, entry.file.name);
  const attention = preview?.notes.filter((n) => n.level !== 'info') ?? [];
  const infos = preview?.notes.filter((n) => n.level === 'info') ?? [];
  const labelId = `package-label-${entry.id}`;
  const languageId = `package-language-${entry.id}`;
  const formatId = `package-format-${entry.id}`;

  return (
    <article
      aria-label={title}
      className={cn(
        'rounded-lg border bg-card p-4 transition-opacity',
        entry.skipped && 'opacity-60',
      )}
    >
      <div className="flex flex-wrap items-start gap-3">
        {contestId && preview && (
          <div className="w-16 shrink-0 space-y-1">
            <Label htmlFor={labelId} className="text-xs text-muted-foreground">
              {t('admin.field.label')}
            </Label>
            <Input
              id={labelId}
              value={entry.label}
              onChange={(e) => onLabel(e.target.value.toUpperCase())}
              disabled={!editable || entry.skipped}
              aria-invalid={labelClash || undefined}
              className={cn(
                'h-8 text-center font-semibold',
                labelClash && 'border-destructive',
              )}
              maxLength={10}
            />
          </div>
        )}
        <div className="min-w-0 flex-1 space-y-1">
          <div className="flex flex-wrap items-center gap-2">
            <h3 className="truncate text-base font-semibold">{title}</h3>
            <StageBadge entry={entry} />
          </div>
          <p className="truncate text-xs text-muted-foreground">
            {entry.file.name} · {fileSize(entry.file.size)}
            {preview?.format && ` · ${formatTitle(preview.format)}`}
          </p>
          {preview && <Facts preview={preview} language={language} />}
        </div>
        <div className="flex shrink-0 items-center gap-2">
          {imported && stage.kind === 'imported' && (
            <Button size="sm" variant="outline" asChild>
              <Link to={`/problems/${stage.problemId}?tab=edit`}>
                {t('packageImport.openEditor')}
                <ArrowRight className="ml-1 h-3.5 w-3.5" />
              </Link>
            </Button>
          )}
          {(stage.kind === 'unreadable' || stage.kind === 'importFailed') && (
            <Button
              size="sm"
              variant="outline"
              onClick={onRetry}
              disabled={locked}
            >
              <RotateCcw className="mr-1 h-3.5 w-3.5" />
              {t('packageImport.retry')}
            </Button>
          )}
          {stage.kind === 'reviewing' && preview?.importable && (
            <label className="flex items-center gap-2 text-sm">
              <Switch
                checked={!entry.skipped}
                onCheckedChange={(checked) => onSkip(!checked)}
                disabled={!editable}
                aria-label={t('packageImport.include', { title })}
              />
              <span className="hidden sm:inline">
                {t('packageImport.includeShort')}
              </span>
            </label>
          )}
          {!imported && (
            <Button
              size="icon"
              variant="ghost"
              className="h-8 w-8"
              onClick={onRemove}
              disabled={!editable}
              aria-label={t('packageImport.remove', { file: entry.file.name })}
            >
              <X className="h-4 w-4" />
            </Button>
          )}
        </div>
      </div>

      {(stage.kind === 'unreadable' || stage.kind === 'importFailed') && (
        <p role="alert" className="mt-3 flex gap-2 text-sm text-destructive">
          <AlertCircle className="mt-0.5 h-4 w-4 shrink-0" aria-hidden />
          {stage.message}
        </p>
      )}
      {stage.kind === 'imported' && stage.warning && (
        <p className="mt-3 flex gap-2 text-sm text-amber-700 dark:text-amber-400">
          <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0" aria-hidden />
          {stage.warning}
        </p>
      )}

      {preview && !imported && (
        <div className="mt-3 space-y-3">
          {attention.length > 0 && <NoteList notes={attention} />}

          {(preview.candidates.length > 1 || preview.statements.length > 1) && (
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
                    value={
                      preview.format
                        ? `${preview.format.plugin_id}/${preview.format.id}`
                        : ''
                    }
                    onValueChange={(value) => {
                      const format = preview.candidates.find(
                        (c) => `${c.plugin_id}/${c.id}` === value,
                      );
                      if (format) onFormat(format);
                    }}
                    disabled={!editable}
                  >
                    <SelectTrigger id={formatId} className="h-8 w-56">
                      <SelectValue />
                    </SelectTrigger>
                    <SelectContent>
                      {preview.candidates.map((c) => (
                        <SelectItem
                          key={`${c.plugin_id}/${c.id}`}
                          value={`${c.plugin_id}/${c.id}`}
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
                    <SelectTrigger id={languageId} className="h-8 w-48">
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

          <div>
            <button
              type="button"
              onClick={() => setOpen((v) => !v)}
              aria-expanded={open}
              className="flex items-center gap-1 text-sm font-medium text-muted-foreground hover:text-foreground"
            >
              <ChevronDown
                className={cn(
                  'h-4 w-4 transition-transform',
                  open && 'rotate-180',
                )}
                aria-hidden
              />
              {open
                ? t('packageImport.hideDetails')
                : t('packageImport.showDetails')}
            </button>
            {open && (
              <div className="mt-3 space-y-4 border-t pt-3">
                <NoteList notes={infos} />
                <Details preview={preview} />
              </div>
            )}
          </div>
        </div>
      )}
    </article>
  );
}
