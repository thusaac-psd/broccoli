// The slate templates shipped with the plugin: read-only slates in
// `templates/`, each one JSON file in the slate's own shape. A text block
// there names its words by a key (`textKey`) instead of holding them, so
// "Use" copies the template into the contest in the language of whoever
// used it. Their picture slots are brand kit bindings (`kit:logo`, the
// kit's background and sponsors), so a changed kit changes every slate that
// still uses them, and a template looks finished with an empty kit: a slot
// with nothing behind it draws nothing and leaves no hole.

import { type Block, readSlate, type Slate } from './model.ts';
import audioCheck from './templates/audio-check.json' with { type: 'json' };
import awardTitle from './templates/award-title.json' with { type: 'json' };
import breakSlate from './templates/break.json' with { type: 'json' };
import countdown from './templates/countdown.json' with { type: 'json' };
import floor from './templates/floor.json' with { type: 'json' };
import safeArea from './templates/safe-area.json' with { type: 'json' };
import soFar from './templates/so-far.json' with { type: 'json' };
import sponsors from './templates/sponsors.json' with { type: 'json' };
import standings from './templates/standings.json' with { type: 'json' };
import startingSoon from './templates/starting-soon.json' with { type: 'json' };
import technicalPause from './templates/technical-pause.json' with { type: 'json' };
import testBars from './templates/test-bars.json' with { type: 'json' };
import thankYou from './templates/thank-you.json' with { type: 'json' };

/** A template as shipped: a slate whose text names its words by key. */
export interface Template {
  id: string;
  /** Under `studio.slates.templates.names`. */
  name: string;
  slate: unknown;
}

/** Every template, in the order the picker shows them. */
export const TEMPLATES: readonly Template[] = [
  startingSoon,
  countdown,
  breakSlate,
  technicalPause,
  sponsors,
  soFar,
  standings,
  floor,
  awardTitle,
  thankYou,
  testBars,
  safeArea,
  audioCheck,
];

/** The translation key of a template's name. */
export const templateNameKey = (template: Template): string =>
  `studio.slates.templates.names.${template.name}`;

/** The translation key of a text block's words. */
export const templateTextKey = (key: string): string =>
  `studio.slates.templates.text.${key}`;

/**
 * `template` as a slate of the contest's own, its text in the words `t`
 * gives each key. Null when the template does not read as a slate.
 */
export function instantiate(
  template: Template,
  t: (key: string) => string,
): Slate | null {
  const slate = readSlate(template.slate);
  if (!slate) return null;
  const blocks = slate.blocks.map((block): Block => {
    if (block.kind !== 'text') return structuredClone(block);
    const { textKey, ...props } = block.props as typeof block.props & {
      textKey?: unknown;
    };
    const text =
      typeof textKey === 'string' ? t(templateTextKey(textKey)) : props.text;
    return { ...structuredClone(block), props: { ...props, text } };
  });
  return { ...slate, background: { ...slate.background }, blocks };
}
