import {
  Button,
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@broccoli/web-sdk/ui';
import type { Blocker } from 'react-router';

/** Asks whether to leave, while `blocker` holds a navigation. */
export function LeaveDialog({
  blocker,
  title,
  description,
  stay,
  leave,
}: {
  blocker: Blocker;
  title: string;
  description: string;
  /** The buttons' labels: keep the page, or go. */
  stay: string;
  leave: string;
}) {
  return (
    <Dialog
      open={blocker.state === 'blocked'}
      onOpenChange={(next) => {
        if (!next && blocker.state === 'blocked') blocker.reset();
      }}
    >
      <DialogContent className="max-w-md" fullScreenOnPhone={false}>
        <DialogHeader>
          <DialogTitle>{title}</DialogTitle>
          <DialogDescription>{description}</DialogDescription>
        </DialogHeader>
        <DialogFooter>
          <Button variant="outline" onClick={() => blocker.reset?.()}>
            {stay}
          </Button>
          <Button variant="destructive" onClick={() => blocker.proceed?.()}>
            {leave}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
