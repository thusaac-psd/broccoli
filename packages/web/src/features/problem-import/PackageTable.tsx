import { API_LIMITS } from '@broccoli/web-sdk/api';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import {
  Button,
  Input,
  Switch,
  TABLE_HEAD_CELL,
  TABLE_HEAD_ROW,
} from '@broccoli/web-sdk/ui';
import { cn, formatKibibytes } from '@broccoli/web-sdk/utils';
import { ChevronRight, X } from 'lucide-react';

import { useFormatTitle } from '@/features/problem-import/format-text';
import { packageTitle } from '@/features/problem-import/package-import';
import { StageBadge, TopNote } from '@/features/problem-import/PackageDetail';
import type { PackageEntry } from '@/features/problem-import/ProblemImportView';

/**
 * The batch as one compact table: a row per package with what a setter
 * scans for (its label, title, standing, size) and the switches they flip
 * without opening it. Selecting a row shows the rest in the detail pane.
 */
export function PackageTable({
  entries,
  selected,
  contestId,
  languageOf,
  clashes,
  locked,
  onSelect,
  onSkip,
  onRemove,
  onLabel,
}: {
  entries: readonly PackageEntry[];
  selected?: number;
  contestId?: number;
  languageOf: (entry: PackageEntry) => string | undefined;
  clashes: ReadonlySet<string>;
  locked: boolean;
  onSelect: (id: number) => void;
  onSkip: (id: number, skipped: boolean) => void;
  onRemove: (id: number) => void;
  onLabel: (id: number, label: string) => void;
}) {
  const { t } = useTranslation();
  const formatTitle = useFormatTitle();
  return (
    <div className="overflow-hidden rounded-lg border">
      <table className="w-full table-fixed text-sm">
        <thead>
          <tr className={TABLE_HEAD_ROW}>
            {contestId && (
              <th scope="col" className={cn(TABLE_HEAD_CELL, 'w-16')}>
                {t('packageImport.column.label')}
              </th>
            )}
            <th scope="col" className={TABLE_HEAD_CELL}>
              {t('packageImport.column.problem')}
            </th>
            <th
              scope="col"
              className={cn(TABLE_HEAD_CELL, 'hidden w-32 sm:table-cell')}
            >
              {t('packageImport.column.status')}
            </th>
            <th
              scope="col"
              className={cn(TABLE_HEAD_CELL, 'hidden w-44 lg:table-cell')}
            >
              {t('packageImport.column.tests')}
            </th>
            <th
              scope="col"
              className={cn(TABLE_HEAD_CELL, 'hidden w-40 2xl:table-cell')}
            >
              {t('packageImport.column.limits')}
            </th>
            <th scope="col" className={cn(TABLE_HEAD_CELL, 'w-24')}>
              <span className="sr-only sm:not-sr-only">
                {t('packageImport.includeShort')}
              </span>
            </th>
          </tr>
        </thead>
        <tbody>
          {entries.map((entry) => {
            const { preview, stage } = entry;
            const title = packageTitle(
              preview,
              languageOf(entry),
              entry.file.name,
            );
            const imported = stage.kind === 'imported';
            const editable = !locked && !imported && stage.kind !== 'importing';
            const label = entry.label.trim();
            const isSelected = entry.id === selected;
            return (
              <tr
                key={entry.id}
                onClick={() => onSelect(entry.id)}
                className={cn(
                  'cursor-pointer border-t align-top transition-colors hover:bg-muted/40',
                  isSelected && 'bg-primary/5 hover:bg-primary/10',
                  entry.skipped && 'text-muted-foreground',
                )}
              >
                {contestId && (
                  <td className="px-3 py-2">
                    {preview ? (
                      <Input
                        value={entry.label}
                        onClick={(e) => e.stopPropagation()}
                        onChange={(e) =>
                          onLabel(entry.id, e.target.value.toUpperCase())
                        }
                        disabled={!editable || entry.skipped}
                        aria-label={t('packageImport.labelOf', { title })}
                        aria-invalid={clashes.has(label) || undefined}
                        className={cn(
                          'h-8 px-1 text-center font-semibold',
                          clashes.has(label) && 'border-destructive',
                        )}
                        maxLength={API_LIMITS.problemLabelMaxChars}
                      />
                    ) : null}
                  </td>
                )}
                <td className="min-w-0 px-3 py-2">
                  <button
                    type="button"
                    onClick={(e) => {
                      e.stopPropagation();
                      onSelect(entry.id);
                    }}
                    aria-label={t('packageImport.showPackage', { title })}
                    aria-current={isSelected || undefined}
                    className="flex w-full min-w-0 items-center gap-1 text-left font-medium hover:underline"
                  >
                    <span className="truncate">{title}</span>
                    <ChevronRight
                      className="h-3.5 w-3.5 shrink-0 text-muted-foreground md:hidden"
                      aria-hidden
                    />
                  </button>
                  <div className="mt-0.5 flex min-w-0 items-center gap-2">
                    <span className="shrink-0 sm:hidden">
                      <StageBadge entry={entry} />
                    </span>
                    <span className="min-w-0 truncate text-xs text-muted-foreground">
                      {entry.file.name}
                      {preview?.format && ` · ${formatTitle(preview.format)}`}
                    </span>
                  </div>
                  {'message' in stage ? (
                    <p
                      role="status"
                      className="mt-1 truncate text-xs text-destructive"
                    >
                      {stage.message}
                    </p>
                  ) : (
                    preview &&
                    !imported &&
                    !entry.skipped && (
                      <div className="mt-1">
                        <TopNote notes={preview.notes} />
                      </div>
                    )
                  )}
                </td>
                <td className="hidden px-3 py-2 sm:table-cell">
                  <StageBadge entry={entry} />
                </td>
                <td className="hidden whitespace-nowrap px-3 py-2 text-muted-foreground lg:table-cell">
                  {preview &&
                    t('packageImport.testsShort', {
                      count: preview.test_count,
                      groups: preview.test_groups.filter(
                        (g) => g.name && g.score > 0,
                      ).length,
                    })}
                </td>
                <td className="hidden px-3 py-2 tabular-nums text-muted-foreground 2xl:table-cell whitespace-nowrap">
                  {preview && (
                    <>
                      <span
                        className={cn(
                          preview.time_limit_ms == null && 'italic',
                        )}
                      >
                        {preview.time_limit_ms == null
                          ? t('packageImport.noLimit')
                          : t('result.timeValue', {
                              value: preview.time_limit_ms,
                            })}
                      </span>
                      {' · '}
                      <span
                        className={cn(
                          preview.memory_limit_kb == null && 'italic',
                        )}
                      >
                        {preview.memory_limit_kb == null
                          ? t('packageImport.noLimit')
                          : formatKibibytes(preview.memory_limit_kb)}
                      </span>
                    </>
                  )}
                </td>
                <td className="px-3 py-2">
                  <div
                    className="flex items-center justify-end gap-1"
                    onClick={(e) => e.stopPropagation()}
                  >
                    {stage.kind === 'reviewing' && preview?.importable && (
                      <Switch
                        checked={!entry.skipped}
                        onCheckedChange={(checked) =>
                          onSkip(entry.id, !checked)
                        }
                        disabled={!editable}
                        aria-label={t('packageImport.include', { title })}
                      />
                    )}
                    {!imported && (
                      <Button
                        size="icon"
                        variant="ghost"
                        className="h-8 w-8"
                        onClick={() => onRemove(entry.id)}
                        disabled={!editable}
                        aria-label={t('packageImport.remove', {
                          file: entry.file.name,
                        })}
                      >
                        <X className="h-4 w-4" />
                      </Button>
                    )}
                  </div>
                </td>
              </tr>
            );
          })}
        </tbody>
      </table>
    </div>
  );
}
