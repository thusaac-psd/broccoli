import { Navigate, useParams } from 'react-router';

import { SubmissionCompareView } from '@/features/submission/components/SubmissionCompareView';
import { contestPageTitle, type RouteHandle } from '@/lib/route-title';

export const handle: RouteHandle = contestPageTitle('submissionCompare.title');

export default function ContestSubmissionCompare() {
  const { contestId } = useParams();
  const cid = Number(contestId);
  if (!Number.isSafeInteger(cid) || cid <= 0) {
    return <Navigate to="/" replace />;
  }
  return <SubmissionCompareView contestId={cid} />;
}
