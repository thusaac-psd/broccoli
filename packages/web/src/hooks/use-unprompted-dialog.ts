import type { DialogContent } from '@broccoli/web-sdk/ui';
import { type ComponentProps, useRef } from 'react';

/** How long after it opens a key or click meant for the page is ignored. */
const SETTLE_MS = 1_000;

type UnpromptedProps = Pick<
  ComponentProps<typeof DialogContent>,
  | 'onOpenAutoFocus'
  | 'onCloseAutoFocus'
  | 'onEscapeKeyDown'
  | 'onInteractOutside'
>;

/**
 * The `DialogContent` props of a dialog that opens by itself, over someone
 * who may be typing. The panel takes the focus rather than a button, so the
 * next Enter or Space presses nothing; an Escape or a click beside it in the
 * first second is ignored, so it is not dismissed unread; and closing it
 * gives the focus back to where they were (the editor).
 */
export function useUnpromptedDialog(): UnpromptedProps {
  const openedAt = useRef(0);
  const before = useRef<HTMLElement | null>(null);
  const holdWhileSettling = (event: Event) => {
    if (performance.now() - openedAt.current < SETTLE_MS) {
      event.preventDefault();
    }
  };
  return {
    onOpenAutoFocus: (event) => {
      event.preventDefault();
      openedAt.current = performance.now();
      const active = document.activeElement;
      before.current = active instanceof HTMLElement ? active : null;
      (event.currentTarget as HTMLElement | null)?.focus();
    },
    onCloseAutoFocus: (event) => {
      event.preventDefault();
      before.current?.focus();
      before.current = null;
    },
    onEscapeKeyDown: holdWhileSettling,
    onInteractOutside: holdWhileSettling,
  };
}
