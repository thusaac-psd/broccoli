import '@/lib/monaco-setup';

import { DiffEditor, type Monaco } from '@monaco-editor/react';
import type { editor } from 'monaco-editor';
import { useEffect, useRef, useState } from 'react';

import {
  type ChangeCount,
  countChanges,
} from '@/features/submission/compare/compare-model';

/** What the toolbar drives once the diff editor is up. */
export interface DiffNavigator {
  next: () => void;
  previous: () => void;
}

interface SourceDiffEditorProps {
  /** Names the file on show; a new one scrolls the diff back to the top. */
  fileKey: string;
  original: string;
  modified: string;
  originalLanguage: string;
  modifiedLanguage: string;
  sideBySide: boolean;
  ignoreWhitespace: boolean;
  collapseUnchanged: boolean;
  dark: boolean;
  /**
   * The tallest the editor may grow, in pixels. Shorter code gets a shorter
   * editor, and only code taller than this has unchanged lines hidden.
   */
  maxHeight: number;
  /** Called with each new diff's line counts. */
  onChanges: (count: ChangeCount) => void;
  onNavigator: (navigator: DiffNavigator | null) => void;
}

const FONT_SIZE = 13;
const PADDING = 8;
const MIN_HEIGHT = 120;

// Added lines read green and removed ones red, strongly enough to tell apart
// at a glance on either theme; the overview ruler matches.
const DIFF_COLORS = {
  light: {
    'diffEditor.insertedLineBackground': '#dafbe1',
    'diffEditor.insertedTextBackground': '#a6f0b880',
    'diffEditor.removedLineBackground': '#ffebe9',
    'diffEditor.removedTextBackground': '#ffb8b080',
    'diffEditorGutter.insertedLineBackground': '#ccf5d6',
    'diffEditorGutter.removedLineBackground': '#ffdcd7',
    'diffEditorOverview.insertedForeground': '#2da44e',
    'diffEditorOverview.removedForeground': '#cf222e',
    'diffEditor.border': '#d0d7de',
  },
  dark: {
    'diffEditor.insertedLineBackground': '#2ea04326',
    'diffEditor.insertedTextBackground': '#2ea04366',
    'diffEditor.removedLineBackground': '#f8514926',
    'diffEditor.removedTextBackground': '#f8514966',
    'diffEditorGutter.insertedLineBackground': '#3fb9504d',
    'diffEditorGutter.removedLineBackground': '#f851494d',
    'diffEditorOverview.insertedForeground': '#3fb950',
    'diffEditorOverview.removedForeground': '#f85149',
    'diffEditor.border': '#30363d',
  },
} as const;

const THEME = { light: 'broccoli-diff-light', dark: 'broccoli-diff-dark' };

function defineThemes(monaco: Monaco) {
  monaco.editor.defineTheme(THEME.light, {
    base: 'vs',
    inherit: true,
    rules: [],
    colors: DIFF_COLORS.light,
  });
  monaco.editor.defineTheme(THEME.dark, {
    base: 'vs-dark',
    inherit: true,
    rules: [],
    colors: DIFF_COLORS.dark,
  });
}

function lineCount(text: string): number {
  let lines = 1;
  for (let i = text.indexOf('\n'); i !== -1; i = text.indexOf('\n', i + 1)) {
    lines++;
  }
  return lines;
}

