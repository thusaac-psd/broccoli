import { useApiClient, useErrorMessage } from '@broccoli/web-sdk/api';
import { useScoreboardExporter } from '@broccoli/web-sdk/contest';
import { isAlreadyDone, useIdempotentRequest } from '@broccoli/web-sdk/hooks';
import { useFormat, useTranslation } from '@broccoli/web-sdk/i18n';
import { useAnnounceChange } from '@broccoli/web-sdk/live';
import { Slot } from '@broccoli/web-sdk/slot';
import {
  Button,
  QueryView,
  Skeleton,
  Tabs,
  TabsContent,
  TabsList,
  TabsTrigger,
} from '@broccoli/web-sdk/ui';
import { saveBlob } from '@broccoli/web-sdk/utils';
import { Download, Info } from 'lucide-react';
import { useState } from 'react';
import { Link, useParams } from 'react-router';
import { toast } from 'sonner';

import { PageLayout } from '@/components/PageLayout';
import { Unauthorized } from '@/components/Unauthorized';
import {
  ReportCounters,
  TimelineChart,
  VerdictBreakdown,
} from '@/features/contest-report/components/ReportView';
import {
  type BundleText,
  reportBundle,
} from '@/features/contest-report/export';
import {
  useCanArchive,
  useCanReadReport,
  useContestReport,
} from '@/features/contest-report/hooks';
import {
  type ContestReport,
  reportTotals,
} from '@/features/contest-report/report-model';
import { useOutcomeLabel } from '@/features/contest-report/use-outcome-label';
import { toastUnsettled } from '@/lib/idempotency-feedback';
import { contestPageTitle, type RouteHandle } from '@/lib/route-title';

export const handle: RouteHandle = contestPageTitle('contestReport.title');

/** What the last export did with the archive. */
type ArchiveState = 'queued' | 'failed' | null;

export default function ContestReportPage() {
  const { t } = useTranslation();
  const format = useFormat();
  const contestId = Number(useParams().contestId);
  const allowed = useCanReadReport();
  const canArchive = useCanArchive();
  const query = useContestReport(contestId, allowed);
  const exporter = useScoreboardExporter();
  const outcomeLabel = useOutcomeLabel();
  const apiClient = useApiClient();
  const announceChange = useAnnounceChange();
  const sendIdempotent = useIdempotentRequest();
  const errorMessage = useErrorMessage();
  const [exporting, setExporting] = useState(false);
  const [archive, setArchive] = useState<ArchiveState>(null);

  if (!allowed) return <Unauthorized />;

  function bundleText(report: ContestReport): BundleText {
    const totals = reportTotals(report);
    return {
      breakdown: {
        label: t('contestReport.export.label'),
        problem: t('contestReport.breakdown.problem'),
        submissions: t('contestReport.breakdown.submissions'),
        tried: t('contestReport.export.tried'),
        solved: t('contestReport.export.solved'),
        firstSolve: t('contestReport.export.firstSolve'),
        total: t('contestReport.breakdown.total'),
        outcome: outcomeLabel,
      },
      timeline: {
        minute: t('contestReport.export.minute'),
        submissions: t('contestReport.breakdown.submissions'),
        accepted: t('contestReport.timeline.accepted'),
        rejected: t('contestReport.timeline.rejected'),
        pending: t('contestReport.pending'),
      },
      chart: {
        title: t('contestReport.timeline.chartTitle'),
        accepted: t('contestReport.timeline.accepted'),
        rejected: t('contestReport.timeline.rejected'),
        pending: t('contestReport.pending'),
        axis: t('contestReport.timeline.axis'),
      },
      summary: {
        columns: [
          t('contestReport.export.field'),
          t('contestReport.export.value'),
        ],
        rows: [
          [t('contestReport.export.contest'), report.title],
          [t('contestReport.export.start'), format.dateTime(report.start_time)],
          [t('contestReport.export.end'), format.dateTime(report.end_time)],
          [
            t('contestReport.export.generated'),
            format.dateTime(report.generated_at),
          ],
          [t('contestReport.participants'), report.participants],
          [t('contestReport.disqualified'), report.disqualified],
          [t('contestReport.submitters'), report.submitters],
          [t('contestReport.submissions'), totals.submissions],
          [t('contestReport.accepted'), totals.accepted],
          [t('contestReport.pending'), totals.pending],
          [
            t('contestReport.problemsSolved'),
            t('contestReport.ofTotal', {
              count: totals.solvedProblems,
              total: report.problems.length,
            }),
          ],
        ],
      },
    };
  }

  async function startArchive() {
    const body = { contest_ids: [contestId] };
    const { error } = await sendIdempotent(body, (key) =>
      apiClient.POST('/archives', {
        headers: { 'Idempotency-Key': key },
        body,
      }),
    );
    const refetch = () => announceChange('archives');
    if (toastUnsettled(error, t, { refetch })) return;
    if (error && !isAlreadyDone(error)) {
      setArchive('failed');
      toast.error(errorMessage(error, t('archives.createError')));
      return;
    }
    setArchive('queued');
    void refetch();
  }

  async function exportAll(report: ContestReport) {
    setExporting(true);
    setArchive(null);
    try {
      // The board is paged on the server: the export fetches the whole of it.
      const ranking = exporter ? await exporter.table() : null;
      saveBlob(
        await reportBundle(report, bundleText(report), ranking),
        `contest-${contestId}-report.zip`,
      );
      if (ranking) toast.success(t('contestReport.export.done'));
      else toast.warning(t('contestReport.export.doneNoRanking'));
    } catch (error) {
      toast.error(errorMessage(error, t('contestReport.export.failed')));
      setExporting(false);
      return;
    }
    // The archive holds everyone's code, which no report carries: it is
    // started with every export, so a contest torn down after its report
    // keeps both.
    if (canArchive) await startArchive();
    setExporting(false);
  }

  const report = query.data;
  return (
    <PageLayout
      pageId="contest-report"
      title={t('contestReport.title')}
      actions={
        report ? (
          <Button
            size="sm"
            disabled={exporting}
            onClick={() => void exportAll(report)}
          >
            <Download className="mr-2 h-4 w-4" />
            {canArchive
              ? t('contestReport.exportAndArchive')
              : t('contestReport.export')}
          </Button>
        ) : undefined
      }
      contentClassName="flex flex-col gap-4"
    >
      {archive === 'queued' && (
        <p className="flex flex-wrap items-center gap-x-2 rounded-md border bg-muted/40 px-3 py-2 text-sm">
          {t('contestReport.archive.queued')}
          <Link
            to="/admin/archives"
            className="font-medium underline underline-offset-4"
          >
            {t('contestReport.archive.follow')}
          </Link>
        </p>
      )}
      <QueryView
        query={query}
        loading={<Skeleton className="h-96 w-full" />}
        notFound={t('contests.notFound')}
        failure={t('contestReport.loadFailed')}
      >
        {(report) => <ReportBody report={report} />}
      </QueryView>
    </PageLayout>
  );
}

