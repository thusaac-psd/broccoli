// Holds every mocked answer to what the server really answers: the JSON
// responses of its OpenAPI document, which `just gen-api` writes to
// `api-answers.gen.json`.
import { expect, type Page, type Request, type Route } from '@playwright/test';
import { Ajv2020, type ValidateFunction } from 'ajv/dist/2020.js';

import answers from './api-answers.gen.json' with { type: 'json' };

type Schema = Record<string, unknown>;

/**
 * `schema` with every object closed: a field it does not name is one the
 * server never sends, so a screen that reads it works only in the checks.
 * An object that is a part of another (`allOf`) is closed by the whole, so a
 * schema it names is read from `parts`, where the schemas are left open.
 */
function closed(schema: unknown, part = false): unknown {
  if (Array.isArray(schema)) return schema.map((s) => closed(s, part));
  if (schema === null || typeof schema !== 'object') return schema;
  const { properties, allOf, ...rest } = schema as Schema;
  const out: Schema = {};
  for (const [key, value] of Object.entries(rest)) {
    if (key === '$ref' && part) {
      out.$ref = String(value).replace('/schemas/', '/parts/');
      continue;
    }
    out[key] =
      key === 'oneOf' || key === 'anyOf' ? closed(value, part) : closed(value);
  }
  if (properties) {
    out.properties = Object.fromEntries(
      Object.entries(properties).map(([name, s]) => [name, closed(s)]),
    );
    if (!part && !('additionalProperties' in rest)) {
      out.additionalProperties = false;
    }
  }
  if (allOf) {
    out.allOf = closed(allOf, true);
    if (!part) out.unevaluatedProperties = false;
  }
  return out;
}

const ajv = new Ajv2020({
  strict: false,
  validateFormats: false,
  allErrors: true,
});
const schemas = Object.entries(answers.components.schemas);
ajv.addSchema(
  {
    components: {
      schemas: Object.fromEntries(
        schemas.map(([name, schema]) => [name, closed(schema)]),
      ),
      parts: Object.fromEntries(
        schemas.map(([name, schema]) => [name, closed(schema, true)]),
      ),
    },
  },
  'api',
);

type Methods = Record<string, Record<string, unknown>>;

const PATHS = Object.entries(answers.paths as Record<string, Methods>)
  .map(([path, methods]) => ({
    path,
    methods,
    pattern: new RegExp(`^${path.replace(/\{[^}]+\}/g, '[^/]+')}$`),
  }))
  // A path with fewer parameters is the closer match (`/users/me`).
  .sort((a, b) => a.path.split('{').length - b.path.split('{').length);

const validators = new Map<string, ValidateFunction>();

/** Every `$ref` of `schema`, into the document `ajv` holds. */
const located = (schema: unknown): unknown =>
  JSON.parse(JSON.stringify(schema).replaceAll('"#/', '"api#/'));

/** The answers of `method path` by status, or none it describes. */
function endpoint(method: string, path: string) {
  const verb = method.toLowerCase();
  const found = PATHS.find(
    ({ pattern, methods }) => pattern.test(path) && verb in methods,
  );
  return (
    found && {
      name: `${method} ${found.path}`,
      statuses: found.methods[verb],
    }
  );
}

/** The status `method path` succeeds with. */
export function successStatus(method: string, path: string): number {
  const statuses = Object.keys(endpoint(method, path)?.statuses ?? {});
  return Number(statuses.find((status) => status.startsWith('2')) ?? 200);
}

/**
 * What is wrong with the body `read` gives as the server's answer to `method path`
 * (`path` after `/api/v1`) with `status`, one line each. An endpoint the
 * document does not describe (a plugin's own, typed by its contract) or whose
 * answer is not JSON passes unread.
 */
export function wrongAnswer(
  method: string,
  path: string,
  status: number,
  read: () => unknown,
): string[] {
  const answered = endpoint(method, path);
  if (!answered) return [];
  const name = `${answered.name} ${status}`;
  if (status < 300 && !(status in answered.statuses)) {
    return [`${name}: it answers ${Object.keys(answered.statuses)[0]}`];
  }
  const schema = answered.statuses[status];
  if (!schema) return [];
  let validate = validators.get(name);
  if (!validate) {
    validate = ajv.compile(closed(located(schema)) as Schema);
    validators.set(name, validate);
  }
  if (validate(read())) return [];
  return (validate.errors ?? []).map(
    ({ instancePath, message, params }) =>
      `${name}${instancePath}: ${message} ${JSON.stringify(params)}`,
  );
}

type Fulfill = Parameters<Route['fulfill']>[0];

/** Fails the check when `answer` is not one the server gives to `request`. */
function checkAnswer(request: Request, answer: Fulfill) {
  const { pathname } = new URL(request.url());
  const path = /^\/api\/v1(\/.*)$/.exec(pathname)?.[1];
  const text = typeof answer?.body === 'string' ? answer.body : undefined;
  if (!path || (answer?.json === undefined && text === undefined)) return;
  const wrong = wrongAnswer(
    request.method(),
    path,
    answer?.status ?? 200,
    // As it reaches the page: a field set to `undefined` is left out.
    () => JSON.parse(text ?? JSON.stringify(answer?.json)),
  );
  expect.soft(wrong, 'the server never gives this mocked answer').toEqual([]);
}

/**
 * Checks every answer a route of `page` gives from here on, the ones a
 * check sets up itself included.
 */
export function checkAnswers(page: Page) {
  const route = page.route.bind(page);
  page.route = (url, handler, options) =>
    route(
      url,
      (asked, request) => {
        const fulfill = asked.fulfill.bind(asked);
        asked.fulfill = (answer) => {
          if (!answer?.response) checkAnswer(request, answer);
          return fulfill(answer);
        };
        return handler(asked, request);
      },
      options,
    );
}
