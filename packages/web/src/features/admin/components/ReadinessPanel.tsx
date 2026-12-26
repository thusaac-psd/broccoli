import type { ApiSchemas } from '@broccoli/web-sdk/api';
import { useAuth } from '@broccoli/web-sdk/auth';
import { useQueryState } from '@broccoli/web-sdk/hooks';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { PROBLEM_EDIT } from '@broccoli/web-sdk/permissions';
import { QueryErrorState, ShowMoreList } from '@broccoli/web-sdk/ui';
import { AlertTriangle, ArrowRight, CheckCircle2, Loader2 } from 'lucide-react';
import type { ReactNode } from 'react';
import { Link } from 'react-router';

import {
  ConfigIssueList,
  SHOW_MORE,
} from '@/features/admin/components/ConfigIssueList';
import {
  useContestReadiness,
  useProblemReadiness,
} from '@/features/admin/hooks/use-readiness';
import {
  type ReadinessIssue,
  readinessIssueText,
} from '@/features/admin/readiness-text';
import {
  type EditorSection,
  editorSectionOf,
  problemEditorPath,
} from '@/features/problem/editor-sections';
import { useEditorSectionTitles } from '@/features/problem/hooks/use-editor-section-titles';

type ProblemReadiness = ApiSchemas['ProblemReadiness'];

function ReadyNotice({ text }: { text: string }) {
  return (
    <p
      role="status"
      className="mb-4 flex items-center gap-2 rounded-lg border border-emerald-500/30 bg-emerald-500/10 px-4 py-3 text-sm font-medium text-emerald-800 dark:text-emerald-300"
    >
      <CheckCircle2 className="h-4 w-4 shrink-0" />
      {text}
    </p>
  );
}

function NotReady({ title, children }: { title: string; children: ReactNode }) {
  return (
    <div
      role="alert"
      className="mb-4 rounded-lg border border-amber-500/30 bg-amber-500/10 px-4 py-3 text-sm text-amber-800 dark:text-amber-300"
    >
      <p className="flex items-center gap-2 font-medium">
        <AlertTriangle className="h-4 w-4 shrink-0" />
        {title}
      </p>
      <div className="mt-2 space-y-2">{children}</div>
    </div>
  );
}

/** Where an issue is fixed, as a link that brings it into view. */
interface FixLink {
  section: (issue: ReadinessIssue) => EditorSection | null;
  onFix: (section: EditorSection) => void;
}

function FixButton({
  section,
  onFix,
}: {
  section: EditorSection;
  onFix: (section: EditorSection) => void;
}) {
  const { t } = useTranslation();
  const titles = useEditorSectionTitles();
  return (
    <a
      href={`#${section}`}
      onClick={(event) => {
        event.preventDefault();
        onFix(section);
      }}
      className="ml-2 inline-flex items-center gap-0.5 font-medium underline underline-offset-2 hover:no-underline"
    >
      {t('admin.readiness.fixIn', { section: titles[section] })}
      <ArrowRight className="h-3 w-3" />
    </a>
  );
}

function IssueList({
  issues,
  fix,
}: {
  issues: readonly ReadinessIssue[];
  fix?: FixLink;
}) {
  const i18n = useTranslation();
  if (issues.length === 0) return null;
  return (
    <ShowMoreList items={issues} buttonClassName={SHOW_MORE}>
      {(shown) => (
        <ul className="list-disc space-y-1 pl-5">
          {shown.map((issue) => {
            const section = fix?.section(issue);
            return (
              <li key={JSON.stringify(issue)}>
                {readinessIssueText(issue, i18n)}
                {fix && section && (
                  <FixButton section={section} onFix={fix.onFix} />
                )}
              </li>
            );
          })}
        </ul>
      )}
    </ShowMoreList>
  );
}

