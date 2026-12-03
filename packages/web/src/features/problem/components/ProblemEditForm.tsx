import {
  type ApiClient,
  useApiClient,
  useErrorMessage,
} from '@broccoli/web-sdk/api';
import { useAsyncSubmit } from '@broccoli/web-sdk/hooks';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import {
  Button,
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@broccoli/web-sdk/ui';
import { useQuery, useQueryClient } from '@tanstack/react-query';
import { type ReactNode, useEffect, useState } from 'react';
import { useBlocker } from 'react-router';
import { toast } from 'sonner';

import { RecordLoader } from '@/components/RecordLoader';
import { AdditionalFilesSection } from '@/features/admin/components/AdditionalFilesSection';
import { AttachmentsSection } from '@/features/admin/components/AttachmentsSection';
import { CheckerSourceSection } from '@/features/admin/components/CheckerSourceSection';
import { EffectiveSettingsPanel } from '@/features/admin/components/EffectiveSettingsPanel';
import { ProblemForm } from '@/features/admin/components/ProblemForm';
import { ProblemReadinessPanel } from '@/features/admin/components/ReadinessPanel';
import { TestCaseList } from '@/features/admin/components/TestCaseList';
import { invalidateReadiness } from '@/features/admin/hooks/use-readiness';
import {
  type ProblemFormData,
  problemFormProblem,
  problemFormValues,
  problemRequestBody,
} from '@/features/admin/problem-form-values';
import {
  type Attachment,
  attachmentsQueryKey,
  fetchAttachments,
} from '@/features/problem/api/attachments';
import {
  type EditorSection as EditorSectionId,
  editorSectionElementId,
} from '@/features/problem/editor-sections';
import { useEditorSectionTitles } from '@/features/problem/hooks/use-editor-section-titles';
import { changedFields } from '@/lib/changed-fields';

/** Offered to the content editor until the attachments load. */
const NO_ATTACHMENTS: Attachment[] = [];

async function fetchProblem(apiClient: ApiClient, id: number) {
  const { data, error } = await apiClient.GET('/problems/{id}', {
    params: { path: { id } },
  });
  if (error) throw error;
  return data;
}

/**
 * Everything a problem needs before it can be judged, on one page: what it
 * still lacks, then its statement, attachments, test data, judging files and
 * plugin settings, in the order a setter fills them in.
 */
export function ProblemEditForm({
  problemId,
  onFix,
  onReady,
}: {
  problemId: number;
  /** Bring a section into view, for a readiness issue fixed there. */
  onFix: (section: EditorSectionId) => void;
  /** The sections have rendered. */
  onReady: () => void;
}) {
  const apiClient = useApiClient();
  return (
    <RecordLoader
      key={problemId}
      queryKey={['problem-edit', problemId]}
      queryFn={() => fetchProblem(apiClient, problemId)}
    >
      {(problem) => (
        <ProblemEditor
          problemId={problemId}
          title={problem.title}
          initial={problemFormValues(problem)}
          onFix={onFix}
          onReady={onReady}
        />
      )}
    </RecordLoader>
  );
}

function ProblemEditor({
  problemId,
  title,
  initial,
  onFix,
  onReady,
}: {
  problemId: number;
  title: string;
  initial: ProblemFormData;
  onFix: (section: EditorSectionId) => void;
  onReady: () => void;
}) {
  const { t } = useTranslation();
  const sectionTitle = useEditorSectionTitles();
  useEffect(onReady, [onReady]);
  return (
    <div className="space-y-10">
      <ProblemReadinessPanel problemId={problemId} onFix={onFix} />

      <EditorSection id="statement" title={sectionTitle.statement}>
        <StatementForm problemId={problemId} initial={initial} />
      </EditorSection>

      <EditorSection id="attachments" title={sectionTitle.attachments}>
        <AttachmentsSection problemId={problemId} />
      </EditorSection>

      <EditorSection id="tests" title={sectionTitle.tests}>
        <TestCaseList problemId={problemId} />
      </EditorSection>

      <EditorSection
        id="judging"
        title={sectionTitle.judging}
        description={t('admin.editor.judgingDescription')}
      >
        <div className="space-y-6">
          <div className="space-y-3">
            <h3 className="font-medium">{t('admin.checkerSource.title')}</h3>
            <CheckerSourceSection problemId={problemId} />
          </div>
          <div className="space-y-3">
            <h3 className="font-medium">{t('admin.additionalFiles.title')}</h3>
            <AdditionalFilesSection problemId={problemId} />
          </div>
        </div>
      </EditorSection>

      <EditorSection id="settings" title={sectionTitle.settings}>
        <EffectiveSettingsPanel
          scope={{ scope: 'problem', problemId }}
          resourceLabel={title}
        />
      </EditorSection>
    </div>
  );
}

function EditorSection({
  id,
  title,
  description,
  children,
}: {
  id: EditorSectionId;
  title: string;
  description?: string;
  children: ReactNode;
}) {
  const elementId = editorSectionElementId(id);
  const headingId = `${elementId}-heading`;
  return (
    <section
      id={elementId}
      aria-labelledby={headingId}
      className="scroll-mt-16 space-y-4 border-t pt-8 first-of-type:border-t-0 first-of-type:pt-0"
    >
      <div className="space-y-1">
        <h2 id={headingId} className="text-lg font-semibold">
          {title}
        </h2>
        {description && (
          <p className="text-sm text-muted-foreground">{description}</p>
        )}
      </div>
      {children}
    </section>
  );
}

/**
 * The problem's own fields. A save stays on the page and becomes what the
 * next save is compared against, so each save sends only what changed since.
 */
function StatementForm({
  problemId,
  initial,
}: {
  problemId: number;
  initial: ProblemFormData;
}) {
  const { t } = useTranslation();
  const errorMessage = useErrorMessage();
  const apiClient = useApiClient();
  const queryClient = useQueryClient();
  const saving = useAsyncSubmit();

  const [saved, setSaved] = useState(initial);
  const [formData, setFormData] = useState(initial);
  // Offered to the content editor for embedding only.
  const attachmentsQuery = useQuery({
    queryKey: attachmentsQueryKey(problemId),
    queryFn: () => fetchAttachments(apiClient, problemId),
  });
  const attachments = attachmentsQuery.isSuccess
    ? attachmentsQuery.data
    : NO_ATTACHMENTS;

  async function save() {
    const sent = formData;
    const { error } = await apiClient.PATCH('/problems/{id}', {
      params: { path: { id: problemId } },
      body: changedFields(problemRequestBody(saved), problemRequestBody(sent)),
    });
    if (error) {
      toast.error(errorMessage(error, t('admin.editError')));
      throw error;
    }
    setSaved(sent);
    toast.success(t('toast.problem.updated'));
    queryClient.invalidateQueries({ queryKey: ['problem', problemId] });
    queryClient.invalidateQueries({ queryKey: ['admin-problems'] });
    invalidateReadiness(queryClient);
  }

  // Leaving with edits not saved asks first; the page and the tab are
  // left, never just a section.
  const dirty =
    JSON.stringify(problemRequestBody(saved)) !==
    JSON.stringify(problemRequestBody(formData));
  const blocker = useBlocker(
    ({ currentLocation, nextLocation }) =>
      dirty &&
      !saving.submitting &&
      (currentLocation.pathname !== nextLocation.pathname ||
        currentLocation.search !== nextLocation.search),
  );
  useEffect(() => {
    if (!dirty) return;
    const warn = (event: BeforeUnloadEvent) => event.preventDefault();
    window.addEventListener('beforeunload', warn);
    return () => window.removeEventListener('beforeunload', warn);
  }, [dirty]);

  function handleSubmit(e: React.FormEvent) {
    e.preventDefault();
    const problem = problemFormProblem(formData);
    if (problem) {
      toast.error(t(problem));
      return;
    }
    void saving.submit(save);
  }

  return (
    <form onSubmit={handleSubmit} className="space-y-6">
      <ProblemForm
        data={formData}
        onChange={setFormData}
        problemId={problemId}
        attachments={attachments}
      />
      <Button
        type="submit"
        disabled={saving.submitting}
        className="w-full sm:w-auto"
      >
        {saving.submitting ? t('admin.saving') : t('admin.save')}
      </Button>
      <Dialog
        open={blocker.state === 'blocked'}
        onOpenChange={(open) => {
          if (!open && blocker.state === 'blocked') blocker.reset();
        }}
      >
        <DialogContent className="max-w-md">
          <DialogHeader>
            <DialogTitle>{t('admin.editor.unsaved.title')}</DialogTitle>
            <DialogDescription>
              {t('admin.editor.unsaved.description')}
            </DialogDescription>
          </DialogHeader>
          <DialogFooter>
            <Button variant="outline" onClick={() => blocker.reset?.()}>
              {t('admin.editor.unsaved.stay')}
            </Button>
            <Button variant="destructive" onClick={() => blocker.proceed?.()}>
              {t('admin.editor.unsaved.leave')}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </form>
  );
}
