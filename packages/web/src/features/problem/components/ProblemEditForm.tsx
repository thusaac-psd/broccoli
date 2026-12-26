import { type ApiClient, useApiClient } from '@broccoli/web-sdk/api';
import { useAsyncSubmit } from '@broccoli/web-sdk/hooks';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { useAnnounceChange } from '@broccoli/web-sdk/live';
import { Button } from '@broccoli/web-sdk/ui';
import { useQuery } from '@tanstack/react-query';
import { type ReactNode, useEffect, useState } from 'react';
import { toast } from 'sonner';

import { LeaveDialog } from '@/components/LeaveDialog';
import { RecordLoader } from '@/components/RecordLoader';
import { AdditionalFilesSection } from '@/features/admin/components/AdditionalFilesSection';
import { AttachmentsSection } from '@/features/admin/components/AttachmentsSection';
import { EffectiveSettingsPanel } from '@/features/admin/components/EffectiveSettingsPanel';
import { ProblemForm } from '@/features/admin/components/ProblemForm';
import { ProblemReadinessPanel } from '@/features/admin/components/ReadinessPanel';
import { TestCaseList } from '@/features/admin/components/TestCaseList';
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
import { useSavedJudgingToast } from '@/features/submission/hooks/use-saved-judging-toast';
import { useLeaveGuard } from '@/hooks/use-leave-guard';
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
 * still lacks, then its statement, attachments, test data, grader files and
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
    <div className="space-y-6">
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
        <AdditionalFilesSection problemId={problemId} />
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
      className="scroll-mt-16 space-y-3 border-t pt-6 first-of-type:border-t-0 first-of-type:pt-0"
    >
      <div className="space-y-1">
        <h2 id={headingId} className="text-base font-semibold">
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
  const apiClient = useApiClient();
  const announceChange = useAnnounceChange();
  const toastSaved = useSavedJudgingToast();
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
    if (error) throw error;
    setSaved(sent);
    const judgedByOther = (
      ['timeLimit', 'memoryLimit', 'problemType', 'checkerFormat'] as const
    ).some((field) => sent[field] !== saved[field]);
    if (judgedByOther) toastSaved(problemId, t('toast.problem.updated'));
    else toast.success(t('toast.problem.updated'));
    void announceChange('problems', { problem: problemId });
  }

  // Leaving with edits not saved asks first; the page and the tab are
  // left, never just a section.
  const dirty =
    JSON.stringify(problemRequestBody(saved)) !==
    JSON.stringify(problemRequestBody(formData));
  const blocker = useLeaveGuard(dirty, saving.submitting);

  function handleSubmit(e: React.FormEvent) {
    e.preventDefault();
    const problem = problemFormProblem(formData);
    if (problem) {
      toast.error(t(problem));
      return;
    }
    void saving.submit(save, t('admin.editError'));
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
      <LeaveDialog
        blocker={blocker}
        title={t('admin.editor.unsaved.title')}
        description={t('admin.editor.unsaved.description')}
        stay={t('admin.editor.unsaved.stay')}
        leave={t('admin.editor.unsaved.leave')}
      />
    </form>
  );
}
