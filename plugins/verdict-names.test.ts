import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';

// Verdicts carry the names contestants know from ICPC, Codeforces and
// DOMjudge: a limit verdict says the limit was exceeded.
const english = readFileSync(
  new URL('./broccoli-en/locales/en.toml', import.meta.url),
  'utf8',
);
const chinese = readFileSync(
  new URL('./broccoli-zh-cn/locales/zh-CN.toml', import.meta.url),
  'utf8',
);

function value(toml: string, key: string): string | undefined {
  const line = toml.split('\n').find((l) => l.startsWith(`'${key}' = `));
  return line
    ?.slice(line.indexOf('=') + 1)
    .trim()
    .replace(/^"|"$/g, '');
}

test('limit verdicts are named as exceeded limits', () => {
  assert.equal(value(english, 'result.timeLimit'), 'Time Limit Exceeded');
  assert.equal(value(english, 'result.memoryLimit'), 'Memory Limit Exceeded');
  assert.equal(value(chinese, 'result.timeLimit'), '时间超限');
  assert.equal(value(chinese, 'result.memoryLimit'), '内存超限');
});
