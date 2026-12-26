import { useTranslation } from '@broccoli/web-sdk/i18n';
import { useTheme } from '@broccoli/web-sdk/theme';
import { Badge, Button, Skeleton } from '@broccoli/web-sdk/ui';
import { cn } from '@broccoli/web-sdk/utils';
import { ChevronDown, Copy, FileText, GripHorizontal } from 'lucide-react';
import { Suspense, useCallback, useRef, useState } from 'react';
import { toast } from 'sonner';

import { lazyImpl } from '@/components/lazy-impl';
import {
  LANG_DISPLAY,
  LANG_TO_MONACO,
} from '@/features/submission/utils/source-language';
import { copyText } from '@/lib/clipboard';

// Monaco loads when the source is first opened, not with the page.
const SourceEditor = lazyImpl(
  () => import('./ReadOnlySourceEditor.impl'),
  'ReadOnlySourceEditor',
);

interface ReadOnlyCodeViewerProps {
  files: { filename: string; content: string }[];
  language?: string;
  defaultOpen?: boolean;
}

export function ReadOnlyCodeViewer({
  files,
  language,
  defaultOpen = false,
}: ReadOnlyCodeViewerProps) {
  const [open, setOpen] = useState(defaultOpen);
  const [activeIndex, setActiveIndex] = useState(0);
  const [userHeight, setUserHeight] = useState<number | null>(null);
  const dragRef = useRef<{ startY: number; startH: number } | null>(null);
  const heightRef = useRef(0);
  const { theme } = useTheme();
  const { t } = useTranslation();

  const onPointerMove = useCallback((e: PointerEvent) => {
    if (!dragRef.current) return;
    const delta = e.clientY - dragRef.current.startY;
    setUserHeight(Math.max(80, dragRef.current.startH + delta));
  }, []);

  const onPointerUp = useCallback(() => {
    dragRef.current = null;
    document.removeEventListener('pointermove', onPointerMove);
    document.removeEventListener('pointerup', onPointerUp);
    document.body.style.userSelect = '';
  }, [onPointerMove]);

  const onDragStart = useCallback(
    (e: React.PointerEvent) => {
      dragRef.current = { startY: e.clientY, startH: heightRef.current };
      document.addEventListener('pointermove', onPointerMove);
      document.addEventListener('pointerup', onPointerUp);
      document.body.style.userSelect = 'none';
    },
    [onPointerMove, onPointerUp],
  );

  if (files.length === 0) return null;

  const copy = async (content: string) => {
    if (await copyText(content)) toast.success(t('problem.copiedSimple'));
    else toast.error(t('common.copyFailed'));
  };

  const activeFile = files[activeIndex] ?? files[0];
  const lineCount = activeFile.content.split('\n').length;
  const autoHeight = Math.min(Math.max(lineCount * 19, 80), 400);
  const editorHeight = userHeight ?? autoHeight;
  heightRef.current = editorHeight;
  const monacoLang = language
    ? (LANG_TO_MONACO[language] ?? language)
    : 'plaintext';
  const langLabel = language ? (LANG_DISPLAY[language] ?? language) : null;

  return (
    <div className="overflow-hidden rounded-lg border border-border">
      {/* Header */}
      <div className="flex items-stretch bg-muted/50">
        <button
          type="button"
          onClick={() => setOpen(!open)}
          className="flex min-w-0 flex-1 cursor-pointer items-center justify-between gap-2 border-none px-3 py-2 transition-colors hover:bg-muted"
        >
          <div className="flex min-w-0 items-center gap-2">
            <FileText className="h-3.5 w-3.5 shrink-0 text-muted-foreground" />
            <span className="truncate font-mono text-xs text-foreground">
              {t('submissionDetail.sourceCode')}
            </span>
            {langLabel && (
              <Badge variant="outline" className="px-1.5 py-0 text-xs">
                {langLabel}
              </Badge>
            )}
          </div>
          <ChevronDown
            className={cn(
              'h-4 w-4 shrink-0 text-muted-foreground transition-transform duration-200',
              open && 'rotate-180',
            )}
          />
        </button>
        <Button
          type="button"
          variant="ghost"
          size="sm"
          className="h-auto rounded-none border-l px-3 text-xs text-muted-foreground"
          // The file on its tab, so a copy pastes back as one file.
          onClick={() => void copy(activeFile.content)}
        >
          <Copy className="mr-1 h-3 w-3" />
          {t('problem.copy')}
        </Button>
      </div>

      {/* Collapsible body — CSS grid-template-rows animation */}
      <div
        className={cn(
          'grid transition-[grid-template-rows] duration-250 ease-in-out',
          open ? 'grid-rows-[1fr]' : 'grid-rows-[0fr]',
        )}
      >
        <div className="overflow-hidden">
          {/* Multi-file tabs */}
          {files.length > 1 && (
            <div className="flex gap-0 overflow-x-auto border-b border-border bg-muted/30">
              {files.map((file, i) => (
                <button
                  key={file.filename}
                  type="button"
                  onClick={(e) => {
                    e.stopPropagation();
                    setActiveIndex(i);
                  }}
                  className={cn(
                    'shrink-0 border-b-2 px-3 py-1.5 font-mono text-xs transition-colors',
                    i === activeIndex
                      ? 'border-primary text-foreground bg-background'
                      : 'border-transparent text-muted-foreground hover:text-foreground hover:bg-muted/50',
                  )}
                >
                  {file.filename}
                </button>
              ))}
            </div>
          )}

          <div style={{ height: editorHeight }}>
            {open && (
              <Suspense fallback={<Skeleton className="h-full w-full" />}>
                <SourceEditor
                  language={monacoLang}
                  value={activeFile.content}
                  dark={theme === 'dark'}
                />
              </Suspense>
            )}
          </div>

          {/* Resize handle */}
          <div
            onPointerDown={onDragStart}
            className={cn(
              'flex h-5 cursor-row-resize items-center justify-center',
              'border-t border-border bg-muted/30 hover:bg-muted/60 transition-colors',
            )}
          >
            <GripHorizontal className="h-3 w-3 text-muted-foreground" />
          </div>
        </div>
      </div>
    </div>
  );
}
