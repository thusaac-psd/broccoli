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

/** How many records a line names before it counts the rest. */
export const NAMED_IN_LINE = 5;

/**
 * `names` joined by `list` as the viewer's language lists them. Past
 * [`NAMED_IN_LINE`] it names the first ones and counts the rest with `more`,
 * so a line about hundreds of records stays readable.
 */
export function namesLine(
  names: string[],
  list: (items: string[]) => string,
  more: (count: number) => string,
): string {
  if (names.length <= NAMED_IN_LINE + 1) return list(names);
  return list([
    ...names.slice(0, NAMED_IN_LINE),
    more(names.length - NAMED_IN_LINE),
  ]);
}

/**
 * `kept` as one line, each record worded by `item`, named as [`namesLine`]
 * names them: "Two Sum (in a contest) and Paths (already gone)".
 */
export function keptLine(
  kept: KeptRecord[],
  item: (record: KeptRecord) => string,
  list: (items: string[]) => string,
  more: (count: number) => string,
): string {
  return namesLine(kept.map(item), list, more);
}
