import { useAuth } from '@broccoli/web-sdk/auth';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { CONTEST_MANAGE } from '@broccoli/web-sdk/permissions';
import { Button, DropdownMenuItem } from '@broccoli/web-sdk/ui';
import { ScanSearch } from 'lucide-react';
import { Link } from 'react-router';

import { similarityPath } from './lib/links';

/** "Similarity check" in a contest's admin actions and its row menu. */
export function SimilarityAction({
  contestId,
  variant = 'panel',
}: {
  contestId?: number;
  variant?: 'panel' | 'menu';
}) {
  const { user } = useAuth();
  const { t } = useTranslation();
  if (!contestId || !user?.permissions.includes(CONTEST_MANAGE)) return null;
  const link = (
    <Link to={similarityPath(contestId)}>
      <ScanSearch className="h-3.5 w-3.5" />
      {t('dolos.action')}
    </Link>
  );
  return variant === 'menu' ? (
    <DropdownMenuItem asChild>{link}</DropdownMenuItem>
  ) : (
    <Button
      asChild
      variant="ghost"
      size="sm"
      className="h-8 w-full justify-start gap-2 text-xs"
    >
      {link}
    </Button>
  );
}
