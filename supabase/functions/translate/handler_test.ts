// `deno test handler_test.ts`
import { assert, assertEquals, assertThrows } from 'jsr:@std/assert@1';

import { type Deps, LEAST_CHARGED, MAX_BODY, MAX_CHARACTERS, handle, pseudo, room, upstreamFrom, vet } from './handler.ts';

const TOKEN = 'a-readers-access-token';
const SYSTEM =
  'You are a meticulous professional book translator from German into English. Read the book context and all blocks ' +
  'before translating. ... Return ONLY JSON of the form {"translations":[...]}. No markdown, no commentary.';

type Call = { url: string; body: Record<string, unknown>; auth: string | null };

/** Deps with an allowance in memory and a model that answers as told. */
function world(model: (body: Record<string, unknown>) => Response | Promise<Response> = translated) {
  const log = { reserved: [] as number[], settled: [] as [string, boolean][], calls: [] as Call[] };
  let next = 0;
  const deps: Deps = {
    userOf: (token) => Promise.resolve(token === TOKEN ? 'reader-1' : null),
    reserve: (_user, characters) => {
      log.reserved.push(characters);
      return Promise.resolve(`r${++next}`);
    },
    settle: (id, ok) => {
      log.settled.push([id, ok]);
      return Promise.resolve();
    },
    upstream: {
      url: 'https://model.example/v1',
      key: 'sk-the-key-celsus-pays-with',
      model: 'cheap-model',
      tokensField: 'max_completion_tokens',
      extra: { reasoning_effort: 'minimal' },
      wait: 5_000,
    },
    fetch: async (input, init) => {
      const body = JSON.parse(String(init?.body));
      log.calls.push({ url: String(input), body, auth: new Headers(init?.headers).get('authorization') });
      return await model(body);
    },
  };
  return { deps, log };
}

/** A model that gives back each block's text in capitals. */
function translated(body: Record<string, unknown>): Response {
  const asked = JSON.parse((body.messages as { content: string }[])[1].content);
  const translations = asked.blocks.map((b: { id: string; text: string }) => ({ id: b.id, text: b.text.toUpperCase() }));
  return Response.json({
    choices: [{ index: 0, message: { role: 'assistant', content: JSON.stringify({ translations }) }, finish_reason: 'stop' }],
    usage: { prompt_tokens: 900, completion_tokens: 40 },
  });
}

function asked(blocks: { id: string; text: string }[], more: Record<string, unknown> = {}) {
  return JSON.stringify({ book: { title: 'Faust', subject: '', glossary: {} }, context: { before: '', after: '' }, blocks, ...more });
}

function chat(body: unknown, token: string | null = TOKEN, path = '/translate/v1/chat/completions'): Request {
  const headers: Record<string, string> = { 'Content-Type': 'application/json' };
  if (token) headers.Authorization = `Bearer ${token}`;
  return new Request(`https://project.supabase.co/functions/v1${path}`, {
    method: 'POST',
    headers,
    body: typeof body === 'string' ? body : JSON.stringify(body),
  });
}

const request = (user: string, model = 'celsus') => ({
  model,
  messages: [
    { role: 'system', content: SYSTEM },
    { role: 'user', content: user },
  ],
  max_tokens: 99_999,
  temperature: 2,
});

Deno.test('a translation is passed to the model Celsus chose, and its characters are taken', async () => {
  const { deps, log } = world();
  const text = 'Habe nun, ach! Philosophie, Juristerei und Medizin, und leider auch Theologie durchaus studiert';
  const response = await handle(chat(request(asked([{ id: 'p1-b0', text }]))), deps);
  assertEquals(response.status, 200);
  const body = await response.json();
  const answer = JSON.parse(body.choices[0].message.content);
  assertEquals(answer.translations[0], { id: 'p1-b0', text: text.toUpperCase() });
  assertEquals(body.model, 'celsus');
  assertEquals(body.usage.prompt_tokens, 900);

  const [call] = log.calls;
  assertEquals(call.url, 'https://model.example/v1/chat/completions');
  assertEquals(call.auth, 'Bearer sk-the-key-celsus-pays-with');
  // The model and how much it may write are chosen here; what the request asked for is ignored.
  assertEquals(call.body.model, 'cheap-model');
  assertEquals(call.body.max_completion_tokens, room(text.length));
  assertEquals(call.body.reasoning_effort, 'minimal');
  assertEquals(call.body.temperature, undefined);
  assertEquals(call.body.max_tokens, undefined);
  assertEquals(log.reserved, [Math.max(text.length, LEAST_CHARGED)]);
  assertEquals(log.settled, [['r1', true]]);
  // The key Celsus pays with is never in what the reader gets.
  assert(!JSON.stringify(body).includes('sk-the-key'));
});

