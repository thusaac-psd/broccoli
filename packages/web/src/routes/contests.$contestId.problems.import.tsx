import { useParams } from 'react-router';

import { ProblemImportView } from '@/features/problem-import/ProblemImportView';
import { contestPageTitle, type RouteHandle } from '@/lib/route-title';

export const handle: RouteHandle = contestPageTitle('packageImport.title');

export default function ContestProblemImportPage() {
  const { contestId } = useParams();
  return <ProblemImportView contestId={Number(contestId)} />;
}
