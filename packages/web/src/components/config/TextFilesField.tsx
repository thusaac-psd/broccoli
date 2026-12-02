import { useFormat, useTranslation } from '@broccoli/web-sdk/i18n';
import {
  Button,
  FileDropZone,
  Input,
  Label,
  Textarea,
} from '@broccoli/web-sdk/ui';
import { formatBytes } from '@broccoli/web-sdk/utils';
import { ChevronDown, FileCode, FilePlus, Upload, X } from 'lucide-react';
import { useEffect, useId, useRef, useState } from 'react';

import { FieldError } from './FieldError';
import {
  newTextFileName,
  renamedTextFiles,
  type TextFile,
  textFiles,
  textOf,
  withTextFiles,
} from './text-files';
import type { FieldProblem } from './types';

/**
 * An array of `text-file` items, edited as files: dropped or picked files
 * are read as text and join the list, one of a listed name replacing it; a
 * new file can be written in place, and each file opens to read, rename and
 * edit over many lines, or can be removed. They are stored with the form's
 * save.
 */
export function TextFilesField({
  label,
  description,
  value,
  onChange,
  badge,
  error,
  itemError,
}: Readonly<{
  label: string;
  description?: string;
  value: unknown;
  onChange: (files: TextFile[]) => void;
  /** Shown beside the label, such as that the field holds its default. */
  badge?: React.ReactNode;
  /** The array's own problem. */
  error?: FieldProblem;
  /** The problem of the item at `index`, its name's or its content's. */
  itemError: (index: number) => FieldProblem | undefined;
}>) {
  const { t } = useTranslation();
  const format = useFormat();
  const files = textFiles(value);
  const [unreadable, setUnreadable] = useState<string[]>([]);
  // The file open for editing, by its place in the list (a rename keeps it).
  const [open, setOpen] = useState<number | null>(null);
  // A name being typed that another file holds: kept here, unsaved, so the
  // typing goes on through it. Leaving the field on it gives the file back
  // the name it had when the field was entered, not the last free prefix.
  const [taken, setTaken] = useState<{ index: number; name: string } | null>(
    null,
  );
  const nameOnEntry = useRef<string | null>(null);
  const id = useId();

  // The files as last rendered: a pick adds to these once its reads end, so
  // an edit made while they ran is kept.
  const latest = useRef(files);
  useEffect(() => {
    latest.current = files;
  });

  async function pick(picked: File[]) {
    const read = await Promise.allSettled(
      picked.map(async (file) => ({
        filename: file.name,
        content: textOf(new Uint8Array(await file.arrayBuffer())),
      })),
    );
    const contents: TextFile[] = [];
    const failed: string[] = [];
    read.forEach((result, i) => {
      if (result.status === 'fulfilled' && result.value.content !== null) {
        contents.push({ ...result.value, content: result.value.content });
      } else {
        failed.push(picked[i].name);
      }
    });
    setUnreadable(failed);
    if (contents.length > 0) {
      const next = withTextFiles(latest.current, contents);
      latest.current = next;
      onChange(next);
    }
  }

  return (
    <div className="space-y-1.5">
      <div className="flex items-center gap-2">
        <Label className="text-xs font-medium text-muted-foreground uppercase tracking-wider">
          {label}
        </Label>
        {badge}
      </div>
      {description && (
        <p className="text-xs text-muted-foreground">{description}</p>
      )}
      {files.length > 0 && (
        <ul className="max-h-96 divide-y overflow-y-auto rounded-md border">
          {files.map((file, i) => (
            // Keyed by place: a file being renamed stays the same row.
            // eslint-disable-next-line react-x/no-array-index-key
            <li key={i} className="px-3 py-2">
              <div className="flex items-center gap-2 text-sm">
                <button
                  type="button"
                  aria-expanded={open === i}
                  aria-controls={`${id}-${i}`}
                  aria-label={t('config.files.edit', { name: file.filename })}
                  onClick={() => setOpen(open === i ? null : i)}
                  className="flex min-w-0 flex-1 items-center gap-2 rounded-sm text-left hover:text-foreground focus-visible:outline-hidden focus-visible:ring-1 focus-visible:ring-ring"
                >
                  <ChevronDown
                    className={`h-3.5 w-3.5 shrink-0 text-muted-foreground transition-transform ${
                      open === i ? '' : '-rotate-90'
                    }`}
                  />
                  <FileCode className="h-4 w-4 shrink-0 text-muted-foreground" />
                  <span className="flex-1 truncate font-mono text-xs">
                    {file.filename}
                  </span>
                </button>
                <span className="shrink-0 text-xs text-muted-foreground">
                  {formatBytes(new Blob([file.content]).size)}
                </span>
                <Button
                  type="button"
                  variant="ghost"
                  size="icon"
                  className="h-7 w-7 shrink-0 text-muted-foreground hover:text-destructive"
                  aria-label={t('config.files.remove', { name: file.filename })}
                  onClick={() => {
                    setOpen(null);
                    setTaken(null);
                    onChange(files.filter((_, j) => j !== i));
                  }}
                >
                  <X className="h-3.5 w-3.5" />
                </Button>
              </div>
              {open === i && (
                <div id={`${id}-${i}`} className="mt-2 space-y-2">
                  <div className="space-y-1">
                    <Label htmlFor={`${id}-${i}-name`} className="text-xs">
                      {t('config.files.name')}
                    </Label>
                    <Input
                      id={`${id}-${i}-name`}
                      value={taken?.index === i ? taken.name : file.filename}
                      spellCheck={false}
                      aria-invalid={taken?.index === i}
                      className="h-8 font-mono text-xs md:text-xs"
                      onChange={(e) => {
                        const name = e.currentTarget.value;
                        const renamed = renamedTextFiles(files, i, name);
                        setTaken(renamed ? null : { index: i, name });
                        if (renamed) onChange(renamed);
                      }}
                      onFocus={() => {
                        nameOnEntry.current = file.filename;
                      }}
                      onBlur={() => {
                        const entered = nameOnEntry.current;
                        nameOnEntry.current = null;
                        if (taken?.index !== i) return;
                        setTaken(null);
                        if (entered === null || entered === file.filename)
                          return;
                        const restored = renamedTextFiles(files, i, entered);
                        if (restored) onChange(restored);
                      }}
                    />
                    {taken?.index === i && (
                      <p role="alert" className="text-xs text-destructive">
                        {t('config.files.nameTaken')}
                      </p>
                    )}
                  </div>
                  <div className="space-y-1">
                    <Label htmlFor={`${id}-${i}-content`} className="text-xs">
                      {t('config.files.content', { name: file.filename })}
                    </Label>
                    <Textarea
                      id={`${id}-${i}-content`}
                      value={file.content}
                      spellCheck={false}
                      wrap="off"
                      rows={Math.min(
                        24,
                        Math.max(8, file.content.split('\n').length + 1),
                      )}
                      className="font-mono text-xs leading-5 md:text-xs"
                      onChange={(e) =>
                        onChange(
                          files.map((f, j) =>
                            j === i
                              ? { ...f, content: e.currentTarget.value }
                              : f,
                          ),
                        )
                      }
                    />
                  </div>
                </div>
              )}
              <FieldError problem={itemError(i)} />
            </li>
          ))}
        </ul>
      )}
      <Button
        type="button"
        variant="outline"
        size="sm"
        className="h-8 gap-1"
        onClick={() => {
          onChange([
            ...files,
            { filename: newTextFileName(files), content: '' },
          ]);
          setOpen(files.length);
        }}
      >
        <FilePlus className="h-3.5 w-3.5" />
        {t('config.files.new')}
      </Button>
      <FileDropZone
        multiple
        onFilesSelected={(picked) => void pick(picked)}
        className="py-4"
        aria-label={t('config.files.add', { name: label })}
      >
        <Upload className="h-4 w-4" />
        <span className="text-xs">{t('config.files.prompt')}</span>
      </FileDropZone>
      {unreadable.length > 0 && (
        <p role="alert" className="text-xs text-destructive">
          {t('config.files.unreadable', { names: format.list(unreadable) })}
        </p>
      )}
      <FieldError problem={error} />
    </div>
  );
}
