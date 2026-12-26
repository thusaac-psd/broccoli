import assert from 'node:assert/strict';
import { test } from 'node:test';

import { RequestError } from '../api/errors.ts';
import {
  nextPollDelay,
  POLL_BACKOFF_MAX_MS,
  POLL_SPREAD,
  pollInterval,
  UNOPENED_POLL_MS,
} from './poll.ts';

interface Data {
  done: boolean;
}

const every = pollInterval<Data>((data) => (data?.done ? false : 1_000), {
  random: () => 1,
  spread: 0,
});

function polled(
  state: Partial<{
    data: Data;
    error: unknown;
    dataUpdateCount: number;
    errorUpdateCount: number;
  }>,
) {
  return {
    state: {
      data: undefined,
      error: null,
      dataUpdateCount: 0,
      errorUpdateCount: 0,
      ...state,
    },
  };
}

const serverError = RequestError.fromBody(502, {});

test('polls at its pace while polls succeed, and stops once the data says so', () => {
  assert.equal(every(polled({})), 1_000);
  assert.equal(
    every(polled({ data: { done: false }, dataUpdateCount: 1 })),
    1_000,
  );
  assert.equal(
    every(polled({ data: { done: true }, dataUpdateCount: 1 })),
    false,
  );
});

test('each failing poll in a row doubles the wait, and a success resets it', () => {
  const query = polled({ data: { done: false }, dataUpdateCount: 1 });
  const fail = () => {
    query.state.error = serverError;
    query.state.errorUpdateCount += 1;
    return every(query);
  };
  assert.equal(every(query), 1_000);
  assert.deepEqual([fail(), fail(), fail()], [2_000, 4_000, 8_000]);
  for (let i = 0; i < 10; i += 1) fail();
  assert.equal(fail(), POLL_BACKOFF_MAX_MS);

  query.state.error = null;
  query.state.dataUpdateCount += 1;
  assert.equal(every(query), 1_000);
  assert.equal(fail(), 2_000);
});

test('a slow poll is never made faster by failing', () => {
  const slow = pollInterval<Data>(60_000, { spread: 0 });
  assert.equal(
    slow(
      polled({
        data: { done: false },
        error: serverError,
        dataUpdateCount: 1,
        errorUpdateCount: 1,
      }),
    ),
    60_000,
  );
});

test('a poll that has never loaded keeps asking, ever more slowly', () => {
  const query = polled({});
  const fail = () => {
    query.state.error = serverError;
    query.state.errorUpdateCount += 1;
    return every(query);
  };
  assert.deepEqual([fail(), fail(), fail()], [2_000, 4_000, 8_000]);
  for (let i = 0; i < 10; i += 1) fail();
  assert.equal(fail(), POLL_BACKOFF_MAX_MS);
});

test('a failure asking again cannot change stops polling, loaded or not', () => {
  for (const status of [403, 404]) {
    const error = RequestError.fromBody(status, {});
    assert.equal(
      every(
        polled({
          data: { done: false },
          error,
          dataUpdateCount: 1,
          errorUpdateCount: 1,
        }),
      ),
      false,
    );
    assert.equal(every(polled({ error, errorUpdateCount: 1 })), false);
  }
});

test('a view opened before its contest asks again slowly, spread out, until it loads', () => {
  const early = (chance: number) =>
    pollInterval<Data>(() => false, { random: () => chance, opensLater: true });
  const notFound = RequestError.fromBody(404, {});
  const waiting = polled({ error: notFound, errorUpdateCount: 1 });
  assert.equal(early(0)(waiting), UNOPENED_POLL_MS);
  assert.equal(
    early(1)(polled({ error: notFound, errorUpdateCount: 1 })),
    UNOPENED_POLL_MS * (1 - POLL_SPREAD),
  );
  // It had loaded and is gone now, or may not be read at all.
  assert.equal(
    early(0)(
      polled({
        data: { done: false },
        error: notFound,
        dataUpdateCount: 1,
        errorUpdateCount: 1,
      }),
    ),
    false,
  );
  const forbidden = RequestError.fromBody(403, {});
  assert.equal(
    early(0)(polled({ error: forbidden, errorUpdateCount: 1 })),
    false,
  );
});

