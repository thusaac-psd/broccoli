import {
  errorKind,
  retryCanFix,
  toRequestError,
  useApiFetch,
} from '@broccoli/web-sdk/api';
import { nextPollDelay } from '@broccoli/web-sdk/hooks';
import { pollSleep } from '@broccoli/web-sdk/utils';
import { useEffect, useState } from 'react';

/** The first retry of a figure that did not load waits about this long. */
const RETRY_BASE_MS = 1_000;

/**
 * Image component that detects API URLs (starting with /api/) and fetches
 * them with authentication headers, rendering via blob URL. Non-API URLs
 * render as normal <img> tags. One that did not load is asked for again,
 * backing off, unless the server refused it. A new `revision` asks again
 * too, keeping the image on screen until the answer.
 */
export function AuthImage({
  src,
  revision,
  alt,
  className,
}: {
  src?: string;
  revision?: string;
  alt?: string;
  className?: string;
}) {
  const apiFetch = useApiFetch();
  const [shown, setShown] = useState<{ src: string; url: string } | null>(null);
  const [failedSrc, setFailedSrc] = useState<string | null>(null);

  const needsAuth = src?.startsWith('/api/') ?? false;

  useEffect(() => {
    if (!needsAuth || !src) return;
    const controller = new AbortController();
    const { signal } = controller;

    void (async () => {
      for (let failures = 1; !signal.aborted; failures += 1) {
        try {
          const res = await apiFetch(src, { signal });
          if (!res.ok) throw await toRequestError(res);
          const blob = await res.blob();
          if (signal.aborted) return;
          setShown({ src, url: URL.createObjectURL(blob) });
          setFailedSrc(null);
          return;
        } catch (error) {
          if (signal.aborted) return;
          setFailedSrc(src);
          if (!retryCanFix(errorKind(error))) return;
          await pollSleep(
            nextPollDelay(RETRY_BASE_MS, failures, { error }),
            signal,
          );
        }
      }
    })();

    return () => controller.abort();
  }, [src, revision, needsAuth, apiFetch]);

  // A blob URL lives as long as the image that shows it.
  useEffect(() => {
    if (!shown) return;
    return () => URL.revokeObjectURL(shown.url);
  }, [shown]);

  if (!needsAuth) {
    // External (non-/api/) image from author-controlled markdown. `no-referrer`
    // keeps the current problem/contest URL out of the outbound request, so an
    // embedded tracking pixel cannot learn which page a contestant is viewing.
    // The request still discloses the contestant's IP/User-Agent to the host,
    // which is inherent to loading any external image - blocking or proxying
    // external images entirely is a separate policy decision (it would restrict a
    // legitimate authoring feature).
    return (
      <img
        src={src}
        alt={alt}
        className={className}
        referrerPolicy="no-referrer"
      />
    );
  }

  if (!shown || shown.src !== src) {
    // Show broken image on failure so users can report it to admins
    return failedSrc === src ? <img alt={alt} className={className} /> : null;
  }

  return <img src={shown.url} alt={alt} className={className} />;
}
