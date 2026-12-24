/**
 * Celsus's own translation provider, as the app's engine talks to it: an OpenAI-compatible chat endpoint that
 * passes the text of a book to the model Celsus pays for, and takes what it costs from the reader's allowance.
 *
 * It answers to the engine and to nothing else:
 *
 * - every request needs a signed-in reader's access token;
 * - a request must be a translation exactly as the engine asks for one (its instructions, then the blocks to
 *   translate as JSON), within limits on every part, or it is turned away before anything is spent;
 * - the model, and how much it may write, are chosen here, never by the request;
 * - characters are taken before the model is asked and given back if it fails or runs out of room.
 *
 * Nothing that is sent is kept or written to the log.
 *
 * Everything outside, the database and the model, is handed in as `Deps`, so that this can be tested without
 * either.
 */

/** What the handler needs from outside. */
export type Deps = {
  /** The reader an access token belongs to, or null if it is not a valid one. */
  userOf: (token: string) => Promise<string | null>;
  /** Take characters for one request; gives the request's id. Throws an error whose message says why not. */
  reserve: (user: string, characters: number) => Promise<string>;
  /** Say how a request ended; a failed one gives its characters back. */
  settle: (id: string, ok: boolean, usage?: { model: string; prompt: number; completion: number }) => Promise<void>;
  upstream: Upstream;
  /** `fetch`, for tests to replace. */
  fetch?: typeof fetch;
};

/** The model Celsus pays for. */
export type Upstream = {
  /** Its address, ending in `/v1`. */
  url: string;
  key: string;
  model: string;
  /** The field that limits how much it writes: `max_completion_tokens` for OpenAI, `max_tokens` elsewhere. */
  tokensField: string;
  /** Anything else to put in each request, such as how hard a reasoning model should think. */
  extra: Record<string, unknown>;
  /** How long to wait for an answer, in milliseconds. */
  wait: number;
  /** No model is asked: the function answers itself, as `standIn` does. For a project that has no key yet. */
  standIn?: boolean;
};

/** What UPSTREAM_URL is set to for a project that answers itself. */
export const STAND_IN = 'stand-in';

/**
 * What the stand-in "translates" `text` to: the same words with accents on their vowels, as the test provider
 * does (`crates/celsus-testapi`). Tags such as `<i>` and everything that is not a plain vowel stay as they are.
 */
export function pseudo(text: string): string {
  const accents: Record<string, string> = { a: 'á', e: 'é', i: 'í', o: 'ó', u: 'ú', A: 'Á', E: 'É', I: 'Í', O: 'Ó', U: 'Ú' };
  let inTag = false;
  let out = '';
  for (const c of text) {
    if (c === '<') inTag = true;
    else if (c === '>') inTag = false;
    out += inTag ? c : (accents[c] ?? c);
  }
  return out;
}

/** The stand-in's answer to a request, in the shape a model's answer has. */
function standIn(messages: { role: string; content: string }[]): Response {
  const asked = messages[messages.length - 1]?.content ?? '';
  let blocks: unknown;
  try {
    blocks = (JSON.parse(asked) as Json).blocks;
  } catch {
    blocks = undefined;
  }
  const translations = (Array.isArray(blocks) ? blocks : []).filter(isObject).map((b) => ({
    id: b.id,
    text: pseudo(typeof b.text === 'string' ? b.text : ''),
  }));
  return Response.json({
    choices: [{ index: 0, message: { role: 'assistant', content: JSON.stringify({ translations }) }, finish_reason: 'stop' }],
    usage: { prompt_tokens: 0, completion_tokens: 0 },
  });
}

/** The name the app asks for. Any other is not offered. */
export const MODEL = 'celsus';
/** The name the engine uses to check a key without spending anything. */
const KEY_CHECK = 'celsus-key-check';

/** The most a request may carry, in bytes. A batch of a book's text is a few thousand characters. */
export const MAX_BODY = 256 * 1024;
/** The most characters of text to translate in one request; the engine sends at most 20,000. */
export const MAX_CHARACTERS = 25_000;
/** A request is counted as at least this many characters: each one costs the instructions as well. */
export const LEAST_CHARGED = 200;
const MAX_BLOCKS = 400;
const MAX_CONTEXT = 3_000;
const MAX_SYSTEM = 8_000;
const SYSTEM_START = 'You are a meticulous professional book translator from ';
const SYSTEM_HAS = 'Return ONLY JSON';

