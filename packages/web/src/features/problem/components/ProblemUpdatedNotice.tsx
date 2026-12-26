import { useTranslation } from '@broccoli/web-sdk/i18n';
import { Button, Timestamp } from '@broccoli/web-sdk/ui';
import { useState } from 'react';

/**
 * Says that the problem changed while its page was open (`updatedAt`, its
 * `updated_at`), until the reader has seen it.
 */
export function ProblemUpdatedNotice({ updatedAt }: { updatedAt: string }) {
  const { t } = useTranslation();
  const [seen, setSeen] = useState(updatedAt);
  if (updatedAt === seen) return null;
  return (
    <div
      role="status"
      className="mx-4 mb-4 flex items-center justify-between gap-3 rounded-md border border-primary/30 bg-primary/5 px-3 py-2 text-sm md:mx-6"
    >
      <span>
        {t('problem.updated')} <Timestamp value={updatedAt} />
      </span>
      <Button variant="ghost" size="sm" onClick={() => setSeen(updatedAt)}>
        {t('common.close')}
      </Button>
    </div>
  );
}
