import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Bot } from 'lucide-react';
import { Link } from 'react-router';

import { similarityPath } from '../lib/links';
import type { AiFlagKind } from '../types';

/**
 * What the AI signals list flags a submission for, as one link to the
 * contestant's rows there.
 */
export function AiFlagsChip({
  contestId,
  userId,
  problemId,
  kinds,
}: {
  contestId: number;
  userId: number;
  problemId: number;
  kinds: AiFlagKind[];
}) {
  const { t } = useTranslation();
  if (kinds.length === 0) return null;
  return (
    <Link
      to={similarityPath(contestId, { tab: 'habits', userId, problemId })}
      className="inline-flex items-center gap-1 whitespace-nowrap rounded-md border border-amber-500/30 bg-amber-500/10 px-1.5 py-0.5 text-xs text-amber-900 hover:bg-amber-500/20 dark:text-amber-200"
    >
      <Bot className="size-3 shrink-0" aria-hidden />
      {kinds.map((kind) => t(`dolos.flag.${kind}`)).join(' · ')}
    </Link>
  );
}
