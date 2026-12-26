/** A length of time as `h:mm:ss`, in whole seconds rounded down: "1:05:09". */
export function formatElapsed(seconds: number): string {
  const total = Math.floor(Math.max(0, seconds));
  const two = (n: number) => String(n).padStart(2, '0');
  return `${Math.floor(total / 3600)}:${two(Math.floor((total % 3600) / 60))}:${two(total % 60)}`;
}