function ReportBody({ report }: { report: ContestReport }) {
  const { t } = useTranslation();
  const format = useFormat();
  const pending = reportTotals(report).pending;
  const live = report.phase !== 'ended' && report.phase !== 'deactivated';
  return (
    <>
      {(live || pending > 0) && (
        <p className="flex items-center gap-2 text-sm text-muted-foreground">
          <Info className="h-4 w-4 shrink-0" aria-hidden />
          {live
            ? t('contestReport.notOver')
            : t('contestReport.stillJudging', { count: pending })}
        </p>
      )}
      <ReportCounters report={report} />
      {report.disqualified > 0 && (
        <p className="text-xs text-muted-foreground">
          {t('contestReport.disqualifiedLeftOut', {
            count: report.disqualified,
          })}
        </p>
      )}
      <Tabs defaultValue="summary">
        <TabsList>
          <TabsTrigger value="summary">
            {t('contestReport.tab.summary')}
          </TabsTrigger>
          <TabsTrigger value="ranking">
            {t('contestReport.tab.ranking')}
          </TabsTrigger>
        </TabsList>
        <TabsContent value="summary" className="flex flex-col gap-4">
          <TimelineChart report={report} />
          <VerdictBreakdown report={report} />
          <p className="text-xs text-muted-foreground">
            {t('contestReport.generatedAt', {
              time: format.dateTime(report.generated_at),
            })}
          </p>
        </TabsContent>
        {/* The board stays mounted while hidden: it is what the export
            reads the final ranking from, whatever the contest's type. */}
        <TabsContent
          value="ranking"
          forceMount
          className="data-[state=inactive]:hidden"
        >
          <Slot name="ranking.content" as="div" className="w-full">
            <div className="rounded-lg border border-dashed p-8 text-center text-sm text-muted-foreground">
              {t('ranking.unavailable')}
            </div>
          </Slot>
        </TabsContent>
      </Tabs>
    </>
  );
}
