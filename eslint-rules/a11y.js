/**
 * A button (or link) whose content is only icons has no accessible name, so
 * a screen reader announces just "button". Such a control needs an
 * `aria-label` (or `aria-labelledby`); `<Button size="icon">` requires one at
 * the type level, and this rule catches the rest: native `<button>`/`<a>`,
 * `<Link>`, and `<Button asChild>` wrappers.
 *
 * Content counts as text when it holds JSX text, an image with `alt`, or an
 * expression that is not just icons (`{cond ? <A /> : <B />}`, `{x && <A />}`
 * are icons; `{t('key')}` is text).
 */

const CONTROLS = new Set(['Button', 'button', 'a', 'Link', 'NavLink']);
const LABEL_ATTRS = new Set(['aria-label', 'aria-labelledby']);

function elementName(node) {
  const name = node.openingElement.name;
  return name.type === 'JSXIdentifier' ? name.name : null;
}

function attribute(node, name) {
  return node.openingElement.attributes.find(
    (attr) => attr.type === 'JSXAttribute' && attr.name.name === name,
  );
}

function hasLabelAttribute(node) {
  return node.openingElement.attributes.some(
    (attr) =>
      // A spread may carry the label (a wrapper forwarding its props).
      attr.type === 'JSXSpreadAttribute' ||
      (attr.type === 'JSXAttribute' && LABEL_ATTRS.has(attr.name.name)),
  );
}

/** An `alt` that is not empty: an image that names its control. */
function hasAlt(node) {
  const alt = attribute(node, 'alt');
  if (!alt?.value) return false;
  return !(alt.value.type === 'Literal' && alt.value.value.trim() === '');
}

function isTextExpression(expr) {
  switch (expr.type) {
    case 'JSXEmptyExpression':
      return false;
    case 'JSXElement':
    case 'JSXFragment':
      return hasText(expr);
    case 'ConditionalExpression':
      return (
        isTextExpression(expr.consequent) || isTextExpression(expr.alternate)
      );
    case 'LogicalExpression':
      return isTextExpression(expr.right);
    case 'Literal':
      return typeof expr.value === 'string' && expr.value.trim() !== '';
    case 'Identifier':
      return expr.name !== 'undefined';
    default:
      return true;
  }
}

function hasText(node) {
  return node.children.some((child) => {
    switch (child.type) {
      case 'JSXText':
        return child.value.trim() !== '';
      case 'JSXExpressionContainer':
        return isTextExpression(child.expression);
      case 'JSXElement':
        return (
          hasLabelAttribute(child) ||
          (elementName(child) === 'img' && hasAlt(child)) ||
          hasText(child)
        );
      case 'JSXFragment':
        return hasText(child);
      default:
        return true;
    }
  });
}

/** @type {import('eslint').Rule.RuleModule} */
const iconButtonLabel = {
  meta: {
    type: 'problem',
    docs: { description: 'Require an accessible name on icon-only controls' },
    messages: {
      missing:
        'This control shows only an icon: give it an aria-label (for <Button>, size="icon" with aria-label).',
    },
    schema: [],
  },
  create(context) {
    return {
      JSXElement(node) {
        const name = elementName(node);
        if (!name || !CONTROLS.has(name)) return;
        if (node.openingElement.selfClosing) return;
        if (hasLabelAttribute(node)) return;
        // `<Button asChild><Link>…</Link></Button>`: the child is the
        // control and is checked on its own.
        if (attribute(node, 'asChild')) return;
        if (hasText(node)) return;
        context.report({ node: node.openingElement, messageId: 'missing' });
      },
    };
  },
};

/**
 * An icon says nothing to a sighted user who does not know it, so every
 * icon-only control shows its name in a tooltip on hover and focus.
 * `<Button size="icon">` does that itself, from its `aria-label`; any other
 * icon-only control is `<Button size="icon">` or sits directly in a
 * `<WithTooltip>` or `<TooltipTrigger>`.
 *
 * @type {import('eslint').Rule.RuleModule}
 */
