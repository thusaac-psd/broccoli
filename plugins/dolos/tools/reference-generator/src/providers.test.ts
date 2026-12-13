import assert from 'node:assert/strict';
import { test } from 'node:test';

import { keyEnv, parseProviders, providerName } from './providers.ts';

test('a providers file names each AI to run', () => {
  const providers = parseProviders(
    JSON.stringify([
      { provider: 'anthropic' },
      {
        provider: 'openai',
        model: 'deepseek-chat',
        base_url: 'https://api.deepseek.com',
        api_key_env: 'DEEPSEEK_API_KEY',
      },
      { provider: 'openai', model: 'gpt-5', name: 'chatgpt' },
    ]),
  );
  assert.deepEqual(providers.map(providerName), [
    'claude-opus-5-5',
    'deepseek-chat',
    'chatgpt',
  ]);
  assert.deepEqual(providers.map(keyEnv), [
    undefined,
    'DEEPSEEK_API_KEY',
    'OPENAI_API_KEY',
  ]);
});

test('a providers file that is wrong says where', () => {
  assert.throws(() => parseProviders('{}'), /JSON array/);
  assert.throws(() => parseProviders('[{"provider":"gemini"}]'), /provider 1/);
  assert.throws(
    () => parseProviders('[{"provider":"anthropic","base_url":"x"}]'),
    /base_url/,
  );
  assert.throws(
    () =>
      parseProviders(
        '[{"provider":"openai","model":"qwen-max"},{"provider":"openai","model":"qwen-max"}]',
      ),
    /both named qwen-max/,
  );
});
