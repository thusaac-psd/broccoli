import { SubmissionCompareView } from '@/features/submission/components/SubmissionCompareView';
import { pageTitle, type RouteHandle } from '@/lib/route-title';

export const handle: RouteHandle = pageTitle('submissionCompare.title');

export default function StandaloneSubmissionCompare() {
  return <SubmissionCompareView />;
}