const iconButtonTooltip = {
  meta: {
    type: 'problem',
    docs: { description: 'Require a hover tooltip on icon-only controls' },
    messages: {
      missing:
        'This control shows only an icon: use <Button size="icon" aria-label=…> (it shows the label as a tooltip) or wrap it in <WithTooltip content=…>.',
    },
    schema: [],
  },
  create(context) {
    const TOOLTIP_PARENTS = new Set(['WithTooltip', 'TooltipTrigger']);
    return {
      JSXElement(node) {
        const name = elementName(node);
        if (!name || !CONTROLS.has(name)) return;
        if (node.openingElement.selfClosing) return;
        if (attribute(node, 'asChild')) return;
        if (hasText(node)) return;
        const size = attribute(node, 'size');
        if (
          name === 'Button' &&
          size?.value?.type === 'Literal' &&
          size.value.value === 'icon'
        )
          return;
        // A control that only forwards its props (a wrapper) is checked
        // where it is used.
        if (
          node.openingElement.attributes.some(
            (attr) => attr.type === 'JSXSpreadAttribute',
          )
        )
          return;
        let parent = node.parent;
        // `<X asChild><button/></X>` renders X as the button, so the
        // tooltip may sit around X.
        while (
          parent &&
          (parent.type !== 'JSXElement' ||
            (attribute(parent, 'asChild') &&
              !TOOLTIP_PARENTS.has(elementName(parent) ?? '')))
        ) {
          if (parent.type === 'JSXElement') {
            parent = parent.parent;
            continue;
          }
          if (
            parent.type === 'JSXExpressionContainer' ||
            parent.type === 'LogicalExpression' ||
            parent.type === 'ConditionalExpression' ||
            parent.type === 'JSXFragment'
          ) {
            parent = parent.parent;
            continue;
          }
          break;
        }
        if (
          parent?.type === 'JSXElement' &&
          TOOLTIP_PARENTS.has(elementName(parent) ?? '')
        )
          return;
        context.report({ node: node.openingElement, messageId: 'missing' });
      },
    };
  },
};

/**
 * An image without `alt` is announced by its file name. A decorative image
 * says so with `alt=""`.
 *
 * @type {import('eslint').Rule.RuleModule}
 */
const imgAlt = {
  meta: {
    type: 'problem',
    docs: { description: 'Require alt on images' },
    messages: {
      missing: 'Give this image an alt text, or alt="" if it is decorative.',
    },
    schema: [],
  },
  create(context) {
    return {
      JSXOpeningElement(node) {
        if (node.name.type !== 'JSXIdentifier' || node.name.name !== 'img')
          return;
        const labelled = node.attributes.some(
          (attr) =>
            attr.type === 'JSXSpreadAttribute' ||
            attr.name.name === 'alt' ||
            attr.name.name === 'aria-hidden',
        );
        if (!labelled) context.report({ node, messageId: 'missing' });
      },
    };
  },
};

/**
 * A `<select>` shows its current option, not what it chooses, so it needs a
 * name: an `aria-label`, `aria-labelledby`, or an `id` a `<Label htmlFor>`
 * points at.
 *
 * @type {import('eslint').Rule.RuleModule}
 */
const selectLabel = {
  meta: {
    type: 'problem',
    docs: { description: 'Require a label on select elements' },
    messages: {
      missing:
        'Name this select: aria-label, aria-labelledby, or an id with a <Label htmlFor>.',
    },
    schema: [],
  },
  create(context) {
    return {
      JSXOpeningElement(node) {
        if (node.name.type !== 'JSXIdentifier' || node.name.name !== 'select')
          return;
        const labelled = node.attributes.some(
          (attr) =>
            attr.type === 'JSXSpreadAttribute' ||
            ['id', ...LABEL_ATTRS].includes(attr.name.name),
        );
        if (!labelled) context.report({ node, messageId: 'missing' });
      },
    };
  },
};

const INPUTS = new Set([
  'input',
  'Input',
  'textarea',
  'Textarea',
  'Checkbox',
  'Switch',
  // A combobox is not named by the option it shows.
  'SelectTrigger',
]);
const LABELS = new Set(['label', 'Label']);

