/**
 * Submit-gating context. Allows plugins to block the submit button.
 *
 * Plugins register "gates" (e.g., cooldown timer, submission limit) via the
 * `useSubmitGate` hook. The host app reads `useSubmitGating()` to determine
 * whether the submit button should be disabled and why. A gate that also
 * holds back a test run (`blocksRun`) disables Run the same way.
 */
import {
  createContext,
  type ReactNode,
  use,
  useCallback,
  useEffect,
  useMemo,
  useState,
} from 'react';

import { type SubmitGate, summarizeGates } from '@/submission/submit-gates';

export type { SubmitGate } from '@/submission/submit-gates';

export interface SubmitGatingContextValue {
  setGate: (gate: SubmitGate) => void;
  removeGate: (id: string) => void;
  /** True if any registered gate is blocked. */
  isBlocked: boolean;
  /** Human-readable reason from the first blocking gate (if any). */
  blockReason: string | undefined;
  /** True if any blocked gate also holds back a test run. */
  isRunBlocked: boolean;
}

const SubmitGatingContext = createContext<SubmitGatingContextValue | undefined>(
  undefined,
);

export function SubmitGatingProvider({ children }: { children: ReactNode }) {
  const [gates, setGates] = useState<Map<string, SubmitGate>>(new Map());

  const setGate = useCallback((gate: SubmitGate) => {
    setGates((prev) => {
      const existing = prev.get(gate.id);
      if (
        existing &&
        existing.blocked === gate.blocked &&
        existing.reason === gate.reason &&
        existing.blocksRun === gate.blocksRun
      ) {
        return prev;
      }
      const next = new Map(prev);
      next.set(gate.id, gate);
      return next;
    });
  }, []);

  const removeGate = useCallback((id: string) => {
    setGates((prev) => {
      if (!prev.has(id)) return prev;
      const next = new Map(prev);
      next.delete(id);
      return next;
    });
  }, []);

  const { isBlocked, blockReason, isRunBlocked } = useMemo(
    () => summarizeGates(gates.values()),
    [gates],
  );

  const value = useMemo(
    () => ({ setGate, removeGate, isBlocked, blockReason, isRunBlocked }),
    [setGate, removeGate, isBlocked, blockReason, isRunBlocked],
  );

  return <SubmitGatingContext value={value}>{children}</SubmitGatingContext>;
}

/**
 * Read the submit-gating state. Returns `undefined` when outside a
 * `SubmitGatingProvider` (i.e., when the component is rendered in a context
 * that doesn't support gating, such as standalone code editors).
 */
export function useSubmitGating(): SubmitGatingContextValue | undefined {
  return use(SubmitGatingContext);
}

/**
 * Convenience hook for plugins to register a submit gate. With
 * `options.blocksRun` it holds back a test run too.
 */
export function useSubmitGate(
  id: string,
  blocked: boolean,
  reason?: string,
  options?: { blocksRun?: boolean },
): void {
  const ctx = useSubmitGating();
  const setGate = ctx?.setGate;
  const removeGate = ctx?.removeGate;
  const blocksRun = options?.blocksRun ?? false;

  // Update gate on value change
  useEffect(() => {
    setGate?.({ id, blocked, reason, blocksRun });
  }, [setGate, id, blocked, reason, blocksRun]);

  // Remove gate on unmount only
  useEffect(() => {
    return () => removeGate?.(id);
  }, [removeGate, id]);
}