type Json = Record<string, unknown>;

const headers = { 'Content-Type': 'application/json', 'Cache-Control': 'no-store', 'X-Content-Type-Options': 'nosniff' };

function answer(status: number, body: unknown, extra: Record<string, string> = {}): Response {
  return new Response(JSON.stringify(body), { status, headers: { ...headers, ...extra } });
}

/** An error the way OpenAI words one, which is how the engine reads it. */
function failure(status: number, message: string, code: string, type = 'invalid_request_error', extra = {}): Response {
  return answer(status, { error: { message, type, param: null, code } }, extra);
}

const refused = (why: string) => failure(400, why, 'invalid_request');

/** Characters as the reader counts them, not UTF-16 units. */
const length = (s: string) => [...s].length;

const isObject = (v: unknown): v is Json => typeof v === 'object' && v !== null && !Array.isArray(v);

/**
 * Check that `body` is a translation request as the engine makes it, and count the characters to translate.
 * Gives the messages to send on, or why it is refused.
 */
export function vet(body: unknown): { messages: { role: string; content: string }[]; characters: number } | string {
  if (!isObject(body)) return 'The request body must be a JSON object.';
  if (body.stream === true) return 'Answers are not streamed.';
  const messages = body.messages;
  if (!Array.isArray(messages) || messages.length !== 2) return 'A request has two messages: instructions, then text.';
  const [system, user] = messages as unknown[];
  if (!isObject(system) || system.role !== 'system' || typeof system.content !== 'string') {
    return 'The first message must be the instructions.';
  }
  if (!isObject(user) || user.role !== 'user' || typeof user.content !== 'string') {
    return 'The second message must be the text to translate.';
  }
  const instructions = system.content;
  if (length(instructions) > MAX_SYSTEM || !instructions.startsWith(SYSTEM_START) || !instructions.includes(SYSTEM_HAS)) {
    return 'Only translation requests from the Celsus app are taken.';
  }
  let asked: unknown;
  try {
    asked = JSON.parse(user.content);
  } catch {
    return 'The text to translate must be JSON.';
  }
  if (!isObject(asked)) return 'The text to translate must be a JSON object.';
  const known = ['book', 'context', 'blocks', 'previous_attempt_problems'];
  if (Object.keys(asked).some((k) => !known.includes(k))) return 'The text to translate has fields it should not.';

  const blocks = asked.blocks;
  if (!Array.isArray(blocks) || blocks.length === 0 || blocks.length > MAX_BLOCKS) {
    return `There must be between 1 and ${MAX_BLOCKS} blocks.`;
  }
  let characters = 0;
  for (const block of blocks) {
    if (!isObject(block) || typeof block.id !== 'string' || typeof block.text !== 'string') {
      return 'Each block has an id and a text.';
    }
    if (block.id.length > 64 || Object.keys(block).length !== 2) return 'A block has an id and a text, nothing else.';
    characters += length(block.text);
  }
  if (characters === 0) return 'There is no text to translate.';
  if (characters > MAX_CHARACTERS) return `A request may carry at most ${MAX_CHARACTERS} characters to translate.`;

  // What surrounds the blocks only helps the model; it is limited so that it cannot carry a book of its own.
  const book = asked.book ?? {};
  const context = asked.context ?? {};
  if (!isObject(book) || !isObject(context)) return 'The book and the context must be objects.';
  const text = (v: unknown, most: number) => v === undefined || (typeof v === 'string' && length(v) <= most);
  if (!text(book.title, 500) || !text(book.subject, 2_000)) return 'The book is described at too great a length.';
  if (!text(context.before, MAX_CONTEXT) || !text(context.after, MAX_CONTEXT)) return 'The context is too long.';
  if (book.glossary !== undefined) {
    if (!isObject(book.glossary)) return 'The glossary must be an object.';
    const entries = Object.entries(book.glossary);
    const size = entries.reduce((n, [k, v]) => n + length(k) + (typeof v === 'string' ? length(v) : Infinity), 0);
    if (entries.length > 300 || size > 6_000) return 'The glossary is too long.';
  }
  const problems = asked.previous_attempt_problems;
  if (problems !== undefined) {
    if (!Array.isArray(problems) || problems.length > 40 || problems.some((p) => typeof p !== 'string' || length(p) > 400)) {
      return 'The problems of an earlier answer are too many or too long.';
    }
  }
  return {
    messages: [
      { role: 'system', content: instructions },
      { role: 'user', content: user.content },
    ],
    characters,
  };
}