/**
 * A field is announced by its name, and a placeholder is not one: it is gone
 * once something is typed, and a checkbox or switch has none at all. A field
 * needs an `aria-label`, `aria-labelledby`, an `id` a `<Label htmlFor>`
 * points at, or a `<label>` around it.
 *
 * @type {import('eslint').Rule.RuleModule}
 */
const inputLabel = {
  meta: {
    type: 'problem',
    docs: { description: 'Require a name on form fields' },
    messages: {
      missing:
        'Name this field: aria-label, aria-labelledby, an id with a <Label htmlFor>, or a <label> around it. A placeholder is not a name.',
    },
    schema: [],
  },
  create(context) {
    return {
      JSXOpeningElement(node) {
        if (node.name.type !== 'JSXIdentifier' || !INPUTS.has(node.name.name))
          return;
        const named = node.attributes.some(
          (attr) =>
            attr.type === 'JSXSpreadAttribute' ||
            ['id', ...LABEL_ATTRS].includes(attr.name.name) ||
            (attr.name.name === 'type' && attr.value?.value === 'hidden') ||
            // Not rendered (`display: none`): a file picker a button opens.
            (attr.name.name === 'className' &&
              /(^|\s)hidden(\s|$)/.test(attr.value?.value ?? '')),
        );
        if (named) return;
        for (let up = node.parent.parent; up; up = up.parent) {
          if (
            up.type === 'JSXElement' &&
            up.openingElement.name.type === 'JSXIdentifier' &&
            LABELS.has(up.openingElement.name.name)
          ) {
            return;
          }
        }
        context.report({ node, messageId: 'missing' });
      },
    };
  },
};

const DIMMED_TEXT = /(^|[\s:])text-(muted-foreground|primary|destructive)\/\d/;

/**
 * The muted, primary and destructive text tokens are tuned to read at 4.5:1
 * on every surface; an opacity modifier on them (`text-muted-foreground/60`)
 * drops below that. De-emphasize with size or weight instead.
 *
 * @type {import('eslint').Rule.RuleModule}
 */
const textTokenOpacity = {
  meta: {
    type: 'problem',
    docs: {
      description: 'Forbid opacity modifiers on contrast-tuned text tokens',
    },
    messages: {
      dimmed:
        'An opacity modifier on this text token falls below 4.5:1 contrast: use the token as it is.',
    },
    schema: [],
  },
  create(context) {
    const check = (node, text) => {
      if (DIMMED_TEXT.test(text)) context.report({ node, messageId: 'dimmed' });
    };
    return {
      Literal(node) {
        if (typeof node.value === 'string') check(node, node.value);
      },
      TemplateElement(node) {
        check(node, node.value.raw);
      },
    };
  },
};

const SHOUTED_LABEL =
  /(^|[\s:])(uppercase(?=$|\s)|tracking-(wide|wider|widest)(?=$|\s)|tracking-\[)/;

/**
 * Chinese has no letter case and reads letter-spaced text as broken, so a
 * label set apart with `uppercase` or wide tracking looks wrong in zh-CN. Set
 * it apart with size and weight (`text-sm font-semibold`) instead.
 *
 * @type {import('eslint').Rule.RuleModule}
 */
const labelCase = {
  meta: {
    type: 'problem',
    docs: {
      description: 'Forbid uppercase and wide letter spacing on text',
    },
    messages: {
      shouted:
        'Set a label apart with size and weight (text-sm font-semibold), not uppercase or wide letter spacing, which read as broken in Chinese.',
    },
    schema: [],
  },
  create(context) {
    const check = (node, text) => {
      if (SHOUTED_LABEL.test(text))
        context.report({ node, messageId: 'shouted' });
    };
    return {
      Literal(node) {
        if (typeof node.value === 'string') check(node, node.value);
      },
      TemplateElement(node) {
        check(node, node.value.raw);
      },
    };
  },
};

/** Accessibility rules for the web app, the SDK and plugin frontends. */
export default {
  rules: {
    'icon-button-label': iconButtonLabel,
    'icon-button-tooltip': iconButtonTooltip,
    'img-alt': imgAlt,
    'label-case': labelCase,
    'input-label': inputLabel,
    'select-label': selectLabel,
    'text-token-opacity': textTokenOpacity,
  },
};
