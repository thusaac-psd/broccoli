import { Navigate, useParams } from 'react-router';

import { SubmissionDetailView } from '@/features/submission/components/SubmissionDetailView';
import { pageTitle, type RouteHandle } from '@/lib/route-title';

export const handle: RouteHandle = pageTitle('result.title');

export default function StandaloneSubmissionDetail() {
  const { submissionId } = useParams();
  const sid = Number(submissionId);

  if (isNaN(sid)) {
    return <Navigate to="/" replace />;
  }

  return <SubmissionDetailView submissionId={sid} />;
}
