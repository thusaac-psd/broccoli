import '@/lib/monaco-setup';

import { DiffEditor } from '@monaco-editor/react';
import type { editor } from 'monaco-editor';
import { useEffect, useRef } from 'react';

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
  /** Called with each new diff's line counts. */
  onChanges: (count: ChangeCount) => void;
  onNavigator: (navigator: DiffNavigator | null) => void;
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
    <DiffEditor
      height="100%"
      original={original}
      modified={modified}
      originalLanguage={originalLanguage}
      modifiedLanguage={modifiedLanguage}
      theme={dark ? 'vs-dark' : 'vs'}
      keepCurrentOriginalModel
      keepCurrentModifiedModel
      onMount={(diffEditor) => {
        editorRef.current = diffEditor;
        const report = () => {
          const changes = diffEditor.getLineChanges();
          if (changes) onChangesRef.current(countChanges(changes));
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
        hideUnchangedRegions: {
          enabled: collapseUnchanged,
          contextLineCount: 3,
          minimumLineCount: 4,
          revealLineCount: 20,
        },
        renderOverviewRuler: sideBySide,
        enableSplitViewResizing: true,
        minimap: { enabled: false },
        fontSize: 13,
        lineNumbers: 'on',
        scrollBeyondLastLine: false,
        renderLineHighlight: 'none',
        contextmenu: false,
        selectionHighlight: false,
        occurrencesHighlight: 'off',
        folding: false,
        lineDecorationsWidth: 8,
        glyphMargin: false,
        padding: { top: 8, bottom: 8 },
        wordWrap: 'off',
        diffWordWrap: 'off',
      }}
    />
  );
}
