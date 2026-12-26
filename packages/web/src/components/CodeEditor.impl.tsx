import '@/lib/monaco-setup';

import { errorCodeText, useErrorMessage } from '@broccoli/web-sdk/api';
import { useAuth } from '@broccoli/web-sdk/auth';
import {
  type QueryState,
  type RegistryChoice,
  registryChoiceLabel,
} from '@broccoli/web-sdk/hooks';
import {
  formatList,
  pluginName,
  useIdentifierLabel,
  useTranslation,
} from '@broccoli/web-sdk/i18n';
import { Slot } from '@broccoli/web-sdk/slot';
import {
  type ClosedLanguage,
  useSubmitGating,
} from '@broccoli/web-sdk/submission';
import { useTheme } from '@broccoli/web-sdk/theme';
import {
  Button,
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
  QueryErrorState,
  WithTooltip,
} from '@broccoli/web-sdk/ui';
import { formatKibibytes } from '@broccoli/web-sdk/utils';
import type { Monaco } from '@monaco-editor/react';
import Editor from '@monaco-editor/react';
import {
  ChevronDown,
  ChevronRight,
  Maximize2,
  Minimize2,
  Play,
  Plus,
  Terminal,
  Upload,
  X,
} from 'lucide-react';
import type { editor } from 'monaco-editor';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { toast } from 'sonner';

import { KeybindingModeDropdown } from '@/components/KeybindingModeDropdown';
import type { ProblemLanguages } from '@/features/problem/utils/submit-closure';
import type { SupportedLanguage } from '@/features/problem/utils/supported-languages';
import type { SubmissionEntry } from '@/features/submission/hooks/use-submissions';
import { useEditorKeybindings } from '@/lib/use-editor-keybindings';

import {
  applyEditorUploads,
  type EditorDraft,
  type EditorFile,
  getConfiguredFilenames,
  nextNewFilename,
  normalizeEditorFiles,
  readEditorUploads,
  rememberLastLanguage,
  restoreEditorDraft,
  saveEditorDraft,
} from './code-editor-draft';

export type { EditorFile } from './code-editor-draft';

type Language = SupportedLanguage;

export interface CodeEditorProps {
  onSubmit?: (files: EditorFile[], language: string) => void;
  onRun?: (
    files: EditorFile[],
    language: string,
    customTestCases: { input: string; expected_output?: string | null }[],
  ) => void;
  latestRun?: SubmissionEntry | null;
  isFullscreen?: boolean;
  onToggleFullscreen?: () => void;
  /** Unique key for persisting code to localStorage (e.g. problem ID). */
  storageKey?: string;
  /** Currently selected contest type. */
  contestType?: string;
  /** Callback when contest type changes. */
  onContestTypeChange?: (contestType: string) => void;
  /** Available contest types from registry. */
  /** The contest types to judge a practice submission as, the chosen one kept. */
  contestTypes?: RegistryChoice[];
  /**
   * Server-provided file names per language (from problem.submission_format).
   * Keys are language ids (e.g. "cpp", "java"), values are arrays of filenames.
   * Takes precedence over the language's default filename.
   */
  submissionFormat?: Record<string, string[]> | null;
  /**
   * The languages the problem takes work in (`useProblemLanguages`): the
   * open ones are offered, the closed ones listed in the picker as
   * unavailable, naming the plugin.
   */
  languages: QueryState<ProblemLanguages>;
}

const EXT_TO_MONACO: Record<string, string> = {
  cpp: 'cpp',
  cc: 'cpp',
  cxx: 'cpp',
  'c++': 'cpp',
  hpp: 'cpp',
  h: 'c',
  c: 'c',
  py: 'python',
  java: 'java',
  js: 'javascript',
  ts: 'typescript',
  json: 'json',
  xml: 'xml',
  txt: 'plaintext',
  md: 'markdown',
  sh: 'shell',
  yml: 'yaml',
  yaml: 'yaml',
};

function getMonacoLanguage(filename: string): string {
  const ext = filename.split('.').pop()?.toLowerCase() ?? '';
  return EXT_TO_MONACO[ext] ?? 'plaintext';
}

