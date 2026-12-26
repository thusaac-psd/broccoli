import '@/lib/monaco-setup';

import { API_LIMITS } from '@broccoli/web-sdk/api';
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
  useConfirmDialog,
  WithTooltip,
} from '@broccoli/web-sdk/ui';
import { formatKibibytes } from '@broccoli/web-sdk/utils';
import type { Monaco } from '@monaco-editor/react';
import Editor from '@monaco-editor/react';
import {
  ChevronDown,
  Maximize2,
  Minimize2,
  Play,
  Plus,
  Upload,
} from 'lucide-react';
import type { editor } from 'monaco-editor';
import {
  type ReactNode,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
} from 'react';
import { toast } from 'sonner';

import { KeybindingModeDropdown } from '@/components/KeybindingModeDropdown';
import type { ProblemLanguages } from '@/features/problem/utils/submit-closure';
import type { SupportedLanguage } from '@/features/problem/utils/supported-languages';
import type { SubmissionEntry } from '@/features/submission/hooks/use-submissions';
import { useEditorKeybindings } from '@/lib/use-editor-keybindings';

import { ClosableTab } from './ClosableTab';
import { checkCases, checkCode, type PayloadRefusal } from './code-checks';
import {
  applyEditorUploads,
  type EditorDraft,
  type EditorFile,
  getConfiguredFilenames,
  nextNewFilename,
  normalizeEditorFiles,
  putBackFile,
  readEditorUploads,
  rememberLastLanguage,
  restoreEditorDraft,
  saveEditorDraft,
  sourceFiles,
} from './code-editor-draft';
import { type CustomRun, runInFlight } from './custom-run';
import { CustomRunPanel } from './CustomRunPanel';

export type { EditorFile } from './code-editor-draft';

type Language = SupportedLanguage;

/** What `putBackFile` takes after the draft. */
type PutBack = [file: EditorFile, index: number, insteadOf?: string];

export interface CodeEditorProps {
  onSubmit?: (files: EditorFile[], language: string) => void;
  onRun?: (
    files: EditorFile[],
    language: string,
    customTestCases: { input: string; expected_output?: string | null }[],
  ) => void;
  latestRun: SubmissionEntry | null;
  /** The custom test cases, which the page keeps while the editor is away. */
  customRun: CustomRun;
  onCustomRunChange: (change: (run: CustomRun) => CustomRun) => void;
  /** The most code the server takes; not checked here until it is known. */
  codeMaxBytes?: number;
  /** Shown beside Submit: the latest result while nothing else shows it. */
  latestResult?: ReactNode;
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

const UNDO_TOAST_MS = 10_000;

/** Files a submission may carry besides the languages' own sources. */
const OTHER_UPLOADS = [
  'h',
  'hpp',
  'txt',
  'json',
  'xml',
  'md',
  'sh',
  'yml',
  'yaml',
];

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
  rs: 'rust',
  go: 'go',
  kt: 'kotlin',
  pas: 'pascal',
  pp: 'pascal',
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
  customRun,
  onCustomRunChange,
  codeMaxBytes = Infinity,
  latestResult,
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
  const [confirm, confirmDialog] = useConfirmDialog();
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
  const isRunGated = (gating?.isRunBlocked ?? false) || runInFlight(latestRun);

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
  // The names of the source files the contestant agreed to send together.
  const agreedSources = useRef<string | null>(null);
  const undoToast = useRef<string | number | undefined>(undefined);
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

  // An undo has no editor to put the file back into once this one is gone.
  useEffect(() => () => void toast.dismiss(undoToast.current), []);

  const offerUndo = useCallback(
    (message: string, language: Language, ...file: PutBack) => {
      undoToast.current = toast.info(message, {
        duration: UNDO_TOAST_MS,
        action: {
          label: t('editor.undo'),
          onClick: () =>
            setDraft((prev) =>
              prev.language.id === language.id
                ? putBackFile(prev, ...file)
                : prev,
            ),
        },
      });
    },
    [t],
  );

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
      if (isFormatLocked || files.length <= 1) return;
      const index = files.findIndex((file) => file.filename === filename);
      const closed = files[index];
      if (closed?.content.trim()) {
        offerUndo(
          t('editor.fileClosed', { file: filename }),
          selectedLanguage,
          closed,
          index,
        );
      }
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
    [files, isFormatLocked, offerUndo, selectedLanguage, submissionFormat, t],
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

