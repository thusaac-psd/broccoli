import { useAsyncDialog } from '@broccoli/web-sdk/hooks';
import { useTranslation } from '@broccoli/web-sdk/i18n';
import {
  Button,
  Dialog,
  DialogContent,
  DialogFooter,
  DialogHeader,
  DialogTitle,
  DialogTrigger,
} from '@broccoli/web-sdk/ui';
import { type ReactNode, useState } from 'react';

import { MessageField } from '@/features/clarification/components/MessageField';
import { isSendableMessage } from '@/features/clarification/message';

/**
 * A dialog that composes and sends one message. The text is cleared and the
 * dialog closed only once `onSubmit` resolves; when it rejects (it reports
 * its own failure), the dialog stays open with the text, ready to retry.
 */
export function ComposeMessageDialog({
  trigger,
  title,
  placeholder,
  hint,
  submitLabel,
  onSubmit,
  ready = true,
  onSent,
  children,
  below,
}: {
  trigger: ReactNode;
  title: string;
  placeholder: string;
  hint: string;
  submitLabel: string;
  onSubmit: (content: string) => Promise<unknown>;
  /** Whether the fields in `children` are complete. */
  ready?: boolean;
  /** Runs after a successful send, to clear the fields in `children`. */
  onSent?: () => void;
  /** Extra fields shown above the message. */
  children?: ReactNode;
  /** What to show under the message, given what has been typed so far. */
  below?: (content: string) => ReactNode;
}) {
  const { t } = useTranslation();
  const dialog = useAsyncDialog(undefined, { silent: true });
  const [content, setContent] = useState('');
  const canSend = ready && isSendableMessage(content) && !dialog.submitting;

  const handleSubmit = async () => {
    if (!canSend) return;
    if (await dialog.submit(() => onSubmit(content))) {
      setContent('');
      onSent?.();
    }
  };

  return (
    <Dialog open={dialog.open} onOpenChange={dialog.onOpenChange}>
      <DialogTrigger asChild>{trigger}</DialogTrigger>
      {/* Taller than the screen, the dialog scrolls rather than losing its
          title and buttons off the edges. */}
      <DialogContent className="max-h-[calc(100dvh-2rem)] overflow-y-auto">
        <DialogHeader>
          <DialogTitle>{title}</DialogTitle>
        </DialogHeader>
        <div className="space-y-4 py-4">
          {children}
          <MessageField
            value={content}
            onChange={setContent}
            placeholder={placeholder}
            hint={hint}
            disabled={dialog.submitting}
          />
          {below?.(content)}
        </div>
        <DialogFooter>
          <Button
            variant="outline"
            disabled={dialog.submitting}
            onClick={() => dialog.onOpenChange(false)}
          >
            {t('common.cancel')}
          </Button>
          <Button onClick={handleSubmit} disabled={!canSend}>
            {dialog.submitting ? t('clarification.sending') : submitLabel}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
