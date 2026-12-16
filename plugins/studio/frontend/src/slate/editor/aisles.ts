/** Aisle columns as typed, "4, 8": each a whole number from 1 to 59, once. */
export const readAisles = (text: string): number[] =>
  [
    ...new Set(
      text
        .split(/[\s,，、]+/)
        .map(Number)
        .filter((n) => Number.isInteger(n) && n > 0 && n < 60),
    ),
  ]
    .sort((a, b) => a - b)
    .slice(0, 20);
