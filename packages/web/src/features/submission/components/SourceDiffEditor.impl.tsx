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

  useEffect(() => () => onNavigatorRef.current(null), []);

  return (
    <DiffEditor
      height="100%"
      original={original}
      modified={modified}
      originalLanguage={originalLanguage}
      modifiedLanguage={modifiedLanguage}
      theme={dark ? 'vs-dark' : 'vs'}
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
