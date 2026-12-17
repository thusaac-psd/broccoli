import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';

import { CANVAS } from './model.ts';
import {
  instantiate,
  templateNameKey,
  TEMPLATES,
  templateTextKey,
} from './templates.ts';

/** The keys a language pack of the plugin defines. */
const packKeys = (locale: string): Set<string> => {
  const text = readFileSync(
    new URL(`../../../i18n/${locale}.toml`, import.meta.url),
    'utf8',
  );
  return new Set([...text.matchAll(/^'([^']+)' =/gm)].map((m) => m[1]));
};

test('every template makes a whole slate in the words it is given', () => {
  assert.equal(TEMPLATES.length, 13);
  const ids = new Set(TEMPLATES.map((t) => t.id));
  assert.equal(ids.size, TEMPLATES.length);
  for (const template of TEMPLATES) {
    const slate = instantiate(template, (key) => `«${key}»`);
    assert.ok(slate, template.id);
    // Every block the template holds reads: none is dropped.
    assert.equal(
      slate.blocks.length,
      (template.slate as { blocks: unknown[] }).blocks.length,
      template.id,
    );
    assert.ok(slate.blocks.length <= 40, template.id);
    const blockIds = slate.blocks.map((b) => b.id);
    assert.equal(new Set(blockIds).size, blockIds.length, template.id);
    for (const block of slate.blocks) {
      assert.match(block.id, /^[a-z0-9-]{1,32}$/);
      assert.ok(block.x >= 0 && block.x + block.w <= CANVAS.w, block.id);
      assert.ok(block.y >= 0 && block.y + block.h <= CANVAS.h, block.id);
      if (block.kind === 'text') {
        assert.match(block.props.text, /^«studio\.slates\.templates\.text\./);
        assert.equal('textKey' in block.props, false);
      }
      if (block.kind === 'image') {
        // A template brings no picture of its own: only kit slots.
        assert.match(block.props.asset, /^kit:/);
      }
    }
  }
});

test('a slate made from a template is its own copy', () => {
  const template = TEMPLATES[0];
  const a = instantiate(template, (key) => key);
  const b = instantiate(template, (key) => key);
  assert.ok(a && b);
  a.blocks[0].x += 10;
  assert.notEqual(a.blocks[0].x, b.blocks[0].x);
});

test('every template names its words in both language packs', () => {
  for (const locale of ['en', 'zh-CN']) {
    const keys = packKeys(locale);
    for (const template of TEMPLATES) {
      assert.ok(
        keys.has(templateNameKey(template)),
        `${locale} ${template.id}`,
      );
      for (const block of (
        template.slate as { blocks: { props: { textKey?: string } }[] }
      ).blocks) {
        const key = block.props.textKey;
        if (key) assert.ok(keys.has(templateTextKey(key)), `${locale} ${key}`);
      }
    }
  }
});