export function CodeEditor(props: CodeEditorProps) {
  const { languages } = props;

  // Editor state (saved language + draft file) initializes only against the
  // real language list: against any other, the saved language id would not
  // be found, the draft for the real language would not load, and the
  // auto-save effect would overwrite the contestant's persisted draft with
  // the template. So the stateful editor mounts only once the registries
  // have answered, and a failed fetch is said for what it is, with a retry.
  if (languages.status === 'error') {
    return <QueryErrorState className="h-full" state={languages} />;
  }
  if (languages.status !== 'data' && languages.status !== 'empty') {
    return (
      <div className="h-full flex flex-col p-3">
        <div className="flex-1 min-h-0 rounded-lg border bg-muted/30 animate-pulse" />
      </div>
    );
  }

  const { open, closed } = languages.data;
  // No language to write in: the problem view shows that as a closed submit
  // (`submitClosure`), so no editor is offered for code the server refuses.
  if (open.length === 0) return null;
  return (
    <CodeEditorContent
      {...props}
      availableLanguages={open}
      closedLanguages={closed}
    />
  );
}

function CodeEditorContent({
  onSubmit,
  onRun,
  latestRun,
  isFullscreen,
  onToggleFullscreen,
  storageKey: storageKeyProp,
  contestType,
  onContestTypeChange,
  contestTypes,
  submissionFormat,
  closedLanguages,
  availableLanguages,
}: CodeEditorProps & {
  availableLanguages: Language[];
  closedLanguages: ClosedLanguage[];
}) {
  const { t, lookup, locale } = useTranslation();
  const label = useIdentifierLabel();
  const errorMessage = useErrorMessage();
  const { user, isLoading: authLoading } = useAuth();
  // Scope the localStorage draft keys by the signed-in user so a shared contest
  // machine never surfaces one contestant's in-progress solution to the next.
  // The key follows the live session: a token renewal keeps the user, and a
  // sign-out drops the key at once, so a mounted editor neither shows nor
  // saves the previous user's draft. Nothing is saved before auth has
  // resolved or while signed out, so no draft lands under an unscoped key.
  const storageKey =
    !authLoading && storageKeyProp && user
      ? `u${user.id}:${storageKeyProp}`
      : undefined;
  const gating = useSubmitGating();
  const isGated = gating?.isBlocked ?? false;
  // A run still on its way or being judged holds Run back: each click would
  // queue another run on the same workers that judge submissions.
  const runInFlight =
    !!latestRun &&
    (latestRun.status === 'submitting' ||
      (latestRun.status === 'polling' && !latestRun.codeRun?.result));
  const isRunGated = (gating?.isRunBlocked ?? false) || runInFlight;

  const [draft, setDraft] = useState(() =>
    restoreEditorDraft(
      storageKey ? localStorage : undefined,
      storageKey,
      availableLanguages,
      submissionFormat,
    ),
  );
  const selectedLanguage = draft.language;
  const files = useMemo(
    () =>
      normalizeEditorFiles(
        selectedLanguage,
        submissionFormat,
        draft.files,
        draft.activeFilename,
      ),
    [selectedLanguage, submissionFormat, draft.files, draft.activeFilename],
  );
  const activeFile =
    files.find((file) => file.filename === draft.activeFilename) ?? files[0];
  // Required filenames fix the tabs: they can't be added, closed or renamed.
  const isFormatLocked =
    getConfiguredFilenames(selectedLanguage.id, submissionFormat).length > 0;

  // Restore the draft when switching problems/users or when the
  // problem's submission format makes the selected language unavailable.
  useEffect(() => {
    if (
      draft.storageKey === storageKey &&
      availableLanguages.some((lang) => lang.id === selectedLanguage.id)
    ) {
      return;
    }
    setDraft(
      restoreEditorDraft(
        storageKey ? localStorage : undefined,
        storageKey,
        availableLanguages,
        submissionFormat,
      ),
    );
  }, [
    availableLanguages,
    draft.storageKey,
    selectedLanguage.id,
    storageKey,
    submissionFormat,
  ]);

  const editorRef = useRef<editor.IStandaloneCodeEditor | null>(null);
  const fileInputRef = useRef<HTMLInputElement | null>(null);
  // Warn once per editor, not on every keystroke, when drafts cannot be saved.
  const draftUnsavedWarned = useRef(false);
  const uploadState = useRef({ generation: 0 });
  const vimStatusRef = useRef<HTMLDivElement | null>(null);
  const [editorInstance, setEditorInstance] =
    useState<editor.IStandaloneCodeEditor | null>(null);
  const [monacoInstance, setMonacoInstance] = useState<Monaco>(null);
  const [keybindingMode, setKeybindingMode] = useEditorKeybindings(
    editorInstance,
    monacoInstance,
    vimStatusRef,
  );
  const { theme } = useTheme();

  // Ignore a pending file read after changing problems/languages or unmounting.
  useEffect(() => {
    const pendingUpload = uploadState.current;
    return () => {
      pendingUpload.generation++;
    };
  }, [storageKey, selectedLanguage.id]);

  // Do not save the previous problem's file under a newly selected problem's
  // key while the restore effect above is still updating the editor state.
  useEffect(() => {
    if (
      !storageKey ||
      draft.storageKey !== storageKey ||
      !availableLanguages.some((lang) => lang.id === selectedLanguage.id)
    ) {
      return;
    }
    const saved = saveEditorDraft(localStorage, {
      ...draft,
      files,
      activeFilename: activeFile.filename,
    });
    if (!saved && !draftUnsavedWarned.current) {
      draftUnsavedWarned.current = true;
      toast.warning(t('editor.draftNotSaved'));
    }
  }, [
    storageKey,
    draft,
    files,
    activeFile.filename,
    availableLanguages,
    selectedLanguage.id,
    t,
  ]);

  const handleLanguageChange = useCallback(
    (language: Language) => {
      if (storageKey) {
        rememberLastLanguage(localStorage, storageKey, language.id);
      }
      setDraft(
        restoreEditorDraft(
          storageKey ? localStorage : undefined,
          storageKey,
          availableLanguages,
          submissionFormat,
          language.id,
        ),
      );
    },
    [availableLanguages, storageKey, submissionFormat],
  );

  const updateFileContent = useCallback(
    (filename: string, content: string) => {
      setDraft((prev) => ({
        ...prev,
        files: normalizeEditorFiles(
          prev.language,
          submissionFormat,
          prev.files,
          prev.activeFilename,
        ).map((file) =>
          file.filename === filename ? { ...file, content } : file,
        ),
      }));
    },
    [submissionFormat],
  );

  const selectFile = useCallback((filename: string) => {
    setDraft((prev) => ({ ...prev, activeFilename: filename }));
  }, []);

  const addFile = useCallback(() => {
    if (isFormatLocked) return;
    setDraft((prev) => {
      const filename = nextNewFilename(prev);
      return {
        ...prev,
        files: [
          ...normalizeEditorFiles(
            prev.language,
            submissionFormat,
            prev.files,
            prev.activeFilename,
          ),
          { filename, content: '' },
        ],
        activeFilename: filename,
      };
    });
  }, [isFormatLocked, submissionFormat]);

  const closeFile = useCallback(
    (filename: string) => {
      if (isFormatLocked) return;
      setDraft((prev) => {
        const current = normalizeEditorFiles(
          prev.language,
          submissionFormat,
          prev.files,
          prev.activeFilename,
        );
        if (current.length <= 1) return prev;
        const remaining = current.filter((file) => file.filename !== filename);
        return {
          ...prev,
          files: remaining,
          activeFilename:
            prev.activeFilename === filename
              ? remaining[0].filename
              : prev.activeFilename,
        };
      });
    },
    [isFormatLocked, submissionFormat],
  );

  const processUploadedFiles = useCallback(
    async (fileList: FileList) => {
      const generation = ++uploadState.current.generation;
      const read = await readEditorUploads(Array.from(fileList));
      if (generation !== uploadState.current.generation) return;
      if ('error' in read) {
        toast.error(t(read.error));
        return;
      }

      // The first uploaded file with a known extension picks the language.
      const language =
        read.files
          .map((file) => file.filename.split('.').pop()?.toLowerCase() ?? '')
          .map((ext) =>
            availableLanguages.find((lang) => lang.extensions.includes(ext)),
          )
          .find((lang) => lang !== undefined) ?? selectedLanguage;
      // An upload in another language lands in that language's saved draft.
      const base = (current: EditorDraft): EditorDraft =>
        language.id === current.language.id
          ? {
              ...current,
              files: normalizeEditorFiles(
                current.language,
                submissionFormat,
                current.files,
                current.activeFilename,
              ),
            }
          : restoreEditorDraft(
              storageKey ? localStorage : undefined,
              storageKey,
              availableLanguages,
              submissionFormat,
              language.id,
            );

      const preview = applyEditorUploads(
        base(draft),
        read.files,
        submissionFormat,
      );
      if (preview.skipped.length === read.files.length) {
        toast.error(
          t('editor.uploadNoMatch', {
            required: formatList(
              getConfiguredFilenames(language.id, submissionFormat),
              locale,
            ),
          }),
        );
        return;
      }
      setDraft(
        (prev) =>
          applyEditorUploads(base(prev), read.files, submissionFormat).draft,
      );
      for (const { from, to } of preview.loadedInto) {
        toast.info(t('editor.uploadLoadedInto', { from, to }));
      }
      if (preview.skipped.length > 0) {
        toast.warning(
          t('editor.uploadSkipped', {
            files: formatList(preview.skipped, locale),
            required: formatList(
              getConfiguredFilenames(language.id, submissionFormat),
              locale,
            ),
          }),
        );
      }
    },
    [
      availableLanguages,
      draft,
      locale,
      selectedLanguage,
      storageKey,
      submissionFormat,
      t,
    ],
  );

  const handleUploadClick = () => {
    fileInputRef.current?.click();
  };

  const handleFileInputChange = (e: React.ChangeEvent<HTMLInputElement>) => {
    if (e.target.files && e.target.files.length > 0) {
      processUploadedFiles(e.target.files);
      // Reset so the same file can be selected again
      e.target.value = '';
    }
  };

  const handleSubmit = () => {
    if (onSubmit) {
      onSubmit(files, selectedLanguage.id);
    }
    if (storageKey) {
      rememberLastLanguage(localStorage, storageKey, selectedLanguage.id);
    }
  };

  const [customTestCases, setCustomTestCases] = useState([
    { input: '', expectedOutput: '' },
  ]);
  const [activeTestCase, setActiveTestCase] = useState(0);
  const [showCustomInput, setShowCustomInput] = useState(false);

  const updateTestCase = useCallback(
    (index: number, field: 'input' | 'expectedOutput', value: string) => {
      setCustomTestCases((prev) =>
        prev.map((tc, i) => (i === index ? { ...tc, [field]: value } : tc)),
      );
    },
    [],
  );

  const addTestCase = useCallback(() => {
    setCustomTestCases((prev) => {
      if (prev.length >= 10) return prev;
      const next = [...prev, { input: '', expectedOutput: '' }];
      setActiveTestCase(next.length - 1);
      return next;
    });
  }, []);

  const removeTestCase = useCallback(
    (index: number) => {
      setCustomTestCases((prev) => {
        if (prev.length <= 1) return prev;
        const next = prev.filter((_, i) => i !== index);
        if (activeTestCase >= next.length) {
          setActiveTestCase(next.length - 1);
        }
        return next;
      });
    },
    [activeTestCase],
  );

  const handleRun = () => {
    if (!onRun || isRunGated) return;
    if (!showCustomInput) {
      setShowCustomInput(true);
      return;
    }
    const tcs = customTestCases.map((tc) => ({
      input: tc.input,
      // Stored answer files end with a single trailing newline, and exact
      // checkers compare byte-for-byte. Normalize the user's expected output
      // the same way (strip trailing whitespace, append one '\n') so a custom
      // run agrees with the real judge instead of reporting WrongAnswer for
      // the trailing newline that every correct program prints.
      expected_output:
        tc.expectedOutput.trim().length === 0
          ? null
          : `${tc.expectedOutput.trimEnd()}\n`,
    }));
    onRun(files, selectedLanguage.id, tcs);
  };

  const handleEditorDidMount = (
    ed: editor.IStandaloneCodeEditor,
    monaco: Monaco,
  ) => {
    editorRef.current = ed;
    setEditorInstance(ed);
    setMonacoInstance(monaco);
  };

  const handleDrop = useCallback(
    (e: React.DragEvent) => {
      // Only intercept file drops, let dockview panel drags pass through
      if (!e.dataTransfer.types.includes('Files')) return;
      e.preventDefault();
      e.stopPropagation();
      if (e.dataTransfer.files.length > 0) {
        processUploadedFiles(e.dataTransfer.files);
      }
    },
    [processUploadedFiles],
  );

  const handleDragOver = useCallback((e: React.DragEvent) => {
    if (!e.dataTransfer.types.includes('Files')) return;
    e.preventDefault();
    e.stopPropagation();
  }, []);

  const toolbar = (
    <div className="flex items-center gap-1">
      <Slot
        name="problem-detail.editor.toolbar"
        as="div"
        className="flex items-center gap-1"
        slotProps={{
          file: { filename: activeFile.filename, content: activeFile.content },
          language: selectedLanguage.id,
        }}
      />
      {contestTypes && contestTypes.length > 0 && onContestTypeChange && (
        <DropdownMenu>
          <DropdownMenuTrigger asChild>
            <Button
              variant="ghost"
              size="sm"
              className="h-7 px-2 text-xs gap-1 text-muted-foreground"
            >
              {contestType
                ? label('contestType', contestType)
                : t('admin.field.selectPlaceholder')}
              <ChevronDown className="h-3 w-3" />
            </Button>
          </DropdownMenuTrigger>
          <DropdownMenuContent align="start">
            {contestTypes.map((choice) => (
              <DropdownMenuItem
                key={choice.value}
                onClick={() => onContestTypeChange(choice.value)}
              >
                {registryChoiceLabel(
                  choice,
                  label('contestType', choice.value),
                  t,
                )}
              </DropdownMenuItem>
            ))}
          </DropdownMenuContent>
        </DropdownMenu>
      )}
      <WithTooltip
        content={t(isFormatLocked ? 'editor.uploadIntoTab' : 'editor.upload')}
      >
        <Button
          aria-label={t(
            isFormatLocked ? 'editor.uploadIntoTab' : 'editor.upload',
          )}
          variant="ghost"
          size="sm"
          className="h-7 w-7 p-0 text-muted-foreground"
          onClick={handleUploadClick}
          title={t(isFormatLocked ? 'editor.uploadIntoTab' : 'editor.upload')}
        >
          <Upload className="h-3.5 w-3.5" />
        </Button>
      </WithTooltip>
      <input
        ref={fileInputRef}
        type="file"
        multiple
        accept=".c,.cpp,.cc,.cxx,.h,.hpp,.py,.java,.js,.ts,.txt,.json,.xml,.md,.sh,.yml,.yaml"
        className="hidden"
        onChange={handleFileInputChange}
      />
      {onToggleFullscreen && (
        <WithTooltip content={t('editor.toggleFullscreen')}>
          <Button
            variant="ghost"
            size="sm"
            className="h-7 w-7 p-0 text-muted-foreground"
            onClick={onToggleFullscreen}
            aria-label={t('editor.toggleFullscreen')}
          >
            {isFullscreen ? (
              <Minimize2 className="h-3.5 w-3.5" />
            ) : (
              <Maximize2 className="h-3.5 w-3.5" />
            )}
          </Button>
        </WithTooltip>
      )}
      <div className="h-4 w-px bg-border mx-1" />
      <KeybindingModeDropdown
        mode={keybindingMode}
        onChange={setKeybindingMode}
      />
      <DropdownMenu>
        <DropdownMenuTrigger asChild>
          <Button
            variant="ghost"
            size="sm"
            className="h-7 px-2 text-xs gap-1 font-medium"
          >
            {selectedLanguage.name}
            <ChevronDown className="h-3 w-3" />
          </Button>
        </DropdownMenuTrigger>
        <DropdownMenuContent align="end">
          {availableLanguages.map((lang) => (
            <DropdownMenuItem
              key={lang.id}
              onClick={() => handleLanguageChange(lang)}
            >
              {lang.name}
            </DropdownMenuItem>
          ))}
          {closedLanguages.map(({ language, closed_by }) => (
            <DropdownMenuItem key={language} disabled>
              {t('problem.languageClosed', {
                language,
                plugin: pluginName(lookup, closed_by.plugin_id),
              })}
            </DropdownMenuItem>
          ))}
        </DropdownMenuContent>
      </DropdownMenu>
    </div>
  );

  const fileTabs = (
    <div className="flex items-center gap-0 overflow-x-auto border-b">
      {files.map((file) => (
        <button
          key={file.filename}
          type="button"
          onClick={() => selectFile(file.filename)}
          className={`group flex items-center gap-1.5 px-3 py-1.5 text-xs font-medium border-b-2 transition-colors whitespace-nowrap ${
            file.filename === activeFile.filename
              ? 'border-primary text-foreground'
              : 'border-transparent text-muted-foreground hover:text-foreground hover:border-muted-foreground/30'
          }`}
        >
          <span>{file.filename}</span>
          {files.length > 1 && !isFormatLocked && (
            <span
              role="button"
              tabIndex={0}
              onClick={(e) => {
                e.stopPropagation();
                closeFile(file.filename);
              }}
              onKeyDown={(e) => {
                if (e.key === 'Enter' || e.key === ' ') {
                  e.stopPropagation();
                  closeFile(file.filename);
                }
              }}
              className="opacity-0 group-hover:opacity-100 hover:text-destructive transition-opacity"
            >
              <X className="h-3 w-3" />
            </span>
          )}
        </button>
      ))}
      {!isFormatLocked && (
        <WithTooltip content={t('editor.addFile')}>
          <button
            aria-label={t('editor.addFile')}
            type="button"
            onClick={addFile}
            title={t('editor.addFile')}
            className="flex items-center px-2 py-1.5 text-muted-foreground hover:text-foreground transition-colors border-b-2 border-transparent"
          >
            <Plus className="h-3.5 w-3.5" />
          </button>
        </WithTooltip>
      )}
    </div>
  );

  const editorArea = (
    <div className="flex-1 min-h-0 border rounded-lg overflow-hidden flex flex-col">
      <div className="flex-1 min-h-0">
        <Editor
          height="100%"
          // One Monaco model per tab, so undo never carries text across tabs.
          // Keyed by the restored draft, so a model starts with the saved code
          // and undo can't step back past it to the template.
          path={`inmemory://editor/${encodeURIComponent(
            draft.storageKey ?? 'draft',
          )}/${selectedLanguage.id}/${encodeURIComponent(activeFile.filename)}`}
          language={getMonacoLanguage(activeFile.filename)}
          value={activeFile.content}
          onChange={(value) =>
            updateFileContent(activeFile.filename, value || '')
          }
          onMount={handleEditorDidMount}
          theme={theme === 'dark' ? 'vs-dark' : 'vs'}
          options={{
            minimap: { enabled: false },
            fontSize: 14,
            lineNumbers: 'on',
            roundedSelection: false,
            scrollBeyondLastLine: false,
            automaticLayout: true,
            tabSize: 4,
            wordWrap: 'on',
          }}
        />
      </div>
      <div
        ref={vimStatusRef}
        className={`vim-status-bar h-6 shrink-0 border-t border-border bg-muted/40 px-3 font-mono text-xs leading-6 text-muted-foreground ${keybindingMode !== 'vim' ? 'hidden' : ''}`}
      />
    </div>
  );

  // Auto-expand custom input panel when a run completes
  useEffect(() => {
    if (latestRun && latestRun.status !== 'submitting') {
      setShowCustomInput(true);
    }
  }, [latestRun?.status]);

  const runResult = latestRun?.codeRun?.result;
  // Why a finished run failed, when the server names a cause for the viewer.
  const runFailure = runResult?.error_code
    ? errorCodeText(runResult.error_code, { lookup })
    : undefined;
  const runTcResults = runResult?.test_case_results ?? [];
  const activeTc = customTestCases[activeTestCase];
  const activeRunTc = runTcResults.find((r) => r.run_index === activeTestCase);
  const activeCustomTc =
    latestRun?.codeRun?.custom_test_cases?.[activeTestCase];
  const activeHasExpected = activeCustomTc?.expected_output != null;

  const customInputPanel = (
    <div className="flex flex-col gap-1.5">
      <button
        type="button"
        onClick={() => setShowCustomInput((v) => !v)}
        className="flex items-center gap-1.5 px-1 py-1 text-xs font-medium text-muted-foreground hover:text-foreground transition-colors self-start"
      >
        {showCustomInput ? (
          <ChevronDown className="h-3 w-3" />
        ) : (
          <ChevronRight className="h-3 w-3" />
        )}
        <Terminal className="h-3 w-3" />
        {t('editor.customInput')}
      </button>
      {showCustomInput && (
        <div className="flex flex-col gap-2">
          {/* Test case tabs */}
          <div
            className="flex items-center gap-0 text-xs overflow-x-auto"
            style={{ scrollbarWidth: 'none' }}
          >
            {customTestCases.map((_, i) => (
              <button
                key={i}
                type="button"
                onClick={() => setActiveTestCase(i)}
                className={`group flex items-center gap-1 px-2.5 py-1 rounded-t-md border-b-2 whitespace-nowrap transition-colors ${
                  i === activeTestCase
                    ? 'border-primary text-foreground font-medium'
                    : 'border-transparent text-muted-foreground hover:text-foreground'
                }`}
              >
                {t('editor.caseLabel', { index: i + 1 })}
                {customTestCases.length > 1 && (
                  <span
                    role="button"
                    tabIndex={0}
                    onClick={(e) => {
                      e.stopPropagation();
                      removeTestCase(i);
                    }}
                    onKeyDown={(e) => {
                      if (e.key === 'Enter' || e.key === ' ') {
                        e.stopPropagation();
                        removeTestCase(i);
                      }
                    }}
                    className="opacity-0 group-hover:opacity-100 hover:text-destructive ml-0.5"
                  >
                    <X className="h-3 w-3" />
                  </span>
                )}
              </button>
            ))}
            {customTestCases.length < 10 && (
              <WithTooltip content={t('editor.addTestCase')}>
                <button
                  aria-label={t('editor.addTestCase')}
                  type="button"
                  onClick={addTestCase}
                  className="px-1.5 py-1 text-muted-foreground hover:text-foreground transition-colors"
                >
                  <Plus className="h-3.5 w-3.5" />
                </button>
              </WithTooltip>
            )}
          </div>

          {/* Active test case editor */}
          {activeTc && (
            <div className="grid grid-cols-2 gap-2">
              <div className="flex flex-col gap-1">
                <label className="text-xs font-medium text-muted-foreground">
                  {t('editor.stdin')}
                </label>
                <textarea
                  aria-label={t('editor.stdin')}
                  value={activeTc.input}
                  onChange={(e) =>
                    updateTestCase(activeTestCase, 'input', e.target.value)
                  }
                  placeholder={t('editor.inputPlaceholder')}
                  spellCheck={false}
                  className="w-full resize-y rounded-md border bg-muted/50 px-3 py-2 font-mono text-sm leading-relaxed placeholder:text-muted-foreground focus:outline-none focus:ring-1 focus:ring-ring min-h-[4.5rem] max-h-[12rem]"
                />
              </div>
              <div className="flex flex-col gap-1">
                <label className="text-xs font-medium text-muted-foreground">
                  {t('editor.expectedOutput')}
                  <span className="ml-1 text-muted-foreground font-normal">
                    ({t('editor.optional')})
                  </span>
                </label>
                <textarea
                  aria-label={t('editor.expectedOutput')}
                  value={activeTc.expectedOutput}
                  onChange={(e) =>
                    updateTestCase(
                      activeTestCase,
                      'expectedOutput',
                      e.target.value,
                    )
                  }
                  placeholder={t('editor.expectedOutputPlaceholder')}
                  spellCheck={false}
                  className="w-full resize-y rounded-md border bg-muted/50 px-3 py-2 font-mono text-sm leading-relaxed placeholder:text-muted-foreground focus:outline-none focus:ring-1 focus:ring-ring min-h-[4.5rem] max-h-[12rem]"
                />
              </div>
            </div>
          )}

          {/* Run status / results */}
          {latestRun &&
            (latestRun.status === 'submitting' ||
              (latestRun.status === 'polling' && !runResult)) && (
              <div className="rounded-md border bg-muted/30 px-3 py-2 text-sm text-muted-foreground animate-pulse">
                {t('editor.running')}
              </div>
            )}
          {latestRun &&
            (latestRun.status === 'rejected' ||
              latestRun.status === 'error') && (
              <div
                role="alert"
                className="rounded-md border border-destructive/30 bg-destructive/5 px-3 py-2 text-sm text-destructive"
              >
                {errorMessage(latestRun.error, t('toast.submission.runError'))}
              </div>
            )}
          {runFailure && latestRun?.status === 'done' && (
            <div
              role="alert"
              className="rounded-md border border-destructive/30 bg-destructive/5 px-3 py-2 text-sm text-destructive"
            >
              {runFailure}
            </div>
          )}
          {runResult && latestRun?.status === 'done' && activeRunTc && (
            <div className="rounded-md border bg-muted/30 overflow-hidden">
              <div className="flex items-center gap-3 px-3 py-1.5 border-b bg-muted/50 text-xs">
                {latestRun.codeRun?.status === 'CompilationError' ? (
                  <span className="font-medium text-amber-600 dark:text-amber-400">
                    {t('editor.compilationError')}
                  </span>
                ) : activeHasExpected ? (
                  <span
                    className={
                      activeRunTc.verdict === 'Accepted'
                        ? 'font-medium text-green-600 dark:text-green-400'
                        : 'font-medium text-red-600 dark:text-red-400'
                    }
                  >
                    {activeRunTc.verdict}
                  </span>
                ) : (
                  <span className="font-medium text-foreground">
                    {t('editor.executed')}
                  </span>
                )}
                {activeRunTc.time_used != null && (
                  <span className="text-muted-foreground">
                    {t('result.timeValue', { value: activeRunTc.time_used })}
                  </span>
                )}
                {activeRunTc.memory_used != null && (
                  <span className="text-muted-foreground">
                    {formatKibibytes(activeRunTc.memory_used)}
                  </span>
                )}
              </div>
              {runResult.compile_output && (
                <div className="px-3 py-2 border-b">
                  <div className="text-xs font-medium text-muted-foreground mb-1">
                    {t('editor.compilerOutput')}
                  </div>
                  <pre className="font-mono text-xs whitespace-pre-wrap text-foreground/80 max-h-[8rem] overflow-y-auto">
                    {runResult.compile_output}
                  </pre>
                </div>
              )}
              {activeRunTc.stdout != null && (
                <div className="px-3 py-2">
                  <div className="text-xs font-medium text-muted-foreground mb-1">
                    {t('editor.stdout')}
                  </div>
                  <pre className="font-mono text-sm whitespace-pre-wrap text-foreground max-h-[10rem] overflow-y-auto">
                    {activeRunTc.stdout || t('editor.emptyOutput')}
                  </pre>
                </div>
              )}
              {activeRunTc.stderr && (
                <div className="px-3 py-2 border-t">
                  <div className="text-xs font-medium text-muted-foreground mb-1">
                    {t('editor.stderr')}
                  </div>
                  <pre className="font-mono text-xs whitespace-pre-wrap text-foreground/70 max-h-[6rem] overflow-y-auto">
                    {activeRunTc.stderr}
                  </pre>
                </div>
              )}
              {!runResult.compile_output &&
                !activeRunTc.stdout &&
                !activeRunTc.stderr && (
                  <div className="px-3 py-2 text-sm text-muted-foreground">
                    {t('editor.noOutput')}
                  </div>
                )}
            </div>
          )}
          {/* Compilation error shown once (not per test case) */}
          {runResult &&
            latestRun?.status === 'done' &&
            latestRun.codeRun?.status === 'CompilationError' &&
            !activeRunTc && (
              <div className="rounded-md border bg-muted/30 overflow-hidden">
                <div className="flex items-center gap-3 px-3 py-1.5 border-b bg-muted/50 text-xs">
                  <span className="font-medium text-amber-600 dark:text-amber-400">
                    {t('editor.compilationError')}
                  </span>
                </div>
                {runResult.compile_output && (
                  <div className="px-3 py-2">
                    <pre className="font-mono text-xs whitespace-pre-wrap text-foreground/80 max-h-[8rem] overflow-y-auto">
                      {runResult.compile_output}
                    </pre>
                  </div>
                )}
              </div>
            )}
        </div>
      )}
    </div>
  );

  const actionButtons = (
    <div className="flex flex-col items-end gap-1.5">
      <div className="flex gap-2">
        <Button variant="outline" onClick={handleRun} disabled={isRunGated}>
          <Play className="mr-2 h-4 w-4" />
          {t('editor.run')}
        </Button>
        <Button onClick={handleSubmit} disabled={isGated}>
          {t('editor.submit')}
        </Button>
      </div>
      {isGated && gating?.blockReason && (
        <span className="text-xs text-muted-foreground">
          {gating.blockReason}
        </span>
      )}
    </div>
  );

  return (
    <div
      className="h-full flex flex-col"
      onDrop={handleDrop}
      onDragOver={handleDragOver}
    >
      <div className="flex items-center justify-between px-2 py-1.5 shrink-0 border-b">
        {toolbar}
      </div>
      {fileTabs}
      <div className="flex-1 flex flex-col gap-3 p-3 min-h-0">
        {editorArea}
        {customInputPanel}
        {actionButtons}
      </div>
    </div>
  );
}