test('a failing poll waits a jittered backoff, never less than its pace', () => {
  assert.equal(nextPollDelay(1_000, 0, { random: () => 0 }), 1_000);
  // Equal jitter: somewhere in the upper half of the doubled wait.
  assert.equal(nextPollDelay(1_000, 3, { random: () => 0 }), 4_000);
  assert.equal(nextPollDelay(1_000, 3, { random: () => 1 }), 8_000);
  assert.equal(
    nextPollDelay(1_000, 20, { random: () => 1 }),
    POLL_BACKOFF_MAX_MS,
  );
  assert.equal(
    nextPollDelay(1_000, 20, { random: () => 0 }),
    POLL_BACKOFF_MAX_MS / 2,
  );
  assert.equal(nextPollDelay(60_000, 5, { random: () => 0 }), 60_000);
});

test('a failing poll keeps its jittered wait however often it is asked', () => {
  // TanStack asks for the interval on every render and restarts its timer
  // whenever the answer changes: a wait drawn anew each time would never end.
  let draws = 0;
  const jittered = pollInterval<Data>(1_000, {
    random: () => [0, 1][draws++ % 2],
  });
  const query = polled({
    data: { done: false },
    error: serverError,
    dataUpdateCount: 1,
    errorUpdateCount: 3,
  });
  const first = jittered(query);
  assert.equal(jittered(query), first);
  assert.equal(jittered(query), first);
  // The next failure draws its wait afresh.
  const drawn = draws;
  query.state.errorUpdateCount += 1;
  jittered(query);
  assert.equal(draws, drawn + 1);
});

test('a poll that has never loaded keeps asking whatever its pace says', () => {
  // Every caller's pace, whether a number or a function of the data, may
  // say `false` while there is no data ("not yet"): with nothing on screen
  // and a failure, the poll asks again by the shared backoff all the same.
  const stops = pollInterval<Data>(() => false, { random: () => 1 });
  const temporary = new RequestError(503, 'PLUGIN_UNAVAILABLE');
  for (const error of [serverError, temporary, RequestError.network()]) {
    const query = polled({});
    const fail = () => {
      query.state.error = error;
      query.state.errorUpdateCount += 1;
      return stops(query);
    };
    const waits = Array.from({ length: 12 }, fail);
    assert.ok(
      waits.every((wait) => typeof wait === 'number' && wait > 0),
      String(waits),
    );
    assert.equal(waits.at(-1), POLL_BACKOFF_MAX_MS);
  }
  // A refusal asking again cannot change still stops.
  assert.equal(
    stops(
      polled({ error: RequestError.fromBody(403, {}), errorUpdateCount: 1 }),
    ),
    false,
  );
});

test('data nothing polls is asked for again after a refresh that failed, until it succeeds', () => {
  const stops = pollInterval<Data>(() => false, { random: () => 1 });
  const query = polled({ data: { done: true }, dataUpdateCount: 1 });
  assert.equal(stops(query), false);
  for (const error of [serverError, RequestError.network()]) {
    query.state.error = error;
    query.state.errorUpdateCount += 1;
    const wait = stops(query);
    assert.ok(typeof wait === 'number' && wait > 0, String(wait));
  }
  query.state.error = null;
  query.state.dataUpdateCount += 1;
  assert.equal(stops(query), false);
  // The server's answer to the question itself stands.
  query.state.error = RequestError.fromBody(400, {});
  query.state.errorUpdateCount += 1;
  assert.equal(stops(query), false);
});

test("a failing poll waits at least the server's Retry-After, spread across seats", () => {
  const busy = new RequestError(503, 'QUEUE_OVERLOADED', '', undefined, 10_000);
  assert.equal(
    nextPollDelay(1_000, 1, { random: () => 0, error: busy }),
    10_000,
  );
  assert.equal(
    nextPollDelay(1_000, 1, { random: () => 1, error: busy }),
    20_000,
  );
  // A backoff already longer than Retry-After stands.
  assert.equal(
    nextPollDelay(1_000, 20, { random: () => 1, error: busy }),
    POLL_BACKOFF_MAX_MS,
  );
});