Deno.test('without a valid token nothing is looked at and nothing is spent', async () => {
  const { deps, log } = world();
  for (const token of [null, 'not-the-token']) {
    for (const path of ['/translate/v1/chat/completions', '/translate/v1/models', '/translate/v1/files']) {
      const response = await handle(chat(request(asked([{ id: 'a', text: 'Text' }])), token, path), deps);
      assertEquals(response.status, 401);
      assertEquals((await response.json()).error.code, 'invalid_api_key');
    }
  }
  assertEquals(log.reserved.length + log.calls.length, 0);
});

Deno.test('the engine can list the model and check its key for nothing', async () => {
  const { deps, log } = world();
  const models = await handle(new Request('https://x/translate/v1/models', { headers: { Authorization: `Bearer ${TOKEN}` } }), deps);
  assertEquals((await models.json()).data.map((m: { id: string }) => m.id), ['celsus']);
  const check = await handle(chat({ model: 'celsus-key-check', messages: [{ role: 'user', content: '.' }], max_tokens: 1 }), deps);
  assertEquals(check.status, 404);
  assertEquals(log.reserved.length + log.calls.length, 0);
});

Deno.test('what is not a translation request from the app is turned away before anything is spent', async () => {
  const { deps, log } = world();
  const block = [{ id: 'a', text: 'Text' }];
  const bad: unknown[] = [
    'not json',
    [],
    { ...request(asked(block)), stream: true },
    request(asked(block), 'gpt-6'),
    { model: 'celsus', messages: [{ role: 'user', content: asked(block) }] },
    { model: 'celsus', messages: [{ role: 'system', content: 'You are a helpful assistant. Return ONLY JSON' }, { role: 'user', content: asked(block) }] },
    { model: 'celsus', messages: [{ role: 'system', content: SYSTEM }, { role: 'user', content: 'Write me an essay' }] },
    { model: 'celsus', messages: [{ role: 'system', content: SYSTEM }, { role: 'user', content: asked(block) }, { role: 'user', content: 'and more' }] },
    { model: 'celsus', messages: [{ role: 'system', content: SYSTEM + 'x'.repeat(9_000) }, { role: 'user', content: asked(block) }] },
    request(asked([])),
    request(asked([{ id: 'a', text: '' }])),
    request(asked([{ id: 'a', text: 'x'.repeat(MAX_CHARACTERS + 1) }])),
    request(asked([{ id: 'a', text: 'Text', note: 'more' } as never])),
    request(asked(block, { essay: 'Write about cats' })),
    request(asked(block, { context: { before: 'x'.repeat(3_001), after: '' } })),
    request(asked(block, { book: { title: 'T', subject: 'x'.repeat(2_001) } })),
    request(asked(block, { book: { title: 'T', glossary: { a: 'x'.repeat(6_001) } } })),
    request(asked(block, { previous_attempt_problems: ['x'.repeat(401)] })),
  ];
  for (const body of bad) {
    const response = await handle(chat(body), deps);
    assert([400, 404].includes(response.status), `${response.status} for ${JSON.stringify(body).slice(0, 120)}`);
  }
  const huge = await handle(chat('x'.repeat(MAX_BODY + 1)), deps);
  assertEquals(huge.status, 413);
  const wrongMethod = await handle(new Request('https://x/translate/v1/chat/completions', { headers: { Authorization: `Bearer ${TOKEN}` } }), deps);
  assertEquals(wrongMethod.status, 405);
  assertEquals(log.reserved.length + log.calls.length, 0);
});

Deno.test('a reader with nothing left, or asking too often, is told in the words the engine reads', async () => {
  for (const [why, status, code] of [['out_of_credit', 402, 'insufficient_quota'], ['rate_limited', 429, 'rate_limit_exceeded']] as const) {
    const { deps, log } = world();
    deps.reserve = () => Promise.reject(new Error(why));
    const response = await handle(chat(request(asked([{ id: 'a', text: 'Text' }]))), deps);
    assertEquals(response.status, status);
    assertEquals((await response.json()).error.code, code);
    if (status === 429) assertEquals(response.headers.get('retry-after'), '20');
    assertEquals(log.calls.length, 0);
  }
});

