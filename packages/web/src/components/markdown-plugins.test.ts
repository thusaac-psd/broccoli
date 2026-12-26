import assert from 'node:assert/strict';
import { test } from 'node:test';

import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import ReactMarkdown from 'react-markdown';

import { REMARK_PLUGINS } from './markdown-plugins.ts';

const html = (text: string) =>
  renderToStaticMarkup(
    createElement(ReactMarkdown, { remarkPlugins: REMARK_PLUGINS }, text),
  );

test('Chinese bold text ends beside punctuation without a space', () => {
  for (const [text, expected] of [
    ['**注意：**输出不换行', '<p><strong>注意：</strong>输出不换行</p>'],
    [
      '请输出**“YES”**或**“NO”**。',
      '<p>请输出<strong>“YES”</strong>或<strong>“NO”</strong>。</p>',
    ],
    ['对于*所有（*数据', '<p>对于<em>所有（</em>数据</p>'],
  ]) {
    assert.equal(html(text), expected);
  }
});

test('English emphasis and GitHub extensions read as usual', () => {
  assert.equal(
    html('a **bold** b ~~gone~~ 2 * 3 * 4'),
    '<p>a <strong>bold</strong> b <del>gone</del> 2 * 3 * 4</p>',
  );
  assert.match(html('| a |\n| - |\n| 1 |'), /<table>/);
});
