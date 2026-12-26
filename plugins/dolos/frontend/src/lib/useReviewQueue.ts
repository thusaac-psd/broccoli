import { useState } from 'react';

import { extendQueue, neighbours } from './queue';

/** Which of the listed results is open, and stepping through them. */
export function useReviewQueue(listed: readonly number[]) {
  const [queue, setQueue] = useState<readonly number[]>([]);
  const [open, setOpen] = useState<number | null>(null);
  const all = extendQueue(queue, listed);
  const { prev, next } = neighbours(all, open);
  const step = (id: number | undefined) =>
    id === undefined
      ? undefined
      : () => {
          setQueue(all);
          setOpen(id);
        };
  return {
    open,
    show: (id: number) => {
      setQueue(listed);
      setOpen(id);
    },
    close: () => setOpen(null),
    onPrev: step(prev),
    onNext: step(next),
  };
}