test('a succeeding poll comes early by up to the spread, drawn once per answer', () => {
  const draws = [1, 0, 0.5];
  const spread = pollInterval<Data>(10_000, {
    random: () => draws.shift() ?? 0.5,
    spread: 0.1,
  });
  const query = polled({ data: { done: false }, dataUpdateCount: 1 });
  assert.equal(spread(query), 9_000);
  // Asked again for the same answer, it keeps its wait.
  assert.equal(spread(query), 9_000);
  query.state.dataUpdateCount += 1;
  assert.equal(spread(query), 10_000);
  query.state.dataUpdateCount += 1;
  assert.equal(spread(query), 9_500);
});

test('a spread poll is never later than its pace, nor past what a timer holds', () => {
  // A pace that names a deadline (a contest's start) is never missed.
  const late = pollInterval<Data>(60_000, { random: () => 0, spread: 0.1 });
  assert.equal(
    late(polled({ data: { done: false }, dataUpdateCount: 1 })),
    60_000,
  );
  // A browser fires a longer timer at once.
  const far = pollInterval<Data>(3_000_000_000, { random: () => 0 });
  assert.equal(
    far(polled({ data: { done: false }, dataUpdateCount: 1 })),
    2 ** 31 - 1,
  );
});

test('every poll spreads by default, and a stopped one stays stopped', () => {
  const spread = pollInterval<Data>((data) => (data?.done ? false : 10_000), {
    random: () => 1,
  });
  assert.equal(
    spread(polled({ data: { done: false }, dataUpdateCount: 1 })),
    10_000 * (1 - POLL_SPREAD),
  );
  assert.equal(
    spread(polled({ data: { done: true }, dataUpdateCount: 1 })),
    false,
  );
});

test('views that read one query at different paces each keep their wait', () => {
  // The console's Auto and its feed wall read the relay's status at their own
  // paces; asked in turn on every render, each must keep its answer.
  let draws = 0;
  const random = () => [0, 1, 0.5, 0.25][draws++ % 4];
  const slow = pollInterval<Data>(5_000, { random, spread: 0.1 });
  const fast = pollInterval<Data>(2_000, { random, spread: 0.1 });
  const query = polled({ data: { done: false }, dataUpdateCount: 1 });
  const slowWait = slow(query);
  const fastWait = fast(query);
  for (let render = 0; render < 5; render += 1) {
    assert.equal(slow(query), slowWait);
    assert.equal(fast(query), fastWait);
  }
  // One draw for the answer, taken at either pace.
  assert.equal(draws, 1);
  assert.equal(slowWait, 5_000);
  assert.equal(fastWait, 2_000);
  // Failing, each keeps its own backoff the same way.
  query.state.error = serverError;
  query.state.errorUpdateCount = 1;
  const slowRetry = slow(query);
  const fastRetry = fast(query);
  for (let render = 0; render < 5; render += 1) {
    assert.equal(slow(query), slowRetry);
    assert.equal(fast(query), fastRetry);
  }
});

test('a pace that moves with time draws once per answer, however many it asks at', () => {
  // A countdown asks at the time left on every render: each pace gets the
  // same share of spread, and nothing is kept per pace.
  let draws = 0;
  let asked = 0;
  const countdown = pollInterval<Data>(
    (data) => (data?.done ? false : 1_000_000 - asked * 1_000),
    { random: () => (draws++, 0.5), spread: 0.1 },
  );

  const query = polled({ data: { done: false }, dataUpdateCount: 1 });
  for (; asked < 1_000; asked += 1) {
    assert.equal(
      countdown(query),
      Math.round((1_000_000 - asked * 1_000) * 0.95),
    );
  }
  assert.equal(draws, 1);
  query.state.dataUpdateCount += 1;
  countdown(query);
  assert.equal(draws, 2);
});
