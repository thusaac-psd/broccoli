import type { ApiSchemas } from '@broccoli/web-sdk/api';

export type BulkOutcome = ApiSchemas['BulkOutcome'];

/** One record a bulk action kept, named and with why, for the viewer. */
export interface KeptRecord {
  id: number;
  name: string;
  reason: string;
}

/**
 * The records a bulk action refused, each named by `nameOf` and told why by
 * `reasonOf` (from the code the server answered for it).
 */
export function keptRecords(
  outcome: BulkOutcome,
  nameOf: (id: number) => string,
  reasonOf: (code: string) => string,
): KeptRecord[] {
  return outcome.refused.map((r) => ({
    id: r.id,
    name: nameOf(r.id),
    reason: reasonOf(r.code),
  }));
}

/**
 * `kept` as one line, each record worded by `item` and the records joined
 * by `list` as the viewer's language lists them: "Two Sum (in a contest)
 * and Paths (already gone)".
 */
export function keptLine(
  kept: KeptRecord[],
  item: (record: KeptRecord) => string,
  list: (items: string[]) => string,
): string {
  return list(kept.map(item));
}
