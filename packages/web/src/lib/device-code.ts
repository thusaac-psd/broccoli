/** A device code is typed one character to a box. */
export const DEVICE_CODE_LENGTH = 8;

export interface CodeBoxes {
  /** One character per box; `''` for an empty one. */
  chars: string[];
  /** The box to type in next. */
  focus: number;
}

/** The characters of `text` a code can hold: a pasted dash is dropped. */
function codeCharacters(text: string): string {
  return text.toUpperCase().replace(/[^A-Z0-9]/g, '');
}

/** The boxes for a whole code, or as much of one as `text` holds. */
export function codeBoxes(text: string): string[] {
  const code = codeCharacters(text);
  return Array.from({ length: DEVICE_CODE_LENGTH }, (_, i) => code[i] ?? '');
}

/**
 * The boxes after `text` was typed or pasted into box `index`, or null when
 * it holds nothing a code can. A whole code fills every box whichever one it
 * lands in; less fills on from that box.
 */
export function insertCode(
  chars: readonly string[],
  index: number,
  text: string,
): CodeBoxes | null {
  const added = codeCharacters(text);
  if (added === '') return null;
  const from = added.length >= DEVICE_CODE_LENGTH ? 0 : index;
  const next = chars.map((char, i) => added[i - from] ?? char);
  return {
    chars: next,
    focus: Math.min(from + added.length, DEVICE_CODE_LENGTH - 1),
  };
}

/**
 * The boxes after an input event left box `index` reading `value`, which is
 * all a phone keyboard tells: empty clears the box, and beside the character
 * already there, only the new ones count.
 */
export function editCodeBox(
  chars: readonly string[],
  index: number,
  value: string,
): CodeBoxes | null {
  if (value === '') {
    return { chars: chars.map((c, i) => (i === index ? '' : c)), focus: index };
  }
  const held = chars[index];
  const typed =
    held !== '' && value.length > 1
      ? value.startsWith(held)
        ? value.slice(1)
        : value.endsWith(held)
          ? value.slice(0, -1)
          : value
      : value;
  return insertCode(chars, index, typed);
}