      if (read.reencoded.length > 0) {
        toast.warning(
          t('editor.uploadReencoded', {
            files: formatList(read.reencoded, locale),
          }),
        );
      }

      // The first uploaded file with a known extension picks the language,
      // the one being written when several share the extension.
      const language =
        read.files
          .map((file) => file.filename.split('.').pop()?.toLowerCase() ?? '')
          .map((ext) =>
            [selectedLanguage, ...availableLanguages].find((lang) =>
              lang.extensions.includes(ext),
            ),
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
      if (preview.replaced) {
        const { file, index, by } = preview.replaced;
        offerUndo(
          t('editor.uploadReplaced', { by, file: file.filename }),
          language,
          file,
          index,
          by,
        );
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
      offerUndo,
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

  const refusalText = (refusal: PayloadRefusal): string => {
    switch (refusal.kind) {
      case 'emptyFile':
        return t(
          isFormatLocked ? 'editor.requiredFileEmpty' : 'editor.fileEmpty',
          { file: refusal.filename },
        );
      case 'codeTooLong':
        return t('editor.codeTooLong', {
          max: formatKibibytes(refusal.maxBytes / 1024),
        });
      case 'caseTooLong':
        return t('editor.caseTooLong', {
          index: refusal.index + 1,
          max: formatKibibytes(refusal.maxBytes / 1024),
        });
    }
  };

  // Sends the files once they are what the server takes and what the
  // contestant means: with several sources open, which one runs is the
  // language's rule, not the tab on screen, so each set of names is agreed to
  // once.
  const sendChecked = (
    refusal: PayloadRefusal | null,
    confirmLabel: string,
    send: () => void,
  ) => {
    if (refusal) {
      toast.error(refusalText(refusal));
      return;
    }
    const names = sourceFiles({ language: selectedLanguage, files }).map(
      (file) => file.filename,
    );
    const agreed = names.join('\n');
    if (
      isFormatLocked ||
      names.length <= 1 ||
      agreedSources.current === agreed
    ) {
      send();
      return;
    }
    confirm({
      title: t('editor.severalSources.title', { count: names.length }),
      description: t('editor.severalSources.description', {
        files: formatList(names, locale),
      }),
      confirmLabel,
      onConfirm: () => {
        agreedSources.current = agreed;
        send();
      },
    });
  };

  const handleSubmit = () => {
    sendChecked(checkCode(files, codeMaxBytes), t('editor.submit'), () => {
      onSubmit?.(files, selectedLanguage.id);
      if (storageKey) {
        rememberLastLanguage(localStorage, storageKey, selectedLanguage.id);
      }
    });
  };

  const handleRun = () => {
    if (!onRun || isRunGated) return;
    if (!customRun.open) {
      onCustomRunChange((run) => ({ ...run, open: true }));
      return;
    }
    const tcs = customRun.cases.map((tc) => ({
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
    sendChecked(
      checkCode(files, codeMaxBytes) ??
        checkCases(tcs, API_LIMITS.customTestCaseMaxBytes),
      t('editor.run'),
      () => {
        onCustomRunChange((run) => ({ ...run, sent: customRun.cases }));
        onRun(files, selectedLanguage.id, tcs);
      },
    );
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
        accept={[
          ...availableLanguages.flatMap((lang) => lang.extensions),
          ...OTHER_UPLOADS,
        ]
          .map((ext) => `.${ext}`)
          .join(',')}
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
        <ClosableTab
          key={file.filename}
          label={file.filename}
          active={file.filename === activeFile.filename}
          onSelect={() => selectFile(file.filename)}
          onClose={
            files.length > 1 && !isFormatLocked
              ? () => closeFile(file.filename)
              : undefined
          }
          closeLabel={t('editor.closeFile', { file: file.filename })}
        />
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

  const actionButtons = (
    <div className="flex flex-col items-end gap-1.5">
      <div className="flex items-center gap-2">
        {latestResult}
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
        <CustomRunPanel
          run={customRun}
          onChange={onCustomRunChange}
          latest={latestRun}
        />
        {actionButtons}
      </div>
      {confirmDialog}
    </div>
  );
}
