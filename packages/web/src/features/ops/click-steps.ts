// What a click was on, as the steps a report attaches name it: the button,
// link, tab or menu item by its visible name, a text field by its label. A
// field's value, the code in the editor and anything under
// `data-private` are never read, so what a user typed never leaves the page.

import type { ClickTarget } from './client-issues';

/** Characters kept of a control's name. */
export const LABEL_CHARS = 80;

/** A control's name as a step shows it: one line, clipped. */
export function clipLabel(text: string | null | undefined): string {
  const line = (text ?? '').replace(/\s+/g, ' ').trim();
  return line.length > LABEL_CHARS
    ? `${line.slice(0, LABEL_CHARS - 1)}…`
    : line;
}

/** Input types whose value is a choice, not text the user typed. */
const CHOICE_INPUTS = new Set([
  'button',
  'submit',
  'reset',
  'checkbox',
  'radio',
  'image',
  'range',
  'color',
]);

/** Whether a click on an element with this tag, role and input type lands
 * in something the user types into. */
export function isTextEntry(
  tag: string,
  role: string | null,
  inputType: string | null,
  editable: boolean,
): boolean {
  if (editable) return true;
  if (role === 'textbox' || role === 'searchbox' || role === 'combobox') {
    return true;
  }
  switch (tag.toLowerCase()) {
    case 'textarea':
      return true;
    case 'input':
      return !CHOICE_INPUTS.has((inputType ?? 'text').toLowerCase());
    default:
      return false;
  }
}

const CONTROLS = [
  'a[href]',
  'button',
  'summary',
  'select',
  'input',
  'textarea',
  'label',
  '[contenteditable]:not([contenteditable="false"])',
  ...[
    'button',
    'link',
    'tab',
    'menuitem',
    'menuitemcheckbox',
    'menuitemradio',
    'option',
    'checkbox',
    'radio',
    'switch',
    'combobox',
    'textbox',
    'searchbox',
    'treeitem',
    'row',
  ].map((role) => `[role="${role}"]`),
].join(',');

/** The code editor: its content is the contestant's code. */
const EDITOR = '.monaco-editor';
/** A subtree whose text is never named in a step. */
const PRIVATE = '[data-private]';

/** The name a field goes by, never its value. */
function fieldName(el: Element): string {
  const aria = el.getAttribute('aria-label');
  if (aria) return clipLabel(aria);
  const labelledBy = el.getAttribute('aria-labelledby');
  if (labelledBy) {
    const text = labelledBy
      .split(/\s+/)
      .map((id) => el.ownerDocument.getElementById(id)?.textContent ?? '')
      .join(' ');
    if (text.trim()) return clipLabel(text);
  }
  const labels = (el as HTMLInputElement).labels;
  if (labels && labels.length > 0) return clipLabel(labels[0]?.textContent);
  return clipLabel(
    el.getAttribute('placeholder') ?? el.getAttribute('name') ?? '',
  );
}

/** The name a control goes by: its accessible label or visible text. */
function controlName(el: Element): string {
  const aria = el.getAttribute('aria-label') ?? el.getAttribute('title');
  if (aria) return clipLabel(aria);
  const input = el as HTMLInputElement;
  if (el.tagName === 'INPUT') {
    if (input.labels && input.labels.length > 0) {
      return clipLabel(input.labels[0]?.textContent);
    }
    // A submit button's value is its caption, set by the page.
    return clipLabel(input.type === 'submit' ? input.value : '');
  }
  const text = clipLabel(el.textContent);
  if (text) return text;
  const img = el.querySelector('img[alt]');
  return clipLabel(img?.getAttribute('alt'));
}

/** The step a click on `target` makes; null for a click on no control
 * (plain text, the page's background). */
export function describeClick(target: EventTarget | null): ClickTarget | null {
  if (!(target instanceof Element)) return null;
  if (target.closest(EDITOR)) return { kind: 'editor', label: '' };
  const el = target.closest(CONTROLS);
  if (!el) return null;
  const hidden = el.closest(PRIVATE) !== null;
  const entry = isTextEntry(
    el.tagName,
    el.getAttribute('role'),
    el.getAttribute('type'),
    el instanceof HTMLElement && el.isContentEditable,
  );
  if (entry) return { kind: 'field', label: hidden ? '' : fieldName(el) };
  return { kind: 'click', label: hidden ? '' : controlName(el) };
}
