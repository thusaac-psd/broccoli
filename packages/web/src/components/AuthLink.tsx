import {
  toRequestError,
  useApiFetch,
  useErrorMessage,
} from '@broccoli/web-sdk/api';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import { saveBlob } from '@broccoli/web-sdk/utils';
import { type ReactNode, useCallback } from 'react';
import { toast } from 'sonner';

import { dispositionFilename } from '@/lib/content-disposition';

/**
 * Link component that detects API URLs (starting with /api/) and handles
 * clicks by fetching with authentication headers, then triggering a browser
 * download from the blob. Non-API URLs render as normal <a> tags.
 */
export function AuthLink({
  href,
  children,
  className,
}: {
  href?: string;
  children?: ReactNode;
  className?: string;
}) {
  const apiFetch = useApiFetch();
  const errorMessage = useErrorMessage();
  const { t } = useTranslation();
  const needsAuth = href?.startsWith('/api/') ?? false;

  const handleClick = useCallback(
    async (e: React.MouseEvent<HTMLAnchorElement>) => {
      if (!needsAuth || !href) return;
      e.preventDefault();

      try {
        const res = await apiFetch(href);
        if (!res.ok) throw await toRequestError(res);
        const blob = await res.blob();
        saveBlob(
          blob,
          dispositionFilename(res.headers.get('content-disposition')) ??
            (href.split('/').at(-1) || 'download'),
        );
      } catch (error) {
        // The URL opened on its own carries no token, so there is nothing to
        // fall back to.
        toast.error(
          errorMessage(error, t('contests.attachments.downloadError')),
        );
      }
    },
    [href, needsAuth, apiFetch, errorMessage, t],
  );

  if (!needsAuth) {
    return (
      <a
        href={href}
        className={className}
        target="_blank"
        rel="noopener noreferrer"
      >
        {children}
      </a>
    );
  }

  return (
    <a href={href} className={className} onClick={handleClick}>
      {children}
    </a>
  );
}