/** How much the model may write for `characters` of text: room for the translation, and no more. */
export function room(characters: number): number {
  return Math.min(16_384, characters + 1_024);
}

/** The token a request carries, if it carries one. */
function tokenOf(request: Request): string | null {
  const header = request.headers.get('authorization') ?? '';
  const [scheme, token] = header.split(' ');
  return scheme?.toLowerCase() === 'bearer' && token ? token.trim() : null;
}

/** Read the body, but no more than `MAX_BODY` bytes of it. */
async function bodyOf(request: Request): Promise<string | null> {
  const declared = Number(request.headers.get('content-length') ?? '0');
  if (declared > MAX_BODY) return null;
  const reader = request.body?.getReader();
  if (!reader) return '';
  const parts: Uint8Array[] = [];
  let size = 0;
  for (;;) {
    const { done, value } = await reader.read();
    if (done) break;
    size += value.length;
    if (size > MAX_BODY) {
      await reader.cancel();
      return null;
    }
    parts.push(value);
  }
  const all = new Uint8Array(size);
  let at = 0;
  for (const part of parts) {
    all.set(part, at);
    at += part.length;
  }
  return new TextDecoder().decode(all);
}

export async function handle(request: Request, deps: Deps): Promise<Response> {
  const path = new URL(request.url).pathname;
  const chat = path.endsWith('/v1/chat/completions');
  const models = path.endsWith('/v1/models');
  // The token is looked at before anything else, so that nothing is said to anyone without one.
  const token = tokenOf(request);
  const user = token ? await deps.userOf(token).catch(() => null) : null;
  if (!user) {
    return failure(401, 'Sign in to translate with Celsus.', 'invalid_api_key', 'invalid_request_error', {
      'WWW-Authenticate': 'Bearer',
    });
  }
  if (!chat && !models) return failure(404, 'There is nothing at this address.', 'not_found');
  if (models) {
    if (request.method !== 'GET') return failure(405, 'Use GET.', 'method_not_allowed');
    return answer(200, { object: 'list', data: [{ id: MODEL, object: 'model', created: 0, owned_by: 'celsus' }] });
  }
  if (request.method !== 'POST') return failure(405, 'Use POST.', 'method_not_allowed');

  const raw = await bodyOf(request);
  if (raw === null) return failure(413, 'The request is too large.', 'too_large');
  let body: unknown;
  try {
    body = JSON.parse(raw);
  } catch {
    return refused('The request body is not JSON.');
  }
  const model = isObject(body) ? body.model : undefined;
  if (model !== MODEL) {
    // The engine's key check names a model nobody has: the key was taken, and nothing is spent.
    return failure(404, `The model ${model === KEY_CHECK ? 'asked for' : String(model)} is not offered.`, 'model_not_found');
  }
  const vetted = vet(body);
  if (typeof vetted === 'string') return refused(vetted);

  const charged = Math.max(vetted.characters, LEAST_CHARGED);
  let id: string;
  try {
    id = await deps.reserve(user, charged);
  } catch (error) {
    const why = error instanceof Error ? error.message : String(error);
    if (why.includes('out_of_credit')) {
      return failure(402, 'You have no pages left. Buy more, or wait for next month.', 'insufficient_quota', 'insufficient_quota');
    }
    if (why.includes('rate_limited')) {
      return failure(429, 'Too many requests. Try again in 20 seconds.', 'rate_limit_exceeded', 'rate_limit_error', {
        'Retry-After': '20',
      });
    }
    console.error('reserve failed');
    return failure(503, 'The allowance could not be checked. Try again shortly.', 'unavailable', 'server_error', {
      'Retry-After': '5',
    });
  }

  const up = deps.upstream;
  const sent = {
    ...up.extra,
    model: up.model,
    messages: vetted.messages,
    [up.tokensField]: room(vetted.characters),
  };
  let reply: Response;
  try {
    reply = up.standIn ? standIn(vetted.messages) : await (deps.fetch ?? fetch)(`${up.url}/chat/completions`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json', Authorization: `Bearer ${up.key}` },
      body: JSON.stringify(sent),
      redirect: 'error',
      signal: AbortSignal.timeout(up.wait),
    });
  } catch {
    await deps.settle(id, false).catch(() => {});
    return failure(503, 'The model did not answer. Try again shortly.', 'unavailable', 'server_error', { 'Retry-After': '5' });
  }

  let parsed: Json | null = null;
  try {
    parsed = (await reply.json()) as Json;
  } catch {
    parsed = null;
  }
  const choice = parsed && Array.isArray(parsed.choices) ? (parsed.choices[0] as Json | undefined) : undefined;
  const message = choice && isObject(choice.message) ? choice.message : undefined;
  const content = typeof message?.content === 'string' ? message.content : null;
  if (!reply.ok || content === null || choice?.finish_reason === 'length') {
    // Nothing usable came back: the reader keeps their characters.
    await deps.settle(id, false).catch(() => {});
    if (reply.status === 429) {
      const wait = reply.headers.get('retry-after') ?? '10';
      return failure(429, 'The model is busy. Try again shortly.', 'rate_limit_exceeded', 'rate_limit_error', {
        'Retry-After': /^\d{1,4}$/.test(wait) ? wait : '10',
      });
    }
    if (reply.ok) return failure(502, 'The model gave no usable answer.', 'bad_answer', 'server_error');
    console.error(`the model answered ${reply.status}`);
    return failure(503, 'The translation service is having trouble. Try again shortly.', 'unavailable', 'server_error', {
      'Retry-After': '10',
    });
  }

  const usage = isObject(parsed?.usage) ? parsed.usage : {};
  const prompt = Number(usage.prompt_tokens) || 0;
  const completion = Number(usage.completion_tokens) || 0;
  await deps.settle(id, true, { model: up.model, prompt, completion }).catch(() => console.error('settle failed'));
  return answer(200, {
    id: `celsus-${id}`,
    object: 'chat.completion',
    created: Math.floor(Date.now() / 1000),
    model: MODEL,
    choices: [{ index: 0, message: { role: 'assistant', content }, finish_reason: 'stop' }],
    usage: { prompt_tokens: prompt, completion_tokens: completion, total_tokens: prompt + completion },
  });
}

