/** A reason Submit is held back, registered through `useSubmitGate`. */
export interface SubmitGate {
  id: string;
  blocked: boolean;
  reason?: string;
  /** Whether the gate holds back a test run (Run) as well as Submit. */
  blocksRun?: boolean;
}

/** What a set of gates leaves of Submit and Run. */
export interface GateSummary {
  /** True if any gate is blocked. */
  isBlocked: boolean;
  /** The reason of the first blocked gate that gives one. */
  blockReason: string | undefined;
  /** True if any blocked gate also holds back a test run. */
  isRunBlocked: boolean;
}

export function summarizeGates(gates: Iterable<SubmitGate>): GateSummary {
  let isBlocked = false;
  let blockReason: string | undefined;
  let isRunBlocked = false;
  for (const gate of gates) {
    if (!gate.blocked) continue;
    isBlocked = true;
    blockReason ??= gate.reason;
    if (gate.blocksRun) isRunBlocked = true;
  }
  return { isBlocked, blockReason, isRunBlocked };
}
