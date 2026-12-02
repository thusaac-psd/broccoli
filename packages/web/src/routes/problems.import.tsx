import { ProblemImportView } from '@/features/problem-import/ProblemImportView';
import { pageTitle, type RouteHandle } from '@/lib/route-title';

export const handle: RouteHandle = pageTitle('packageImport.title');

export default function ProblemImportPage() {
  return <ProblemImportView />;
}