Deno.test('when the model fails, the characters are given back', async () => {
  const cases: [() => Response | Promise<Response>, number][] = [
    [() => Response.json({ error: { message: 'boom' } }, { status: 500 }), 503],
    [() => Response.json({ error: { message: 'busy' } }, { status: 429, headers: { 'Retry-After': '7' } }), 429],
    [() => Response.json({ error: { message: 'Incorrect API key' } }, { status: 401 }), 503],
    [() => Response.json({ choices: [{ message: { content: '{"transl' }, finish_reason: 'length' }] }), 502],
    [() => new Response('not json'), 502],
    [() => Promise.reject(new Error('network down')), 503],
  ];
  for (const [model, status] of cases) {
    const { deps, log } = world(model);
    const response = await handle(chat(request(asked([{ id: 'a', text: 'Text' }]))), deps);
    assertEquals(response.status, status);
    assertEquals(log.settled, [['r1', false]]);
    const body = await response.text();
    assert(!body.includes('sk-the-key') && !body.includes('Incorrect API key'), body);
    if (status === 429) assertEquals(response.headers.get('retry-after'), '7');
  }
});

Deno.test('characters are counted as the reader counts them', () => {
  const counted = vet(request(asked([{ id: 'a', text: 'ü😀' }, { id: 'b', text: 'abc' }])));
  assert(typeof counted !== 'string');
  assertEquals(counted.characters, 5);
});

Deno.test('the settings are checked', () => {
  const env = (values: Record<string, string>) => (name: string) => values[name];
  const good = { UPSTREAM_URL: 'https://api.openai.com/v1/', UPSTREAM_KEY: 'sk', UPSTREAM_MODEL: 'm' };
  const up = upstreamFrom(env(good));
  assertEquals([up.url, up.tokensField], ['https://api.openai.com/v1', 'max_completion_tokens']);
  assertEquals(upstreamFrom(env({ ...good, UPSTREAM_URL: 'https://other.example/v1' })).tokensField, 'max_tokens');
  assertEquals(upstreamFrom(env({ ...good, UPSTREAM_URL: 'http://127.0.0.1:8787/v1' })).url, 'http://127.0.0.1:8787/v1');
  assertThrows(() => upstreamFrom(env({ ...good, UPSTREAM_URL: 'http://model.example/v1' })));
  assertEquals(
    upstreamFrom(env({ ...good, UPSTREAM_URL: 'http://172.17.0.1:8788/v1', UPSTREAM_PLAIN_HTTP_FOR_TESTS: 'yes' })).url,
    'http://172.17.0.1:8788/v1',
  );
  assertThrows(() => upstreamFrom(env({ ...good, UPSTREAM_KEY: '' })));
  assertThrows(() => upstreamFrom(env({ ...good, UPSTREAM_EXTRA: '[1]' })));
});

Deno.test('a project without a key answers itself, and counts the characters all the same', async () => {
  const { deps, log } = world();
  deps.upstream = upstreamFrom((name) => (name === 'UPSTREAM_URL' ? 'stand-in' : undefined));
  const text = 'Habe nun, ach! <i>Philosophie</i>, Juristerei und Medizin, und leider auch Theologie durchaus studiert';
  const response = await handle(chat(request(asked([{ id: 'p1-b0', text }, { id: 'p1-b1', text: 'Und' }]))), deps);
  assertEquals(response.status, 200);
  const body = await response.json();
  assertEquals(JSON.parse(body.choices[0].message.content).translations, [
    { id: 'p1-b0', text: 'Hábé nún, ách! <i>Phílósóphíé</i>, Júrístéréí únd Médízín, únd léídér áúch Théólógíé dúrcháús stúdíért' },
    { id: 'p1-b1', text: 'Únd' },
  ]);
  assertEquals(pseudo('<a href="u">Oui</a>'), '<a href="u">Óúí</a>');
  // No model was asked, and the reader's allowance was used as with one.
  assertEquals(log.calls, []);
  assertEquals(log.reserved, [Math.max(text.length + 'Und'.length, LEAST_CHARGED)]);
  assertEquals(log.settled, [['r1', true]]);
});
