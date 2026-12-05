/**
 * The range a number field accepts, as a short hint ("1 – 100", "≥ 0"), or
 * null when it accepts any number.
 */
function numberRangeText(min?: number, max?: number): string | null {
  if (min !== undefined && max !== undefined) return `${min} – ${max}`;
  if (min !== undefined) return `≥ ${min}`;
  if (max !== undefined) return `≤ ${max}`;
  return null;
}

export { numberRangeText };
