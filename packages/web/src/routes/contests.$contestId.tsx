import { Outlet, useParams } from 'react-router';

import { ContestFrame } from '@/features/contest/components/ContestFrame';
import { contestPageTitle, type RouteHandle } from '@/lib/route-title';

export const handle: RouteHandle = contestPageTitle();

export default function ContestLayout() {
  const { contestId } = useParams();
  const id = Number(contestId);

  if (!contestId || Number.isNaN(id)) {
    return <Outlet />;
  }

  return (
    <ContestFrame contestId={id}>
      <Outlet />
    </ContestFrame>
  );
}
