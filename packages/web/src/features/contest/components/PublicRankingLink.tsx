import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Input, Label } from '@broccoli/web-sdk/ui';
import { ExternalLink } from 'lucide-react';
import { useId } from 'react';

import { publicRankingPath } from '@/features/contest/utils/public-ranking';

/**
 * The address of a contest's public ranking, to hand to people who have no
 * account: selected whole on focus, so it copies in one go, and opened in a
 * new tab to check what they will see.
 */
export function PublicRankingLink({ contestId }: { contestId: number }) {
  const { t } = useTranslation();
  const id = useId();
  const path = publicRankingPath(contestId);
  const url = new URL(path, window.location.origin).toString();
  return (
    <div className="space-y-1.5">
      <Label htmlFor={id} className="text-sm">
        {t('contest.publicRanking.link')}
      </Label>
      <div className="flex items-center gap-2">
        <Input
          id={id}
          readOnly
          value={url}
          onFocus={(e) => e.currentTarget.select()}
          className="font-mono text-xs"
        />
        <a
          href={path}
          target="_blank"
          rel="noreferrer"
          className="inline-flex shrink-0 items-center gap-1 text-sm font-medium text-primary hover:underline"
        >
          <ExternalLink className="h-3.5 w-3.5" aria-hidden />
          {t('contest.publicRanking.open')}
        </a>
      </div>
    </div>
  );
}