/** The upstream as the function's settings give it. Throws if a setting is missing or wrong. */
export function upstreamFrom(env: (name: string) => string | undefined): Upstream {
  const need = (name: string) => {
    const value = env(name)?.trim();
    if (!value) throw new Error(`${name} is not set`);
    return value;
  };
  if (env('UPSTREAM_URL')?.trim() === STAND_IN) {
    return { url: STAND_IN, key: '', model: STAND_IN, tokensField: 'max_tokens', extra: {}, wait: 0, standIn: true };
  }
  const url = need('UPSTREAM_URL').replace(/\/+$/, '');
  // The key Celsus pays with goes to this address; only a test may send it unencrypted, to a test provider.
  const local = /^http:\/\/(127\.0\.0\.1|localhost)(:\d+)?\//.test(`${url}/`);
  if (!url.startsWith('https://') && !local && env('UPSTREAM_PLAIN_HTTP_FOR_TESTS') !== 'yes') {
    throw new Error('UPSTREAM_URL must be https');
  }
  let extra: Json = {};
  const rawExtra = env('UPSTREAM_EXTRA')?.trim();
  if (rawExtra) {
    const value = JSON.parse(rawExtra);
    if (!isObject(value)) throw new Error('UPSTREAM_EXTRA must be a JSON object');
    extra = value;
  }
  return {
    url,
    key: need('UPSTREAM_KEY'),
    model: need('UPSTREAM_MODEL'),
    tokensField: env('UPSTREAM_TOKENS_FIELD')?.trim() || (url.includes('api.openai.com') ? 'max_completion_tokens' : 'max_tokens'),
    extra,
    wait: Number(env('UPSTREAM_WAIT_SECONDS') ?? '') * 1000 || 140_000,
  };
}