function ProblemFindings({
  readiness,
  of,
  fix,
}: {
  readiness: ProblemReadiness;
  of: 'problem' | 'contest';
  fix?: FixLink;
}) {
  return (
    <>
      <IssueList issues={readiness.issues} fix={fix} />
      {readiness.config_issues.length > 0 && (
        <div>
          <ConfigIssueList issues={readiness.config_issues} of={of} />
          {fix && <FixButton section="settings" onFix={fix.onFix} />}
        </div>
      )}
    </>
  );
}

function Checking() {
  const { t } = useTranslation();
  return (
    <p className="mb-4 flex items-center gap-2 text-sm text-muted-foreground">
      <Loader2 className="h-4 w-4 animate-spin" />
      {t('admin.readiness.checking')}
    </p>
  );
}

/**
 * Whether the problem can be judged as set up, and if not, everything it
 * still lacks: test cases, a plugin for each of its types, a checker source
 * its checker compiles, and settings its plugins find wrong.
 */
export function ProblemReadinessPanel({
  problemId,
  enabled = true,
  onFix,
}: {
  problemId: number;
  enabled?: boolean;
  /** Bring the editor section that fixes an issue into view. */
  onFix?: (section: EditorSection) => void;
}) {
  const { t } = useTranslation();
  const query = useProblemReadiness(problemId, { enabled });
  const state = useQueryState(query);
  if (state.status === 'error') {
    return (
      <QueryErrorState state={state} failure={t('admin.readiness.failed')} />
    );
  }
  const readiness = query.data;
  if (!readiness) return <Checking />;
  if (readiness.ready) {
    return <ReadyNotice text={t('admin.readiness.problemReady')} />;
  }
  return (
    <NotReady title={t('admin.readiness.problemNotReady')}>
      <ProblemFindings
        readiness={readiness}
        of="problem"
        fix={onFix && { section: editorSectionOf, onFix }}
      />
    </NotReady>
  );
}

/**
 * A problem's name as a link to where its settings are fixed, for someone
 * who may edit it; its plain name otherwise.
 */
function ProblemEditorLink({
  problemId,
  contestId,
  children,
}: {
  problemId: number;
  contestId: number;
  children: ReactNode;
}) {
  const { user } = useAuth();
  if (!user?.permissions.includes(PROBLEM_EDIT)) return children;
  return (
    <Link
      to={problemEditorPath(problemId, { contestId })}
      className="underline underline-offset-2 hover:no-underline"
    >
      {children}
    </Link>
  );
}

/**
 * Whether the contest can run as set up, and if not, what it and each of its
 * problems still lack, problem by problem in contest order.
 */
export function ContestReadinessPanel({
  contestId,
  enabled = true,
}: {
  contestId: number;
  enabled?: boolean;
}) {
  const { t } = useTranslation();
  const query = useContestReadiness(contestId, { enabled });
  const state = useQueryState(query);
  if (state.status === 'error') {
    return (
      <QueryErrorState state={state} failure={t('admin.readiness.failed')} />
    );
  }
  const readiness = query.data;
  if (!readiness) return <Checking />;
  if (readiness.ready) {
    return <ReadyNotice text={t('admin.readiness.contestReady')} />;
  }
  const lacking = readiness.problems.filter((problem) => !problem.ready);
  return (
    <NotReady title={t('admin.readiness.contestNotReady')}>
      <IssueList issues={readiness.issues} />
      {readiness.config_issues.length > 0 && (
        <ConfigIssueList issues={readiness.config_issues} of="contest" />
      )}
      <ShowMoreList
        items={lacking}
        step={10}
        resetKey={contestId}
        buttonClassName={SHOW_MORE}
      >
        {(shown) =>
          shown.map((problem) => (
            <div key={problem.problem_id}>
              <p className="font-medium">
                <ProblemEditorLink
                  problemId={problem.problem_id}
                  contestId={contestId}
                >
                  {t('admin.readiness.problemHeading', {
                    label: problem.label ?? String(problem.problem_id),
                    title: problem.title,
                  })}
                </ProblemEditorLink>
              </p>
              <ProblemFindings readiness={problem} of="contest" />
            </div>
          ))
        }
      </ShowMoreList>
    </NotReady>
  );
}
