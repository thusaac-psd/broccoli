import assert from 'node:assert/strict';
import { test } from 'node:test';

import type { PluginApi } from './plugin-api.ts';
import { createPluginRoutes } from './plugin-routes.ts';

interface Routes {
  'GET /contests/{contest_id}/things': { answer: { id: number }[] };
  'GET /rooms/{room}/things/{id}': { answer: { id: number } };
  'POST /contests/{contest_id}/push': {
    answer: { pushed: boolean };
    body: { by: number };
  };
  'PUT /things/{id}': { answer: { id: number }; body: { name: string } };
  'DELETE /things/{id}': { answer: null };
  'GET /things': { answer: { id: number }[] };
  'POST /things/{id}/approve': { answer: { ok: boolean } };
}

function client() {
  const calls: unknown[][] = [];
  const api: PluginApi = {
    get: async (path) => {
      calls.push(['GET', path]);
      return undefined as never;
    },
    post: async (path, body) => {
      calls.push(['POST', path, body]);
      return { settled: true, data: undefined };
    },
    send: async (method, path, body) => {
      calls.push([method, path, body]);
      return undefined as never;
    },
    fetch: async () => new Response(),
  };
  return { calls, routes: createPluginRoutes<Routes>(api) };
}

test('a route is called at its path, with its names filled in', async () => {
  const { calls, routes } = client();
  await routes.get('/rooms/{room}/things/{id}', {
    path: { room: 'A/1', id: 7 },
  });
  await routes.post('/contests/{contest_id}/push', {
    path: { contest_id: 3 },
    body: { by: 2 },
  });
  assert.deepEqual(calls, [
    ['GET', '/rooms/A%2F1/things/7'],
    ['POST', '/contests/3/push', { by: 2 }],
  ]);
});

test('a route is sent to once by its method', async () => {
  const { calls, routes } = client();
  const path = { id: 4 };
  await routes.send('PUT', '/things/{id}', { path, body: { name: 'a' } });
  await routes.send('DELETE', '/things/{id}', { path });
  await routes.send('POST', '/things/{id}/approve', { path });
  assert.deepEqual(calls, [
    ['PUT', '/things/4', { name: 'a' }],
    ['DELETE', '/things/4', undefined],
    ['POST', '/things/4/approve', undefined],
  ]);
});

test('a route that needs nothing is given nothing', async () => {
  const { calls, routes } = client();
  await routes.get('/things');
  await routes.post('/things/{id}/approve', { path: { id: 4 } });
  assert.deepEqual(calls, [
    ['GET', '/things'],
    ['POST', '/things/4/approve', undefined],
  ]);
});

test('a query leaves out what is empty', async () => {
  const { calls, routes } = client();
  const path = { contest_id: 3 };
  await routes.get('/contests/{contest_id}/things', {
    path,
    query: { room: '', q: 'a b', page: 0, all: undefined },
  });
  await routes.get('/contests/{contest_id}/things', { path, query: { q: '' } });
  assert.deepEqual(calls, [
    ['GET', '/contests/3/things?q=a+b&page=0'],
    ['GET', '/contests/3/things'],
  ]);
});

test('the types refuse a route, a name or a body the plugin does not have', () => {
  const { routes } = client();
  const misuses = () => [
    // @ts-expect-error no such route
    routes.get('/contests/{contest_id}/gone', { path: { contest_id: 1 } }),
    // @ts-expect-error the path needs contest_id
    routes.get('/contests/{contest_id}/things', { path: {} }),
    routes.post('/contests/{contest_id}/push', {
      path: { contest_id: 1 },
      // @ts-expect-error the body holds a number
      body: { by: '2' },
    }),
    // @ts-expect-error the route reads a body
    routes.post('/contests/{contest_id}/push', { path: { contest_id: 1 } }),
    routes.post('/things/{id}/approve', {
      path: { id: 1 },
      // @ts-expect-error the route reads no body
      body: { by: 2 },
    }),
    // @ts-expect-error the plugin has no such route under PUT
    routes.send('PUT', '/things/{id}/approve', { path: { id: 1 } }),
    // @ts-expect-error the route reads a body
    routes.send('PUT', '/things/{id}', { path: { id: 1 } }),
    // @ts-expect-error the path needs id
    routes.post('/things/{id}/approve'),
  ];
  assert.equal(typeof misuses, 'function');
});
