// Which AI tools to ask. No network here, so it unit-tests on its own.

export interface Provider {
  /** The API's shape: Anthropic's, or OpenAI's (most other vendors speak it). */
  provider: 'anthropic' | 'openai';
  model: string;
  /** What references from this provider are labelled with (default the model). */
  name?: string;
  /** The OpenAI-compatible endpoint, e.g. https://api.deepseek.com */
  base_url?: string;
  /** The environment variable that holds the key. */
  api_key_env?: string;
  /** Anthropic effort. */
  effort?: 'low' | 'medium' | 'high' | 'xhigh' | 'max';
}

const EFFORTS = ['low', 'medium', 'high', 'xhigh', 'max'];

/** The model a provider uses when none is named. */
export function defaultModel(provider: Provider['provider']): string {
  return provider === 'anthropic' ? 'claude-opus-5-5' : 'gpt-6.3-astra';
}

/** The environment variable a provider reads its key from. */
export function keyEnv(p: Provider): string | undefined {
  if (p.api_key_env) return p.api_key_env;
  // With no key in the environment the Anthropic SDK uses an
  // `ant auth login` profile, so no variable is required.
  return p.provider === 'openai' ? 'OPENAI_API_KEY' : undefined;
}

/** The name references from a provider carry. */
export function providerName(p: Provider): string {
  return p.name?.trim() || p.model;
}

/**
 * A providers file: a JSON array of providers, each run in the same
 * generator run. Throws naming the entry that is wrong.
 */
export function parseProviders(text: string): Provider[] {
  const value: unknown = JSON.parse(text);
  if (!Array.isArray(value) || value.length === 0) {
    throw new Error('a providers file is a JSON array of providers');
  }
  const out = value.map((entry: unknown, i): Provider => {
    const where = `provider ${i + 1}`;
    if (!entry || typeof entry !== 'object') {
      throw new Error(`${where} is not an object`);
    }
    const e = entry as Record<string, unknown>;
    const provider = e.provider ?? 'anthropic';
    if (provider !== 'anthropic' && provider !== 'openai') {
      throw new Error(
        `${where}: provider is "anthropic" or "openai", not ${JSON.stringify(provider)}`,
      );
    }
    for (const field of ['model', 'name', 'base_url', 'api_key_env']) {
      if (e[field] !== undefined && typeof e[field] !== 'string') {
        throw new Error(`${where}: ${field} is not text`);
      }
    }
    if (e.effort !== undefined && !EFFORTS.includes(e.effort as string)) {
      throw new Error(`${where}: effort is one of ${EFFORTS.join(', ')}`);
    }
    if (provider === 'anthropic' && e.base_url !== undefined) {
      throw new Error(
        `${where}: base_url is for "openai" providers; Anthropic's API needs none`,
      );
    }
    return {
      provider,
      model: (e.model as string | undefined) ?? defaultModel(provider),
      name: e.name as string | undefined,
      base_url: e.base_url as string | undefined,
      api_key_env: e.api_key_env as string | undefined,
      effort: e.effort as Provider['effort'],
    };
  });
  const names = new Set<string>();
  for (const p of out) {
    const name = providerName(p);
    if (names.has(name)) {
      throw new Error(
        `two providers are both named ${name}: give one a "name" so their references stay apart`,
      );
    }
    names.add(name);
  }
  return out;
}

/**
 * The providers that can run now: those whose key is set (an Anthropic
 * provider with no key variable uses an `ant auth login` profile), and the
 * key variables of the rest, so one providers file serves whoever has keys
 * for some of its AIs.
 */
export function runnable(
  providers: readonly Provider[],
  env: Record<string, string | undefined>,
): { run: Provider[]; skipped: { name: string; env: string }[] } {
  const run: Provider[] = [];
  const skipped: { name: string; env: string }[] = [];
  for (const p of providers) {
    const name = keyEnv(p);
    if (!name || env[name]) run.push(p);
    else skipped.push({ name: providerName(p), env: name });
  }
  return { run, skipped };
}
