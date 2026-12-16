import { assertEquals } from 'jsr:@std/assert@1';

import { type Deps, type Kind, handle } from './handler.ts';

const READER = '0f8fad5b-d9cb-469f-a165-70867728950e';
type Call = { event: string; user: string; kind: Kind; product: string; until: Date | null };

function setup(fail?: string) {
  const calls: Call[] = [];
  const seen = new Set<string>();
  const deps: Deps = {
    secret: 'hook-secret',
    packs: ['celsus_pages_1000'],
    plans: ['celsus_monthly_1000'],
    sandbox: false,
    record: async (event, user, kind, product, until) => {
      if (fail) throw new Error(fail);
      calls.push({ event, user, kind, product, until });
      const fresh = !seen.has(event);
      seen.add(event);
      return fresh;
    },
  };
  return { deps, calls };
}

const send = (deps: Deps, event: Record<string, unknown>, auth = 'Bearer hook-secret') =>
  handle(
    new Request('https://x/functions/v1/purchases', {
      method: 'POST',
      headers: { Authorization: auth, 'Content-Type': 'application/json' },
      body: JSON.stringify({ api_version: '1.0', event }),
    }),
    deps,
  );

const event = (over: Record<string, unknown>) => ({
  id: crypto.randomUUID(),
  app_user_id: READER,
  environment: 'PRODUCTION',
  ...over,
});

Deno.test('a pack bought adds pages, once', async () => {
  const { deps, calls } = setup();
  const pack = event({ type: 'NON_RENEWING_PURCHASE', product_id: 'celsus_pages_1000' });
  const first = await send(deps, pack);
  assertEquals(first.status, 200);
  assertEquals(await first.json(), { recorded: true, kind: 'pack' });
  const again = await send(deps, pack);
  assertEquals(await again.json(), { recorded: false, kind: 'pack' });
  assertEquals(calls.map((c) => c.kind), ['pack', 'pack']);
});

Deno.test('a month of the plan paid for gives pages until it ends; the end takes them', async () => {
  const { deps, calls } = setup();
  const ends = Date.now() + 30 * 86_400_000;
  await send(deps, event({ type: 'INITIAL_PURCHASE', product_id: 'celsus_monthly_1000:monthly', expiration_at_ms: ends }));
  await send(deps, event({ type: 'RENEWAL', product_id: 'celsus_monthly_1000', expiration_at_ms: ends + 1 }));
  await send(deps, event({ type: 'CANCELLATION', product_id: 'celsus_monthly_1000', cancel_reason: 'UNSUBSCRIBE' }));
  await send(deps, event({ type: 'EXPIRATION', product_id: 'celsus_monthly_1000' }));
  assertEquals(calls.map((c) => [c.kind, c.product]), [
    ['plan', 'celsus_monthly_1000'],
    ['plan', 'celsus_monthly_1000'],
    ['plan_end', 'celsus_monthly_1000'],
  ]);
  assertEquals(calls[0].until?.getTime(), ends);
});

Deno.test('what is paid back is taken back', async () => {
  const { deps, calls } = setup();
  await send(deps, event({ type: 'CANCELLATION', product_id: 'celsus_pages_1000', cancel_reason: 'CUSTOMER_SUPPORT' }));
  await send(deps, event({ type: 'CANCELLATION', product_id: 'celsus_monthly_1000', cancel_reason: 'CUSTOMER_SUPPORT' }));
  assertEquals(calls.map((c) => c.kind), ['refund', 'plan_end']);
});

Deno.test('nothing is recorded without the secret', async () => {
  const { deps, calls } = setup();
  const pack = event({ type: 'NON_RENEWING_PURCHASE', product_id: 'celsus_pages_1000' });
  assertEquals((await send(deps, pack, 'Bearer wrong')).status, 401);
  assertEquals((await send(deps, pack, '')).status, 401);
  assertEquals((await send({ ...deps, secret: '' }, pack, 'Bearer ')).status, 401);
  assertEquals(calls.length, 0);
});

Deno.test('test purchases, other products and readers who are not Celsus readers count for nothing', async () => {
  const { deps, calls } = setup();
  const answers = await Promise.all([
    send(deps, event({ type: 'NON_RENEWING_PURCHASE', product_id: 'celsus_pages_1000', environment: 'SANDBOX' })),
    send(deps, event({ type: 'NON_RENEWING_PURCHASE', product_id: 'something_else' })),
    send(deps, event({ type: 'NON_RENEWING_PURCHASE', product_id: 'celsus_pages_1000', app_user_id: '$RCAnonymousID:abc' })),
    send(deps, event({ type: 'TEST', product_id: 'celsus_pages_1000' })),
    send(deps, event({ type: 'INITIAL_PURCHASE', product_id: 'celsus_monthly_1000' })),
  ]);
  assertEquals(answers.map((a) => a.status), [200, 200, 200, 200, 200]);
  assertEquals(calls.length, 0);
  const allowed = await send({ ...deps, sandbox: true }, event({ type: 'NON_RENEWING_PURCHASE', product_id: 'celsus_pages_1000', environment: 'SANDBOX' }));
  assertEquals((await allowed.json()).kind, 'pack');
});

Deno.test('a failure to record is answered so that it is sent again', async () => {
  const { deps } = setup('connection refused');
  const answer = await send(deps, event({ type: 'NON_RENEWING_PURCHASE', product_id: 'celsus_pages_1000' }));
  assertEquals(answer.status, 500);
  const gone = await send(setup('no_such_reader').deps, event({ type: 'NON_RENEWING_PURCHASE', product_id: 'celsus_pages_1000' }));
  assertEquals(gone.status, 200);
});