/** A read-only Monaco diff of two source files. */
export function SourceDiffEditor({
  fileKey,
  original,
  modified,
  originalLanguage,
  modifiedLanguage,
  sideBySide,
  ignoreWhitespace,
  collapseUnchanged,
  dark,
  maxHeight,
  onChanges,
  onNavigator,
}: SourceDiffEditorProps) {
  const editorRef = useRef<editor.IStandaloneDiffEditor | null>(null);
  // The callbacks change identity on every render of the page; the editor's
  // listener reads the latest through these refs.
  const onChangesRef = useRef(onChanges);
  onChangesRef.current = onChanges;
  const onNavigatorRef = useRef(onNavigator);
  onNavigatorRef.current = onNavigator;

  // Monaco's own line height for the font size, known once it is up.
  const [lineHeight, setLineHeight] = useState(Math.round(FONT_SIZE * 1.5));
  // How tall the diff draws, unchanged regions and alignment gaps included.
  const [contentHeight, setContentHeight] = useState<number | null>(null);

  // Hiding lines only helps when the code would not fit: a short diff shows
  // in full. The longer side decides, since both are drawn line for line.
  const fullHeight =
    Math.max(lineCount(original), lineCount(modified)) * lineHeight +
    2 * PADDING;
  const collapse = collapseUnchanged && fullHeight > maxHeight;
  const height = Math.max(
    MIN_HEIGHT,
    Math.min(maxHeight, contentHeight ?? fullHeight),
  );

  useEffect(
    () => () => {
      onNavigatorRef.current(null);
      // The library disposes its models before the diff widget when it
      // unmounts, and Monaco throws "TextModel got disposed before
      // DiffEditorWidget model got reset". It keeps them instead
      // (keepCurrent*Model below), and they are let go here: reset the
      // widget first, then dispose them. This cleanup runs before the
      // library's own, so the widget is still alive to reset.
      const diffEditor = editorRef.current;
      editorRef.current = null;
      const models = diffEditor?.getModel();
      diffEditor?.setModel(null);
      models?.original.dispose();
      models?.modified.dispose();
    },
    [],
  );

  // A new file reuses the editor and its models, so its view would start
  // where the last file's was scrolled to.
  const firstFile = useRef(true);
  useEffect(() => {
    if (firstFile.current) {
      firstFile.current = false;
      return;
    }
    editorRef.current?.getModifiedEditor().setScrollTop(0);
    editorRef.current?.getOriginalEditor().setScrollTop(0);
  }, [fileKey]);

  return (
    <div className="source-diff" style={{ height }}>
      <DiffEditor
        height="100%"
        original={original}
        modified={modified}
        originalLanguage={originalLanguage}
        modifiedLanguage={modifiedLanguage}
        theme={dark ? THEME.dark : THEME.light}
        beforeMount={defineThemes}
        keepCurrentOriginalModel
        keepCurrentModifiedModel
        onMount={(diffEditor, monaco) => {
          editorRef.current = diffEditor;
          const modifiedEditor = diffEditor.getModifiedEditor();
          setLineHeight(
            modifiedEditor.getOption(monaco.editor.EditorOption.lineHeight),
          );
          // The modified side's height takes in the removed lines a unified
          // diff draws inline, and matches the original side's when split.
          const measure = () =>
            setContentHeight(modifiedEditor.getContentHeight());
          modifiedEditor.onDidContentSizeChange(measure);
          measure();
          const report = () => {
            const changes = diffEditor.getLineChanges();
            if (changes) onChangesRef.current(countChanges(changes));
            measure();
          };
          diffEditor.onDidUpdateDiff(report);
          report();
          onNavigatorRef.current({
            next: () => diffEditor.goToDiff('next'),
            previous: () => diffEditor.goToDiff('previous'),
          });
        }}
        options={{
          readOnly: true,
          originalEditable: false,
          domReadOnly: true,
          renderSideBySide: sideBySide,
          // The page picks the layout; Monaco does not switch it on its own.
          useInlineViewWhenSpaceIsLimited: false,
          ignoreTrimWhitespace: ignoreWhitespace,
          // Only long unchanged runs fold, with a few lines of context kept
          // on each side of a change.
          hideUnchangedRegions: {
            enabled: collapse,
            contextLineCount: 5,
            minimumLineCount: 10,
            revealLineCount: 20,
          },
          // The editor is no taller than its code, and the toolbar steps
          // through the changes, so the ruler adds little.
          renderOverviewRuler: false,
          enableSplitViewResizing: true,
          minimap: { enabled: false },
          fontSize: FONT_SIZE,
          lineNumbers: 'on',
          scrollBeyondLastLine: false,
          scrollbar: { alwaysConsumeMouseWheel: false },
          renderLineHighlight: 'none',
          contextmenu: false,
          selectionHighlight: false,
          occurrencesHighlight: 'off',
          folding: false,
          lineDecorationsWidth: 12,
          glyphMargin: false,
          padding: { top: PADDING, bottom: PADDING },
          wordWrap: 'off',
          diffWordWrap: 'off',
        }}
      />
    </div>
  );
}
